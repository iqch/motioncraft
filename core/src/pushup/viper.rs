//! A pinned string of cross-sections, evaluated once per playback sample.
use super::{Armature, Axis, Muscle, Pushup, Vec2};

#[derive(Clone,Debug,PartialEq)]
pub struct Section {
    pub base:Vec2,
    pub center:Vec2,
    pub radius:f32,
    pub capture:f32,
    pub(crate) strain:f32,
}

pub(super) struct History {
    bones:[u64;2],
    nurbs:bool,
    axes:Vec<[Axis;3]>,
    lengths:Vec<f32>,
    span:f32,
}

// Two cubic Hermite spans, parametrized by their chord lengths.
fn rail(x:Vec2,j:Vec2,y:Vec2,dirs:[Vec2;2],n:usize,m:Muscle)->Vec<Vec2>{
    if m.nurbs {
        // Open quadratic NURBS: knots 000111, weights [1,w,1].
        let weight=m.joint_weight.clamp(0.01,100.) as f64;
        let point=|t:f64|{
            let s=1.-t;
            let mid=2.*s*t*weight;
            let denom=s*s+mid+t*t;
            x+(j-x)*((mid/denom) as f32)+(y-x)*((t*t/denom) as f32)
        };
        // Sample densely near the ends where high weights concentrate speed.
        let steps=(n*12).max(256);
        let mut table=Vec::with_capacity(steps+1);
        table.push((0.0_f64,0.0_f64));
        let mut prev=x;
        let mut length=0.0_f64;
        for k in 1..=steps {
            let t=0.5*(1.-(std::f64::consts::PI*k as f64/steps as f64).cos());
            let q=if k==steps {y}else{point(t)};
            length+=prev.distance(q) as f64;
            table.push((length,t));
            prev=q;
        }
        let mut nodes=Vec::with_capacity(n+1);
        nodes.push(x);
        let mut k=1;
        for i in 1..n {
            let target=length*i as f64/n as f64;
            while k<steps && table[k].0<target {k+=1;}
            let (start,mut lo)=table[k-1];
            let (end,mut hi)=table[k];
            let origin=point(lo);
            // Invert local travel too, even on straight nonuniform spans.
            if end>start {
                for _ in 0..12 {
                    let mid=(lo+hi)*0.5;
                    if (origin.distance(point(mid)) as f64)<target-start {lo=mid;}else{hi=mid;}
                }
            }
            nodes.push(point((lo+hi)*0.5));
        }
        nodes.push(y);
        return nodes
    }
    let a=j-x;let b=y-j;
    let (la,lb)=(a.length(),b.length());
    let u=a.normalized();let v=b.normalized();
    let orient=|d:Vec2,f:Vec2|if d.length()<1e-6 {f}else if d.dot(f)<0. {-d.normalized()}else{d.normalized()};
    let first=orient(dirs[0],if la>1e-5{u}else{v});
    let last=orient(dirs[1],if lb>1e-5{v}else{u});
    let mid=(u+v)*0.5;
    let half=n/2;
    (0..=n).map(|i|{
        if i==0{return x}
        if i==n{return y}
        let (start,end,d0,d1,len,t)=if la<1e-5 {
            (x,y,first,last,lb,i as f32/n as f32)
        }else if lb<1e-5 {
            (x,y,first,last,la,i as f32/n as f32)
        }else if i<=half {
            (x,j,first,mid,la,i as f32/half as f32)
        }else{
            (j,y,mid,last,lb,(i-half) as f32/(n-half) as f32)
        };
        if t==1. {return end}
        start+(end-start)*(t*t*(3.-2.*t))+(d0*(1.-t)-d1*t)*(len*t*(1.-t))
    }).collect()
}

