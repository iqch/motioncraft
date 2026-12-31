//! AniCraft native_tool adapted to KC geometry keys.
use super::*;
use kc::curves::*;
use crate::numeric_drag::DragValue;
#[derive(Default)]
pub(super) struct Native {
    pub build:bool,pub edit:bool, parameter:f64,draft:Vec<ControlPoint>,closed:bool,
    pub(super) ids:Vec<u64>,cv:Option<usize>,drag:Option<(Option<usize>,bool)>,
    pub(super) owner:Option<(usize,usize,u32)>,
    pub(super) bind_mode:bool, paint_mode:bool, brush:u8, radius:f32, strength:f32, box_start:Option<Pos2>, bind_bone:Option<u64>, bind_cv:usize, inner:Option<u64>, outer:Option<u64>,
}
fn reserved_id(layers:&[Layer],index:usize)->u64 {
    layers.iter().filter_map(|l|l.sdf.as_ref()).flat_map(|s|&s.members)
        .filter(|m|m.layer==index).map(|m|m.curve).max().unwrap_or(0)
}
fn cp(p:V,w:f64)->ControlPoint {ControlPoint::new(Point::new(p.x as f64,p.y as f64),w)}
#[derive(Clone)]
struct CurvePreview { path:NurbsPath, style:([u8;3],Option<[u8;3]>,f32,f32,kc::StrokeCap), scale:f32, pp:f32, clip:[i32;4], tiles:Vec<(Rect,egui::TextureHandle)> }
fn paint(p:&egui::Painter,pts:Vec<Pos2>,c:&Curve,path:&NurbsPath,z:f32,origin:Pos2,selected:bool,cap:kc::StrokeCap,id:egui::Id)->Result<(),String> {
    let pp=p.ctx().pixels_per_point();let scale=z*pp;
    let r=p.clip_rect().translate(-origin.to_vec2());
    let clip=[(r.left()*pp).floor() as i32,(r.top()*pp).floor() as i32,(r.right()*pp).ceil() as i32,(r.bottom()*pp).ceil() as i32];
    let style=(c.stroke,c.fill,c.width,c.opacity,cap);
    let old=p.ctx().data_mut(|d|d.get_temp::<CurvePreview>(id));
    let preview=if let Some(v)=old.filter(|v|v.path==*path && v.style==style && v.scale==scale && v.pp==pp && v.clip==clip){v}else{
        let mut tiles=Vec::new();
        kc::curve_render::draw(c,path,cap,scale,clip,|x,y,im|{
            let image=egui::ColorImage::from_rgba_premultiplied([im.width as usize,im.height as usize],&im.pixels);
            let texture=p.ctx().load_texture("NURBS coverage",image,egui::TextureOptions::LINEAR);
            tiles.push((Rect::from_min_size(pos2(x as f32/pp,y as f32/pp),vec2(im.width as f32/pp,im.height as f32/pp)),texture));
        })?;
        let v=CurvePreview{path:path.clone(),style,scale,pp,clip,tiles};p.ctx().data_mut(|d|d.insert_temp(id,v.clone()));v
    };
    if selected {p.add(egui::Shape::line(pts,Stroke::new(c.width*z+3.,T.selection)));}
    for (rect,texture) in &preview.tiles {p.image(texture.id(),rect.translate(origin.to_vec2()),Rect::from_min_max(Pos2::ZERO,pos2(1.,1.)),C::WHITE);}
    Ok(())
}
fn hit(pts:&[Pos2],m:Pos2,fill:bool,width:f32)->bool {
    let mut inside=false;
    for pair in pts.windows(2) {
        let (a,b)=(pair[0],pair[1]);
        let v=b-a;
        if m.distance(a+v*((m-a).dot(v)/v.length_sq().max(1e-6)).clamp(0.,1.))<width {return true}
        if fill && (a.y>m.y)!=(b.y>m.y) && m.x<a.x+(m.y-a.y)*v.x/v.y {inside=!inside}
    }
    inside
}
impl Native {
    pub(super) fn has_draft(&self)->bool {self.build && !self.draft.is_empty()}
}
impl Editor {
    pub(super) fn commit_draft_for_save(&mut self)->Result<(),&'static str>{
        let n=&self.native;
        if !n.has_draft(){return Ok(())}
        if n.draft.len()<2 || n.owner!=Some((self.scene,self.layer,self.frame)){
            return Err("Cancel and finish the curve with at least two points.")
        }
        let path=NurbsPath::from_controls(n.draft.clone()).and_then(|v|v.with_periodic(n.closed && n.draft.len()>2))
            .map_err(|_|"Cannot finish the curve. Cancel to edit it.")?;
        let reserved=reserved_id(&self.doc.scenes[self.scene].layers,self.layer);
        let l=&mut self.doc.scenes[self.scene].layers[self.layer];
        if !l.geometry || l.locked {return Err("Cancel and unlock the geometry layer.")}
        let id=l.keys.values().flat_map(|k|k.curves.iter().map(|c|c.id)).max().unwrap_or(0).max(reserved)+1;
        let Some((_,k))=l.keys.range_mut(..=self.frame).next_back() else{return Err("Missing geometry span")};
        k.curves.push(Curve{id,name:format!("NURBS_{id}"),path,stroke:[255;3],width:5.,fill:None,opacity:1.,bind:l.bone_track.map(|layer|Bind{layer,..Default::default()})});
        Ok(())
    }

    pub(super) fn activate_native(&mut self,build:bool) {
        let layers=&self.doc.scenes[self.scene].layers;
        if layers[self.layer].sdf.is_some() || !layers[self.layer].geometry || layers[self.layer].locked || !layers[self.layer].visible {
            let Some(i)=layers.iter().position(|l|l.geometry && l.sdf.is_none() && l.visible && !l.locked && l.bone_track==Some(self.layer))
                .or_else(||layers.iter().position(|l|l.geometry && l.sdf.is_none() && l.visible && !l.locked)) else {self.status="Add or unlock a geometry layer".into();return};
            self.layer=i;
        }
        self.reset_selection();self.fx=false;self.rest=true;
        self.native.build=build;self.native.edit=!build;self.native.closed=true;self.native.parameter=0.5;
        self.native.owner=Some((self.scene,self.layer,self.frame));
    }
    pub(super) fn native_properties(&mut self,ui:&mut Ui) {
        let layers=&mut self.doc.scenes[self.scene].layers;
        let n=&mut self.native;
        let layer=&layers[self.layer];
        let mut k=layer.key(self.frame);
        let old=k.clone();
        ui.heading("NURBS");
        if n.build {
            ui.checkbox(&mut n.closed,"Closed (C)");
            ui.label("Click to add • Del to undo point • Enter / Esc / RMB to finish");
            return
        }
        for c in &k.curves {
            if ui.selectable_label(n.ids.contains(&c.id),&c.name).clicked(){
                if ui.input(|i|i.modifiers.shift) {
                    if n.ids.contains(&c.id) {n.ids.retain(|&id|id!=c.id);}else{n.ids.push(c.id);}
                }else{n.ids=vec![c.id];}
                n.owner=Some((self.scene,self.layer,self.frame));
                n.cv=None;n.edit=true;self.rest=true;
            }
        }
        let Some(&id)=n.ids.last() else{ui.label("N  Build    •    Shift+N  Edit");return};
        let region_curves:Vec<_>=k.curves.iter().filter(|c|c.path.is_periodic()).map(|c|(c.id,c.name.clone(),c.path.clone())).collect();
        let Some(c)=k.curves.iter_mut().find(|c|c.id==id) else{return};
        ui.separator();
        let mut name=c.name.clone();
        if ui.text_edit_singleline(&mut name).changed() && !name.trim().is_empty() && !layers.iter().enumerate().any(|(i,l)|l.keys.values().any(|k|k.curves.iter().any(|v|(i!=self.layer || v.id!=id) && v.name==name))){c.name=name;}
        let can_key=!layer.locked;
        let mut forced=Vec::new();
        let mut closed=c.path.is_periodic();
        if ui.checkbox(&mut closed,"Closed").changed() && let Ok(path)=c.path.clone().with_periodic(closed){c.path=path;}
        ui.horizontal(|ui|{
            let width_id=ui.scope_id().with(("stroke_width",self.scene,self.layer,c.id));
            let mut stroke=c.width>0.;
            if ui.checkbox(&mut stroke,"Stroke").changed(){
                if stroke {c.width=ui.data(|d|d.get_temp::<f32>(width_id)).unwrap_or(5.).max(0.01);}
                else {ui.data_mut(|d|d.insert_temp(width_id,c.width));c.width=0.;}
            }
            ui.add_enabled_ui(stroke,|ui|{
                let mut probe=c.clone();probe.stroke=probe.stroke.map(|v|255-v);let state=style_state(layer,self.frame,c,&mut probe);let r=ui_scenic::motion::property_widget(ui,state,|ui|ui.color_edit_button_srgb(&mut c.stroke));if ui_scenic::motion::set_key_menu(&r,can_key){let mut probe=c.clone();probe.stroke=probe.stroke.map(|v|255-v);forced.extend(property_channels(c,&mut probe));}
                let mut probe=c.clone();probe.width+=1.;let state=style_state(layer,self.frame,c,&mut probe);let r=ui_scenic::motion::property_widget(ui,state,|ui|ui.add(DragValue::new(&mut c.width).speed(0.1).range(0.01..=500.).prefix("Width ")));if ui_scenic::motion::set_key_menu(&r,can_key){let mut probe=c.clone();probe.width+=1.;forced.extend(property_channels(c,&mut probe));}
            });
            let mut fill=c.fill.is_some();
            if ui.checkbox(&mut fill,"Fill").changed(){c.fill=fill.then_some([100,180,165]);}
            let mut probe=c.clone();probe.fill=probe.fill.map(|rgb|rgb.map(|v|255-v));let state=style_state(layer,self.frame,c,&mut probe);if let Some(f)=&mut c.fill {let r=ui_scenic::motion::property_widget(ui,state,|ui|ui.color_edit_button_srgb(f));if ui_scenic::motion::set_key_menu(&r,can_key){let mut probe=c.clone();probe.fill=probe.fill.map(|rgb|rgb.map(|v|255-v));forced.extend(property_channels(c,&mut probe));}}
        });
        if !closed && c.width>0. {
            let mut cap=k.stroke_caps.get(&id).copied().unwrap_or_default();let before=cap;
            ui.label("Stroke cap");
            egui::ComboBox::from_id_salt(("stroke_cap",id)).selected_text(format!("{cap:?}")).show_ui(ui,|ui|{
                for (label,value) in [("Butt",kc::StrokeCap::Butt),("Round",kc::StrokeCap::Round),("Square",kc::StrokeCap::Square)] {ui.selectable_value(&mut cap,value,label);}
            });
            if cap!=before{k.stroke_caps.insert(id,cap);}
        }
        let mut probe=c.clone();probe.opacity=if c.opacity>0.5{0.}else{1.};let state=style_state(layer,self.frame,c,&mut probe);let r=ui_scenic::motion::property_widget(ui,state,|ui|ui.add(egui::Slider::new(&mut c.opacity,0.0..=1.).text("Opacity")));if ui_scenic::motion::set_key_menu(&r,can_key){let mut probe=c.clone();probe.opacity=if c.opacity>0.5{0.}else{1.};forced.extend(property_channels(c,&mut probe));}
        ui.horizontal(|ui|{
            ui.add(DragValue::new(&mut n.parameter).range(0.001..=0.999).speed(0.002).prefix("u "));
            if ui.button("Insert CV").clicked() && let Ok(path)=c.path.insert_vertex(n.parameter){c.path=path;n.cv=None;}
        });
        if let Some(i)=n.cv && let Some(mut v)=c.path.controls().get(i).copied() {
            ui.label(format!("CV {}",i+1));
            let before=(v.position.x,v.position.y,v.weight);
            ui.horizontal(|ui|{
                ui.add(DragValue::new(&mut v.position.x).prefix("X "));
                ui.add(DragValue::new(&mut v.position.y).prefix("Y "));
            });
            ui.add(DragValue::new(&mut v.weight).speed(0.01).range(0.0001..=100000.).prefix("Weight "));
            if before!=(v.position.x,v.position.y,v.weight) && let Ok(path)=c.path.set_control(i,v){c.path=path;}
            let mut corners=c.path.corners().to_vec();
            let mut corner=corners.contains(&i);
            if ui.checkbox(&mut corner,"Corner").changed(){
                corners.retain(|&j|j!=i);
                if corner {corners.push(i);corners.sort_unstable();}
                if let Ok(path)=NurbsPath::with_topology(c.path.controls().to_vec(),corners,closed){c.path=path;}
            }
        }
        ui.separator();
        ui.heading("Bone binding");
        if ui.checkbox(&mut n.bind_mode,"Bind tool").changed() && n.bind_mode {self.rest=true;n.edit=false;n.build=false;n.radius=20.;n.strength=0.25;}
        if n.bind_mode {
            ui.checkbox(&mut n.paint_mode,"Paint weights");
            if n.paint_mode {ui.horizontal(|ui|{for (i,label) in [(0,"Add"),(1,"Subtract"),(2,"Smooth")] {ui.selectable_value(&mut n.brush,i,label);}});ui.add(DragValue::new(&mut n.radius).range(1.0..=500.).prefix("Radius "));ui.add(DragValue::new(&mut n.strength).range(0.0..=1.).prefix("Strength "));}
            else {ui.label("Click bone; click or box points. Shift shares, Ctrl removes.");}
        }
        let mut binding=c.bind.clone();
        if binding.is_none() && let Some(i)=layer.bone_track.or_else(|| { let mut refs=layer.keys.values().flat_map(|k|&k.curves).filter_map(|c|c.bind.as_ref().map(|b|b.layer)); let i=refs.next()?; refs.all(|j|j==i).then_some(i) })
            && ui.button("Bind selection").clicked(){binding=Some(Bind{layer:i,..Default::default()});}
        if let Some(b)=&mut binding {
            ui.label(format!("Bones: {}",layers.get(b.layer).map_or("Missing",|l|l.name.as_str())));
            if let Some(l)=layers.get(b.layer){
                let rig=l.key(self.frame).rig;
                egui::ComboBox::from_id_salt("rigid").selected_text(b.bone.map_or("Auto weights".into(),|id|rig.bone(id).map_or("Missing bone".into(),|v|v.display_name()))).show_ui(ui,|ui|{
                    ui.selectable_value(&mut b.bone,None,"Auto weights");
                    for bone in &rig.bones {ui.selectable_value(&mut b.bone,Some(bone.id),bone.display_name());}
                });
            }
            if b.bone.is_none(){
                ui.horizontal(|ui|{ui.selectable_value(&mut b.harmonic,false,"Geodesic");ui.selectable_value(&mut b.harmonic,true,"Harmonic");});
                if b.harmonic {
                    ui.add(DragValue::new(&mut b.iterations).range(8..=256).prefix("Iterations "));
                    if !closed {ui.add(DragValue::new(&mut b.ribbon).range(1.0..=4096.).prefix("Open width "));}
                }
                ui.label("Capture radii • both positive to enable");
                ui.horizontal(|ui|{
                    ui.add(DragValue::new(&mut b.head).range(0.0..=10000.).prefix("Head "));
                    ui.add(DragValue::new(&mut b.tail).range(0.0..=10000.).prefix("Tail "));
                });
            }
            if b.bone.is_none() && let Some(l)=layers.get(b.layer) {
                ui.collapsing("Per-bone capture",|ui|{
                    for bone in &l.key(self.frame).rig.bones {
                        ui.push_id(bone.id,|ui|{
                            let mut custom=b.radii.iter().any(|r|r.0==bone.id);
                            if ui.checkbox(&mut custom,bone.display_name()).changed() {
                                b.radii.retain(|r|r.0!=bone.id);
                                if custom {
                                    let radius=bone.head.distance(bone.tail).max(1.);
                                    b.radii.push((bone.id,if b.head>0.{b.head}else{radius},if b.tail>0.{b.tail}else{radius}));
                                }
                            }
                            if let Some(r)=b.radii.iter_mut().find(|r|r.0==bone.id){
                                ui.horizontal(|ui|{
                                    ui.add(DragValue::new(&mut r.1).range(0.01..=10000.).prefix("Head "));
                                    ui.add(DragValue::new(&mut r.2).range(0.01..=10000.).prefix("Tail "));
                                });
                            }
                        });
                    }
                });
            }
            if let Some(l)=layers.get(b.layer) {
                let rig=l.key(self.frame).rig;
                ui.collapsing("Bind regions and weights",|ui|{
                    egui::ComboBox::from_id_salt("weight_bone").selected_text(n.bind_bone.and_then(|id|rig.bone(id)).map_or_else(||"Select bone".into(),|v|v.display_name())).show_ui(ui,|ui|{
                        for bone in &rig.bones {ui.selectable_value(&mut n.bind_bone,Some(bone.id),bone.display_name());}
                    });
                    if let Some(bone)=n.bind_bone.filter(|id|rig.bone(*id).is_some()) {
                        for (label,selection) in [("Inner",&mut n.inner),("Outer",&mut n.outer)] {
                            egui::ComboBox::from_id_salt(label).selected_text(region_curves.iter().find(|v|Some(v.0)==*selection).map_or(label,|v|v.1.as_str())).show_ui(ui,|ui|{
                                for (id,name,_) in &region_curves {ui.selectable_value(selection,Some(*id),name);}
                            });
                        }
                        if ui.button("Create bind region").clicked() && n.inner!=n.outer {
                            if let (Some(inner),Some(outer))=(region_curves.iter().find(|v|Some(v.0)==n.inner),region_curves.iter().find(|v|Some(v.0)==n.outer)) {
                                b.regions.push((bone,BindRegion{contours:[inner.2.clone(),outer.2.clone()],active:true,value:1.,mode:BindRegionMode::Add}));
                            }
                        }
                        let mut remove=None;
                        for (i,(id,region)) in b.regions.iter_mut().enumerate().filter(|(_,v)|v.0==bone) {
                            ui.push_id(i,|ui|{
                                ui.checkbox(&mut region.active,"Active");
                                ui.add(DragValue::new(&mut region.value).speed(0.01).prefix("Value "));
                                ui.horizontal(|ui|{for (mode,label) in [(BindRegionMode::Add,"Add"),(BindRegionMode::Mult,"Mult"),(BindRegionMode::Replace,"Replace")] {ui.selectable_value(&mut region.mode,mode,label);} });
                                if ui.button("Remove region").clicked(){remove=Some(i);}
                            });
                            let _=id;
                        }
                        if let Some(i)=remove {b.regions.remove(i);}
                        if ui.button("Reset manual weights").clicked(){b.manual.clear();b.manual_source=None;}
                        let mut preview=c.clone();preview.bind=Some(b.clone());
                        if let Some((path,mut weights))=preview.binding_points(&rig) && !weights.is_empty() {
                            n.bind_cv=n.bind_cv.min(weights.len()-1);
                            ui.add(DragValue::new(&mut n.bind_cv).range(0..=weights.len()-1).prefix("Binding CV "));
                            let mut w=weights[n.bind_cv].weight(bone);
                            if ui.add(DragValue::new(&mut w).range(0.0..=1.0).speed(0.01).prefix("Bone share ")).changed(){
                                let segments:Vec<_>=rig.bones.iter().map(|v|(v.id,v.head,v.tail)).collect();
                                let at=point(&path.controls()[n.bind_cv]);
                                weights[n.bind_cv]=kc::weights::with_share(&weights[n.bind_cv],bone,w,||kc::weights::others_at(&segments,bone,at));
                                b.manual=weights;b.manual_source=Some(path);
                            }
                        }
                    }
                });
            }
            if ui.button("Unbind selection").clicked(){binding=None;}
        }
        if binding!=c.bind {for v in &mut k.curves {if n.ids.contains(&v.id){let mut next=binding.clone(); if v.id!=id {if let Some(b)=&mut next {b.manual.clear();b.manual_source=None;}} v.bind=next;}}}
        if ui.button("Delete selected curves").clicked(){k.curves.retain(|v|!n.ids.contains(&v.id));k.stroke_caps.retain(|id,_|!n.ids.contains(id));n.ids.clear();n.cv=None;}
        if k!=old {layers[self.layer].keys.insert(self.frame,k);}
        for (name,value) in forced {kinetic_core::motion::set_property_key(layers[self.layer].scalar_channels.entry(name).or_default(),self.frame,value,false);}
    }
    pub(super) fn native_stage(&mut self,curve_hit:&mut Option<(usize,u64)>,ui:&mut Ui,r:&egui::Response,p:&egui::Painter,z:f32,screen:impl Fn(V)->Pos2,world:impl Fn(Pos2)->V) {
        let n=&mut self.native;
        let owner=(self.scene,self.layer,self.frame);
        if n.owner!=Some(owner){*n=Native{owner:Some(owner),..Default::default()};}
        let protected=self.doc.scenes[self.scene].protected(self.frame as f32);
        let layers=&mut self.doc.scenes[self.scene].layers;
        let f=self.frame;
        let mouse=if r.drag_started(){ui.input(|i|i.pointer.press_origin())}else{r.interact_pointer_pos().or_else(||r.hover_pos())};
        let mut pick=None;
        let mut vertex=None;
        let mut binding_hit=None;
        let paths=kc::curves::frame_paths(layers,&mut self.cache,f,self.doc.fps,self.rest,false);
        let pin_mode=self.pin_pick.is_some();
        if let Some((scene,rig,frame,joint))=self.pin_pick {
            if scene!=self.scene || frame!=f || layers.get(rig).is_none_or(|l|l.fx_locked || !l.visible) || r.secondary_clicked(){self.pin_pick=None;return}
            if r.clicked_by(egui::PointerButton::Primary) && let Some(m)=mouse {
                let mut chosen=None;
                for item in kc::sdf::items(layers,&paths,false) {let kc::sdf::Item::Curve(i,c,path,false)=item else{continue};if layers[i].locked || !layers[i].visible {continue}
                    let pts:Vec<_>=sample(path).into_iter().map(&screen).collect();
                    if !hit(&pts,m,c.fill.is_some() && path.is_periodic(),12.+c.width*z*0.5){continue}
                    let controls=layers[rig].fx(f);
                    let Some(e)=controls.items.iter().find(|e|e.joint==joint) else{continue};
                    let (center,turn)=if self.rest {(e.pos,0.)} else {
                        (self.cache[rig].resolved_position(joint).unwrap_or(e.pos),
                         self.cache[rig].resolved_rotation(joint).unwrap_or(e.rotation)-e.rotation)
                    };
                    chosen=kc::CurvePin::bind(i,c.id,path,center,turn);
                }
                if let Some(pin)=chosen {if kc::curves::pin_cycle(layers,rig,pin){self.status="Pin would create a dependency cycle".into();}else{let l=&mut layers[rig];let mut fx=l.fx(f);fx.pins.insert(joint,pin);fx.ik_start=None;l.controls.insert(f,fx);self.pin_pick=None;for entry in &mut self.cache {*entry=Default::default();}ui.ctx().request_repaint();self.status="Effector pinned to NURBS".into();}}
                else {self.status="Click the outline or fill of a visible unlocked NURBS. Escape cancels.".into();}
            }
        }
        self.sdf_cache.resize_with(layers.len(),||None);
        let mut sdf_hit=None;
        let select_curve=ui.is_enabled() && r.clicked_by(egui::PointerButton::Primary)
            && !pin_mode && !self.draw && !n.build && !n.edit && !n.bind_mode
            && self.playing.is_none() && self.mirror_pick.is_none();
        for item in kc::sdf::items(layers,&paths,false) {
                let (i,c,path,owned)=match item {
                    kc::sdf::Item::Field(index,field)=>{
                        match crate::sdf::preview(&mut self.sdf_cache[index],field,p,screen(V::new(0.,0.)),z,mouse) {
                            Ok(true) if !layers[index].locked=>sdf_hit=Some(index),
                            Err(e)=>self.status=format!("{}: {e}",layers[index].name),
                            _=>{}
                        }
                        continue
                    }
                    kc::sdf::Item::Curve(i,c,path,owned)=>(i,c,path,owned),
                };
                let active=i==self.layer;
                let selected=active && n.ids.contains(&c.id);
                let pts:Vec<_>=sample(path).into_iter().map(&screen).collect();
                if (active || select_curve) && layers[i].visible && !layers[i].locked
                    && (!owned || (active && n.edit)) && let Some(m)=mouse
                    && hit(&pts,m,c.fill.is_some() && path.is_periodic(),5.+c.width*z*0.5) {
                    if active {pick=Some(c.id);}
                    if select_curve {*curve_hit=Some((i,c.id));}
                }
                if !owned {let cap=if path.is_periodic(){kc::StrokeCap::Round}else{layers[i].keys.range(..=f).next_back().and_then(|(_,k)|k.stroke_caps.get(&c.id)).copied().unwrap_or_default()};if let Err(e)=paint(p,pts,c,path,z,screen(V::new(0.,0.)),selected,cap,egui::Id::unique(("cn_curve",self.scene,i,c.id))){self.status=e;}}
                else if selected && n.edit {p.add(egui::Shape::line(pts,Stroke::new(1.,T.selection)));}
                // AC bone_tool::draw_selected_weights: inspect the bound geometry from the bone layer.
                if self.rest && let Some(b)=&c.bind && b.layer==self.layer && let Some(rig_layer)=layers.get(b.layer) {
                    let rig=rig_layer.key(f).rig;
                    let selected:Vec<_>=rig.bones.iter().filter(|bone|self.pick==Some(Pick::Bone(bone.id)) || self.selected_bones.contains(&bone.id)).collect();
                    if !selected.is_empty() {
                        if let Some((path,weights))=c.binding_points(&rig) {
                            let mut hover=None;let mut nearest=8.;
                            for (v,w) in path.controls().iter().zip(&weights) {
                                let at=point(v);let q=screen(at);
                                let mut total=0.;let mut rgb=[0.;3];
                                for bone in &selected {
                                    let share=w.weight(bone.id).clamp(0.,1.);total+=share;
                                    let axis=bone.tail-bone.head;let t=((at-bone.head).dot(axis)/axis.dot(axis).max(1e-10)).clamp(0.,1.);
                                    let first=rig.bone_into(bone.parent).map_or(bone.color,|b|b.color);
                                    for k in 0..3 {rgb[k]+=share*(first[k] as f32*(1.-t)+bone.color[k] as f32*t);}
                                }
                                if total>0. {let color=C::from_rgb((rgb[0]/total) as u8,(rgb[1]/total) as u8,(rgb[2]/total) as u8);p.circle(q,2.5+4.*total.clamp(0.,1.),color,Stroke::new(0.75,C::BLACK));}
                                else {p.circle_stroke(q,2.5,Stroke::new(1.,C::GRAY));}
                                if let Some(m)=mouse {let d=m.distance(q);if d<nearest {nearest=d;hover=Some((q,w));}}
                            }
                            if let Some((q,w))=hover {let text=selected.iter().map(|b|format!("{}: {:.6}",b.display_name(),w.weight(b.id))).collect::<Vec<_>>().join("\n");let galley=p.layout_no_wrap(text,font(Type::Caption),C::WHITE);let pos=q+vec2(12.,12.);let overlay=ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip,egui::Id::unique("bone_weight")));overlay.rect_filled(Rect::from_min_size(pos,galley.size()+vec2(12.,8.)),4.,C::BLACK);overlay.galley(pos+vec2(6.,4.),galley,C::WHITE);}
                        }
                        for (id,region) in &b.regions {if selected.iter().any(|bone|bone.id==*id) {for (j,contour) in region.contours.iter().enumerate(){let color=if region.active {if j==0 {C::YELLOW}else{ACCENT}}else{C::GRAY};p.add(egui::Shape::line(sample(contour).into_iter().map(&screen).collect(),Stroke::new(1.5,color)));}}}
                    }
                }
                if active && n.bind_mode && self.rest && let Some(b)=&c.bind && let Some(rig_layer)=layers.get(b.layer) {
                    let rig=rig_layer.key(f).rig;
                    if let Some((path,weights))=c.binding_points(&rig) {
                        for (j,(v,w)) in path.controls().iter().zip(&weights).enumerate(){
                            let q=screen(point(v));let share=n.bind_bone.map_or(0.,|id|w.weight(id));
                            let color=if n.paint_mode {C::from_rgb((255.*share) as u8,40,(255.*(1.-share)) as u8)}else if share>0. {ACCENT}else{C::GRAY};
                            if w.bones.len()>1 {p.add(egui::Shape::convex_polygon(vec![q+vec2(0.,-4.),q+vec2(-4.,4.),q+vec2(4.,4.)],color,Stroke::new(1.,T.ink)));}else{p.rect_filled(Rect::from_center_size(q,vec2(7.,7.)),0.,color);}
                            if mouse.is_some_and(|m|m.distance(q)<6.) {binding_hit=Some((c.id,j));}
                        }
                    }
                }
                if selected && n.edit && self.rest {
                    let mut cage:Vec<_>=path.controls().iter().map(|v|screen(point(v))).collect();
                    if path.is_periodic() && !cage.is_empty(){cage.push(cage[0]);}
                    p.add(egui::Shape::line(cage,Stroke::new(1.,C::LIGHT_GRAY)));
                    for (j,v) in path.controls().iter().enumerate(){
                        let q=screen(point(v));
                        p.circle(q,4.,if n.cv==Some(j)&&n.ids.last()==Some(&c.id){ACCENT}else{C::WHITE},Stroke::new(1.,T.ink));
                        if mouse.is_some_and(|m|m.distance(q)<8.){vertex=Some((c.id,j));}
                    }
                }
        }
        if protected || pin_mode{return}
        if curve_hit.is_some_and(|(i,_)|i!=self.layer) {return}
        if r.clicked() && !n.build && !n.edit && !n.bind_mode && !self.draw && pick.is_none()
            && layers[self.layer].geometry && let Some(index)=sdf_hit {
            self.layer=index; self.fx=false; self.reset_selection();return
        }
        if layers[self.layer].sdf.is_some(){return}
        if n.bind_mode && self.rest && layers[self.layer].geometry {
            if layers[self.layer].locked || !layers[self.layer].visible || self.playing.is_some(){return}
            let mut k=layers[self.layer].key(f);let old=k.clone();
            let mods=ui.input(|i|i.modifiers);
            if r.clicked() && binding_hit.is_none() && let Some(m)=mouse {
                let mut best=8.;
                for c in &k.curves {if let Some(b)=&c.bind && let Some(l)=layers.get(b.layer) {for bone in &l.key(f).rig.bones {let a=screen(bone.head);let t=screen(bone.tail);let v=t-a;let d=m.distance(a+v*((m-a).dot(v)/v.length_sq().max(0.001)).clamp(0.,1.));if d<best {best=d;n.bind_bone=Some(bone.id);n.ids=vec![c.id];}}}}
            }
            if r.drag_started() {n.box_start=mouse;}
            let area=n.box_start.zip(mouse).map(|(a,b)|Rect::from_two_pos(a,b));
            if !n.paint_mode && r.dragged() && let Some(rect)=area {p.rect_stroke(rect,0.,Stroke::new(1.,ACCENT),egui::StrokeKind::Inside);}
            if n.paint_mode && let Some(m)=mouse {p.circle_stroke(m,n.radius*z,Stroke::new(1.,ACCENT));}
            if let Some(bone)=n.bind_bone {
                for c in &mut k.curves {
                    let Some(b)=c.bind.as_ref() else{continue};let Some(l)=layers.get(b.layer) else{continue};let rig=l.key(f).rig;
                    if rig.bone(bone).is_none() {continue}
                    let Some((path,mut weights))=c.binding_points(&rig) else{continue};
                    let segments:Vec<_>=rig.bones.iter().map(|v|(v.id,v.head,v.tail)).collect();
                    let mut targets=Vec::new();
                    for (j,v) in path.controls().iter().enumerate(){let q=screen(point(v));
                        let amount=if n.paint_mode && (r.clicked()||r.dragged()) {mouse.map_or(0.,|m|kc::weights::falloff(m.distance(q)/z,n.radius))*n.strength}
                        else if !n.paint_mode && ((r.clicked()&&binding_hit==Some((c.id,j)))||(r.drag_stopped()&&area.is_some_and(|a|a.contains(q)))) {1.}else{0.};
                        if amount>0. {targets.push((j,amount));}
                    }
                    if targets.is_empty(){continue}
                    let mean=targets.iter().map(|&(j,a)|weights[j].weight(bone)*a).sum::<f32>()/targets.iter().map(|v|v.1).sum::<f32>();
                    for (j,a) in targets {let w=weights[j].weight(bone);let target=if n.paint_mode {match n.brush {1=>w-a,2=>w+(mean-w)*a,_=>w+a}}else if mods.ctrl {0.}else if mods.shift {1./(weights[j].bones.len()+usize::from(w==0.)).max(1) as f32}else{1.};
                        weights[j]=kc::weights::with_share(&weights[j],bone,target,||kc::weights::others_at(&segments,bone,point(&path.controls()[j])));n.bind_cv=j;n.ids=vec![c.id];}
                    if let Some(b)=&mut c.bind {b.manual=weights;b.manual_source=Some(path);}
                }
            }
            if r.drag_stopped(){n.box_start=None;}
            if k!=old {layers[self.layer].keys.insert(f,k);ui.ctx().request_repaint();}
            return
        }
        let reserved=reserved_id(layers,self.layer);
        let mut names:std::collections::HashSet<String>=layers.iter().flat_map(|l|l.keys.values()).flat_map(|k|k.curves.iter()).map(|c|c.name.clone()).collect();
        let l=&mut layers[self.layer];
        if !l.geometry || l.locked || !l.visible || self.playing.is_some(){return}
        let mut k=l.key(f);
        let old=k.clone();
        let key=|v|ui.is_enabled() && !ui.ctx().egui_wants_keyboard_input() && ui.input(|i|i.key_pressed(v));
        let del=key(egui::Key::Delete)||key(egui::Key::Backspace);
        if n.build {
            if del {n.draft.pop();n.cv=None;}
            if r.drag_started_by(egui::PointerButton::Primary) && let Some(m)=mouse {
                n.cv=n.draft.iter().rposition(|v|screen(point(v)).distance(m)<8.);
            }
            if r.dragged_by(egui::PointerButton::Primary) && let Some(i)=n.cv && let Some(v)=n.draft.get_mut(i){
                let d=ui.input(|i|i.pointer.delta());
                if ui.input(|i|i.modifiers.ctrl){v.weight=(v.weight*(d.x/160.).exp() as f64).clamp(0.0001,100000.);}
                else {v.position.x+=(d.x/z) as f64;v.position.y+=(d.y/z) as f64;}
            }
            if !ui.input(|i|i.modifiers.command) && key(egui::Key::C){n.closed=!n.closed;}
            if r.clicked() && let Some(m)=mouse {
                let v=world(m);
                if n.draft.last().is_none_or(|a|point(a)!=v){n.draft.push(cp(v,1.));}
            }
            let pts:Vec<_>=n.draft.iter().map(|v|screen(point(v))).collect();
            for &q in &pts {p.circle_filled(q,4.,ACCENT);}
            if pts.len()>1 {p.add(egui::Shape::line(pts,Stroke::new(1.,C::GRAY)));}
            let finish=r.secondary_clicked()||key(egui::Key::Enter)||key(egui::Key::Escape);
            if let Ok(path)=NurbsPath::from_controls(n.draft.clone()).and_then(|path|path.with_periodic(n.closed && n.draft.len()>2)) {
                p.add(egui::Shape::line(sample(&path).into_iter().map(&screen).collect(),Stroke::new(2.,C::WHITE)));
                if finish {
                    let id=l.keys.values().flat_map(|k|k.curves.iter().map(|c|c.id)).max().unwrap_or(0).max(reserved)+1;
                    k.curves.push(Curve{id,name:format!("NURBS_{id}"),path,stroke:[255;3],width:5.,fill:None,opacity:1.,bind:l.bone_track.map(|layer|Bind{layer,..Default::default()})});
                    n.ids=vec![id];n.edit=true;
                }
            }
            if finish {n.cv=None;n.draft.clear();n.build=false;}
        } else {
            if r.clicked() || r.drag_started_by(egui::PointerButton::Primary){
                let id=vertex.map(|v|v.0).or(pick);
                n.cv=vertex.map(|v|v.1);
                let shift=ui.input(|i|i.modifiers.shift);
                if let Some(id)=id {
                    if !shift && !n.ids.contains(&id){n.ids.clear();}
                    let had=n.ids.contains(&id);
                    n.ids.retain(|&j|j!=id);
                    if !shift || !had || vertex.is_some(){n.ids.push(id);}
                    if r.double_clicked(){n.edit=true;self.rest=true;}
                    if r.drag_started() && self.rest {
                        let ctrl=ui.input(|i|i.modifiers.ctrl);
                        if ctrl && n.cv.is_none(){
                            let mut next=l.keys.values().flat_map(|k|k.curves.iter().map(|c|c.id)).max().unwrap_or(0).max(reserved)+1;
                            let mut copies=Vec::new();
                            for mut c in k.curves.iter().filter(|c|n.ids.contains(&c.id)).cloned(){
                                if let Some(cap)=k.stroke_caps.get(&c.id).copied(){k.stroke_caps.insert(next,cap);}
                                c.id=next;next+=1;
                                let base=c.name.clone();let mut suffix=2;
                                loop {let candidate=format!("{base}_{suffix}");if names.insert(candidate.clone()){c.name=candidate;break}suffix+=1;}
                                copies.push(c);
                            }
                            n.ids=copies.iter().map(|c|c.id).collect();k.curves.extend(copies);
                        }
                        n.drag=Some((n.cv,ctrl));
                    }
                }else{n.ids.clear();}
            }
            if r.dragged_by(egui::PointerButton::Primary) && let Some((cv,ctrl))=n.drag {
                let d=ui.input(|i|i.pointer.delta());
                for c in k.curves.iter_mut().filter(|v|n.ids.contains(&v.id)){
                    if cv.is_some() && n.ids.last()!=Some(&c.id){continue}
                    if cv.is_none() && let Some(bind)=&mut c.bind && let Some(path)=&mut bind.manual_source {for j in 0..path.controls().len(){let mut v=path.controls()[j];v.position.x+=(d.x/z) as f64;v.position.y+=(d.y/z) as f64;if let Ok(next)=path.set_control(j,v){*path=next;}}}
                    for j in 0..c.path.controls().len(){
                        if cv.is_some_and(|i|i!=j){continue}
                        let mut v=c.path.controls()[j];
                        if ctrl && cv.is_some(){v.weight=(v.weight*(d.x/160.).exp() as f64).clamp(0.0001,100000.);}
                        else {v.position.x+=(d.x/z) as f64;v.position.y+=(d.y/z) as f64;}
                        if let Ok(path)=c.path.set_control(j,v){c.path=path;}
                    }
                }
            }
            if !ui.input(|i|i.pointer.primary_down()){n.drag=None;}
            if !ui.input(|i|i.modifiers.command) && key(egui::Key::C) && n.edit {for c in k.curves.iter_mut().filter(|v|n.ids.contains(&v.id)){
                if let Ok(path)=c.path.clone().with_periodic(!c.path.is_periodic()){c.path=path;}
            }}
            if del {
                if let Some(j)=n.cv.take(){
                    if let Some(c)=k.curves.iter_mut().find(|v|Some(&v.id)==n.ids.last()) && j<c.path.controls().len() && c.path.controls().len()>2 {
                        let mut pts=c.path.controls().to_vec();pts.remove(j);
                        let corners=c.path.corners().iter().filter(|&&i|i!=j).map(|&i|if i>j{i-1}else{i}).collect();
                        if let Ok(path)=NurbsPath::with_topology(pts,corners,c.path.is_periodic()){c.path=path;}
                    }
                }else{k.curves.retain(|v|!n.ids.contains(&v.id));n.ids.clear();}
            }
        }
        if old!=k {l.keys.insert(f,k);ui.ctx().request_repaint();}
    }
}

fn property_channels(curve:&Curve,probe:&mut Curve)->Vec<(String,f32)> {
    let mut base=curve.clone();
    let mut values=std::collections::BTreeMap::new();
    base.visit_channels(|name,v|{values.insert(name.to_string(),*v);});
    let mut result=Vec::new();
    probe.visit_channels(|name,v|{if let Some(&value)=values.get(&name.to_string()) {if value!=*v {result.push((format!("curve/{}/{name}",curve.id),value));}}});
    result
}

fn style_state(layer:&kc::Layer,frame:u32,curve:&Curve,probe:&mut Curve)->ui_scenic::motion::PropertyState {
    property_channels(curve,probe).iter().filter_map(|(name,_)|layer.scalar_channels.get(name)).map(|c|ui_scenic::motion::PropertyState::from_times(true,frame as f32,c.keys.times().map(|t|t.get()))).max().unwrap_or_default()
}
