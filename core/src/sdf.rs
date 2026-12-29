//! Persistent layer-local links. Only the resolved geometry goes into CN's transient ID space.
use super::{Layer,curves::{Curve,NurbsPath}};
use serde::{Deserialize,Serialize};
use craft_nurbs::{NodeId,geom::{Affine,PathData},color::{Color,Paint},pathops,
    sdf_meta::{self as meta,Component,Composition,Source},prepare::PreparedMeta,raster::Request};
pub use craft_nurbs::raster::Raster;
pub use craft_nurbs::sdf_meta::MAX_COMPONENTS;

#[derive(Clone,PartialEq,Serialize,Deserialize)]
pub struct Member {
    pub layer:usize, pub curve:u64, pub enabled:bool, pub weight:f64, pub fill:Option<[u8;3]>
}
impl Member {
    pub fn new(layer:usize,curve:u64)->Self {
        Self{layer,curve,enabled:true,weight:1.,fill:None}
    }
}
#[derive(Clone,PartialEq,Serialize,Deserialize)]
pub struct Sdf {
    pub members:Vec<Member>, pub radius:f64, pub threshold:f64, pub detail:u16
}
impl Sdf {
    pub fn new(members:Vec<Member>)->Self {Self{members,radius:32.,threshold:0.5,detail:96}}
    pub fn contains(&self,i:usize,id:u64)->bool {
        self.members.iter().any(|m|m.layer==i && m.curve==id)
    }
    pub fn remove_layer(&mut self,index:usize) {
        self.members.retain(|m|m.layer!=index);
        for m in &mut self.members {if m.layer>index {m.layer-=1;}}
    }
}

#[derive(PartialEq)]
struct Input { path:NurbsPath, width:f32, fill:[u8;3], opacity:f32, weight:f64 }
#[derive(PartialEq)]
pub struct Resolved { inputs:Vec<Input>, radius:f64, threshold:f64, detail:u16 }
pub enum Item<'a> { Curve(usize,&'a Curve,&'a NurbsPath,bool), Field(usize,Resolved) }
pub fn items<'a>(layers:&[Layer],paths:&'a [(usize,Curve,NurbsPath)],export:bool)->Vec<Item<'a>> {
    let mut out=Vec::new();
    // Timeline top is foreground; retain curve order inside each layer.
    for (i,l) in layers.iter().enumerate().rev() {
        let start=paths.partition_point(|p|p.0<i);
        let end=paths.partition_point(|p|p.0<=i);
        for (_,c,path) in &paths[start..end] {
            let owned=layers.iter().filter(|l|if export {l.renders()} else {l.visible})
                .filter_map(|l|l.sdf.as_ref()).any(|s|s.members.iter().any(|m|m.enabled && m.layer==i && m.curve==c.id));
            out.push(Item::Curve(i,c,path,owned));
        }
        let Some(s)=&l.sdf else {continue};
        if !(if export {l.renders()} else {l.visible}) {continue}
        let inputs=s.members.iter().filter(|m|m.enabled && m.weight!=0.).filter_map(|m|{
            let (_,c,path)=paths.iter().find(|(j,c,_)|*j==m.layer && c.id==m.curve)?;
            if !path.is_periodic() && c.width<=0. {return None}
            Some(Input{path:path.clone(),width:c.width,fill:m.fill.or(c.fill).unwrap_or(c.stroke),
                opacity:c.opacity,weight:m.weight})
        }).collect();
        out.push(Item::Field(i,Resolved{inputs,radius:s.radius,threshold:s.threshold,detail:s.detail}));
    }
    out
}

impl Resolved {
    // Bounds are pixel coordinates relative to the stage origin. Tile below CN's 4 MP limit.
    pub fn draw(&self,scale:f32,clip:[i32;4],mut emit:impl FnMut(i32,i32,Raster))->Result<(),String>{
        if !self.inputs.iter().any(|v|v.weight>0.) {return Ok(())}
        let spec=Composition{
            method:meta::Method::Pixar,frame:Affine::IDENTITY,stroke:(),
            output:NodeId(65),outline:NodeId(66),sources:NodeId(67),problem:None,
            radius:self.radius,threshold:self.threshold,detail:self.detail,
            components:self.inputs.iter().enumerate().map(|(i,v)|Component{
                source:NodeId(i as u64+1),weight:v.weight,enabled:true
            }).collect()
        };
        let rendered=meta::render(&spec,|id|{
            let v=&self.inputs[id.0 as usize-1];
            let mut bez=v.path.to_bezpath(0.025).map_err(|e|e.to_string())?;
            let path=if v.path.is_periodic() {
                bez.close_path();
                PathData::from_bezpath(&bez)
            } else {
                pathops::outline_stroke(&PathData::from_bezpath(&bez),v.width as f64,
                    pathops::Cap::Round,pathops::Join::Round,4.)
            };
            let [r,g,b]=v.fill.map(|x|x as f32/255.);
            Ok(Some(Source{path,paint:Paint::solid(Color::rgb(r,g,b)),opacity:v.opacity,even_odd:false}))
        })?;
        let Some(rect)=rendered.outline.bounds() else {return Ok(())};
        let z=scale as f64;
        let left=clip[0].max(((rect.x0*z).floor()-2.) as i32);
        let top=clip[1].max(((rect.y0*z).floor()-2.) as i32);
        let right=clip[2].min(((rect.x1*z).ceil()+2.) as i32);
        let bottom=clip[3].min(((rect.y1*z).ceil()+2.) as i32);
        let prepared=PreparedMeta::new(&rendered,2);
        for y in (top..bottom).step_by(1024) {
            for x in (left..right).step_by(1024) {
                let image=prepared.rasterize(Request{view:Affine::scale(z),x,y,
                    width:(right-x).min(1024) as u32,height:(bottom-y).min(1024) as u32,threads:1})?;
                emit(x,y,image);
            }
        }
        Ok(())
    }
}
