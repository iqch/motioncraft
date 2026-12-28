//! Document playback and ordered dispatch to craft-motion.
// Re-export CM types so the editor and the solver share a single NURBS implementation.
pub use craft_motion::curves::*;

use crate::{Armature,Vec2};
use std::sync::Arc;
// The caller owns playback and the thread-local binding cache. Workers only
// read immutable rig snapshots. Indexed collection preserves painter order.
pub fn frame_paths(layers:&[crate::Layer],cache:&mut [crate::Playback],frame:u32,fps:u32,rest:bool,export:bool)->Vec<(usize,Curve,NurbsPath)>{
    use rayon::prelude::*;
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

