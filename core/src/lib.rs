pub mod curve_render;
pub mod motion;
pub mod curves;
pub mod sdf;
pub use craft_motion::{armature,stable_ik,pushup,weights,skin,skin_mush,Effector,Vec2,ElementId};
pub use armature::*;
fn default_delta_mush()->bool {true}
fn is_false(v:&bool)->bool {!*v}
use serde::{Serialize,Deserialize};
use std::collections::{BTreeMap,HashSet};

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
pub enum StrokeCap { Butt, #[default] Round, Square }
#[derive(Clone,Default,PartialEq,Serialize,Deserialize)]
pub struct Key {
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")]
    pub stroke_caps:BTreeMap<u64,StrokeCap>,
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")]
    pub bone_springs:BTreeMap<u64,stable_ik::BoneSpring>,
    #[serde(default,skip_serializing_if="Vec::is_empty")] pub curves:Vec<curves::Curve>,pub rig:Armature,pub pose:Pose,pub tween:bool,#[serde(default,skip_serializing_if="Option::is_none")] pub motion:Option<motion::MotionCurve>,#[serde(default,skip_serializing_if="BTreeMap::is_empty")] pub motion_channels:BTreeMap<String,motion::MotionCurve>}
#[derive(Clone,Default,PartialEq,Serialize,Deserialize)]
pub struct Controls {
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")] pub pins:BTreeMap<u64,CurvePin>,
    pub items:Vec<Effector>,pub tween:bool,
    #[serde(default,skip_serializing_if="Option::is_none")] pub motion:Option<motion::MotionCurve>,
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")] pub motion_channels:BTreeMap<String,motion::MotionCurve>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub ik_start:Option<IkStart>,
    #[serde(default,skip_serializing_if="is_false")]
    pub reset_history:bool,
}
#[derive(Clone,Copy,PartialEq,Serialize,Deserialize)]
pub struct CurvePin {pub layer:usize,pub curve:u64,pub u:f64,#[serde(default)] pub basis:Option<[f32;3]>}
#[derive(Clone,PartialEq,Serialize,Deserialize)]
pub struct IkStart {
    key:Key, angles:Vec<f32>, targets:Vec<stable_ik::Target>, gate:f32,
}
#[derive(Clone,PartialEq,Serialize,Deserialize)]
pub struct Layer {
    #[serde(default)]
    pub children_collapsed:bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub header_color:Option<[u8;3]>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub fx_header_color:Option<[u8;3]>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub sdf:Option<sdf::Sdf>,
    /// Index of the bone track owned by this geometry layer, independent of curve overrides.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub bone_track:Option<usize>,
    #[serde(default="default_delta_mush")]
    pub delta_mush:bool,
    pub name:String,pub geometry:bool,pub visible:bool,pub locked:bool,pub gate:f32,
    #[serde(default,skip_serializing_if="std::collections::BTreeSet::is_empty")]
    pub muted_bone_springs:std::collections::BTreeSet<u64>,
    #[serde(default)] pub gravity:stable_ik::Gravity,
    #[serde(default)]
    pub fx_locked:bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub renderable:Option<bool>,
    #[serde(default)]
    pub fx_renderable:bool,
    pub keys:BTreeMap<u32,Key>,pub controls:BTreeMap<u32,Controls>,
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")] pub scalar_channels:BTreeMap<String,motion::ScalarCurve>,
}
#[derive(Clone,PartialEq,Serialize,Deserialize)]
pub struct Scene {pub name:String,pub frames:u32,pub layers:Vec<Layer>}
#[derive(Clone,PartialEq,Serialize,Deserialize)]
pub struct Document {pub version:u32,pub width:u32,pub height:u32,pub fps:u32,pub scenes:Vec<Scene>}
impl Default for Document {
    fn default()->Self {Self{version:1,width:1920,height:1080,fps:24,scenes:vec![Scene::new(1)]}}
}
impl Scene {
    /// Names are reserved across all keys of the scene, including hidden layers.
    /// Repeated instances of the same layer-local bone ID are not duplicates.
    pub fn unique_bone_names(&mut self) -> bool {
        let mut reserved = BTreeMap::new();
        for (li, layer) in self.layers.iter().enumerate() {
            for key in layer.keys.values() {
                for bone in &key.rig.bones {
                    reserved.entry(bone.display_name()).or_insert((li, bone.id));
                }
            }
        }
        let mut replacements = BTreeMap::new();
        let mut changed = false;
        for (li, layer) in self.layers.iter_mut().enumerate() {
            for key in layer.keys.values_mut() {
                for bone in &mut key.rig.bones {
                    let name = bone.display_name();
                    let owner = (li, bone.id);
                    if reserved.get(&name) == Some(&owner) { continue; }
                    let replacement = replacements.entry((owner, name.clone())).or_insert_with(|| {
                        let mut n = 2u64;
                        loop {
                            let candidate = format!("{name}_{n}");
                            if !reserved.contains_key(&candidate) {
                                reserved.insert(candidate.clone(), owner);
                                break candidate;
                            }
                            n += 1;
                        }
                    });
                    bone.name = replacement.clone();
                    changed = true;
                }
            }
        }
        changed
    }

