//! Scenic geometry and MotionCraft layer extensions.
use super::{kc,Layer};
use kc::curves::{ControlPoint,Curve,NurbsPath,Point};
use scenic::{Error,Prim,Property,Result,Value};
use std::{collections::BTreeMap,str::FromStr};
use ui_scenic::scenic_io::ScenicData;

#[derive(Clone,Default,PartialEq)]
pub(crate) struct Geometry {
    pub curves:Vec<Curve>,
    extra:Option<Layer>,
    pose:kc::Key,
    pub stroke_caps:BTreeMap<u64,kc::StrokeCap>,
    pub exclude_from_export:bool,
    originals:BTreeMap<u64,std::sync::Arc<Prim>>,
}

fn invalid(key:&str)->Error {Error(format!("Invalid NURBS property: {key}"))}
fn get<'a>(p:&'a Prim,k:&str)->Option<&'a Value>{p.properties.get(k).map(|v|&v.value)}
fn parse<T:FromStr>(v:&Value,k:&str)->Result<T>{
    match v {Value::Atom(s)=>s.parse().map_err(|_|invalid(k)),_=>Err(invalid(k))}
}
fn field<T:FromStr>(p:&Prim,k:&str,base:T)->Result<T>{
    get(p,k).map(|v|parse(v,k)).unwrap_or(Ok(base))
}
fn list<T:FromStr>(p:&Prim,k:&str,base:Vec<T>)->Result<Vec<T>>{
    match get(p,k){
        None=>Ok(base),
        Some(Value::Array(a)|Value::Tuple(a))=>a.iter().map(|v|parse(v,k)).collect(),
        _=>Err(invalid(k)),
    }
}
fn rgb(p:&Prim,k:&str)->Result<[u8;3]>{
    list(p,k,vec![255;3])?.try_into().map_err(|_|invalid(k))
}
fn atom(n:impl ToString)->Value{Value::Atom(n.to_string())}
fn set(p:&mut Prim,k:&str,ty:&str,value:Value){
    p.properties.insert(k.into(),Property{type_name:ty.into(),value});
}
fn points(p:&Prim)->Result<Vec<[f64;2]>>{
    match get(p,"points"){
        Some(Value::Array(a))=>a.iter().map(|v|{
            if let Value::Tuple(t)=v && let [x,y]=t.as_slice(){return Ok([parse(x,"x")?,parse(y,"y")?])}
            Err(invalid("points"))
        }).collect(),
        Some(v @ Value::Call(..))=>Ok(scenic::Blob::from_value(v)?.points()?.into_iter().map(|p|p.map(f64::from)).collect()),
        _=>Err(invalid("points")),
    }
}
fn owned(p:&Prim)->bool{p.kind=="NURBS" && p.specifier=="def"}
impl ScenicData for Geometry {
    fn read_data(p:&Prim)->Result<Self>{
        let mut g=Self{exclude_from_export:!field(p,"renderable",true)?,..Default::default()};
        if let Some(Value::String(s))=get(p,"mcLayer"){g.extra=Some(serde_json::from_str(s).map_err(err)?);}
        if let Some(Value::String(s))=get(p,"mcPose"){g.pose=serde_json::from_str(s).map_err(err)?;}
        for q in p.children.iter().filter(|q|owned(q)){
            let id=field(q,"id",g.curves.len() as u64+1)?;
            if id==0 || id>i64::MAX as u64 || g.originals.insert(id,std::sync::Arc::new(q.clone())).is_some(){return Err(invalid("id"))}
            let xy=points(q)?;
            let weights=list(q,"weights",vec![1.0_f64;xy.len()])?;
            if xy.len()!=weights.len() || weights.iter().any(|w|!w.is_finite()||*w<=0.) || xy.iter().flatten().any(|v|!v.is_finite()){return Err(invalid("points/weights"))}
            let controls=xy.into_iter().zip(weights).map(|([x,y],w)|ControlPoint::new(Point::new(x,y),w)).collect();
            let path=NurbsPath::with_topology(controls,list(q,"corners",vec![])?,!field(q,"open",true)?).map_err(|_|invalid("topology"))?;
            let name=match get(q,"displayName"){Some(Value::String(s))=>s.clone(),_=>q.name.clone()};
            if !scenic::is_identifier(&name)||g.curves.iter().any(|c|c.name==name){return Err(invalid("name"));}
            let width=field(q,"width",5.0_f32)?;
            let opacity=field(q,"opacity",1.0_f32)?;
            if !width.is_finite() || width<0. || !(0.0..=1.).contains(&opacity){return Err(invalid("width/opacity"))}
            if let Some(v)=get(q,"cap"){
                let Value::String(s)=v else{return Err(invalid("cap"))};
                g.stroke_caps.insert(id,match s.as_str(){
                    "Butt"=>kc::StrokeCap::Butt,"Round"=>kc::StrokeCap::Round,"Square"=>kc::StrokeCap::Square,_=>return Err(invalid("cap"))
                });
            }
            let bind=match get(q,"mcBind"){Some(Value::String(s))=>Some(serde_json::from_str(s).map_err(err)?),None=>None,_=>return Err(invalid("mcBind"))};
            g.curves.push(Curve{id,name,path,stroke:rgb(q,"stroke")?,fill:get(q,"fill").map(|_|rgb(q,"fill")).transpose()?,width,opacity,bind});
        }
        Ok(g)
    }
    fn write_data(&self,p:&mut Prim)->Result<()>{
        if let Some(l)=&self.extra {
            let kind=if l.sdf.is_some(){"SDF"}else if l.geometry{"geo"}else{"rig"};
            set(p,"kind","token",Value::String(kind.into()));
            set(p,"mcLayer","string",Value::String(serde_json::to_string(l).map_err(err)?));
        }
        set(p,"mcPose","string",Value::String(serde_json::to_string(&self.pose).map_err(err)?));
        set(p,"renderable","bool",atom(!self.exclude_from_export));
        p.children.retain(|q|!owned(q));
        let mut names=std::collections::HashSet::new();
        for c in &self.curves {
            if !scenic::is_identifier(&c.name)||!names.insert(&c.name){return Err(invalid("name"));}
            let mut q=self.originals.get(&c.id).map(|q|(**q).clone()).unwrap_or_else(||{
                let mut name=format!("Curve{}",c.id);
                while self.originals.values().map(|v|v.as_ref()).chain(p.children.iter()).any(|n|n.name==name){name.push('_');}
                Prim{specifier:"def".into(),kind:"NURBS".into(),name,..Default::default()}
            });
            set(&mut q,"id","uint64",atom(c.id));
            set(&mut q,"displayName","string",Value::String(c.name.clone()));
            set(&mut q,"open","bool",atom(!c.path.is_periodic()));
            let cv=c.path.controls();
            set(&mut q,"points","point2d[]",Value::Array(cv.iter().map(|v|Value::Tuple(vec![atom(v.position.x),atom(v.position.y)])).collect()));
            set(&mut q,"weights","double[]",Value::Array(cv.iter().map(|v|atom(v.weight)).collect()));
            set(&mut q,"corners","int[]",Value::Array(c.path.corners().iter().map(atom).collect()));
            set(&mut q,"stroke","uchar3",Value::Tuple(c.stroke.map(atom).to_vec()));
            if let Some(fill)=c.fill{set(&mut q,"fill","uchar3",Value::Tuple(fill.map(atom).to_vec()));}else{q.properties.remove("fill");}
            set(&mut q,"opacity","float",atom(c.opacity));
            set(&mut q,"width","float",atom(c.width));
            let cap=self.stroke_caps.get(&c.id).copied().unwrap_or_default();
            set(&mut q,"cap","token",Value::String(format!("{cap:?}")));
            if let Some(b)=&c.bind{set(&mut q,"mcBind","string",Value::String(serde_json::to_string(b).map_err(err)?));}else{q.properties.remove("mcBind");}
            p.children.push(q);
        }
        Ok(())
    }
}

