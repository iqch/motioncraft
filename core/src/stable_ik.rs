//! Frame-relative, constrained IK for LayerRig. All positions are in host space.
//! Trials are measured against one immutable frame, never against the last
//! iteration. A rejected bend cannot win by reducing the endpoint residual.
use crate::{ElementId,armature::{Armature, BoneId, Pose, Solved}};
use crate::Vec2;
use std::f32::consts::{PI,TAU};
use std::collections::HashMap;

mod response;
pub(crate) use response::Dynamics;

pub(crate) type Target = (ElementId, Vec2, f32, Option<f32>);
fn wrap(a:f32)->f32 { (a+PI).rem_euclid(TAU)-PI }
fn signed(u:Vec2,v:Vec2)->f32 { u.cross(v).atan2(u.dot(v)) }

struct Spring { a:usize, b:usize, rest:f32, k:f32 }
struct Model {
    parent:Vec<Option<usize>>,
    driver:Vec<usize>,
    rest:Vec<Vec2>,
    anchor:Vec<Vec2>,
    springs:Vec<Spring>,
    branch:Vec<f32>,
    gate:f32,
    has_history:bool,
    interactive:bool,
    step_limit:Vec<f32>,
    drag_radius:Vec<f32>,
}
#[derive(Clone,Copy,Default)]
struct Ray { head:Vec2, tail:Vec2, rotation:f32, bend:f32 }
impl Model {
    fn new(arm:&Armature,gate:f32)->Self {
        let by_child:HashMap<_,_>=arm.bones.iter().enumerate().map(|(i,b)|(b.child,i)).collect();
        let ids:HashMap<_,_>=arm.bones.iter().enumerate().map(|(i,b)|(b.id,i)).collect();
        let mut m=Self{parent:vec![],driver:vec![],rest:vec![],anchor:vec![],springs:vec![],branch:Vec::new(),gate:gate.clamp(0.,30.).to_radians(),has_history:false,interactive:false,step_limit:vec![PI;arm.bones.len()],drag_radius:Vec::new()};
        let mut roots=HashMap::new();
        for (i,b) in arm.bones.iter().enumerate() {
            let parent=by_child.get(&b.parent).copied().filter(|&j|j<i);
            let driver=parent.unwrap_or_else(||*roots.entry(b.parent).or_insert(i));
            let anchor=parent.map_or(arm.bones[driver].head,|j|arm.bones[j].tail);
            m.parent.push(parent);
            m.driver.push(driver);
            m.anchor.push(anchor);
            m.rest.push(b.tail-anchor);
        }
        for link in &arm.angle_links {
            if !link.enabled || link.stiffness<=0. {continue}
            let (Some(&a),Some(&b))=(ids.get(&link.first),ids.get(&link.second)) else {continue};
            let Some((joint,_,_,angle))=arm.angle_link_geometry(link.first,link.second) else {continue};
            if joint==link.joint {
                m.springs.push(Spring{a,b,rest:wrap(link.rest_angle-angle),k:link.stiffness.clamp(0.,1.)});
            }
        }
        m
    }
    // Same shared root, joint turns and rest anchors as LayerRig FK.
    fn fk(&self,p:&Pose,out:&mut [Ray]) {
        for (i,j) in p.0.iter().enumerate() {
            let driver=&p.0[self.driver[i]];
            let (head,rotation)=if let Some(k)=self.parent[i] {
                (out[k].tail,out[k].rotation+driver.turn+j.angle)
            } else {(self.anchor[i]+driver.slide(),driver.root_turn+j.angle)};
            let v=self.rest[i];
            let (s,c)=rotation.sin_cos();
            let dir=Vec2::new(c*v.x-s*v.y,s*v.x+c*v.y);
            let bend=self.parent[i].map_or(0.,|k| {
                let angle=signed(out[k].tail-out[k].head,dir);
                // Roundoff after a straight closure must not choose a bend side.
                if angle.abs()<1e-5 {0.} else {angle}
            });
            out[i]=Ray{head,tail:head+dir,rotation,bend};
        }
    }
    fn strain(&self,r:&[Ray])->f32 {
        self.springs.iter().map(|s| {
            let x=wrap(r[s.b].rotation-r[s.a].rotation-s.rest);
            s.k*x*x/(1.01-s.k)
        }).sum()
    }
    // The residual of an unreachable effector is NOT input motion. Compare
    // consecutive authored targets, independently for each connected rig.
    fn track(&mut self,arm:&Armature,old:&[Target],now:&[Target]) {
        let n=self.parent.len();
        let mut roots:Vec<usize>=Vec::with_capacity(n);
        for (i,&parent) in self.parent.iter().enumerate() {
            roots.push(parent.map_or(self.driver[i],|p|roots[p]));
        }
        let mut count=vec![0usize;n];
        let mut travel=vec![0f32;n];
        let mut turns=vec![0f32;n];
        let mut driven=vec![false;n];
        let mut total=vec![0f32;n];
        let mut lengths=vec![0usize;n];
        for &(joint,pos,w,rot) in now {
            if w<0.99999 || !pos.is_finite() {continue}
            let Some(&(_,before,weight,last_rot))=old.iter().find(|t|t.0==joint) else {continue};
            if weight<0.99999 || !before.is_finite() {continue}
            let end=arm.bones.iter().position(|b|b.child==joint);
            let Some(i)=end.or_else(||arm.bones.iter().position(|b|b.parent==joint)) else {continue};
            let root=roots[i];
            travel[root]=travel[root].max(pos.distance(before));
            if let (Some(a),Some(b))=(rot,last_rot) {
                turns[root]=turns[root].max(wrap(a-b).abs());
            }
            if end.is_none() {continue}
            count[root]+=1;
            let mut at=end;
            while let Some(j)=at {
                if driven[j] {break}
                driven[j]=true;
                total[root]+=self.rest[j].length();
                lengths[root]+=1;
                at=self.parent[j];
            }
        }
        for i in 0..n {
            let r=roots[i];
            if !driven[i] || count[r]<2 {continue}
            let unit=(total[r]/lengths[r].max(1) as f32).max(1.);
            // Allow rapid deliberate moves. A slowly travelling controller
            // cannot teleport an elbow through a same-side singularity.
            let budget=6f32.to_radians()+2.*travel[r]/unit+turns[r];
            self.step_limit[i]=budget.min(PI);
        }
        // At full extension endpoint travel is quadratic in the bend.
        // A linear angular speed bound lags behind even a slow contraction.
        // Use the change in the reachable bend envelope, measured from
        // authored spans only. Never feed last frame's miss back as travel.
        let full=|list:&[Target],id:ElementId|list.iter()
            .find(|t|t.0==id && t.2>=0.99999 && t.1.is_finite()).map(|t|t.1);
        for s in &self.springs {
            if s.k!=1. || self.parent[s.a]!=self.parent[s.b] {continue}
            let Some(lower)=self.parent[s.a] else {continue};
            let Some(upper)=self.parent[lower] else {continue};
            for (held,branch) in [(s.a,s.b),(s.b,s.a)] {
                if !driven[branch] || self.step_limit[lower]>=PI {continue}
                let span=|list:&[Target]|->Option<f32> {
                    let base=full(list,arm.bones[upper].parent)?;
                    let tip=full(list,arm.bones[held].child)?;
                    Some(base.distance(tip))
                };
                let (Some(before),Some(after))=(span(old),span(now)) else {continue};
                let a=self.rest[upper].length();
                let b=self.rest[lower].length();
                let c=self.rest[held].length();
                if a.min(b).min(c)<1e-5 {continue}
                // The other link can contribute at most its own length.
                // Only enlarge the limit near the outer reach boundary.
                let flex=|x:f32,y:f32,other:f32| {
                    let opening=|d:f32| {
                        let reach=(d-other).max(x.hypot(y));
                        ((reach*reach-x*x-y*y)/(2.*x*y)).clamp(-1.,1.).acos()
                    };
                    (opening(after)-opening(before)).abs()
                };
                let margin=6f32.to_radians()+turns[roots[lower]];
                let elbow=flex(a,b,c);
                let fork=flex(b,c,a);
                for (i,change) in [(lower,elbow),(held,fork),(branch,fork)] {
                    self.step_limit[i]=self.step_limit[i].max((margin+change).min(PI*0.5));
                }
            }
        }
    }
    // One immutable trust region per pointer event. All iterations, including
    // the analytic fork closure, spend the same budget. A stationary residual
    // is never a reason to grant another step.
    fn track_drag(&mut self,arm:&Armature,old:&[Target],now:&[Target],prev:&[Ray]) {
        let n=arm.bones.len();
        let mut roots:Vec<usize>=Vec::with_capacity(n);
        let mut travel=vec![0f32;n];
        let mut turn=vec![0f32;n];
        for (i,&parent) in self.parent.iter().enumerate() {
            roots.push(parent.map_or(self.driver[i],|p|roots[p]));
        }
        for &(id,pos,w,rot) in now {
            let Some(&(_,last,weight,angle))=old.iter().find(|t|t.0==id) else {continue};
            let Some(i)=arm.bones.iter().position(|b|b.child==id || b.parent==id) else {continue};
            let root=roots[i];
            let d=last.distance(pos)*w+(weight-w).abs()*last.distance(prev[i].head);
            travel[root]=travel[root].max(d);
            if let (Some(a),Some(b))=(angle,rot) {
                turn[root]=turn[root].max(wrap(b-a).abs()*w);
            }
        }
        self.drag_radius.resize(n,0.);
        for (i,&root) in roots.iter().enumerate() {
            let length=self.rest[i].length().max(1.);
            let d=travel[root]+length*turn[root];
            let unit=d/length;
            // Near extension the elbow moves as sqrt(travel). Grant this
            // allowance only to the two incident links, not the whole rig.
            let flex=if self.parent[i].is_some() {
                (prev[i].bend.sin().powi(2)+4.*unit).sqrt()-prev[i].bend.sin().abs()
            } else {0.};
            let max_angle=12f32.to_radians();
            self.step_limit[i]=(3.*unit+flex).min(max_angle);
            self.drag_radius[i]=3.*d;
        }
        for (i,&parent) in self.parent.iter().enumerate() {
            if let Some(p)=parent {
                let half=0.5*self.step_limit[i];
                self.step_limit[p]=self.step_limit[p].max(half);
                self.drag_radius[p]=self.drag_radius[p].max(self.rest[p].length()*half);
            }
        }
    }
    fn bend_range(&self,prev:f32)->(f32,f32) {
        // A nonzero bend defines a connected branch, not a soft penalty.
        if prev>0. {(0.,PI)} else if prev<0. {(-PI,0.)} else {(-PI,PI)}
    }
    fn feasible(&self,prev:&[Ray],r:&[Ray])->bool {
        for (i,(a,b)) in prev.iter().zip(r).enumerate() {
            if self.interactive && b.tail.distance(a.tail)>self.drag_radius[i]+0.001 {return false}
            let step=self.step_limit[i];
            if step<PI && (wrap(b.rotation-a.rotation).abs()>step+1e-5 ||
                (b.bend-a.bend).abs()>step+1e-5) {return false}
        }
        self.admissible(prev,r)
    }
    fn admissible(&self,prev:&[Ray],r:&[Ray])->bool {
        for (i,(a,b)) in prev.iter().zip(r).enumerate() {
            if a.bend*b.bend<0. || self.branch.get(i).is_some_and(|side| *side*b.bend<0.) {return false}
            if !b.tail.is_finite() || !b.rotation.is_finite() {return false}
            // Do not cross the folded (+/- pi) seam, either.
            if (a.bend-b.bend).abs()>PI+1e-5 {return false}
        }
        self.springs.iter().all(|s| {
            let strain=|v:&[Ray]|wrap(v[s.b].rotation-v[s.a].rotation-s.rest).abs();
            // Full stiffness locks the relative angle. A previously strained
            // key may relax, but IK must never increase an existing excess.
            strain(r)<=((1.-s.k)*PI).max(strain(prev))+1e-5
        })
    }
}