    /// Names are reserved across all keys of the scene, including hidden layers.
    /// Repeated instances of the same layer-local curve ID are not duplicates.
    pub fn unique_curve_names(&mut self) -> bool {
        let mut reserved = BTreeMap::new();
        for (li, layer) in self.layers.iter().enumerate() {
            for key in layer.keys.values() {
                for curve in &key.curves {
                    reserved.entry(curve.name.clone()).or_insert((li, curve.id));
                }
            }
        }
        let mut replacements = BTreeMap::new();
        let mut changed = false;
        for (li, layer) in self.layers.iter_mut().enumerate() {
            for key in layer.keys.values_mut() {
                for curve in &mut key.curves {
                    let name = curve.name.clone();
                    let owner = (li, curve.id);
                    if reserved.get(&name) == Some(&owner) { continue; }
                    let replacement = replacements.entry((owner, name.clone())).or_insert_with(|| {
                        let mut n = 2u64;
                        loop {
                            let candidate = format!("{name}_{n}");
                            if !reserved.contains_key(&candidate) {
                                reserved.insert(candidate.clone(), owner);
                                break candidate;
                            }
                            n += 1;
                        }
                    });
                    curve.name = replacement.clone();
                    changed = true;
                }
            }
        }
        changed
    }

    /// Connected ownership groups, with at most one geometry owner per rig.
    pub fn layer_groups(&self)->Vec<Vec<usize>> {
        let mut roots:Vec<usize>=(0..self.layers.len()).collect();
        for (i,l) in self.layers.iter().enumerate() {
            if !l.geometry {continue}
            if let Some(j)=self.assigned_track(i) {
                let (a,b)=(roots[i],roots[j]);
                for r in &mut roots {if *r==b {*r=a;}}
            }
        }
        let mut groups:Vec<Vec<usize>>=Vec::new();
        for i in 0..roots.len() {
            if let Some(g)=groups.iter_mut().find(|g|roots[g[0]]==roots[i]) {g.push(i);}else{groups.push(vec![i]);}
        }
        for g in &mut groups {g.sort_by_key(|&i|!self.layers[i].geometry);}
        groups
    }
    /// Apply a complete permutation and preserve every layer-index reference.
    pub fn reorder_layers(&mut self,order:&[usize])->Vec<usize> {
        let mut remap=vec![0;order.len()];
        for (new,&old) in order.iter().enumerate(){remap[old]=new;}
        let mut old:Vec<_>=std::mem::take(&mut self.layers).into_iter().map(Some).collect();
        self.layers=order.iter().map(|&i|old[i].take().unwrap()).collect();
        for l in &mut self.layers {
            for c in l.controls.values_mut(){c.pins.retain(|_,p|if let Some(&n)=remap.get(p.layer){p.layer=n;true}else{false});}
            if let Some(i)=&mut l.bone_track {if let Some(&n)=remap.get(*i){*i=n;}}
            if let Some(s)=&mut l.sdf {for m in &mut s.members {if let Some(&n)=remap.get(m.layer){m.layer=n;}}}
            for c in l.keys.values_mut().flat_map(|k|&mut k.curves) {
                if let Some(b)=&mut c.bind {if let Some(&n)=remap.get(b.layer){b.layer=n;}}
            }
        }
        remap
    }
    pub fn assigned_track(&self,host:usize)->Option<usize>{
        let layer=self.layers.get(host)?;
        if !layer.geometry {return Some(host)}
        if let Some(i)=layer.bone_track.filter(|&i|self.layers.get(i).is_some_and(|l|!l.geometry)){return Some(i)}
        // Legacy scenes only stored curve bindings. Reuse an unambiguous existing rig.
        let mut refs=layer.keys.values().flat_map(|k|&k.curves).filter_map(|c|c.bind.as_ref().map(|b|b.layer))
            .filter(|&i|self.layers.get(i).is_some_and(|l|!l.geometry));
        let i=refs.next()?;
        refs.all(|j|j==i).then_some(i)
    }
    /// Reject ambiguous ownership rather than silently discarding existing weights.
    pub fn exclusive_tracks(&self)->bool {
        let mut owners=HashSet::new();
        self.layers.iter().enumerate().all(|(i,l)| {
            if !l.geometry {return true;}
            let track=self.assigned_track(i);
            l.bone_track.is_none_or(|j|Some(j)==track)
                && track.is_none_or(|j|owners.insert(j))
                && l.keys.values().flat_map(|k|&k.curves).all(|c|c.bind.as_ref().is_none_or(|b|Some(b.layer)==track))
        })
    }
    pub fn ensure_track(&mut self,host:usize)->usize{
        if !self.layers[host].geometry {return host}
        if let Some(i)=self.assigned_track(host) {
            if self.layers[host].bone_track.is_none(){self.attach(host,i);}
            return i
        }
        let i=host+1;
        for l in &mut self.layers {
            if let Some(sdf)=&mut l.sdf {
                for m in &mut sdf.members {if m.layer>=i {m.layer+=1;}}
            }
            if let Some(index)=&mut l.bone_track && *index>=i {*index+=1;}
            for c in l.keys.values_mut().flat_map(|k|&mut k.curves){
                if let Some(b)=&mut c.bind && b.layer>=i {b.layer+=1;}
            }
        }
        let mut track=Layer::new(false);
        track.name=format!("Bones · {}",self.layers[host].name);
        self.layers.insert(i,track);
        self.attach(host,i);
        i
    }
    fn attach(&mut self,host:usize,i:usize){
        let l=&mut self.layers[host];
        l.bone_track=Some(i);
        for c in l.keys.values_mut().flat_map(|k|&mut k.curves){
            c.bind.get_or_insert_with(||curves::Bind{layer:i,..Default::default()});
        }
    }

