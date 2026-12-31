//! Document playback and ordered dispatch to craft-motion.
// Re-export CM types so the editor and the solver share a single NURBS implementation.
pub use craft_motion::curves::*;

use crate::{Armature,Vec2};
use std::sync::Arc;
// The caller owns playback and the thread-local binding cache. Workers only
// read immutable rig snapshots. Indexed collection preserves painter order.
pub fn frame_paths(layers:&[crate::Layer],cache:&mut [crate::Playback],frame:u32,fps:f64,rest:bool,export:bool)->Vec<(usize,Curve,NurbsPath)>{
    use rayon::prelude::*;
    if !rest {advance_pins(layers,cache,frame,fps);}
    let mut jobs=Vec::new();
    let mut needed=vec![false;layers.len()];
    for (i,l) in layers.iter().enumerate().filter(|(_,l)|l.geometry && if export{l.renders()}else{l.visible}){
        for curve in l.key(frame).curves {
            let rig=curve.bind.as_ref().map(|b|b.layer).filter(|&j|!rest && layers.get(j).is_some_and(|b|!b.geometry));
            if let Some(j)=rig {needed[j]=true;}
            jobs.push((i,curve,rig,l.delta_mush));
        }
    }
    let rigs:Vec<_>=cache.iter_mut().zip(layers).zip(needed).map(|((play,layer),used)|{
        if !used{return None}
        let (arm,pose)=play.sample_at_fps(layer,frame,fps);
        Some((arm,crate::stable_ik::segments(arm,pose)))
    }).collect();
    let mut count=0;
    let work:Vec<_>=jobs.into_iter().map(|(i,c,rig,mush)|{
        let input=rig.and_then(|j|rigs.get(j)?.as_ref()).and_then(|(arm,world)|{
            let data=c.prepared(arm)?;
            count+=1;
            Some((*arm,world.as_slice(),data))
        });
        (i,c,mush,input)
    }).collect();
    let run=|(i,c,mush,input): (usize,Curve,bool,Option<(&Armature,&[(Vec2,Vec2)],Arc<craft_motion::curves::Prepared>)>)|{
        let path=match input {Some((arm,world,data))=>c.deform(arm,world,mush,&data),None=>c.path.clone()};
        (i,c,path)
    };
    if count>1 {work.into_par_iter().map(run).collect()}else{work.into_iter().map(run).collect()}
}


/// Advance dependent rigs in source-first order, once per frame.
pub fn advance_pins(layers:&[crate::Layer],cache:&mut [crate::Playback],frame:u32,fps:f64){
    if !layers.iter().any(|l|l.controls.values().any(|c|!c.pins.is_empty())){return}
    if cache.iter().any(|c|c.frame>frame){for c in cache.iter_mut(){*c=Default::default();}}
    let start=cache.iter().zip(layers).filter(|(_,l)|!l.geometry).map(|(c,_)|c.frame).min().unwrap_or(frame);
    fn visit(i:usize,layers:&[crate::Layer],cache:&mut [crate::Playback],f:u32,fps:f64,state:&mut [u8])->bool{
        if state[i]==1{return false} if state[i]==2{return true}
        state[i]=1;
        let mut positions=std::collections::BTreeMap::new();
        for (joint,pin) in layers[i].fx(f).pins {
            let Some(g)=layers.get(pin.layer).filter(|l|l.geometry) else{continue};
            let Some(c)=g.key(f).curves.into_iter().find(|c|c.id==pin.curve) else{continue};
            let mut path=c.path.clone();
            if let Some(j)=c.bind.as_ref().map(|b|b.layer).filter(|&j|layers.get(j).is_some_and(|l|!l.geometry)){
                if !visit(j,layers,cache,f,fps,state){continue}
                let (arm,pose)=cache[j].sample_at_fps(&layers[j],f,fps);
                if let Some(data)=c.prepared(arm){path=c.deform(arm,&crate::stable_ik::segments(arm,pose),g.delta_mush,&data);}
            }
            if let Some(target)=pin.resolve(&path){positions.insert(joint,target);}
        }
        cache[i].sample_resolved(&layers[i],f,fps,&positions);state[i]=2;true
    }
    for f in start.saturating_add(1)..=frame {let mut state=vec![0;layers.len()];for i in 0..layers.len(){if !layers[i].geometry{visit(i,layers,cache,f,fps,&mut state);}}}
}
/// Conservative dependency check across authored spans, including future bindings.
pub fn pin_cycle(layers:&[crate::Layer],rig:usize,pin:crate::CurvePin)->bool{
    fn reaches(layers:&[crate::Layer],rig:usize,p:crate::CurvePin,seen:&mut std::collections::HashSet<usize>)->bool{
        let Some(g)=layers.get(p.layer) else{return false};
        for b in g.keys.values().flat_map(|k|&k.curves).filter(|c|c.id==p.curve).filter_map(|c|c.bind.as_ref()){
            if b.layer==rig{return true}
            if seen.insert(b.layer) && let Some(l)=layers.get(b.layer){for p in l.controls.values().flat_map(|c|c.pins.values()){if reaches(layers,rig,*p,seen){return true}}}
        } false
    } reaches(layers,rig,pin,&mut Default::default())
}