struct Search<'a> {
    arm:&'a Armature, model:Model, reference:Vec<Ray>,
    pose:Pose, rays:Vec<Ray>, scratch:Vec<Ray>,
    protected:Vec<(usize,Vec2,Vec2,f32)>,
    frozen:Vec<bool>,
    // Store the achieved segment, even if the two targets are incompatible.
    held_segments:Vec<(usize,Vec2,Vec2)>,
    blocked:Vec<bool>,
}
impl Search<'_> {
    fn objective(&self,r:&[Ray],end:usize,offset:Vec2,goal:Vec2,scale:f32)->f32 {
        let d=endpoint(r[end],offset).distance(goal)/scale;
        // Regularize every free direction, including the first sample.
        // Otherwise an arbitrarily different redundant pose can win on
        // a tiny improvement of the endpoint residual.
        let movement=self.reference.iter().zip(r)
            .map(|(a,b)|wrap(b.rotation-a.rotation).powi(2)
                + (b.tail.distance(a.tail)/scale).powi(2)).sum::<f32>();
        d*d + 1e-7*self.model.strain(r) + movement*0.00001
    }
    // At a shared joint all outgoing bones inherit the same turn. Hence
    // every spring is a difference constraint on local increments. The
    // incoming ray has local increment zero (the extra slot n).
    fn coupled(&self, changes:&[(usize,f32)]) -> Vec<(usize,f32)> {
        if self.model.springs.is_empty() && !self.model.interactive {return changes.iter().copied().filter(|&(i,_)|!self.blocked[i]).collect()}
        let n=self.rays.len();
        let mut bounds=Vec::with_capacity(n+1);
        for (i,b) in self.arm.bones.iter().enumerate() {
            if self.blocked[i] {bounds.push((0.,0.));continue}
            let a=self.pose.0[i].angle;
            let mut lo=b.allow(a-PI)-a;
            let mut hi=b.allow(a+PI)-a;
            if self.model.has_history && self.model.parent[i].is_some() && self.model.rest[i].length()>1e-6 {
                let prev=self.reference[i].bend;
                let now=self.rays[i].bend;
                let (left,right)=self.model.bend_range(prev);
                lo=lo.max(left-now);
                hi=hi.min(right-now);
            }
            bounds.push((lo.min(0.),hi.max(0.)));
        }
        bounds.push((0.,0.));
        let mut edges=Vec::with_capacity(self.model.springs.len()*2);
        for s in &self.model.springs {
            let strain=|r:&[Ray]|wrap(r[s.b].rotation-r[s.a].rotation-s.rest);
            let cap=((1.-s.k)*PI).max(strain(&self.reference).abs());
            if cap>=PI {continue}
            let x=strain(&self.rays);
            let a=if self.model.parent[s.b]==Some(s.a) {n} else {s.a};
            let b=if self.model.parent[s.a]==Some(s.b) {n} else {s.b};
            // delta[b] <= delta[a] + slack, and its reverse.
            edges.push((a,b,(cap-x).max(0.)));
            edges.push((b,a,(cap+x).max(0.)));
        }
        // Propagate both ends through all paths, including cycles. With
        // non-negative slack, no shortest simple path exceeds n edges.
        let propagate=|ranges:&mut [(f32,f32)]| {
            for _ in 0..n {
                let mut changed=false;
                for &(a,b,w) in &edges {
                    let hi=ranges[a].1+w;
                    let lo=ranges[b].0-w;
                    if hi<ranges[b].1 {ranges[b].1=hi;changed=true;}
                    if lo>ranges[a].0 {ranges[a].0=lo;changed=true;}
                }
                if !changed {break}
            }
        };
        propagate(&mut bounds);
        for &(i,d) in changes {
            if self.blocked[i] {continue}
            let (lo,hi)=bounds[i];
            let value=d.max(lo).min(hi);
            bounds[i]=(value,value);
            propagate(&mut bounds);
        }
        // Closest-to-zero completion leaves unrelated animation intact.
        bounds[..n].iter().enumerate().filter_map(|(i,&(lo,hi))| {
            let d=0f32.max(lo).min(hi);
            (!self.blocked[i] && d!=0.).then_some((i,d))
        }).collect()
    }

    fn accepts(&self,r:&[Ray])->bool {
        self.model.feasible(&self.reference,r)
            && self.held_segments.iter().all(|&(i,head,tail)|
                r[i].head.distance(head)<=0.002 && r[i].tail.distance(tail)<=0.002)
            && self.protected.iter().all(|&(i,o,g,e)| {
                let tolerance=if self.model.interactive && self.frozen[i] {0.002} else {e.max(0.5)+1e-4};
                endpoint(r[i],o).distance(g)<=tolerance
            })
    }

    fn trial(&mut self,changes:&[(usize,f32)],end:usize,offset:Vec2,goal:Vec2,scale:f32)->bool {
        let expanded=self.coupled(changes);
        if expanded.is_empty() {return false}
        let mut best=self.objective(&self.rays,end,offset,goal,scale);
        let original:Vec<_>=expanded.iter().map(|&(i,_)|self.pose.0[i].angle).collect();
        let mut chosen=0.;
        let mut factor=1f32;
        if self.model.interactive {
            // Preserve coordinated directions. Scaling individual angles
            // independently here would stretch a rigid spring.
            for &(i,delta) in &expanded {
                if delta.abs()>1e-7 {
                    factor=factor.min(self.model.step_limit[i]/delta.abs());
                }
            }
            if factor<=0. {return false}
        }
        for _ in 0..9 {
            for (&(i,delta),&old) in expanded.iter().zip(&original) {
                self.pose.0[i].angle=self.arm.bones[i].allow(old+delta*factor);
            }
            self.model.fk(&self.pose,&mut self.scratch);
            for (&(i,_),&old) in expanded.iter().zip(&original) {self.pose.0[i].angle=old;}
            if self.accepts(&self.scratch) && endpoint(self.scratch[end],offset).distance(goal) <= endpoint(self.rays[end],offset).distance(goal) {
                let score=self.objective(&self.scratch,end,offset,goal,scale);
                if score+1e-10<best {best=score;chosen=factor;}
                else if chosen>0. {break}
            }
            factor*=0.5;
        }
        if chosen==0. {return false}
        for &(i,d) in &expanded {
            self.pose.0[i].angle=self.arm.bones[i].allow(self.pose.0[i].angle+d*chosen);
        }
        self.model.fk(&self.pose,&mut self.rays);
        true
    }
    fn delta(&self,i:usize,d:f32)->f32 {
        let a=self.pose.0[i].angle;
        self.arm.bones[i].allow(a+wrap(d))-a
    }
    // Solve a damped linearization over the active chain and the chains
    // of earlier targets. A column includes any branches carried along
    // by a tight spring. Recompute after each accepted nonlinear step.
    fn coordinated(&mut self,chain:&[usize],offset:Vec2,goal:Vec2,scale:f32)->bool {
        let end=chain[0];
        let mut pivots=chain.to_vec();
        for &(tip,_,_,_) in &self.protected {
            let mut at=Some(tip);
            while let Some(i)=at {
                if self.blocked[i] || pivots.contains(&i) {break}
                pivots.push(i);
                at=self.model.parent[i];
            }
        }
        let mut tasks=vec![(end,offset,goal)];
        for &(i,o,_,_) in &self.protected {
            tasks.push((i,o,endpoint(self.rays[i],o)));
        }
        let mut residual:Vec<_>=tasks.iter().map(|&(i,o,g)|g-endpoint(self.rays[i],o)).collect();
        let mut columns=Vec::new();
        for &i in &pivots {
            for dir in [1f32,-1.] {
                let step=self.coupled(&[(i,dir*0.01)]);
                let Some(&(_,actual))=step.iter().find(|&&(j,_)|j==i) else {continue};
                if actual.abs()<1e-6 {continue}
                let mut velocity=vec![Vec2::new(0.,0.);tasks.len()];
                for (k,&(tip,o,_)) in tasks.iter().enumerate() {
                    let pt=endpoint(self.rays[tip],o);
                    let mut at=Some(tip);
                    while let Some(j)=at {
                        if let Some(&(_,d))=step.iter().find(|&&(p,_)|p==j) {
                            let v=pt-self.rays[j].head;
                            velocity[k]=velocity[k]+Vec2::new(-v.y,v.x)*(d/actual.abs());
                        }
                        at=self.model.parent[j];
                    }
                }
                columns.push((i,dir,velocity,0f32));
            }
        }
        // Nonnegative coefficients allow different active constraints in
        // each direction. Earlier endpoints receive higher weight here and
        // are checked exactly again by trial().
        let inner=|a:&[Vec2],b:&[Vec2]| -> f32 {
            a.iter().zip(b).enumerate().map(|(k,(u,v))|u.dot(*v)*if k==0 {1.} else {16.}).sum()
        };
        for _ in 0..16 {
            for (_,_,v,x) in &mut columns {
                let damping=(scale*0.005).powi(2);
                let next=(*x+(inner(v,&residual)-damping * *x)/(inner(v,v)+damping)).clamp(0.,0.5);
                for (r,&u) in residual.iter_mut().zip(v.iter()) {*r=*r-u*(next-*x);}
                *x=next;
            }
        }
        let mut moves=Vec::new();
        for i in pivots {
            let d:f32=columns.iter().filter(|c|c.0==i).map(|c|c.1*c.3).sum();
            if d.abs()>1e-6 {moves.push((i,d));}
        }
        !moves.is_empty() && self.trial(&moves,end,offset,goal,scale)
    }
    // A rigid fork with one held tip has one remaining orientation. Rotate
    // around that tip, close the upstream two-link chain, and aim the free
    // terminal segment in one FK trial. No intermediate pose is committed.
    fn close_fork(&mut self,chain:&[usize],offset:Vec2,goal:Vec2) {
        if chain.len()<4 || offset!=Vec2::ZERO {return}
        let (end,branch,lower,upper)=(chain[0],chain[1],chain[2],chain[3]);
        let Some(held)=self.protected.iter().find_map(|&(i,o,_,_)| {
            (o==Vec2::ZERO && i!=branch && self.model.parent[i]==Some(lower)
                && self.model.springs.iter().any(|s|s.k==1. &&
                   ((s.a==branch && s.b==i)||(s.a==i && s.b==branch)))).then_some(i)
        }) else {return};
        let mut linked=vec![false;self.rays.len()];
        linked[held]=true;
        loop {
            let mut changed=false;
            for s in &self.model.springs {
                if s.k==1. && self.model.parent[s.a]==Some(lower) && self.model.parent[s.b]==Some(lower)
                    && linked[s.a]!=linked[s.b] {
                    linked[s.a]=true;
                    linked[s.b]=true;
                    changed=true;
                }
            }
            if !changed {break}
        }
        let pivot=self.rays[held].tail;
        let base=self.rays[upper].head;
        let u=self.rays[upper].tail-base;
        let v=self.rays[lower].tail-self.rays[lower].head;
        let spoke=self.rays[lower].tail-pivot;
        let chord=self.rays[branch].tail-pivot;
        let last=self.rays[end].tail-self.rays[end].head;
        let (a,b)=(u.length(),v.length());
        if a.min(b).min(spoke.length()).min(chord.length()).min(last.length())<1e-5 {return}
        let rotate=|v:Vec2,t:f32| {
            let (s,c)=t.sin_cos();
            Vec2::new(c*v.x-s*v.y,s*v.x+c*v.y)
        };
        let mut angles=vec![0.];
        // Include exact circle intersections, tangencies and the extrema
        // of reach. Sampling alone misses very narrow feasible intervals.
        for (ray,to,radius) in [(chord,goal-pivot,last.length()),(spoke,base-pivot,a+b),
                                (spoke,base-pivot,(a-b).abs())] {
            let (r,d)=(ray.length(),to.length());
            if d<1e-5 {continue}
            let aim=signed(ray,to);
            let half=((r*r+d*d-radius*radius)/(2.*r*d)).clamp(-1.,1.).acos();
            angles.extend([aim,wrap(aim+half),wrap(aim-half)]);
        }
        let mut step=PI/36.;
        if self.model.interactive {
            // Search the connected neighbourhood of the last visible fork.
            // Keep exact intersections in that arc, even for sub-degree moves.
            let center=wrap(self.reference[held].rotation-self.rays[held].rotation);
            let radius=self.model.step_limit[held];
            angles.retain(|&t|wrap(t-center).abs()<=radius+1e-5);
            step=radius/4.;
            angles.extend((-4..=4).map(|k|center+k as f32*step));
        } else {
            angles.extend((-36..36).map(|i|i as f32*PI/36.));
        }
        let mut best=self.pose.clone();
        let mut best_cost=self.fork_cost(&self.rays,end,goal);
        let mut best_angle=0f32;
        let mut trial=self.pose.clone();
        for _ in 0..10 {
            for &theta in &angles {
                let to=pivot+rotate(spoke,theta)-base;
                let d=to.length();
                if d<1e-5 || d>a+b+1e-3 || d<(a-b).abs()-1e-3 {continue}
                let opening=((d*d-a*a-b*b)/(2.*a*b)).clamp(-1.,1.).acos();
                let wrist=pivot+rotate(chord,theta);
                // Project the last link onto its allowed arc. Rejecting an
                // entire fork orientation when only the tip exceeds this
                // frame's travel budget can leave the branch stuck straight.
                let aim=signed(rotate(last,theta),goal-wrist);
                let mut tip_turn=aim;
                if self.model.has_history {
                    let prev=self.reference[end].bend;
                    let now=self.rays[end].bend;
                    let step=self.model.step_limit[end];
                    let (left,right)=self.model.bend_range(prev);
                    let local=self.pose.0[end].angle;
                    let bone=&self.arm.bones[end];
                    let lo=(left.max(prev-step)-now).max(bone.allow(local-PI)-local);
                    let hi=(right.min(prev+step)-now).min(bone.allow(local+PI)-local);
                    let drift=wrap(self.rays[end].rotation+theta-self.reference[end].rotation);
                    let mut nearest=f32::INFINITY;
                    for turn in [-TAU,0.,TAU] {
                        let l=lo.max(turn-drift-step);
                        let h=hi.min(turn-drift+step);
                        if l>h {continue}
                        for desired in [aim,aim-TAU,aim+TAU] {
                            let candidate=desired.clamp(l,h);
                            let gap=(candidate-desired).abs();
                            if gap<nearest {nearest=gap;tip_turn=candidate;}
                        }
                    }
                    if !nearest.is_finite() {continue}
                }
                let side=if self.model.interactive && self.reference[lower].bend<0. {-opening} else {opening};
                for bend in [side,-side] {
                    let shoulder=signed(u,to)-(b*bend.sin()).atan2(a+b*bend.cos());
                    let elbow=wrap(bend-signed(u,v));
                    let fork=wrap(theta-shoulder-elbow);
                    trial.clone_from(&self.pose);
                    let mut set=|i:usize,delta:f32| {
                        let old=self.pose.0[i].angle;
                        trial.0[i].angle=self.arm.bones[i].allow(old+wrap(delta));
                    };
                    set(upper,shoulder);
                    set(lower,elbow);
                    // Common rotation preserves the entire fan of springs.
                    for (i,&parent) in self.model.parent.iter().enumerate() {
                        if linked[i] {set(i,fork);}
                        if parent==Some(held) {set(i,-theta);}
                    }
                    set(end,tip_turn);
                    // Only the path boundary is immutable in local space.
                    // A child of the held pivot must counter-rotate by -theta
                    // to retain its orientation in the host frame.
                    if trial.0.iter().zip(&self.pose.0).enumerate().any(|(i,(a,b))|
                        self.blocked[i] && a.angle!=b.angle &&
                        !(self.model.parent[i]==Some(held) && self.frozen[i])) {continue}
                    self.model.fk(&trial,&mut self.scratch);
                    if self.scratch[held].tail.distance(pivot)>0.002 ||
                        !self.accepts(&self.scratch) ||
                        self.scratch[end].tail.distance(goal)>self.rays[end].tail.distance(goal) {continue}
                    let cost=self.fork_cost(&self.scratch,end,goal);
                    if cost+1e-5<best_cost {
                        best_cost=cost;
                        best_angle=theta;
                        best.clone_from(&trial);
                    }
                }
            }
            step*=0.5;
            angles.clear();
            angles.extend([best_angle-step,best_angle+step]);
        }
        self.pose=best;
        self.model.fk(&self.pose,&mut self.rays);
    }

    fn fork_cost(&self,r:&[Ray],end:usize,goal:Vec2)->f32 {
        let gap=r[end].tail.distance(goal);
        let movement=self.reference.iter().zip(r).map(|(a,b)| {
            let length=a.head.distance(a.tail).max(1.);
            (b.tail.distance(a.tail)/length).powi(2)+wrap(b.rotation-a.rotation).powi(2)
        }).sum::<f32>();
        gap*gap+4.*movement+0.01*self.model.strain(r)
    }

    // Put the first driven fork tip on the span axis before locking it.
    // Close the two upstream links together. Pairwise CCD alone can leave
    // a small arbitrary kink at full reach, or oscillate just inside it.
    fn seed_span(&mut self,chain:&[usize],goal:Vec2,scale:f32) {
        let &[held,lower,upper]=chain else {return};
        if self.model.interactive || (self.model.has_history && self.model.step_limit[held]>=PI)
            || !self.model.springs.iter().any(|s|s.k==1.
            && (s.a==held || s.b==held) && self.model.parent[s.a]==self.model.parent[s.b]) {return}
        let base=self.rays[upper].head;
        let axis=goal-base;
        let u=self.rays[upper].tail-base;
        let w=self.rays[held].tail-self.rays[held].head;
        let (a,b,c)=(u.length(),self.model.rest[lower].length(),w.length());
        let span=axis.length()-c;
        if a.min(b).min(c)<1e-5 || span<a.hypot(b) {return}
        if !self.model.has_history && span<a+b {return}
        let opening=if span>=a+b {0.} else {
            ((span*span-a*a-b*b)/(2.*a*b)).clamp(-1.,1.).acos()
        };
        let bend=self.rays[lower].bend;
        let preferred=if bend<0. {-opening} else {opening};
        let original=self.pose.clone();
        let mut best=original.clone();
        let mut cost=self.objective(&self.rays,held,Vec2::ZERO,goal,scale);
        for target in [preferred,-preferred] {
            let shoulder=signed(u,axis)-(b*target.sin()).atan2(a+b*target.cos());
            let elbow=wrap(target-bend);
            let fork=wrap(signed(w,axis)-shoulder-elbow);
            let moves=[(upper,shoulder),(lower,elbow),(held,fork)];
            if self.trial(&moves,held,Vec2::ZERO,goal,scale) {
                let score=self.objective(&self.rays,held,Vec2::ZERO,goal,scale);
                if score<cost {best.clone_from(&self.pose);cost=score;}
                self.pose.clone_from(&original);
                self.model.fk(&self.pose,&mut self.rays);
            }
            if opening==0. {break}
        }
        self.pose=best;
        self.model.fk(&self.pose,&mut self.rays);
    }

    // Independent searches from the same accepted pose. The radius is a
    // search domain, not a per-iteration angular speed limiter.
    fn reach_stable(&mut self,chain:&[usize],offset:Vec2,goal:Vec2,fork:bool) {
        let Some(&end)=chain.first() else {return};
        let initial=self.pose.clone();
        let initial_rays=self.rays.clone();
        let limits=self.model.step_limit.clone();
        let scale=self.model.rest.iter().map(|v|v.length()).sum::<f32>().max(1.);
        let mut best=initial.clone();
        let mut best_error=endpoint(initial_rays[end],offset).distance(goal);
        let mut best_motion=0.;
        let tolerance=0.5;
        for radius in [0.025f32,0.05,0.1,0.2,0.4,0.8,1.6,PI] {
            for strategy in 0..(if fork {3} else {2}) {
                self.pose.clone_from(&initial);
                self.rays.clone_from(&initial_rays);
                for (limit,&original) in self.model.step_limit.iter_mut().zip(&limits) {
                    *limit=original.min(radius);
                }
                match strategy {
                    0=>self.reach_local_first(chain,offset,goal),
                    1=>self.reach(chain,offset,goal),
                    _=>{
                        self.close_fork(chain,offset,goal);
                        self.reach_local_first(chain,offset,goal);
                    }
                }
                if !self.accepts(&self.rays) {continue}
                let error=endpoint(self.rays[end],offset).distance(goal);
                let motion=self.reference.iter().zip(&self.rays).map(|(a,b)|
                    wrap(b.rotation-a.rotation).powi(2)
                    +(b.head.distance(a.head)/scale).powi(2)
                    +(b.tail.distance(a.tail)/scale).powi(2)).sum::<f32>();
                if (error<=tolerance && best_error>tolerance)
                    || (error<=tolerance && best_error<=tolerance && motion<best_motion)
                    || (best_error>tolerance && error+tolerance<best_error) {
                    best.clone_from(&self.pose);
                    best_error=error;
                    best_motion=motion;
                }
            }
            if best_error<=tolerance {break}
            if radius>=limits.iter().copied().fold(0f32,f32::max) {break}
        }
        // Only retry a different branch at an actual straight joint.
        // Keep its departure within the gate and compare against the
        // best same-side result, including previously held targets.
        if best_error>tolerance && self.model.gate>0. {
            for &i in chain {
                if self.reference[i].bend!=0. || self.model.branch.get(i).copied().unwrap_or(0.)==0. {continue}
                let side=self.model.branch[i];
                self.model.branch[i]=0.;
                self.model.step_limit.clone_from(&limits);
                self.model.step_limit[i]=limits[i].min(self.model.gate);
                self.pose.clone_from(&initial);
                self.rays.clone_from(&initial_rays);
                self.reach_local_first(chain,offset,goal);
                let error=endpoint(self.rays[end],offset).distance(goal);
                if error+tolerance<best_error && self.accepts(&self.rays) {
                    best.clone_from(&self.pose);
                    self.model.branch[i]=self.rays[i].bend.signum();
                    break
                }
                self.model.branch[i]=side;
            }
        }
        self.model.step_limit=limits;
        self.pose=best;
        self.model.fk(&self.pose,&mut self.rays);
    }

    fn reach_local_first(&mut self,chain:&[usize],offset:Vec2,goal:Vec2) {
        let Some(&end)=chain.first() else {return};
        let original=self.blocked.clone();
        for count in 1..=chain.len() {
            if endpoint(self.rays[end],offset).distance(goal)<=0.003 {break}
            // Keep upstream pivots fixed while the shorter chain is tried.
            // Coupled spring and protected-target moves may use other
            // branches, but cannot rotate these upstream pivots yet.
            self.blocked.clone_from(&original);
            for &i in &chain[count..] {self.blocked[i]=true;}
            self.reach(&chain[..count],offset,goal);
        }
        self.blocked=original;
    }

    fn reach(&mut self,chain:&[usize],offset:Vec2,goal:Vec2) {
        let end=chain[0];
        if endpoint(self.rays[end],offset).distance(goal)<=0.003 {return}
        let scale=chain.iter().map(|&i|self.model.rest[i].length()).sum::<f32>().max(1.);
        if chain.len()==3 && offset==Vec2::ZERO && !self.model.springs.is_empty() {
            self.seed_span(chain,goal,scale);
            let distance=goal.distance(self.rays[chain[2]].head);
            if self.rays[end].tail.distance(goal)<(distance-scale).max(0.)+0.001 {return}
        }
        // Paired analytic moves can leave a straight singularity where
        // rotating either segment alone increases the positional error.
        for pair in chain.windows(2) {
            let (i,j)=(pair[0],pair[1]);
            let base=self.rays[j].head;
            let pivot=self.rays[i].head;
            let u=pivot-base;
            let v=endpoint(self.rays[end],offset)-pivot;
            let g=goal-base;
            let (a,b,d)=(u.length(),v.length(),g.length());
            if a.min(b).min(d)<1e-5 {continue}
            let opening=((d*d-a*a-b*b)/(2.*a*b)).clamp(-1.,1.).acos();
            let bend=signed(u,v);
            let aim=signed(u,g);
            let sign=if bend<0. {-1.} else {1.};
            let initial=self.pose.clone();
            let mut best=initial.clone();
            let mut cost=self.objective(&self.rays,end,offset,goal,scale);
            for theta in [sign*opening,-sign*opening] {
                if self.model.interactive && theta*bend<0. {continue}
                let shoulder=aim-(b*theta.sin()).atan2(a+b*theta.cos());
                let moves=[(j,self.delta(j,shoulder)),(i,self.delta(i,theta-bend))];
                if self.trial(&moves,end,offset,goal,scale) {
                    let score=self.objective(&self.rays,end,offset,goal,scale);
                    if score+1e-9<cost {
                        best=self.pose.clone();
                        cost=score;
                    }
                    self.pose=initial.clone();
                    self.model.fk(&self.pose,&mut self.rays);
                }
            }
            self.pose=best;
            self.model.fk(&self.pose,&mut self.rays);
        }
        for _ in 0..24 {
            if endpoint(self.rays[end],offset).distance(goal)<0.001 {break}
            let mut progress=!self.model.springs.is_empty() && self.coordinated(chain,offset,goal,scale);
            for &i in chain {
                let pivot=self.rays[i].head;
                let u=endpoint(self.rays[end],offset)-pivot;
                let v=goal-pivot;
                if u.length().min(v.length())<1e-6 {continue}
                let d=self.delta(i,signed(u,v));
                if d.abs()>1e-6 {progress|=self.trial(&[(i,d)],end,offset,goal,scale);}
            }
            // A constrained CCD step can be blocked even though a coupled
            // move of two pivots is feasible (notably at a spring boundary).
            if !progress && !self.model.interactive {
                for (n,&i) in chain.iter().enumerate() {
                    for &j in &chain[n+1..] {
                    for step in [0.35f32,-0.35,0.15,-0.15,0.04,-0.04] {
                        progress |= self.trial(&[(i,step),(j,-step)],end,offset,goal,scale);
                        progress |= self.trial(&[(i,step),(j,step)],end,offset,goal,scale);
                    }
                    }
                }
            }
            if !progress {break}
        }
    }
}
fn endpoint(r:Ray,offset:Vec2)->Vec2 {
    let (s,c)=r.rotation.sin_cos();
    r.tail+Vec2::new(c*offset.x-s*offset.y,s*offset.x+c*offset.y)
}