pub(super) fn solve(m:Muscle,p:Pushup,x:Vec2,y:Vec2,rest:f32,axis:Vec2,joint:Vec2,dirs:[Vec2;2],
                    previous:Option<History>,fps:f32)->(History,Vec<Section>) {
    let n=m.links.clamp(2,48) as usize;
    let bones=m.anchors.map(|a|a.bone);
    let gain=m.strength.clamp(0.,1.);
    let tension=m.tension.clamp(0.,1.);
    let curve=rail(x,joint,y,dirs,n,m);
    let length=curve.windows(2).map(|w|w[0].distance(w[1])).sum::<f32>();
    let previous=previous.filter(|h|h.nurbs==m.nurbs && h.bones==bones && h.axes.len()==n+1);
    let cold=previous.is_none();
    let span=previous.as_ref().map_or(length.max(rest*0.0001),|h|h.span);
    let mut lengths=previous.as_ref().map_or_else(||vec![0.;n+1],|h|h.lengths.clone());
    let placement=axis*p.along+axis.perp()*p.normal;
    let swell=p.radius*m.bulge.clamp(-2.,2.)*(1.-length/span).max(0.)*gain;
    let envelope=|i:usize|{
        let half=n/2;
        let t=if m.nurbs{i as f32/n as f32}else if i<=half{i as f32/half as f32}else{(i-half) as f32/(n-half) as f32};
        (4.*t*(1.-t)).powi(2)
    };
    let base=|i:usize|curve[i]+placement*envelope(i);
    let goal=|i:usize|{
        let tangent=curve[(i+1).min(n)]-curve[i.saturating_sub(1)];
        base(i)+tangent.normalized().perp()*(swell*envelope(i))
    };
    let mut axes=previous.map_or_else(||(0..=n).map(|i|{
        let q=goal(i);
        [q.x,q.y,p.radius].map(Axis::rest)
    }).collect::<Vec<_>>(),|h|h.axes);
    let fps=fps.clamp(1.,240.);
    let steps=if cold || !m.center_motion.enabled {1}else{(240./fps).ceil() as usize};
    let rate=fps*steps as f32;
    let start=axes.iter().map(|a|Vec2::new(a[0].input,a[1].input)).collect::<Vec<_>>();
    let mut centers=vec![Vec2::ZERO;n+1];
    let mut corrections=centers.clone();
    for step in 1..=steps {
        let t=step as f32/steps as f32;
        for i in 0..=n {
            let q=start[i]+(goal(i)-start[i])*t;
            let a=&mut axes[i];
            if i==0 || i==n || cold || !m.center_motion.enabled {
                a[0]=Axis::rest(q.x);a[1]=Axis::rest(q.y);
            } else {
                a[0].advance(q.x,m.center_motion,rate,p.falloff.max(1.));
                a[1].advance(q.y,m.center_motion,rate,p.falloff.max(1.));
            }
            centers[i]=Vec2::new(a[0].position,a[1].position);
        }
        // Simultaneous elastic coupling of adjacent errors, with fixed end points.
        // Feed the impulse back into velocity so waves travel in both directions.
        if !cold && m.center_motion.enabled {
            let error=|i:usize|centers[i]-(start[i]+(goal(i)-start[i])*t);
            for i in 1..n {
                corrections[i]=(error(i-1)+error(i+1)-error(i)*2.)*(tension*(120./rate).powi(2));
            }
            for i in 1..n {
                for (k,d) in [corrections[i].x,corrections[i].y].into_iter().enumerate() {
                    axes[i][k].position+=d;
                    axes[i][k].velocity+=d*rate;
                }
            }
        }
    }
    for i in 0..=n {
        let q=goal(i);
        centers[i]=q+(Vec2::new(axes[i][0].position,axes[i][1].position)-q)*gain;
    }
    centers[0]=x;centers[n]=y;
    let mut sections=Vec::with_capacity(n+1);
    for i in 0..=n {
        let l=i.saturating_sub(1);let r=(i+1).min(n);
        let local=(centers[i].distance(centers[l])+centers[i].distance(centers[r]))*n as f32/(r-l) as f32;
        // Only strain relative to the initial posed section drives the skin.
        // Filter a dimensionless change, never the authored capture radius.
        if cold {lengths[i]=local;}
        let stretch=if (local-lengths[i]).abs()<=rest*1e-5 {1.}
            else {(local/lengths[i].max(rest*1e-5)).clamp(0.0625,16.)};
        let u=i as f32/n as f32;
        let neutral=m.response.at(0.5);
        let capture=p.radius*p.scale*m.profile.at(u)*neutral;
        let ratio=if neutral>1e-6 {m.response.at(stretch*0.5)/neutral}else{1.};
        let change=(ratio/stretch.sqrt()-1.).clamp(-1.,7.);
        let a=&mut axes[i][2];
        if cold {*a=Axis::rest(0.)}else{a.advance(change,m.radius_motion,fps,2.);}
        let radius=capture*(1.+gain*a.position).max(0.);
        let origin=base(i);
        sections.push(Section{base:origin,center:centers[i],capture,radius,strain:(stretch-1.).abs()});
    }
    (History{nurbs:m.nurbs,bones,axes,lengths,span},sections)
}

pub fn sections(arm:&Armature,joint:u64,world:&[(Vec2,Vec2)])->Option<Vec<Section>> {
    if let Some(s)=arm.viper.get(&joint){return Some(s.clone())}
    let p=*arm.pushups.get(&joint)?;
    let m=p.muscle.filter(|m|m.enabled && m.chain_enabled)?;
    let anchor=|a:super::Anchor|{
        let i=arm.bones.iter().position(|b|b.id==a.bone)?;
        let b=&arm.bones[i];let &(h,t)=world.get(i)?;
        Some((a.at(arm.point(b.parent).unwrap_or(b.head),b.tail),a.at(h,t),t-h))
    };
    let (a,x,da)=anchor(m.anchors[0])?;let (b,y,db)=anchor(m.anchors[1])?;
    let i=arm.bones.iter().position(|b|b.child==joint).or_else(||arm.bones.iter().position(|b|b.parent==joint))?;
    let &(h,t)=world.get(i)?;
    (a.distance(b)>1e-4).then(||solve(m,p,x,y,a.distance(b),(t-h).normalized(),if arm.bones[i].child==joint{t}else{h},[da,db],None,24.).1)
}

