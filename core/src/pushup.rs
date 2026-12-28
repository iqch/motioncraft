//! Post-skin volume correction adapted from AC-R415 armature.rs. No IK feedback.
pub mod viper;
use crate::{Armature,Vec2};
use serde::{Serialize,Deserialize};
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
pub struct Anchor {pub bone:u64,pub u:f32,pub normal:f32}
impl Anchor {fn at(self,a:Vec2,b:Vec2)->Vec2 {a+(b-a)*self.u+(b-a).normalized().perp()*self.normal}}
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(default)]
pub struct MuscleDynamics {
    pub enabled: bool,
    pub lag_ms: f32,
    pub frequency: f32,
    pub damping: f32,
}

impl Default for MuscleDynamics {
    fn default() -> Self {
        Self {enabled:false,lag_ms:20.,frequency:4.,damping:0.7}
    }
}

impl MuscleDynamics {
    pub fn is_default(&self)->bool { *self==Self::default() }

    pub fn bounded(self)->Self {
        let finite=|v:f32,d:f32| if v.is_finite() {v} else {d};
        Self { enabled:self.enabled,
            lag_ms:finite(self.lag_ms,20.).clamp(0.,500.),
            frequency:finite(self.frequency,4.).clamp(0.25,12.),
            damping:finite(self.damping,0.7).clamp(0.,2.) }
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
pub struct Muscle {
    #[serde(default)] pub nurbs:bool,
    #[serde(default="default_joint_weight")] pub joint_weight:f32,
    #[serde(default)] pub chain_enabled:bool,
    #[serde(default="muscle_enabled")] pub contour_enabled:bool,
    #[serde(default)] pub profile:viper::Spline,
    #[serde(default)] pub response:viper::Spline,
    #[serde(default="default_links")] pub links:u8,
    #[serde(default="default_tension")] pub tension:f32,
    #[serde(default="muscle_enabled")] pub enabled:bool,pub anchors:[Anchor;2],pub strength:f32,pub bulge:f32,#[serde(default,skip_serializing_if="MuscleDynamics::is_default")] pub center_motion:MuscleDynamics,#[serde(default,skip_serializing_if="MuscleDynamics::is_default")] pub radius_motion:MuscleDynamics,#[serde(skip)] pub motion:Option<(Vec2,f32)>}
fn default_links()->u8 {16}
fn default_joint_weight()->f32 {1.}
fn default_tension()->f32 {0.65}
fn muscle_enabled()->bool {true}
impl Muscle {
    pub fn new(arm:&Armature,joint:u64)->Option<Self>{
        let a=arm.bone_into(joint).or_else(||arm.bones.iter().find(|b|b.parent==joint))?;
        let b=arm.bones.iter().find(|b|b.parent==joint && b.id!=a.id).or_else(||arm.bones.iter().find(|b|b.id!=a.id && (b.child==a.parent || b.parent==a.child))).or_else(||arm.bones.iter().find(|b|b.id!=a.id))?;
        let anchor=|bone|Anchor{bone,u:0.5,normal:0.};
        Some(Self{nurbs:false,joint_weight:default_joint_weight(),profile:Default::default(),response:Default::default(),chain_enabled:true,contour_enabled:true,links:default_links(),tension:default_tension(),enabled:true,anchors:[anchor(a.id),anchor(b.id)],strength:1.,bulge:0.5,center_motion:MuscleDynamics{enabled:true,..Default::default()},radius_motion:MuscleDynamics{enabled:true,..Default::default()},motion:None})
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(default)]
pub struct Pushup {pub enabled:bool,pub radius:f32,pub falloff:f32,pub along:f32,pub normal:f32,pub scale:f32,pub muscle:Option<Muscle>,pub along_limits:Option<crate::Limits>,pub normal_limits:Option<crate::Limits>,pub scale_limits:Option<crate::Limits>}
impl Default for Pushup {fn default()->Self {Self{enabled:true,radius:24.,falloff:24.,along:0.,normal:0.,scale:1.,muscle:None,along_limits:None,normal_limits:None,scale_limits:None}}}
impl Pushup {
    /// Shared channel enumeration for the editor and evaluated rig.
    pub fn visit_channels(&mut self, mut visit:impl FnMut(&str,&mut f32)) {
        let mut enabled=self.enabled as u8 as f32;visit("enabled",&mut enabled);self.enabled=enabled>=0.5;
        for (name,value) in [("along",&mut self.along),("normal",&mut self.normal),("scale",&mut self.scale),("radius",&mut self.radius),("falloff",&mut self.falloff)] {visit(name,value);}
        if let Some(m)=&mut self.muscle {
            let mut enabled=m.enabled as u8 as f32;visit("reactive_enabled",&mut enabled);m.enabled=enabled>=0.5;
            let mut chain=m.chain_enabled as u8 as f32;visit("chain_enabled",&mut chain);m.chain_enabled=chain>=0.5;
            let mut support=m.contour_enabled as u8 as f32;visit("contour_enabled",&mut support);m.contour_enabled=support>=0.5;
            visit("joint_weight",&mut m.joint_weight);
            visit("tension",&mut m.tension);
            visit("strength",&mut m.strength);visit("bulge",&mut m.bulge);
            for (i,a) in m.anchors.iter_mut().enumerate() {
                let mut bone=a.bone as f32;visit(if i==0{"anchor_a_bone"}else{"anchor_b_bone"},&mut bone);if bone.is_finite() && bone>=0. && bone.fract()==0. && bone!=a.bone as f32 {a.bone=bone as u64;}
                visit(if i==0{"anchor_a_u"}else{"anchor_b_u"},&mut a.u);
                visit(if i==0{"anchor_a_offset"}else{"anchor_b_offset"},&mut a.normal);
            }
            for (prefix,cfg) in [("center",&mut m.center_motion),("radius",&mut m.radius_motion)] {
                let mut enabled=cfg.enabled as u8 as f32;visit(&format!("{prefix}_enabled"),&mut enabled);cfg.enabled=enabled>=0.5;
                for (suffix,value) in [("lag_ms",&mut cfg.lag_ms),("frequency",&mut cfg.frequency),("damping",&mut cfg.damping)] {visit(&format!("{prefix}_{suffix}"),value);}
            }
        }
    }
    pub fn constrain_animated(&mut self) {
        self.constrain();self.radius=self.radius.clamp(1.,10000.);self.falloff=self.falloff.clamp(1.,10000.);
        if let Some(m)=&mut self.muscle {
            m.joint_weight=m.joint_weight.clamp(0.01,100.);
            m.tension=m.tension.clamp(0.,1.);m.strength=m.strength.clamp(0.,1.);m.bulge=m.bulge.clamp(-2.,2.);
            for a in &mut m.anchors {a.u=a.u.clamp(0.,1.);}
            m.center_motion=m.center_motion.bounded();m.radius_motion=m.radius_motion.bounded();
        }
    }
    pub fn constrain(&mut self) {
        fn bounded(v:f32, neutral:f32, low:f32, high:f32, limits:Option<crate::Limits>)->f32 {
            let v=if v.is_finite(){v}else{neutral};
            if let Some(l)=limits.filter(|l|l.min.is_finite() && l.max.is_finite()) {
                return v.clamp(l.min.min(l.max).clamp(low,high),l.min.max(l.max).clamp(low,high));
            }
            v.clamp(low,high)
        }
        self.along=bounded(self.along,0.,-10000.,10000.,self.along_limits);
        self.normal=bounded(self.normal,0.,-10000.,10000.,self.normal_limits);
        self.scale=bounded(self.scale,1.,0.05,8.,self.scale_limits);
    }
}
pub fn displacement(arm:&Armature,world:&[(Vec2,Vec2)],point:Vec2)->Vec2 {
    let mut delta=Vec2::ZERO;let mut reactive=Vec2::ZERO;let mut total=0.;
    for (&joint,p) in &arm.pushups {
        let mut p=*p;p.constrain();
        if !p.enabled || p.radius<=0. || p.falloff<=0. {continue}
        if p.muscle.is_some_and(|m|m.enabled && m.chain_enabled) {
            let preview;
            let sections=if let Some(s)=arm.viper.get(&joint){s}else{
                let Some(s)=viper::sections(arm,joint,world) else{continue};
                preview=s;&preview
            };
            let (local,w)=viper::deformation(sections,point,&p);
            if local==Vec2::ZERO {continue}
            delta=delta+local;reactive=reactive+local;total+=w;
            continue
        }
        let Some((i,b))=arm.bones.iter().enumerate().find(|(_,b)|b.child==joint).or_else(||arm.bones.iter().enumerate().find(|(_,b)|b.parent==joint)) else{continue};
        let Some(&(a,t))=world.get(i) else{continue};let center=if b.child==joint{t}else{a};let axis=(t-a).normalized();
        let shift=axis*p.along+axis.perp()*p.normal;let scale=p.scale;let mut reaction=None;
        if let Some(m)=p.muscle.filter(|m|m.enabled) {
            let anchor=|v:Anchor|{let i=arm.bones.iter().position(|b|b.id==v.bone)?;let b=&arm.bones[i];let &(a,t)=world.get(i)?;Some((v.at(arm.point(b.parent).unwrap_or(b.head),b.tail),v.at(a,t)))};
            if let (Some((a,x)),Some((b,y)))=(anchor(m.anchors[0]),anchor(m.anchors[1])) {
                let rest=a.distance(b);let len=x.distance(y);
                if rest>1e-4 && len.is_finite(){let ratio=len/rest;let strength=m.strength.clamp(0.,1.);let growth=strength*(ratio.max(1./64.).sqrt().recip()-1.);let extra=(y-x).perp()*(p.radius*m.bulge.clamp(-2.,2.)*strength*(1.-ratio).max(0.)/len.max(rest*0.05));reaction=Some((extra,growth));}
            }
        }
        let radial=point-center;
        let distance=radial.length();
        let inner=p.radius.min(p.falloff);
        let t=((p.falloff-distance)/(p.falloff-inner).max(1e-4)).clamp(0.,1.);
        let w=if distance<=inner {1.} else {t*t*(3.-2.*t)};
        delta=delta+(shift+radial*(scale-1.))*w;
        if let Some((mut extra,mut growth))=reaction {
            if let Some((offset,dr))=p.muscle.and_then(|m|m.motion){extra=extra+offset;growth+=dr/p.radius;}
            let direction=if distance>1e-5 {radial*(1.0/distance)} else {Vec2::ZERO};
            let radius_change=p.radius*growth;
            let local=extra+direction*(radius_change*(distance/p.radius).min(1.));
            reactive=reactive+local*w;delta=delta+local*w;total+=w;
        }
    }
    if total>1. {delta=delta-reactive*(1.-1./total);}
    if delta.is_finite(){delta}else{Vec2::ZERO}
}

#[derive(Clone,Copy)]
struct Axis {
    input:f32, filtered:f32, position:f32, velocity:f32,
}
impl Axis {
    fn rest(x:f32)->Self {Self{input:x,filtered:x,position:x,velocity:0.}}
    fn advance(&mut self,target:f32,settings:MuscleDynamics,fps:f32,bound:f32) {
        if !settings.enabled { *self=Self::rest(target); return }
        let cfg=settings.bounded();
        let steps=(240./fps).ceil().clamp(1.,240.) as usize;
        let dt=1./(fps*steps as f32);
        let omega=std::f32::consts::TAU*cfg.frequency;
        let blend=if cfg.lag_ms<=0. {1.} else {1.-(-1000.*dt/cfg.lag_ms).exp()};
        let drag=1./(1.+2.*cfg.damping*omega*dt);
        for i in 1..=steps {
            let drive=self.input+(target-self.input)*(i as f32/steps as f32);
            self.filtered+=(drive-self.filtered)*blend;
            self.velocity=(self.velocity+omega*omega*(self.filtered-self.position)*dt)*drag;
            self.position+=self.velocity*dt;
            // Prevent a teleport from storing a large delayed impulse.
            let offset=self.position-drive;
            if offset.abs()>bound {
                self.position=drive+offset.clamp(-bound,bound);
                self.filtered=self.filtered.clamp(drive-bound,drive+bound);
                self.velocity=0.;
            }
        }
        self.input=target;
        if !self.position.is_finite() || !self.velocity.is_finite() { *self=Self::rest(target); }
    }
}


#[derive(Default)]
pub struct Motion { chains:std::collections::BTreeMap<u64,viper::History>, states:std::collections::BTreeMap<u64,([u64;2],[Axis;3])> }
impl Motion {
    pub fn apply(&mut self,arm:&mut Armature,world:&[(Vec2,Vec2)],fps:f32){
        let mut next=std::collections::BTreeMap::new();
        let mut chains=std::collections::BTreeMap::new();
        arm.viper.clear();
        for (&joint,p) in &mut arm.pushups {
            let settings=*p;
            let Some(m)=p.muscle.as_mut() else{continue};m.motion=None;
            if !p.enabled || !m.enabled || !(m.chain_enabled || m.center_motion.enabled || m.radius_motion.enabled){continue}
            let anchor=|v:Anchor|{let i=arm.bones.iter().position(|b|b.id==v.bone)?;let b=&arm.bones[i];let &(a,t)=world.get(i)?;Some((v.at(arm.bones.iter().find(|parent|parent.child==b.parent).map_or(b.head,|parent|parent.tail),b.tail),v.at(a,t),t-a))};
            let (Some((a,x,da)),Some((b,y,db)))=(anchor(m.anchors[0]),anchor(m.anchors[1])) else{continue};
            let rest=a.distance(b);let len=x.distance(y);if rest<1e-4 || !len.is_finite(){continue}
            let Some((i,bone))=arm.bones.iter().enumerate().find(|(_,b)|b.child==joint).or_else(||arm.bones.iter().enumerate().find(|(_,b)|b.parent==joint)) else{continue};
            let Some(&(h,t))=world.get(i) else{continue};let axis=(t-h).normalized();let center=if bone.child==joint{t}else{h};
            if m.chain_enabled {
                let (history,sections)=viper::solve(*m,settings,x,y,rest,axis,center,[da,db],self.chains.remove(&joint),fps);
                arm.viper.insert(joint,sections);
                chains.insert(joint,history);
                continue
            }
            let ratio=len/rest;let gain=m.strength.clamp(0.,1.);
            let extra=(y-x).perp()*(p.radius*m.bulge.clamp(-2.,2.)*gain*(1.-ratio).max(0.)/len.max(rest*0.05));
            let q=center+axis*p.along+axis.perp()*p.normal+extra;
            let target=[q.x,q.y,p.radius*(p.scale+gain*(ratio.max(1./64.).sqrt().recip()-1.))];
            let config=m.anchors.map(|a|a.bone);let mut axes=target.map(Axis::rest);
            if let Some((_,previous))=self.states.remove(&joint).filter(|(old,_)|*old==config){axes=previous;for i in 0..3 {let (cfg,bound)=if i==2{(m.radius_motion,p.radius*2.)}else{(m.center_motion,p.falloff)};axes[i].advance(target[i],cfg,fps.clamp(1.,240.),bound);}}
            m.motion=Some((Vec2::new(axes[0].position-target[0],axes[1].position-target[1])*gain,(axes[2].position-target[2])*gain));
            next.insert(joint,(config,axes));
        }
        self.chains=chains;self.states=next;
    }
}