// AniCraft ClipPin, single-curve variant. The effector pivot is its center.
impl crate::CurvePin {
    fn at(path:&NurbsPath,u:f64)->Option<Vec2>{
        let p=path.evaluate(u).ok()?;
        let v=Vec2::new(p.x as f32,p.y as f32);
        v.is_finite().then_some(v)
    }
    fn nearest(path:&NurbsPath, p:Vec2) -> Option<f64> {
        let distance = |u| Self::at(path,u).map_or(f32::INFINITY,|q| q.distance(p));
        let n = (path.controls().len()*12).clamp(128,4096);
        let step = 1.0/n as f64;
        let best = (0..=n).map(|i|i as f64/n as f64).min_by(|a,b|distance(*a).total_cmp(&distance(*b)))?;
        let (mut lo,mut hi) = ((best-step).max(0.0),(best+step).min(1.0));
        for _ in 0..24 {
            let d = (hi-lo)/3.0;
            if distance(lo+d) <= distance(hi-d) { hi-=d; } else { lo+=d; }
        }
        let u=(lo+hi)*0.5;
        Some(if distance(best)<distance(u) {best} else {u})
    }

    fn axes(path:&NurbsPath,u:f64)->Option<(Vec2,Vec2)>{
        let d=Self::at(path,(u+0.0001).min(1.))?-Self::at(path,(u-0.0001).max(0.))?;
        let len=d.length();
        if !len.is_finite() || len<1e-6 {return None}
        Some((Self::at(path,u)?,d*(1./len)))
    }
    pub fn bind(layer:usize,curve:u64,path:&NurbsPath,center:Vec2,rotation_delta:f32)->Option<Self>{
        let u=Self::nearest(path,center)?;
        let (origin,x)=Self::axes(path,u)?;
        let d=center-origin;
        Some(Self{layer,curve,u,basis:Some([d.dot(x),d.dot(x.perp()),x.y.atan2(x.x)-rotation_delta])})
    }
    fn resolve(self,path:&NurbsPath)->Option<(Vec2,f32)>{
        let [along,height,angle]=self.basis?;
        let (o,x)=Self::axes(path,self.u)?;
        let pos=o+x*along+x.perp()*height;
        let turn=x.y.atan2(x.x)-angle;
        (pos.is_finite() && turn.is_finite()).then_some((pos,turn.sin().atan2(turn.cos())))
    }
}

// Recover pre-R94 pins from the authored center and the unposed source at the key.
pub fn upgrade_pins(doc:&mut crate::Document){
    for scene in &mut doc.scenes {
        let layers=&mut scene.layers;
        let mut edits=Vec::new();
        for (i,l) in layers.iter().enumerate(){
            for (&f,fx) in &l.controls {
                for (&joint,pin) in &fx.pins {
                    if pin.basis.is_some(){continue}
                    let Some(e)=fx.items.iter().find(|e|e.joint==joint) else{continue};
                    let Some(g)=layers.get(pin.layer) else{continue};
                    let Some(c)=g.key(f).curves.into_iter().find(|c|c.id==pin.curve) else{continue};
                    if let Some(new)=crate::CurvePin::bind(pin.layer,pin.curve,&c.path,e.pos,0.){edits.push((i,f,joint,new));}
                }
            }
        }
        for (i,f,joint,pin) in edits {
            if let Some(fx)=layers[i].controls.get_mut(&f){fx.pins.insert(joint,pin);fx.ik_start=None;}
        }
    }
}