// Project onto the posed chain, then resize about its displaced center.
// Each sample starts from the skinned point, never the preceding frame's output.
pub fn deformation(s:&[Section],point:Vec2,p:&Pushup)->(Vec2,f32) {
    let project=|q:Vec2, moved:bool|{
        let mut best=f32::INFINITY;
        let mut hit=(0,0.,Vec2::ZERO);
        for (i,pair) in s.windows(2).enumerate() {
            let at=|v:&Section|if moved{v.center}else{v.base};
            let start=at(&pair[0]);
            let edge=at(&pair[1])-start;
            let t=((q-start).dot(edge)/edge.dot(edge).max(1e-10)).clamp(0.,1.);
            let radial=q-(start+edge*t);
            let d=radial.dot(radial);
            if d<best {best=d;hit=(i,t,radial);}
        }
        hit
    };
    let weight=|distance:f32,capture:f32|{
        if capture<=1e-6 {return 0.}
        if distance<=capture {return 1.}
        let outer=capture*(p.falloff/p.radius.max(1e-6)).max(1.);
        let f=((outer-distance)/(outer-capture).max(1e-6)).clamp(0.,1.);
        f*f*(3.-2.*f)
    };
    let (i,t,radial)=project(point,false);
    let (l,r)=(&s[i],&s[i+1]);
    let w=weight(radial.length(),l.capture+(r.capture-l.capture)*t);
    if w<=0. {return (Vec2::ZERO,0.)}
    let shift=((l.center-l.base)*(1.-t)+(r.center-r.base)*t)*w;
    let (i,t,radial)=project(point+shift,true);
    let (l,r)=(&s[i],&s[i+1]);
    let capture=l.capture+(r.capture-l.capture)*t;
    let distance=radial.length();
    let dr=(l.radius-l.capture)*(1.-t)+(r.radius-r.capture)*t;
    let influence=weight(distance,capture).min(w);
    (shift+radial*(dr*influence/distance.max(capture).max(1e-6)),w)
}

pub const MAX_POINTS:usize=16;
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Spline {
    data:[[f32;2];MAX_POINTS],
    count:usize,
}
impl Default for Spline {
    fn default()->Self {
        let mut data=[[0.;2];MAX_POINTS];
        data[0]=[0.,1.];data[1]=[1.,1.];
        Self{data,count:2}
    }
}
impl serde::Serialize for Spline {
    fn serialize<S:serde::Serializer>(&self,s:S)->Result<S::Ok,S::Error>{
        serde::Serialize::serialize(self.points(),s)
    }
}
impl<'de> serde::Deserialize<'de> for Spline {
    fn deserialize<D:serde::Deserializer<'de>>(d:D)->Result<Self,D::Error>{
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Stored { Legacy([f32;9]), Points(Vec<[f32;2]>) }
        let mut points=match <Stored as serde::Deserialize>::deserialize(d)? {
            Stored::Legacy(v) if v==[1.;9]=>return Ok(Self::default()),
            Stored::Legacy(v)=>v.into_iter().enumerate().map(|(i,y)|[i as f32/8.,y]).collect(),
            Stored::Points(v)=>v,
        };
        let n=points.len();
        if !(2..=MAX_POINTS).contains(&n) || points[0][0]!=0. || points[n-1][0]!=1.
            || points.windows(2).any(|w|w[0][0]>=w[1][0])
            || points.iter().any(|p|!p[0].is_finite() || !(0.0..=3.).contains(&p[1])) {
            return Err(serde::de::Error::custom("Invalid Viper radius profile"))
        }
        for point in &mut points {point[1]=point[1].min(1.);}
        let mut s=Self::default();s.count=n;s.data[..n].copy_from_slice(&points);
        Ok(s)
    }
}
impl Spline {
    pub fn points(&self)->&[[f32;2]] {&self.data[..self.count]}
    pub fn set(&mut self,i:usize,[x,y]:[f32;2]) {
        if i>=self.count{return}
        if i>0 && i+1<self.count {
            let lo=self.data[i-1][0]+0.0001;
            let hi=self.data[i+1][0]-0.0001;
            if lo<=hi {self.data[i][0]=x.clamp(lo,hi);}
        }
        self.data[i][1]=y.clamp(0.,1.);
    }
    pub fn insert(&mut self,x:f32)->Option<usize>{
        let i=self.points().partition_point(|p|p[0]<x);
        if self.count==MAX_POINTS || i==0 || i==self.count || x-self.data[i-1][0]<0.0001 || self.data[i][0]-x<0.0001 {return None}
        let y=self.at(x);
        self.data.copy_within(i..self.count,i+1);
        self.data[i]=[x,y];self.count+=1;
        Some(i)
    }
    pub fn remove(&mut self,i:usize){
        if i>0 && i+1<self.count {
            self.data.copy_within(i+1..self.count,i);
            self.count-=1;self.data[self.count]=[0.;2];
        }
    }
    pub fn at(&self,u:f32)->f32 {
        let p=self.points();
        let x=u.clamp(0.,1.);
        let i=p.partition_point(|v|v[0]<=x).saturating_sub(1).min(p.len()-2);
        let width=|j:usize|p[j+1][0]-p[j][0];
        let sec=|j:usize|(p[j+1][1]-p[j][1])/width(j);
        let tangent=|j:usize|{
            if j==0 || j+1==p.len(){return 0.}
            let a=sec(j-1);let b=sec(j);
            if a*b<=0.{return 0.}
            let l=2.*width(j)+width(j-1);let r=width(j)+2.*width(j-1);
            (l+r)/(l/a+r/b)
        };
        let h=width(i);let t=(x-p[i][0])/h;
        p[i][1]+(p[i+1][1]-p[i][1])*t*t*(3.-2.*t)
            +h*t*(1.-t)*((1.-t)*tangent(i)-t*tangent(i+1))
    }
}