fn err(e:serde_json::Error)->Error {Error(e.to_string())}

pub(super) fn normalize(doc:&mut kc::Document) {
    fn rename(s:&mut String, used:&mut std::collections::HashSet<String>) {
        if scenic::is_identifier(s) && used.insert(s.clone()){return}
        let mut base:String=s.chars().map(|c|if c.is_ascii_alphanumeric(){c}else{'_'}).collect();
        if !scenic::is_identifier(&base){base.insert(0,'_');}
        *s=scenic::unique_name(&base,|v|used.contains(v));
        used.insert(s.clone());
    }
    let mut scenes=Default::default();
    for scene in &mut doc.scenes {
        rename(&mut scene.name,&mut scenes);
        let mut layers=Default::default();
        for l in &mut scene.layers {
            rename(&mut l.name,&mut layers);
            for k in l.keys.values_mut() {
                let mut curves=Default::default();
                for c in &mut k.curves {rename(&mut c.name,&mut curves);}
                if k.tween && k.motion.is_none(){k.motion=Some(Default::default());}
            }
            for k in l.controls.values_mut(){
                if k.tween && k.motion.is_none(){k.motion=Some(Default::default());}
            }
        }
        scene.unique_curve_names();
    }
}

pub(super) fn encode(doc:&kc::Document)->Result<String>{
    let mut out=ui_scenic::Document::new("MotionCraft",[doc.width,doc.height],Some(doc.fps),Geometry::default());
    out.scenes.clear();
    for s in &doc.scenes {
        let mut scene=ui_scenic::Scene::new(s.name.clone(),Geometry::default());
        scene.frames=s.frames;
        if !s.regions.is_empty(){
            let mut prim=Prim{specifier:"def".into(),kind:"Scene".into(),name:s.name.clone(),..Prim::default()};
            set(&mut prim,"timingRegions","string",Value::String(serde_json::to_string(&s.regions).map_err(err)?));
            scene.scenic_source=Some(prim);
        }
        scene.layers.clear();
        for src in &s.layers {
            let mut l=ui_scenic::Layer::new(src.name.clone(),Geometry::default());
            l.header_color=src.header_color;
            l.visible=src.visible;
            l.locked=src.locked;
            l.animation.scalar_channels=serde_json::from_str(&serde_json::to_string(&src.scalar_channels).map_err(err)?).map_err(err)?;
            let mut extra=src.clone();
            extra.scalar_channels.clear();
            let keys=std::mem::take(&mut extra.keys);
            let mut extra=Some(extra);
            for (frame,mut pose) in keys {
                let data=Geometry{
                    curves:std::mem::take(&mut pose.curves),
                    stroke_caps:std::mem::take(&mut pose.stroke_caps),
                    exclude_from_export:!src.renders(),
                    extra:extra.take(),pose,..Default::default()
                };
                l.keys.insert(frame,ui_scenic::Key::new(data));
            }
            scene.layers.push(l);
        }
        out.scenes.push(scene);
    }
    out.write_scenic()
}