    pub fn new(n:usize)->Self {Self{name:format!("Scene {n}"),frames:120,layers:vec![Layer::new(true)]}}
}
impl Document {
    pub fn valid(&self)->bool {
        self.version==1 && (1..=240).contains(&self.fps) && (1..=32768).contains(&self.width)
        && (1..=32768).contains(&self.height) && !self.scenes.is_empty() && self.scenes.iter().all(|s|{
            (1..=100000).contains(&s.frames) && s.exclusive_tracks() && !s.layers.is_empty() && s.layers.iter().all(|l|{
                l.sdf.as_ref().is_none_or(|field| {
                    let mut refs=HashSet::new();
                    l.geometry && l.bone_track.is_none() && l.keys.values().all(|k|k.curves.is_empty())
                    && field.members.len()<=sdf::MAX_COMPONENTS && (0.01..=1e6).contains(&field.radius)
                    && (0.01..=16.).contains(&field.threshold) && (32..=256).contains(&field.detail)
                    && field.members.iter().all(|m|refs.insert((m.layer,m.curve)) && (-16.0..=16.).contains(&m.weight)
                        && s.layers.get(m.layer).is_some_and(|v|v.geometry && v.sdf.is_none()))
                }) && l.keys.first_key_value().map(|v|*v.0)==Some(1) && l.controls.first_key_value().map(|v|*v.0)==Some(1)
                && l.keys.keys().chain(l.controls.keys()).all(|&f|f<=s.frames)
                && l.controls.values().all(|c|{
                    let mut seen=HashSet::new();
                    c.items.iter().all(|e|seen.insert(e.joint) && e.pos.is_finite() && e.scale>0. && (0.0..=1.).contains(&e.strength))
                }) && l.keys.values().all(|k|{
                    let mut ids=HashSet::new();
                    let mut visited=HashSet::new();
                    k.rig.bones.iter().all(|b|{
                        visited.insert(b.parent);
                        b.id>0 && b.parent>0 && b.child>0 && b.id.max(b.parent).max(b.child)<u64::MAX/2
                        && ids.insert(b.id) && visited.insert(b.child) && b.head.is_finite() && b.tail.is_finite()
                        && b.head.distance(b.tail)>=0.01 && [b.limits,b.slide_x,b.slide_y].into_iter().flatten().all(|a|a.min<=a.max)
                    })
                })
            })
        })
    }
}

fn span<T>(map:&BTreeMap<u32,T>,f:u32)->(&T,Option<(&T,f32)>) {
    let (&start,a)=map.range(..=f).next_back().expect("first key");
    let next=map.range(f+1..).next().filter(|_|start<f).map(|(&end,b)|(b,(f-start) as f32/(end-start) as f32));
    (a,next)
}
// Negative interpolation factors are measured backwards from the final key.
fn channel_t(t:f32,post:bool,base:Option<motion::MotionCurve>,channels:&BTreeMap<String,motion::MotionCurve>,id:u64,name:&str)->f32 {
    if base.is_none(){return if post{0.}else{t};}
    let curve=channels.get(&format!("{id}/{name}")).copied().or(base);
    if post {return t*channels.get(&format!("{id}/{name}")).map_or(0.,|m|m.end_slope());}
    curve.map_or(t,|m|m.sample(t))
}
fn post_span<T>(map:&BTreeMap<u32,T>,f:u32)->Option<(&T,f32)> {
    let (&end,_)=map.last_key_value()?;
    if f<=end{return None;}
    let (&start,previous)=map.range(..end).next_back()?;
    Some((previous,-((f-end) as f32)/(end-start) as f32))
}
fn mix(a:f32,b:f32,t:f32)->f32 {a+(b-a)*t}
fn tint(a:[u8;3],b:[u8;3],t:f32)->[u8;3] {std::array::from_fn(|i|mix(a[i] as f32,b[i] as f32,t).round() as u8)}
impl Layer {
    pub fn renders(&self)->bool {self.renderable.unwrap_or(self.geometry)}
    pub fn new(geometry:bool)->Self {
        Self{children_collapsed:false,header_color:None,fx_header_color:None,sdf:None,bone_track:None,delta_mush:true,name:if geometry{"Geometry"}else{"Bones"}.into(),geometry,visible:true,locked:false,fx_locked:false,renderable:Some(geometry),fx_renderable:false,gate:5.,muted_bone_springs:Default::default(),gravity:Default::default(),
            scalar_channels:BTreeMap::new(),keys:BTreeMap::from([(1,Key::default())]),controls:BTreeMap::from([(1,Controls::default())])}
    }
    pub fn next_id(&self)->u64 {
        self.keys.values().flat_map(|k|k.rig.bones.iter().map(|b|b.id.max(b.child).max(b.parent)))
            .chain(self.controls.values().flat_map(|c|c.items.iter().map(|e|e.joint))).chain(self.muted_bone_springs.iter().copied()).max().unwrap_or(0)+1
    }
    pub fn edit_frame(&self,f:u32,rest:bool)->u32 {
        if rest && !self.geometry {self.keys.range(..=f).next_back().map(|(&n,_)|n).unwrap_or(f)}else{f}
    }
    pub fn key(&self,f:u32)->Key {
        let (a,next)=span(&self.keys,f);
        let mut out=a.clone();
        let post=post_span(&self.keys,f).filter(|(k,_)|k.tween);
        let next=if a.tween {next}else{None}.or(post);
        if let Some((b,t))=next && a.rig.bones.iter().map(|v|(v.id,v.parent,v.child)).eq(b.rig.bones.iter().map(|v|(v.id,v.parent,v.child))) {
            let source=if post.is_some(){b}else{a};
            let ct=|id,name|channel_t(t,post.is_some(),source.motion,&source.motion_channels,id,name);
            for c in &mut out.curves {if let Some(other)=b.curves.iter().find(|v|v.id==c.id){c.tween(other,ct(c.id,"Geometry"));}}
            out.pose=a.pose.allowed(&a.rig);
            for (j,k) in out.pose.0.iter_mut().zip(b.pose.allowed(&b.rig).0) {
                j.preferred=mix(j.preferred,k.preferred,ct(j.bone,"preferred"));
                j.angle=mix(j.angle,k.angle,ct(j.bone,"angle"));j.turn=mix(j.turn,k.turn,ct(j.bone,"turn"));j.root_turn=mix(j.root_turn,k.root_turn,ct(j.bone,"root_turn"));
                j.x=mix(j.x,k.x,ct(j.bone,"x"));j.y=mix(j.y,k.y,ct(j.bone,"y"));
            }
            for (id,p) in &mut out.rig.pushups {if let Some(q)=b.rig.pushups.get(id){let mut q=*q;q.constrain();p.constrain();p.along=mix(p.along,q.along,ct(*id,"along"));p.normal=mix(p.normal,q.normal,ct(*id,"normal"));p.scale=mix(p.scale,q.scale,ct(*id,"scale"));p.constrain();}}
            for (v,w) in out.rig.bones.iter_mut().zip(&b.rig.bones) {v.color=tint(v.color,w.color,ct(v.id,"Color"));}
        }
        if !self.scalar_channels.is_empty() {
            for c in &mut out.curves {let id=c.id;c.visit_channels(|name,value|{if let Some(v)=self.scalar_sample("curve",id,name,f){*value=v;}});}
            out.pose=out.pose.allowed(&out.rig);
            for j in &mut out.pose.0 {
                if let Some(v)=self.scalar_sample("bone",j.bone,"preferred_enabled",f){j.preferred_enabled=v>=0.5;}
                for (name,value) in [("preferred",&mut j.preferred),("angle",&mut j.angle),("turn",&mut j.turn),("root_turn",&mut j.root_turn),("x",&mut j.x),("y",&mut j.y)] {
                    if let Some(v)=self.scalar_sample("bone",j.bone,name,f){*value=v;}
                }
            }
            for (id,p) in &mut out.rig.pushups {
                let previous=p.muscle.map(|m|m.anchors);
                let mut animated=false;
                p.visit_channels(|name,value|{if let Some(v)=self.scalar_sample("pushup",*id,name,f){*value=v;animated=true;}});
                if animated {p.constrain_animated();}
                if let (Some(m),Some(old))=(&mut p.muscle,previous){for (a,b) in m.anchors.iter_mut().zip(old){if !out.rig.bones.iter().any(|bone|bone.id==a.bone){a.bone=b.bone;}}}

            }
            for link in &mut out.rig.angle_links {
                let prefix=link.channel_prefix();
                if let Some(v)=self.scalar_channels.get(&format!("{prefix}/enabled")).and_then(|c|c.sample(f)){link.enabled=v>=0.5;}
                for (name,value) in [("rest_angle",&mut link.rest_angle),("stiffness",&mut link.stiffness)] {
                    if let Some(v)=self.scalar_channels.get(&format!("{prefix}/{name}")).and_then(|c|c.sample(f)).filter(|v|v.is_finite()) {
                        *value=if name=="stiffness"{v.clamp(0.,1.)}else{v};
                    }
                }
            }
        }
        out
    }
    fn scalar_sample(&self,kind:&str,id:u64,name:&str,f:u32)->Option<f32>{
        self.scalar_channels.get(&format!("{kind}/{id}/{name}"))?.sample(f).filter(|v|v.is_finite())
    }
    pub fn fx(&self,f:u32)->Controls {
        let (a,next)=span(&self.controls,f);
        let mut out=a.clone();
        out.reset_history=self.controls.get(&f).is_some_and(|c|c.reset_history);
        let post=post_span(&self.controls,f).filter(|(k,_)|k.tween);
        let next=if a.tween {next}else{None}.or(post);
        if let Some((b,t))=next {
            let source=if post.is_some(){b}else{a};
            let ct=|id,name|channel_t(t,post.is_some(),source.motion,&source.motion_channels,id,name);
            for v in &mut out.items {
                if let Some(w)=b.items.iter().find(|w|w.joint==v.joint) {
                    v.pos=Vec2::new(mix(v.pos.x,w.pos.x,ct(v.joint,"X")),mix(v.pos.y,w.pos.y,ct(v.joint,"Y")));v.scale=mix(v.scale,w.scale,ct(v.joint,"scale"));
                    v.rotation=mix(v.rotation,w.rotation,ct(v.joint,"rotation"));v.strength=mix(v.strength,w.strength,ct(v.joint,"strength"));
                    v.color=tint(v.color,w.color,ct(v.joint,"Color"));
                }
            }
        }
        for e in &mut out.items {
            if let Some(v)=self.scalar_sample("effector",e.joint,"orient",f){e.orient=v>=0.5;}
            for (name,value) in [("X",&mut e.pos.x),("Y",&mut e.pos.y),("scale",&mut e.scale),("rotation",&mut e.rotation),("strength",&mut e.strength)] {
                if let Some(v)=self.scalar_sample("effector",e.joint,name,f){*value=v;}
            }
            e.scale=e.scale.max(0.0001);e.strength=e.strength.clamp(0.,1.);
        }
        out
    }
}

// One cache per layer. Editors invalidate it on authored changes.
// A seek backwards replays the forward trajectory, never integrates backwards.
#[derive(Default)]
pub struct Playback {
    frame:u32,rig:Armature,display_rig:Armature,motion:pushup::Motion,pose:Pose,ik_pose:Pose,base:Pose,targets:Vec<stable_ik::Target>,state:stable_ik::Dynamics,joint_dynamics:stable_ik::JointDynamics,
}
impl Playback {
    // Only the first frame lacks a preceding timeline sample.
    pub fn resolved_rotation(&self,joint:u64)->Option<f32>{self.rig.joint_effectors.iter().find(|e|e.joint==joint).map(|e|e.rotation)}
    pub fn resolved_position(&self,joint:u64)->Option<Vec2>{self.rig.joint_effectors.iter().find(|e|e.joint==joint).map(|e|e.pos)}
    pub fn anchor_first(&self,l:&Layer,fx:&mut Controls) {
        if self.frame!=1 || self.pose.0.len()!=self.rig.bones.len() {return}
        fx.ik_start=Some(IkStart{key:l.key(1),angles:self.pose.0.iter().map(|j|j.angle).collect(),
            targets:self.targets.clone(),gate:l.gate});
    }