// Unilateral contact for open and closed curves. Retain the material side through an
// axis crossing. Only correct residual penetration after skin smoothing.
pub(crate) fn support_contour(arm:&Armature,rest:&[Vec2],posed:&mut [Vec2]) {
    for (&joint,nodes) in &arm.viper {
        let Some(p)=arm.pushups.get(&joint) else {continue};
        let Some(m)=p.muscle.filter(|m|m.enabled && m.chain_enabled && m.contour_enabled) else {continue};
        let anchor=|a:super::Anchor|{
            let b=arm.bone(a.bone)?;
            Some(a.at(arm.point(b.parent).unwrap_or(b.head),b.tail))
        };
        let (Some(a),Some(b))=(anchor(m.anchors[0]),anchor(m.anchors[1])) else {continue};
        let Some(j)=arm.point(joint) else{continue};
        let dirs=m.anchors.map(|anchor|arm.bone(anchor.bone).map_or(Vec2::ZERO,|b|b.tail-arm.point(b.parent).unwrap_or(b.head)));
        let reference=rail(a,j,b,dirs,nodes.len()-1,m);
        let mut arc=vec![0.;nodes.len()];
        for i in 1..nodes.len(){arc[i]=arc[i-1]+nodes[i].center.distance(nodes[i-1].center);}
        let span=arc[nodes.len()-1];
        let gain=m.strength.clamp(0.,1.);
        for (&source,q) in rest.iter().zip(posed.iter_mut()) {
            let mut nearest=(f32::INFINITY,0,0.);
            for (index,pair) in nodes.windows(2).enumerate(){
                let edge=pair[1].center-pair[0].center;
                let rel=*q-pair[0].center;
                let fraction=(rel.dot(edge)/edge.dot(edge).max(1e-10)).clamp(0.,1.);
                let diff=rel-edge*fraction;
                let d=diff.dot(diff);
                if d<nearest.0 {nearest=(d,index,fraction);}
            }
            let (_,i,t)=nearest;
            let l=&nodes[i];let r=&nodes[i+1];
            let capture=l.capture*(1.-t)+r.capture*t;
            if capture<=1e-5 {continue}
            let radius=l.radius*(1.-t)+r.radius*t;
            let strain=l.strain*(1.-t)+r.strain*t;
            let activity=(strain*25.).clamp(0.,1.);
            if activity<=0. || radius<=1e-5 {continue}
            let along=arc[i]+(arc[i+1]-arc[i])*t;
            let normal=(r.center-l.center).normalized().perp();
            let bind=(reference[i+1]-reference[i]).normalized();
            let side=(source-reference[i]).dot(bind.perp());
            if side.abs()<1e-5 {continue}
            let outward=normal*side.signum();
            let center=l.center+(r.center-l.center)*t;
            let distance=(*q-center).dot(outward);
            // Do not inflate points already inside the authored capture band.
            let limit=radius*(side.abs()/capture).min(1.);
            if distance>=limit || distance<=-2.*radius {continue}
            let fade=((distance+2.*radius)/radius).clamp(0.,1.);
            let end=(along.min(span-along)/radius).clamp(0.,1.);
            let w=gain*activity*fade*end;
            *q=*q+outward*((limit-distance)*w);
        }
    }
}