pub(crate) fn solve_sample(arm:&Armature,base:&Pose,previous:Option<&Pose>,old_targets:Option<&[Target]>,
                          targets:&[Target],gate:f32,offset:Vec2,interactive:bool,dynamics:Option<&mut Dynamics>)->Pose {
    if interactive || targets.is_empty() || offset!=Vec2::ZERO {
        return solve_step(arm,base,previous,old_targets,targets,gate,offset,interactive,dynamics,false,&[]);
    }
    // Reconstruct a continuous path even on frame one. Every step starts
    // from the accepted configuration, never from the original key angles.
    if let Some(state)=dynamics {*state=Dynamics::default();}
    let model=Model::new(arm,gate);
    let mut pose=previous.filter(|p|p.0.len()==arm.bones.len() && p.0.iter().zip(&arm.bones).all(|(j,b)|j.bone==b.id))
        .map_or_else(||arm.constrained_pose(base).allowed(arm),|p|p.allowed(arm));
    let mut rays=vec![Ray::default();arm.bones.len()];
    model.fk(&pose,&mut rays);
    let mut branch:Vec<f32>=rays.iter().map(|r|r.bend.signum()).zip(&rays).map(|(sign,r)|if r.bend==0. {0.} else {sign}).collect();
    let start:Vec<Target>=targets.iter().map(|&(id,pos,w,rot)| {
        if let Some(old)=old_targets.and_then(|old|old.iter().find(|t|t.0==id)) {return *old}
        let actual=arm.bones.iter().position(|b|b.child==id).map(|i|rays[i].tail)
            .or_else(||arm.bones.iter().position(|b|b.parent==id).map(|i|rays[i].head)).unwrap_or(pos);
        (id,actual,w,rot.map(|_|pose.joint_rotation(arm,id)))
    }).collect();
    let travel=start.iter().zip(targets).map(|(a,b)|a.1.distance(b.1)).fold(0f32,f32::max);
    let unit=model.rest.iter().map(|v|v.length()).fold(f32::INFINITY,f32::min).max(1.);
    let steps=(travel/(unit*0.04).max(1.)).ceil().clamp(1.,32.) as usize;
    let mut old=start.clone();
    for step in 1..=steps {
        let t=step as f32/steps as f32;
        let next:Vec<Target>=start.iter().zip(targets).map(|(a,b)| {
            let rot=match (a.3,b.3) {(Some(x),Some(y))=>Some(x+t*wrap(y-x)),_=>b.3};
            (b.0,a.1.lerp(b.1,t),a.2+(b.2-a.2)*t,rot)
        }).collect();
        pose=solve_step(arm,base,Some(&pose),Some(&old),&next,gate,offset,false,None,true,&branch);
        model.fk(&pose,&mut rays);
        for (side,r) in branch.iter_mut().zip(&rays) {
            if r.bend!=0. {*side=r.bend.signum();}
        }
        old=next;
    }
    pose
}