    pub fn sample(&mut self,l:&Layer,f:u32)->(&Armature,&Pose) {self.sample_at_fps(l,f,24)}
    pub fn sample_at_fps(&mut self,l:&Layer,f:u32,fps:u32)->(&Armature,&Pose) {self.sample_resolved(l,f,fps,&BTreeMap::new())}
    pub fn sample_resolved(&mut self,l:&Layer,f:u32,fps:u32,positions:&BTreeMap<u64,(Vec2,f32)>)->(&Armature,&Pose) {
        if self.frame>f {*self=Self::default();}
        while self.frame<f {
            self.frame+=1;
            let Key{mut rig,pose:base,mut bone_springs,..}=l.key(self.frame);
            if !l.muted_bone_springs.is_empty() {
                bone_springs.retain(|id,_|!l.muted_bone_springs.contains(id));
            }
            let mut controls=l.fx(self.frame);
            for e in &mut controls.items {if let Some(&(pos,turn))=positions.get(&e.joint){e.pos=pos;e.rotation+=turn;}}
            let mut targets:Vec<_>=controls.items.iter().filter(|v|v.strength>0. && rig.point(v.joint).is_some())
                .map(|v|(v.joint,v.pos,v.strength,v.orient.then_some(v.rotation))).collect();
            targets.sort_by_key(|v|rig.bone_into(v.0).map_or(0,|b|rig.chain(b.id).len()));
            let continuous=self.frame>1 && !controls.reset_history && self.rig.bones.iter().map(|b|(b.id,b.parent,b.child,b.head,b.tail))
                .eq(rig.bones.iter().map(|b|(b.id,b.parent,b.child,b.head,b.tail)))
                && self.targets.iter().map(|v|v.0).eq(targets.iter().map(|v|v.0));
            let dynamic=continuous && self.base==base;
            if !dynamic {self.state=Default::default();}
            if !continuous {self.joint_dynamics=Default::default();}
            if controls.reset_history {self.targets.clear();}
            if self.frame==1 && let Some(anchor)=controls.ik_start.as_ref()
                && anchor.gate==l.gate && anchor.key.rig==rig && anchor.key.pose==base
                && anchor.angles.len()==rig.bones.len() && anchor.targets.len()==targets.len()
                && anchor.targets.iter().zip(&targets).all(|(a,b)|a.0==b.0 && a.2==b.2 && a.3==b.3 && a.1.is_finite())
                && anchor.angles.iter().all(|a|a.is_finite()) {
                let mut seed=rig.constrained_pose(&base).allowed(&rig);
                for (j,&angle) in seed.0.iter_mut().zip(&anchor.angles) {j.angle=angle;}
                stable_ik::restore_carriers(&rig,&mut seed,&anchor.targets);
                self.ik_pose=seed;
                self.targets.clone_from(&anchor.targets);
            }
            let seeded=continuous || (self.frame==1 && !self.targets.is_empty());
            rig.joint_effectors=controls.items;
            self.ik_pose=stable_ik::solve_sample(&rig,&base,seeded.then_some(&self.ik_pose),
                seeded.then_some(&self.targets[..]),&targets,l.gate,Vec2::ZERO,false,dynamic.then_some(&mut self.state));
            self.pose=self.ik_pose.clone();
            if bone_springs.is_empty() {
                self.joint_dynamics.apply(&rig,&mut self.pose,l.gravity,fps as f32);
            }else{
                self.joint_dynamics.apply_axial(&rig,&mut self.pose,l.gravity,fps as f32,&bone_springs);
            }
            self.display_rig=rig.clone();
            if !self.rig.bones.iter().map(|b|(b.id,b.parent,b.child,b.head,b.tail)).eq(rig.bones.iter().map(|b|(b.id,b.parent,b.child,b.head,b.tail))) {self.motion=Default::default();}
            let world=stable_ik::segments(&rig,&self.pose);
            self.motion.apply(&mut self.display_rig,&world,fps as f32);
            self.targets=targets;self.rig=rig;self.base=base;
        }
        (&self.display_rig,&self.pose)
    }
}





impl Key {
    pub fn channel_values(&self)->BTreeMap<String,f32> {
        let mut values=BTreeMap::new();
        for mut c in self.curves.clone(){let id=c.id;c.visit_channels(|name,v|{values.insert(format!("curve/{id}/{name}"),*v);});}
        for j in self.pose.allowed(&self.rig).0 {for (name,v) in [("preferred",j.preferred),("preferred_enabled",j.preferred_enabled as u8 as f32),("angle",j.angle),("turn",j.turn),("root_turn",j.root_turn),("x",j.x),("y",j.y)] {values.insert(format!("bone/{}/{name}",j.bone),v);}}
        for (&id,p) in &self.rig.pushups {let mut p=*p;p.visit_channels(|name,v|{values.insert(format!("pushup/{id}/{name}"),*v);});}
        for link in &self.rig.angle_links {let prefix=link.channel_prefix();for (name,v) in [("rest_angle",link.rest_angle),("stiffness",link.stiffness),("enabled",link.enabled as u8 as f32)] {values.insert(format!("{prefix}/{name}"),v);}}
        values
    }
}
impl Controls {
    pub fn channel_values(&self)->BTreeMap<String,f32> {
        let mut values=BTreeMap::new();for e in &self.items {for (name,v) in [("X",e.pos.x),("Y",e.pos.y),("scale",e.scale),("rotation",e.rotation),("strength",e.strength),("orient",e.orient as u8 as f32)] {values.insert(format!("effector/{}/{name}",e.joint),v);}}values
    }
}
pub fn enum_channel(name:&str)->bool {name.ends_with("/anchor_a_bone") || name.ends_with("/anchor_b_bone")}
pub fn discrete_channel(name:&str)->bool {enum_channel(name) || name.ends_with("enabled") || name.ends_with("/orient")}
impl Layer {
    pub fn capture_channel_edits(&mut self,old:&Layer,f:u32) {
        for fx in [false,true] {
            let changed=if fx {self.controls.get(&f)!=old.controls.get(&f)}else{self.keys.get(&f)!=old.keys.get(&f)};
            if !changed {continue}
            let authored=if fx {self.controls.get(&f).map(Controls::channel_values)}else{self.keys.get(&f).map(Key::channel_values)};
            let Some(authored)=authored else{continue};
            let previous=if fx {old.fx(f).channel_values()}else{old.key(f).channel_values()};
            for (name,value) in authored {
                let Some(&prior)=previous.get(&name) else{continue};
                if value==prior || !value.is_finite(){continue}
                let discrete=discrete_channel(&name);
                let curve=self.scalar_channels.entry(name.clone()).or_insert_with(||{
                    let mut c=motion::ScalarCurve::default();c.discrete=discrete;
                    let frames:Vec<u32>=if fx {old.controls.keys().copied().collect()}else{old.keys.keys().copied().collect()};
                    for frame in frames {let vals=if fx {old.fx(frame).channel_values()}else{old.key(frame).channel_values()};if let Some(&v)=vals.get(&name){let mut k=motion::ScalarKey::new(v);k.interpolation=motion::Interpolation::Hold;c.keys.insert(frame,k);}}
                    if !discrete {
                        let parts:Vec<_>=name.split('/').collect();
                        let legacy_name=if parts[0]=="curve" {"Geometry"}else{parts.last().copied().unwrap_or("")};
                        let legacy_id=parts.get(1).copied().unwrap_or("");
                        let legacy_address=format!("{legacy_id}/{legacy_name}");
                        let frames:Vec<_>=c.keys.keys().copied().collect();
                        // A span with no explicit closing frame can still animate.
                        if let Some(&last)=frames.last() {
                            let tween=if fx {old.controls[&last].tween}else{old.keys[&last].tween};
                            if tween && last<f {c.keys.get_mut(&last).unwrap().interpolation=motion::Interpolation::Linear;}
                        }
                        for pair in frames.windows(2) {
                            let (a,b)=(pair[0],pair[1]);
                            let (tween,base,specific)=if fx {let k=&old.controls[&a];(k.tween,k.motion,k.motion_channels.get(&legacy_address).copied())}else{let k=&old.keys[&a];(k.tween,k.motion,k.motion_channels.get(&legacy_address).copied())};
                            let supported=fx || parts[0]=="bone" || parts[0]=="curve" || (parts[0]=="pushup" && matches!(legacy_name,"along"|"normal"|"scale"));
                            if !tween || !supported {continue}
                            let dt=(b-a) as f32;let dv=c.keys[&b].value-c.keys[&a].value;
                            if let Some(m)=specific.or(base) {let [x1,y1,x2,y2]=m.0;let k=c.keys.get_mut(&a).unwrap();k.interpolation=motion::Interpolation::Bezier;k.outgoing=[dt*x1,dv*y1];c.keys.get_mut(&b).unwrap().incoming=[dt*(x2-1.),dv*(y2-1.)];}
                            else {c.keys.get_mut(&a).unwrap().interpolation=motion::Interpolation::Linear;}
                        }
                    }
                    c
                });
                curve.discrete=discrete;
                let k=curve.keys.entry(f).or_insert_with(||{let mut k=motion::ScalarKey::new(value);k.interpolation=motion::Interpolation::Bezier;k});k.value=value;
                if discrete {k.interpolation=motion::Interpolation::Hold;curve.post=motion::PostExtrapolation::Hold;}
            }
        }
    }
}

impl Layer {
    // Stage and inspector edit evaluated copies. Only Timeline owns frame boundaries.
    pub fn finish_user_edit(&mut self, old:&Layer, f:u32, rest:bool) {
        if self.geometry!=old.geometry {return}
        let key_changed=self.keys.get(&f)!=old.keys.get(&f);
        let fx_changed=self.controls.get(&f)!=old.controls.get(&f);
        if !key_changed && !fx_changed {return}
        if !rest {self.capture_channel_edits(old,f);}
        if key_changed && !old.keys.contains_key(&f)
            && let Some((&start,base))=old.keys.range(..f).next_back()
            && let Some(mut edit)=self.keys.remove(&f) {
            let sample=old.key(f);
            if !rest {
                // Keep the unsampled span values for existing animated properties.
                let raw=base.channel_values();
                let restore=|name:String,v:&mut f32|{if let Some(&x)=raw.get(&name){*v=x;}};
                for c in &mut edit.curves {
                    let id=c.id;
                    c.visit_channels(|name,v|restore(format!("curve/{id}/{name}"),v));
                }
                if edit.rig.bones.iter().map(|b|b.id).eq(base.rig.bones.iter().map(|b|b.id)){
                    edit.pose=base.pose.clone();
                }
                for (id,p) in &mut edit.rig.pushups {
                    p.visit_channels(|name,v|restore(format!("pushup/{id}/{name}"),v));
                }
                for link in &mut edit.rig.angle_links {
                    let prefix=link.channel_prefix();
                    restore(format!("{prefix}/rest_angle"),&mut link.rest_angle);
                    restore(format!("{prefix}/stiffness"),&mut link.stiffness);
                    if let Some(&x)=raw.get(&format!("{prefix}/enabled")){link.enabled=x>=0.5;}
                }
            }
            for b in &mut edit.rig.bones {
                if sample.rig.bones.iter().any(|v|v.id==b.id && v.color==b.color)
                    && let Some(v)=base.rig.bones.iter().find(|v|v.id==b.id){b.color=v.color;}
            }
            self.keys.insert(start,edit);
        }
        if fx_changed && !old.controls.contains_key(&f)
            && let Some((&start,base))=old.controls.range(..f).next_back()
            && let Some(mut edit)=self.controls.remove(&f) {
            let sample=old.fx(f);
            for e in &mut edit.items {
                if let Some(b)=base.items.iter().find(|b|b.joint==e.joint){
                    if !rest {
                        e.pos=b.pos;e.scale=b.scale;e.rotation=b.rotation;e.strength=b.strength;e.orient=b.orient;
                    }
                    if sample.items.iter().any(|s|s.joint==e.joint && s.color==e.color){e.color=b.color;}
                }
            }
            edit.ik_start=base.ik_start.clone();
            edit.reset_history|=base.reset_history;
            self.controls.insert(start,edit);
        }
    }
}
