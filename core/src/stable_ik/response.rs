//! Incremental positional IK. A node starts at rest and becomes mobile only
//! when an incident constraint cannot be satisfied by already mobile nodes.
//! Indices [0,n) are bone tails; n+driver is a shared root.
use super::*;
use std::collections::VecDeque;

#[derive(Clone,Copy,Default)]
struct Motion {
    velocity:Vec2,
    load:Vec2,
    side:f32,
}

#[derive(Clone,Default)]
pub(crate) struct Dynamics {
    joints:HashMap<BoneId,Motion>,
    roots:HashMap<BoneId,Vec2>,
    pending:Vec<ElementId>,
}

#[derive(Clone,Copy)]
struct ArcLimit {
    first:Option<usize>, second:usize,
    lo:f32, hi:f32,
    // Compliance is used only inside the admissible angular interval.
    stiffness:f32, rest:f32,
}

struct Region {
    head:Vec<usize>,
    children:Vec<Vec<usize>>,
    old:Vec<Vec2>, goal:Vec<Vec2>, p:Vec<Vec2>,
    driver:Vec<bool>, mobile:Vec<bool>,
    length:Vec<f32>, arcs:Vec<ArcLimit>,
    memory:Vec<Motion>, load:Vec<Vec2>,
    scale:f32,
    sources:Vec<(ElementId,usize)>,
}

fn bounded(v:Vec2,r:f32)->Vec2 {
    if v.length()>r {v.normalized()*r} else {v}
}

fn continuous_step(prev:Vec2,delta:Vec2,length:f32)->bool {
    // A hard stop is allowed. Reversing at full speed needs more than
    // one sample. The units are scene pixels per solver update.
    let allowance=length*if prev.dot(delta)<0. {0.025} else {0.06};
    (delta-prev).length()<=prev.length().max(allowance)+0.001
}

impl Region {
    fn new(s:&Search<'_>,old:&[Target],now:&[Target],authored:&[Ray],state:&Dynamics)->Option<Self> {
        let n=s.rays.len();
        if n==0 || old.len()!=now.len() {return None}
        let m=&s.model;
        let mut g=Self{
            head:Vec::with_capacity(n),children:vec![vec![];2*n],
            old:vec![Vec2::ZERO;2*n],goal:vec![],p:vec![],
            driver:vec![false;2*n],mobile:vec![false;2*n],
            length:vec![],arcs:vec![],memory:vec![],load:vec![Vec2::ZERO;2*n],scale:0.,sources:vec![],
        };
        let mut nodes=HashMap::new();
        for (i,b) in s.arm.bones.iter().enumerate() {
            let h=m.parent[i].unwrap_or(n+m.driver[i]);
            let len=m.rest[i].length();
            if len<1e-5 {return None}
            g.head.push(h);
            g.length.push(len);
            g.children[h].push(i);
            g.old[h]=s.reference[i].head;
            g.old[i]=s.reference[i].tail;
            nodes.insert(b.parent,h);
            nodes.insert(b.child,i);
            if h>=n {g.driver[h]=true;}
            g.memory.push(state.joints.get(&b.id).copied().unwrap_or_default());
            let angle=s.pose.0[i].angle;
            let mut lo=b.allow(angle-PI)-angle;
            let mut hi=b.allow(angle+PI)-angle;
            if h<n {
                let bend=s.reference[i].bend;
                let (left,right)=m.bend_range(bend);
                lo=lo.max(left-bend);
                hi=hi.min(right-bend);
            }
            if lo>hi {return None}
            g.arcs.push(ArcLimit{first:m.parent[i],second:i,lo,hi,stiffness:0.,rest:0.});
        }
        g.memory.resize(2*n,Motion::default());
        for (i,b) in s.arm.bones.iter().enumerate() {
            if g.head[i]==n+i {
                g.memory[n+i].velocity=state.roots.get(&b.id).copied().unwrap_or_default();
            }
        }
        for link in &m.springs {
            let x=wrap(s.reference[link.b].rotation-s.reference[link.a].rotation-link.rest);
            let cap=((1.-link.k)*PI).max(x.abs());
            g.arcs.push(ArcLimit{first:Some(link.a),second:link.b,lo:-cap-x,hi:cap-x,
                stiffness:link.k,rest:-x});
        }
        g.goal=g.old.clone();
        let mut seen=vec![false;2*n];
        for (&(id,pos,w,r),&(last,prev,weight,rotation)) in now.iter().zip(old) {
            if id!=last || r!=rotation || !pos.is_finite() || w<=0. {return None}
            let &i=nodes.get(&id)?;
            if seen[i] {return None}
            seen[i]=true;
            // An unchanged controller is not evidence that the last solve
            // reached it. Compare actual FK with the *attainable* goal.
            let changed=pos!=prev || weight!=w || state.pending.contains(&id);
            if !changed && w<0.99999 {continue}
            g.driver[i]=true;
            g.goal[i]=if i<n {authored[i].tail.lerp(pos,w)} else {authored[i-n].head};
            if i<n && g.driver[g.head[i]] {
                // Parent-first ordering gives us the correct pivot. A
                // rigid bar between two locators can only reach its circle.
                let h=g.head[i];
                let v=g.goal[i]-g.goal[h];
                let dir=if v.length()>1e-5 {v.normalized()} else {(g.old[i]-g.old[h]).normalized()};
                g.goal[i]=g.goal[h]+dir*g.length[i];
            }
            let gap=g.goal[i].distance(g.old[i]);
            if gap<=0.003 {
                g.goal[i]=g.old[i];
            } else {
                g.sources.push((id,i));
                g.scale=g.scale.max(gap);
            }
        }
        g.p=g.goal.clone();
        Some(g)
    }

