//! Shared CN coverage renderer for Stage and offline export.
use crate::{StrokeCap,curves::{Curve,NurbsPath}};
use craft_nurbs::{color::{Color,Paint},geom::{Affine,Shape},model::{Appearance,LineCap,LineJoin,StrokeStyle},prepare::{PreparedCurve,PreparedStroke},raster::{Raster,Request}};

pub fn draw(c:&Curve,path:&NurbsPath,cap:StrokeCap,scale:f32,clip:[i32;4],mut emit:impl FnMut(i32,i32,Raster))->Result<(),String>{
    if !scale.is_finite() || scale<=0. || c.opacity<=0. {return Ok(())}
    let paint=|rgb:[u8;3]| {let [r,g,b]=rgb.map(|v|v as f32/255.);Paint::solid(Color::rgb(r,g,b))};
    let mut stroke=StrokeStyle::new(paint(c.stroke),c.width.max(0.) as f64);
    stroke.cap=match cap {StrokeCap::Butt=>LineCap::Butt,StrokeCap::Round=>LineCap::Round,StrokeCap::Square=>LineCap::Square};
    stroke.join=LineJoin::Round;
    let fill=if path.is_periodic(){c.fill.map_or(Paint::None,paint)}else{Paint::None};
    let curve=craft_nurbs::model::Curve{path:path.clone(),xf:Affine::IDENTITY,appearance:Appearance{fill,stroke},colored:None,opacity:c.opacity,visible:true};
    let prepared=PreparedCurve::new(&curve,0.025,128)?;
    let mut bounds=if prepared.fill.is_none(){None}else{Some(prepared.outline.bounding_box())};
    if let Some(stroke)=&prepared.stroke {
        let other=match stroke {PreparedStroke::Plain{outline,..}=>outline.bounding_box(),PreparedStroke::Colored(strip)=>strip.outline.bounding_box()};
        bounds=Some(bounds.map_or(other,|b|b.union(other)));
    }
    let Some(b)=bounds else{return Ok(())};
    let z=scale as f64;
    let left=clip[0].max((b.x0*z).floor() as i32-2);let top=clip[1].max((b.y0*z).floor() as i32-2);
    let right=clip[2].min((b.x1*z).ceil() as i32+2);let bottom=clip[3].min((b.y1*z).ceil() as i32+2);
    for y in (top..bottom).step_by(512){for x in (left..right).step_by(512){
        let width=(right-x).min(512) as u32;let height=(bottom-y).min(512) as u32;
        let image=prepared.rasterize(Request{view:Affine::scale(z),x:x-3,y:y-3,width:width+6,height:height+6,threads:1})?;
        let stride=image.width as usize*4;let mut pixels=Vec::with_capacity(width as usize*height as usize*4);
        for row in 0..height as usize {let start=(row+3)*stride+12;pixels.extend_from_slice(&image.pixels[start..start+width as usize*4]);}
        emit(x,y,Raster{width,height,pixels});
    }}
    Ok(())
}