pub(crate) fn restore_carriers(arm:&Armature,authored:&mut Pose,targets:&[Target]) {
    for &(joint,target,strength,rotation) in targets {
        if strength<=0. || !target.is_finite() {continue}
        if let Some(rot)=rotation {
            let a=authored.joint_rotation(arm,joint);
            authored.set_joint_rotation(arm,joint,a+strength*wrap(rot-a));
        }
        if let Some(i)=arm.bones.iter().position(|b|b.parent==joint) && arm.bone_into(joint).is_none() {
            let root=&arm.bones[i];
            let slide=authored.0[i].slide().lerp(target-root.head,strength);
            let shift=root.allow_slide(slide);
            for b in arm.bones.iter().filter(|b|b.parent==joint) {authored.set_slide(b.id,shift);}
        }
    }
}

fn solve_step(arm:&Armature,base:&Pose,previous:Option<&Pose>,old_targets:Option<&[Target]>,
              targets:&[Target],gate:f32,offset:Vec2,interactive:bool,dynamics:Option<&mut Dynamics>,continuation:bool,branch:&[f32])->Pose {
    let mut authored=arm.constrained_pose(base).allowed(arm);
    if targets.is_empty() {
        for j in &mut authored.0 {j.stable_resolved=true;}
        return authored;
    }
    let mut model=Model::new(arm,gate);
    let previous=previous.filter(|p|p.0.len()==arm.bones.len() && p.0.iter().zip(&arm.bones).all(|(j,b)|j.bone==b.id));
    model.branch=branch.to_vec();
    model.has_history=previous.is_some();
    model.interactive=interactive && model.has_history;
    if model.has_history && !interactive && let Some(old)=old_targets {model.track(arm,old,targets);}
    // Resolve the carriers before taking the initial FK snapshot. In
    // particular, the undriven key is not the start pose of a rig whose
    // root is located by a controller.
    restore_carriers(arm,&mut authored,targets);
    let mut pose=previous.map_or_else(||authored.clone(),|p|p.allowed(arm));
    let mut reference=vec![Ray::default();arm.bones.len()];
    model.fk(&pose,&mut reference);
    if continuation {
        let travel=old_targets.unwrap_or(&[]).iter().filter_map(|a|targets.iter().find(|b|b.0==a.0).map(|b|a.1.distance(b.1))).fold(0f32,f32::max);
        for (i,limit) in model.step_limit.iter_mut().enumerate() {
            let u=travel/model.rest[i].length().max(1.);
            let flex=(reference[i].bend.sin().powi(2)+4.*u).sqrt()-reference[i].bend.sin().abs();
            *limit=limit.min((0.025+3.*u+flex).min(0.35));
        }
    }
    if model.interactive {
        model.track_drag(arm,old_targets.unwrap_or(&[]),targets,&reference);
    }
    let mut rays=reference.clone();
    let mut scratch=rays.clone();
    let mut authored_rays=reference.clone();
    model.fk(&authored,&mut authored_rays);
    // On a doubly driven fork the authored angles can be many turns
    // away from the last solution. Keep the shared degrees of freedom
    // near the last valid pose. Other channels retain their current keys.
    let mut seed=authored.clone();
    if model.has_history && !model.interactive {
        let full=|i:usize|targets.iter().any(|t|t.0==arm.bones[i].child && t.2>=1. && t.1.is_finite());
        let mut shared=vec![false;arm.bones.len()];
        for s in &model.springs {
            if s.k!=1. || model.parent[s.a]!=model.parent[s.b] {continue}
            for (held,branch) in [(s.a,s.b),(s.b,s.a)] {
                if !full(held) || !model.parent.iter().enumerate().any(|(i,&p)|p==Some(branch) && full(i)) {continue}
                shared[held]=true;
                shared[branch]=true;
                let mut ancestor=model.parent[held];
                while let Some(i)=ancestor {
                    shared[i]=true;
                    ancestor=model.parent[i];
                }
            }
        }
        for (i,active) in shared.into_iter().enumerate() {
            if model.step_limit[i]<PI {
                // Carry the entire driven chain forward, including the free
                // terminal pivot. Keep this frame's keys for turn/slide,
                // Push-up, all undriven bones and partial-strength goals.
                seed.0[i].angle=pose.0[i].angle;
            } else if active {
                // Keep an authored preference in the redundant directions.
                let old=pose.0[i].angle;
                let bias=wrap(authored.0[i].angle-old).clamp(-0.02,0.02);
                seed.0[i].angle=arm.bones[i].allow(old+bias);
            }
        }
    }
    if model.interactive {
        // A full root effector may have translated the rig far from the
        // authored slide. Keep that translation until the root itself moves.
        for (next,old) in seed.0.iter_mut().zip(&pose.0) {
            next.angle=old.angle;
            next.x=old.x;
            next.y=old.y;
        }
    }
    if continuation {
        for (next,old) in seed.0.iter_mut().zip(&pose.0) {next.angle=old.angle;}
    }
    model.fk(&seed,&mut scratch);
    if model.feasible(&reference,&scratch) {
        pose=seed;
    } else {
        for (i,b) in arm.bones.iter().enumerate() {
            let old=pose.0[i];
            let next=seed.0[i];
            for n in 0..12 {
                let t=0.5f32.powi(n);
                pose.0[i]=next;
                pose.0[i].turn=old.turn+t*wrap(next.turn-old.turn);
                pose.0[i].root_turn=old.root_turn+t*wrap(next.root_turn-old.root_turn);
                pose.0[i].angle=b.allow(old.angle+t*wrap(next.angle-old.angle));
                model.fk(&pose,&mut scratch);
                if model.feasible(&reference,&scratch) {break}
                pose.0[i]=old;
            }
        }
    }
    model.fk(&pose,&mut rays);
    let mut search=Search{arm,model,reference,pose,rays,scratch,protected:Vec::new(),held_segments:Vec::new(),frozen:vec![false;arm.bones.len()],blocked:vec![false;arm.bones.len()]};
    let mut plan=None;
    if offset==Vec2::ZERO && let (Some(state),Some(previous),Some(old))=(dynamics,previous,old_targets) {
        let seed=std::mem::replace(&mut search.pose,previous.allowed(arm));
        // The plan must never mix the current seed's FK with the previous
        // sample's angles. Switch pose and world-space rays together.
        search.rays.clone_from(&search.reference);
        if let Some(mut region)=response::Plan::build(&search,old,targets,&authored_rays,state) {
            if region.resolve(&mut search) {
                region.finish(&mut search,state);
                for j in &mut search.pose.0 {j.stable_resolved=true;}
                return search.pose
            }
            plan=Some((region,state));
        } else {
            *state=Dynamics::default();
            search.pose=seed;
            search.model.fk(&search.pose,&mut search.rays);
        }
    }
    for item in targets {
        let &(joint,target,strength,_)=item;
        if strength<=0. || !target.is_finite() {continue}
        let stationary=search.model.interactive && old_targets.is_some_and(|old|old.contains(item));
        if let Some(end)=arm.bones.iter().position(|b|b.child==joint) {
            // Stop at an effector on this path, not at every ancestor
            // of an effector in a different branch.
            let mut chain=Vec::new();
            let mut at=Some(end);
            while let Some(i)=at {
                if search.frozen[i] {break}
                chain.push(i);
                at=search.model.parent[i];
            }
            search.blocked.fill(false);
            if let Some(boundary)=at {
                for i in 0..arm.bones.len() {
                    let mut ancestor=Some(i);
                    while let Some(j)=ancestor {
                        if j==boundary {break}
                        ancestor=search.model.parent[j];
                    }
                    search.blocked[i]=ancestor.is_none() || i==boundary;
                }
            }
            // Exclude held segments from independent optimization. The fork
            // may still compensate a parent rotation if both endpoints stay put.
            for (i,b) in arm.bones.iter().enumerate() {
                let held=|joint| targets.iter().any(|t|t.0==joint && t.2>=0.99999 && t.1.is_finite());
                if search.frozen[i] && held(b.parent) {search.blocked[i]=true;}
            }
            if chain.is_empty() {continue}
            let start=endpoint(authored_rays[end],offset);
            let goal=start+(target-start)*strength;
            // Skip an unchanged controller only if its joint is already there.
            if !stationary || endpoint(search.rays[end],offset).distance(goal)>0.003 {
                let fork=!search.protected.is_empty() && !search.model.springs.is_empty();
                search.reach_stable(&chain,offset,goal,fork && !search.model.interactive);
            }
            let actual=endpoint(search.rays[end],offset);
            let protected=if search.model.interactive && strength>=0.99999 {actual} else {goal};
            search.protected.push((end,offset,protected,actual.distance(protected)));
            if strength>=0.99999 && (offset==Vec2::ZERO || stationary) {
                search.frozen[end]=true;
                let parent=arm.bones[end].parent;
                if targets.iter().any(|t|t.0==parent && t.2>=0.99999 && t.1.is_finite()) {
                    let ray=search.rays[end];
                    search.held_segments.push((end,ray.head,ray.tail));
                }
            }
        } else if let Some(i)=arm.bones.iter().position(|b|b.parent==joint) {
            // Already blended and clamped above. Do not blend a partial
            // controller twice or skip a stationary but displaced root.
            let shift=authored.0[i].slide();
            if shift==search.pose.0[i].slide() {continue}
            for b in arm.bones.iter().filter(|b|b.parent==joint) {search.pose.set_slide(b.id,shift);}
            search.model.fk(&search.pose,&mut search.rays);
        }
    }
    if let Some((region,state))=plan {region.finish(&mut search,state);}
    for j in &mut search.pose.0 {j.stable_resolved=true;}
    search.pose
}