    fn direction(&self,i:usize)->Vec2 {self.p[i]-self.p[self.head[i]]}
    fn turn(&self,i:usize)->f32 {
        signed(self.old[i]-self.old[self.head[i]],self.direction(i))
    }

    // A driven parent has priority over its direct driven child. Two targets
    // on one rigid bar cannot supply an independent length constraint.
    fn start(&mut self,t:f32) {
        for i in 0..self.p.len() {
            self.p[i]=self.old[i].lerp(self.goal[i],t);
        }
        for i in 0..self.head.len() {
            let h=self.head[i];
            if self.driver[h] && self.driver[i] &&
                (self.p[h]!=self.old[h] || self.p[i]!=self.old[i]) {
                let v=self.direction(i);
                let dir=if v.length()>1e-5 {v.normalized()} else {(self.old[i]-self.old[h]).normalized()};
                self.p[i]=self.p[h]+dir*self.length[i];
            }
        }
    }

    // Any two adjacent links between held endpoints admit a circle-circle
    // closure. This also resolves the singular straight pose without noise.
    fn bridge(&mut self,i:usize) {
        if !self.mobile[i] || self.children[i].len()!=1 {return}
        let j=self.children[i][0];
        let h=self.head[i];
        if self.mobile[h] || self.mobile[j] {return}
        let axis=self.p[j]-self.p[h];
        let d=axis.length();
        let (a,b)=(self.length[i],self.length[j]);
        if d<1e-5 || d>a+b || d<(a-b).abs() {return}
        let x=((a-b)*(a+b)+d*d)/(2.*d);
        let height=if d>=a+b || d<=(a-b).abs() {0.} else {((a-x)*(a+x)).max(0.).sqrt()};
        let normal=axis.perp()*(height/d);
        let center=self.p[h]+axis*(x/d);
        let bend=signed(self.old[i]-self.old[h],self.old[j]-self.old[i]);
        let side=if bend.abs()>1e-4 {bend.signum()} else {self.memory[j].side};
        self.p[i]=if side!=0. {center-normal*side}
            else if (self.p[i]-center).dot(normal)<0. {center-normal} else {center+normal};
    }

    fn bar(&mut self,i:usize,probe:bool)->f32 {
        let h=self.head[i];
        if self.p[i]==self.old[i] && self.p[h]==self.old[h] {return 0.}
        let v=self.direction(i);
        let d=v.length();
        let gap=d-self.length[i];
        if gap.abs()<0.0001 {return 0.}
        let axis=if d>1e-6 {v.normalized()} else {(self.old[i]-self.old[h]).normalized()};
        let pull=axis*gap;
        if probe {
            self.load[h]=self.load[h]+pull;
            self.load[i]=self.load[i]-pull;
        } else {
            let share=if self.mobile[h] && self.mobile[i] {0.5} else {1.};
            if self.mobile[h] {self.p[h]=self.p[h]+pull*share;}
            if self.mobile[i] {self.p[i]=self.p[i]-pull*share;}
        }
        gap.abs()
    }

