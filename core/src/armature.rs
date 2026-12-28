//! LayerRig subset: the drawing, binding and symbol data are not solver inputs.
use crate::{ElementId,Vec2};
use serde::{Deserialize,Serialize};
use std::f32::consts::{PI,TAU};

pub type BoneId=u64;
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
pub struct Limits {pub min:f32,pub max:f32}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
pub struct Bone {
    pub id:BoneId, pub name:String, pub parent:ElementId, pub child:ElementId,
    pub head:Vec2, pub tail:Vec2, pub color:[u8;3],
    pub limits:Option<Limits>, pub slide_x:Option<Limits>, pub slide_y:Option<Limits>,
}
impl Bone {
    pub fn display_name(&self)->String {if self.name.trim().is_empty(){format!("Bone {}",self.id)}else{self.name.clone()}}
    pub fn allow(&self,a:f32)->f32 {
        if a.is_finite(){self.limits.map_or(a,|l|a.clamp(l.min,l.max))}else{0.}
    }
    pub fn allow_slide(&self,p:Vec2)->Vec2 {
        let axis=|x:f32,l:Option<Limits>|l.map_or(x,|r|x.clamp(r.min,r.max));
        Vec2::new(axis(p.x,self.slide_x),axis(p.y,self.slide_y))
    }
}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
pub struct Link {
    pub first:BoneId,pub second:BoneId,pub joint:ElementId,pub enabled:bool,
    pub rest_angle:f32,pub stiffness:f32,
}
impl Link {
    pub fn channel_prefix(&self)->String {format!("spring/{}/{}/{}",self.joint,self.first,self.second)}
}
#[derive(Clone,Debug,Default,PartialEq,Serialize,Deserialize)]
#[serde(default)]
pub struct JointStyle {pub name:String,pub color:Option<[u8;3]>,pub rest_rotation:f32,pub show_in_clip:bool}
#[derive(Clone,Debug,Default,PartialEq,Serialize,Deserialize)]
pub struct Armature {
    pub bones:Vec<Bone>,pub angle_links:Vec<Link>,
    #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")] pub joint_styles:std::collections::BTreeMap<u64,JointStyle>,
    #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")] pub pushups:std::collections::BTreeMap<u64,crate::pushup::Pushup>,
    #[serde(skip)] pub viper:std::collections::BTreeMap<u64,Vec<crate::pushup::viper::Section>>,
    #[serde(skip)] pub joint_effectors:Vec<crate::Effector>,
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Serialize,Deserialize)]
#[serde(default)]
pub struct JointAngle {
    pub bone:BoneId,pub angle:f32,pub turn:f32,pub root_turn:f32,pub x:f32,pub y:f32,
    #[serde(skip)] pub stable_resolved:bool,
}
impl JointAngle {
    pub fn new(bone:u64,angle:f32)->Self {Self{bone,angle,..Self::default()}}
    pub fn slide(&self)->Vec2 {Vec2::new(self.x,self.y)}
}
pub fn wrapped_angle(a:f32)->f32 {(a+PI).rem_euclid(TAU)-PI}
impl Armature {
    pub fn joint_name(&self,id:u64)->String {
        self.joint_styles.get(&id).filter(|s|!s.name.trim().is_empty()).map(|s|s.name.clone()).unwrap_or_else(||format!("Joint {id}"))
    }
    pub fn ensure_joint_name(&mut self,id:u64){
        let name=self.joint_name(id);
        self.joint_styles.entry(id).or_default().name=name;
    }
    pub fn branch(&self,joint:u64)->Vec<u64>{
        let mut ids=vec![joint];let mut i=0;
        while i<ids.len(){let j=ids[i];for b in &self.bones {if b.parent==j && !ids.contains(&b.child){ids.push(b.child);}}i+=1;}
        ids
    }
    pub fn rotate_rest_joint(&mut self,joint:u64,angle:f32){
        let Some(center)=self.point(joint) else{return};
        if !angle.is_finite(){return}
        let ids=self.branch(joint);let style=self.joint_styles.entry(joint).or_default();
        let delta=angle-style.rest_rotation;style.rest_rotation=angle;
        let (s,c)=delta.sin_cos();let rotate=|p:Vec2|{let v=p-center;center+Vec2::new(v.x*c-v.y*s,v.x*s+v.y*c)};
        for b in &mut self.bones {if ids.contains(&b.parent){b.head=rotate(b.head);b.tail=rotate(b.tail);}}
    }
    pub fn bone(&self,id:u64)->Option<&Bone>{self.bones.iter().find(|b|b.id==id)}
    pub fn bone_into(&self,id:u64)->Option<&Bone>{self.bones.iter().find(|b|b.child==id)}
    pub fn parent_bone(&self,b:&Bone)->Option<&Bone>{self.bone_into(b.parent)}
    pub fn point(&self,id:u64)->Option<Vec2>{
        self.bone_into(id).map(|b|b.tail).or_else(||self.bones.iter().find(|b|b.parent==id).map(|b|b.head))
    }
    pub fn move_joint(&mut self,id:u64,p:Vec2){
        if self.bones.iter().any(|b|(b.parent==id && b.tail.distance(p)<0.01)||(b.child==id && b.head.distance(p)<0.01)){return}
        for b in &mut self.bones {
            if b.parent==id {b.head=p;}
            if b.child==id {b.tail=p;}
        }
    }
    pub fn angle_link_geometry(&self, first: BoneId, second: BoneId) -> Option<(ElementId, BoneId, BoneId, f32)> {
        if first == second { return None; }
        let (a, b) = (self.bone(first)?, self.bone(second)?);

        let joint = if a.parent == b.parent { a.parent }
            else if a.child == b.parent { a.child }
            else if b.child == a.parent { b.child }
            else { return None };
        let dir = |bone: &Bone| {
            if bone.parent == joint { bone.tail - bone.head }
            else { bone.head - bone.tail }
        };
        let (u, v) = (dir(a), dir(b));
        if u.length() < 1e-4 || v.length() < 1e-4 { return None; }
        Some((joint, first, second, u.cross(v).atan2(u.dot(v))))
    }