/// Direct manipulation starts at the current edit, even on frame zero.
/// A full ancestor effector bounds the chain in the edited pose. Never bake
/// the displayed root slide or a controller's rotation into the authored key.
pub fn solve_drag(arm:&Armature,base:&Pose,id:BoneId,local:Vec2,target:Vec2,delta:Option<Vec2>,gate:f32)->Option<Solved>{
    let rig=arm;
    let end=rig.bones.iter().position(|b|b.id==id)?;
    let b=&rig.bones[end];
    let offset=local-b.tail;
    let initial=rig.constrained_pose(base).allowed(rig);
    let model=Model::new(rig,gate);
    let mut rays=vec![Ray::default();rig.bones.len()];
    model.fk(&initial,&mut rays);
    let mut before=Vec::new();
    let mut parent=model.parent[end];
    while let Some(i)=parent {
        let joint=rig.bones[i].child;
        if rig.joint_effectors.iter().any(|e|e.joint==joint && e.strength>=0.99999) {
            before.push((joint,endpoint(rays[i],offset),1.,None));
            break
        }
        parent=model.parent[i];
    }
    let from=delta.map_or_else(||endpoint(rays[end],offset),|v|target-v);
    before.push((b.child,from,1.,None));
    let mut after=before.clone();
    after.last_mut()?.1=target;
    let pose=solve_sample(rig,&initial,Some(&initial),Some(&before),&after,gate,offset,true,Some(&mut Dynamics::default()));
    model.fk(&pose,&mut rays);
    Some(Solved{pose,error:endpoint(rays[end],offset).distance(target),chain:rig.chain(id).len()})
}

/// Same forward kinematics for the viewport and the solver.
pub fn segments(arm:&Armature,pose:&Pose)->Vec<(Vec2,Vec2)> {
    let mut rays=vec![Ray::default();arm.bones.len()];
    Model::new(arm,0.).fk(&pose.allowed(arm),&mut rays);
    rays.into_iter().map(|r|(r.head,r.tail)).collect()
}