    // Angular Jacobian for a pair of rays. Merge the shared joint before
    // computing inverse mass: sibling springs and parent/child springs have
    // different gradients at that joint.
    fn angle(&mut self,c:ArcLimit,probe:bool,soft:bool)->f32 {
        let still=|i:usize|self.p[i]==self.old[i] && self.p[self.head[i]]==self.old[self.head[i]];
        if still(c.second) && c.first.is_none_or(still) {return 0.}
        let delta=wrap(self.turn(c.second)-c.first.map_or(0.,|i|self.turn(i)));
        let mut err=delta-delta.clamp(c.lo,c.hi);
        if soft && err.abs()<1e-6 && c.stiffness>0. {
            err=(delta-c.rest)*c.stiffness*0.12;
        }
        if err.abs()<1e-6 {return 0.}
        let mut ids=[0usize;4];
        let mut grad=[Vec2::ZERO;4];
        let mut count=0;
        for (i,sign) in [(Some(c.second),1.),(c.first,-1.)] {
            let Some(i)=i else {continue};
            let v=self.direction(i);
            let g=v.perp()*(sign/v.dot(v).max(1e-8));
            for (k,u) in [(i,g),(self.head[i],-g)] {
                let at=ids[..count].iter().position(|&j|j==k).unwrap_or(count);
                if at==count {ids[at]=k;count+=1;}
                grad[at]=grad[at]+u;
            }
        }
        let mut denom=0.;
        for k in 0..count {
            if probe || self.mobile[ids[k]] {denom+=grad[k].dot(grad[k]);}
        }
        if denom>1e-14 {
            for k in 0..count {
                let i=ids[k];
                let change=grad[k]*(-err.clamp(-0.25,0.25)/denom);
                if probe {self.load[i]=self.load[i]+change;}
                else if self.mobile[i] {self.p[i]=self.p[i]+change;}
            }
        }
        err.abs()*self.length[c.second]
    }

    fn residual(&mut self)->f32 {
        self.load.fill(Vec2::ZERO);
        let mut gap=0f32;
        for i in 0..self.head.len() {
            gap=gap.max(self.bar(i,true));
        }
        for k in 0..self.arcs.len() {
            gap=gap.max(self.angle(self.arcs[k],true,false));
        }
        gap
    }

    // Walk only through the currently loaded region. Fixed drivers stop
    // propagation. Unlock one rim at a time, then re-evaluate the residual.
    fn expand(&mut self)->bool {
        let n=self.head.len();
        let mut queue=VecDeque::new();
        let mut visited=vec![false;n];
        let mut added=false;
        // Before transferring a reaction through a hinge, let the immediate
        // neighbour take up the change in length. An angular residual of the
        // provisional, stretched skeleton is not yet evidence of saturation.
        if !self.mobile.iter().any(|&v|v) {
            for i in 0..n {
                let h=self.head[i];
                if (self.direction(i).length()-self.length[i]).abs()<=0.0007 {continue}
                if self.driver[h] && !self.driver[i] {self.mobile[i]=true;added=true;}
                if self.driver[i] && !self.driver[h] {self.mobile[h]=true;added=true;}
            }
            if added {return true}
        }
        for (i,seen) in visited.iter_mut().enumerate() {
            if self.driver[i] || self.load[i].length()<0.0002 {continue}
            *seen=true;
            queue.push_back(i);
        }
        while let Some(i)=queue.pop_front() {
            if !self.mobile[i] {
                self.mobile[i]=true;
                added=true;
                continue
            }
            for j in std::iter::once(self.head[i]).chain(self.children[i].iter().copied()) {
                if j>=n || visited[j] || self.driver[j] {continue}
                visited[j]=true;
                queue.push_back(j);
            }
        }
        added
    }