pub(super) fn decode(text:&str)->Result<kc::Document>{
    let text=text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('{'){return serde_json::from_str(text).map_err(err);}
    let src=ui_scenic::Document::<Geometry>::parse_scenic(text)?;
    let mut doc=kc::Document{version:1,width:src.size[0],height:src.size[1],fps:src.fps.unwrap_or(24.0),scenes:vec![]};
    for s in src.scenes {
        let regions:Vec<kc::TimingRegion>=match s.scenic_source.as_ref().and_then(|p|get(p,"timingRegions")){
            Some(Value::String(v))=>serde_json::from_str(v).map_err(err)?,
            None=>vec![],_=>return Err(invalid("timingRegions")),
        };
        if regions.iter().any(|r|r.start.is_none()&&r.end.is_none() || r.start==Some(0) || r.end==Some(0) || matches!((r.start,r.end),(Some(a),Some(b)) if a>b)){return Err(invalid("timingRegions"));}
        let mut scene=kc::Scene{regions,name:s.name,frames:s.frames,layers:vec![]};
        for mut src in s.layers {
            let mut l=src.keys.get_mut(&1).and_then(|k|k.data.extra.take())
                .ok_or_else(||Error("Missing MotionCraft layer extension".into()))?;
            l.name=src.name;
            l.header_color=src.header_color;
            l.visible=src.visible;
            l.locked=src.locked;
            l.scalar_channels=serde_json::from_str(&serde_json::to_string(&src.animation.scalar_channels).map_err(err)?).map_err(err)?;
            l.keys.clear();
            for (frame,k) in src.keys {
                let mut pose=k.data.pose;
                pose.curves=k.data.curves;
                pose.stroke_caps=k.data.stroke_caps;
                l.keys.insert(frame,pose);
            }
            scene.layers.push(l);
        }
        doc.scenes.push(scene);
    }
    Ok(doc)
}