    pub fn chain(&self, id: BoneId) -> Vec<&Bone> {
        let mut out = Vec::new();
        let mut cur = self.bone(id);
        while let Some(b) = cur {
            if out.len() >= self.bones.len() || out.iter().any(|o: &&Bone| o.id == b.id) {
                break;
            }
            out.push(b);
            cur = self.parent_bone(b);
        }
        out
    }


    pub fn constrained_pose(&self,pose:&Pose)->Pose {
        let mut result=pose.allowed(self);
        if pose.0.first().is_some_and(|j|j.stable_resolved) {return result}
        let has_springs=!self.angle_links.is_empty();
        if has_springs {
            let sweeps = 24u32;
            for _ in 0..sweeps {
                let mut largest_step = 0.0f32;
                for link in &self.angle_links {
                    if !link.enabled || link.stiffness <= 0.0 { continue; }
                    let Some((joint, first, second, rest)) = self.angle_link_geometry(link.first, link.second) else { continue };
                    if joint != link.joint { continue; }
                    let (Some(a), Some(b)) = (self.bone(first), self.bone(second)) else { continue };
                    let sibling = a.parent == joint && b.parent == joint;
                    let first_incoming = a.child == joint && b.parent == joint;
                    let second_incoming = b.child == joint && a.parent == joint;
                    if !sibling && !first_incoming && !second_incoming { continue; }
                    // Outward-facing world angles: for siblings, both local
                    // angles contribute. At a parent/child joint only the
                    // outgoing local bend changes the *relative* angle.
                    let relative = if sibling { result.angle(second) - result.angle(first) }
                        else if first_incoming { result.angle(second) }
                        else { -result.angle(first) };
                    // Subdivide stiffness across sweeps: independent links
                    // converge together without turning a soft spring into a
                    // rigid one merely because it is iterated 24 times.
                    let strength = 1.0 - (1.0 - link.stiffness.clamp(0.0, 1.0)).powf(1.0 / sweeps as f32);
                    let correction = wrapped_angle(link.rest_angle - rest - relative) * strength;
                    if !correction.is_finite() || correction.abs() <= 1e-6 { continue; }
                    let (da, db) = if sibling {
                        (-correction * 0.5, correction * 0.5)
                    } else if first_incoming {
                        (-correction * 0.5, correction)
                    } else {
                        (-correction, correction * 0.5)
                    };
                    if da != 0.0 {
                        let before = result.angle(first);
                        let next = a.allow(before + da);
                        result.set(first, next);
                        largest_step = largest_step.max((next - before).abs());
                    }
                    if db != 0.0 {
                        let before = result.angle(second);
                        let next = b.allow(before + db);
                        result.set(second, next);
                        largest_step = largest_step.max((next - before).abs());
                    }
                }
                if largest_step < 1e-5 { break; }
            }
        }
        result
    }
}
/// A pose: joint angles by bone. A bone it doesn't list is as drawn (angle 0).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Pose(pub Vec<JointAngle>);