    fn project(&mut self,t:f32)->f32 {
        let n=self.head.len();
        self.start(t);
        if !self.mobile.iter().any(|&v|v) {return self.residual()}
        for i in 0..n {
            if !self.mobile[i] {continue}
            // A reversal in measured load suppresses extrapolation before
            // the iterations. Never predict motion on a passive joint.
            let m=self.memory[i];
            let damping=if m.load.dot(self.load[i])<0. {0.} else {0.55};
            self.p[i]=self.p[i]+bounded(m.velocity*damping,self.scale*t);
            self.bridge(i);
        }
        let mut last=f32::INFINITY;
        let active=self.mobile.iter().filter(|&&v|v).count();
        let passes=(6+active*3).min(48);
        for pass in 0..passes {
            // Bone storage is topological. Send the parent's motion down,
            // then project the response of constrained descendants back up.
            for i in 0..n {self.bar(i,false);}
            for k in 0..self.arcs.len() {
                let c=self.arcs[k];
                if self.mobile[c.second] || self.mobile[self.head[c.second]] ||
                   c.first.is_some_and(|j|self.mobile[j] || self.mobile[self.head[j]]) {
                    self.angle(c,false,pass==0);
                }
            }
            for k in (0..self.arcs.len()).rev() {self.angle(self.arcs[k],false,false);}
            for i in (0..n).rev() {self.bar(i,false);}
            let gap=self.residual();
            if gap<=0.0007 || (pass>=4 && gap>=last*0.9999) {return gap}
            last=gap;
        }
        last
    }

    // Restore exact segment lengths by FK. Local counter-rotation preserves
    // world orientation below a stationary boundary. Do not commit projected
    // points directly: they need not form a realizable rig.
    fn candidate(&self,s:&mut Search<'_>,original:&Pose,exact:bool)->Option<Pose> {
        let n=self.head.len();
        let mut pose=original.clone();
        let mut turns=vec![0f32;n];
        for i in 0..n {
            let b=&s.arm.bones[i];
            let h=self.head[i];
            let parent=if h<n {turns[h]} else {
                let slide=original.0[i].slide()+(self.p[h]-self.old[h]);
                pose.set_slide(b.id,b.allow_slide(slide));
                0.
            };
            let wanted=self.turn(i);
            let a=original.0[i].angle;
            pose.0[i].angle=b.allow(a+wrap(wanted-parent));
            turns[i]=parent+(pose.0[i].angle-a);
        }
        s.model.fk(&pose,&mut s.scratch);
        for i in 0..n {
            let pos=s.scratch[i].tail;
            if !pos.is_finite() {return None}
            if !self.mobile[i] && !self.driver[i] && pos.distance(self.old[i])>0.003 {return None}
            if self.driver[i] {
                let prior=self.old[i].distance(self.p[i]);
                if pos.distance(self.p[i])>if exact {0.004} else {prior+0.003} {return None}
            }
        }
        Some(pose)
    }

    // Numerical constraints are checked separately from the time step.
    // Meeting a speed/acceleration bound must never wake another branch.
    fn continuous(&self,s:&Search<'_>)->bool {
        for (i,(a,b)) in s.reference.iter().zip(&s.scratch).enumerate() {
            let delta=b.tail-a.tail;
            let prev=self.memory[i].velocity;
            let len=self.length[i].max(1.);
            let max_angle=if s.model.interactive {12f32.to_radians()} else {45f32.to_radians()};
            let mut cap=s.model.step_limit[i].min(max_angle);
            // A passive outgoing ray may need a local counter-rotation even
            // though neither endpoint has moved.
            if delta.length()<0.003 && a.head.distance(b.head)<0.003 && self.head[i]<self.head.len() {
                cap=cap.max(s.model.step_limit[self.head[i]].min(max_angle));
            }
            if wrap(b.rotation-a.rotation).abs()>cap+1e-5 || (b.bend-a.bend).abs()>cap+1e-5 {return false}
            if s.model.interactive && delta.length()>s.model.drag_radius[i]+0.003 {return false}
            if !continuous_step(prev,delta,len) {return false}
            let h=self.head[i];
            if h==i+self.head.len() && !continuous_step(self.memory[h].velocity,b.head-a.head,len) {return false}
        }
        true
    }

    fn save(&self,s:&Search<'_>,state:&mut Dynamics,pressure:&[Vec2]) {
        state.joints.clear();
        state.roots.clear();
        for (i,b) in s.arm.bones.iter().enumerate() {
            let prev=self.memory[i];
            let bend=s.rays[i].bend;
            let side=if bend.abs()>1e-4 {bend.signum()} else {prev.side};
            let velocity=s.rays[i].tail-s.reference[i].tail;
            let load=prev.load.lerp(pressure[i],0.5);
            state.joints.insert(b.id,Motion{velocity,load,side});
            if self.head[i]==self.head.len()+i {
                state.roots.insert(b.id,s.rays[i].head-s.reference[i].head);
            }
        }
    }
}

pub(super) struct Plan {
    region:Region,
    pressure:Vec<Vec2>,
    origin:Pose,
    shortened:bool,
}

impl Plan {
    pub(super) fn build(s:&Search<'_>,old:&[Target],now:&[Target],authored:&[Ray],state:&Dynamics)->Option<Self>{
        let region=Region::new(s,old,now,authored,state)?;
        let pressure=vec![Vec2::ZERO;region.head.len()];
        Some(Self{region,pressure,origin:s.pose.clone(),shortened:false})
    }

    pub(super) fn resolve(&mut self,s:&mut Search<'_>)->bool {
        let g=&mut self.region;
        let mut gap=g.project(1.);
        // Each unsuccessful round must add a joint. No fixed chain length
        // or assumption about the location/number of moving controllers.
        while gap>0.0007 {
            for (v,&p) in self.pressure.iter_mut().zip(&g.load) {
                if p.length()>v.length() {*v=p;}
            }
            if !g.expand() {break}
            gap=g.project(1.);
        }
        // Only shorten the requested increment if the spatial solution
        // itself is too fast. A shorter step may need *fewer* mobile nodes.
        let mut best=None;
        let full=g.mobile.clone();
        let (mut lo,mut hi)=(0.,1.);
        for pass in 0..12 {
            let t=if pass==0 {1.} else {(lo+hi)*0.5};
            if pass!=0 {
                g.mobile.fill(false);
                gap=g.project(t);
                let mut count=0;
                while gap>0.0007 && g.expand() {
                    for (enabled,&allowed) in g.mobile.iter_mut().zip(&full) {*enabled&=allowed;}
                    let next=g.mobile.iter().filter(|&&v|v).count();
                    if next==count {break}
                    count=next;
                    gap=g.project(t);
                }
            }
            let candidate=g.candidate(s,&self.origin,gap<0.0007)
                .filter(|_|s.model.admissible(&s.reference,&s.scratch));
            // A failed full step does not imply that the starting pose is
            // the best available result. Try a shorter admissible step first.
            if let Some(p)=candidate && g.continuous(s) {
                best=Some((p,g.mobile.clone()));
                lo=t;
                if pass==0 {break}
            } else {hi=t;}
        }
        self.shortened=lo<1.;
        let Some((pose,mobile))=best else {
            // The constrained search needs the original full set, not the
            // tiny region used by the last bisection trial.
            g.mobile=full;
            return false
        };
        s.pose=pose;
        g.mobile=mobile;
        s.model.fk(&s.pose,&mut s.rays);
        true
    }

    pub(super) fn finish(self,s:&mut Search<'_>,state:&mut Dynamics) {
        let g=&self.region;
        // A fallback trial must not leak into a dormant branch. Recheck the
        // actual FK result including constraints on the far side of the cut.
        let passive_moved=s.rays.iter().enumerate().any(|(i,r)|
            !g.mobile[i] && !g.driver[i] && r.tail.distance(g.old[i])>0.003);
        s.scratch.clone_from(&s.rays);
        let rejected=passive_moved || !g.continuous(s) || !s.model.admissible(&s.reference,&s.rays);
        if rejected {
            s.pose=self.origin;
            s.rays.clone_from(&s.reference);
        }
        state.pending.clear();
        if self.shortened || rejected {
            for &(id,i) in &g.sources {
                let pos=if i<s.rays.len() {s.rays[i].tail} else {s.rays[i-s.rays.len()].head};
                if pos.distance(g.goal[i])>0.003 {state.pending.push(id);}
            }
        }
        g.save(s,state,&self.pressure);
    }
}