impl Pose {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The angle of bone `b` (0 when the pose doesn't list it).
    pub fn angle(&self, b: BoneId) -> f32 {
        self.0.iter().find(|j| j.bone == b).map_or(0.0, |j| j.angle)
    }

    pub fn set(&mut self, b: BoneId, angle: f32) {
        match self.0.iter_mut().find(|j| j.bone == b) {
            Some(j) => j.angle = angle,
            None => self.0.push(JointAngle::new(b, angle)),
        }
    }

    /// How far bone `b`'s joint slides (0 when the pose doesn't list it).
    pub fn slide(&self, b: BoneId) -> Vec2 {
        self.0.iter().find(|j| j.bone == b).map_or(Vec2::ZERO, JointAngle::slide)
    }

    /// Rotation channel of a topological LayerRig joint, independent of each bone's angle.
    /// The incoming bone carries the channel, except at roots, where the first
    /// outgoing bone is its stable carrier. The same channel rotates all branches.
    pub fn joint_rotation(&self, arm: &Armature, joint: ElementId) -> f32 {
        let incoming = arm.bone_into(joint);
        let driver = incoming.or_else(|| arm.bones.iter().find(|b| b.parent == joint));
        driver.map_or(0.0, |b| self.0.iter().find(|v| v.bone == b.id)
            .map_or(0.0, |v| if incoming.is_some() { v.turn } else { v.root_turn }))
    }

    pub fn set_joint_rotation(&mut self, arm: &Armature, joint: ElementId, angle: f32) -> bool {
        let incoming = arm.bone_into(joint);
        let driver = incoming.or_else(|| arm.bones.iter().find(|b| b.parent == joint));
        let Some(driver) = driver else { return false; };
        let value = if angle.is_finite() { angle } else { 0.0 };
        match self.0.iter_mut().find(|v| v.bone == driver.id) {
            Some(v) => { if incoming.is_some() { v.turn = value; } else { v.root_turn = value; } },
            None => {
                let mut v = JointAngle::new(driver.id, 0.0);
                if incoming.is_some() { v.turn = value; } else { v.root_turn = value; }
                self.0.push(v);
            }
        }
        true
    }

    pub fn set_slide(&mut self, b: BoneId, v: Vec2) {
        match self.0.iter_mut().find(|j| j.bone == b) {
            Some(j) => (j.x, j.y) = (v.x, v.y),
            None => { let mut j = JointAngle::new(b, 0.0); j.x = v.x; j.y = v.y; self.0.push(j); },
        }
    }


    pub fn allowed(&self,arm:&Armature)->Pose {
        Pose(arm.bones.iter().map(|b|{
            let mut j=self.0.iter().find(|j|j.bone==b.id).copied().unwrap_or(JointAngle::new(b.id,0.));
            j.angle=b.allow(j.angle);
            let slide=if arm.bone_into(b.parent).is_none(){
                let first=arm.bones.iter().find(|v|v.parent==b.parent).unwrap_or(b);
                first.allow_slide(self.slide(first.id))
            }else{Vec2::ZERO};
            j.x=slide.x;j.y=slide.y;
            j.stable_resolved=false;
            j
        }).collect())
    }
}
pub struct Solved {pub pose:Pose,pub error:f32,pub chain:usize}
