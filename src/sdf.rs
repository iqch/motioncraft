use super::*;
use kc::sdf::{Member,Sdf,Resolved,MAX_COMPONENTS};
use crate::numeric_drag::DragValue;

struct Tile {
    rect:Rect,
    texture:egui::TextureHandle,
    alpha:Vec<u8>,
    width:usize,
}
pub(super) struct Preview {
    field:Resolved,
    scale:f32,
    clip:[i32;4],
    tiles:Vec<Tile>,
    error:Option<String>,
}
pub(super) fn preview(slot:&mut Option<Preview>,field:Resolved,p:&egui::Painter,origin:Pos2,z:f32,mouse:Option<Pos2>)->Result<bool,String> {
    let r=p.clip_rect().translate(-origin.to_vec2());
    let clip=[r.left().floor() as i32,r.top().floor() as i32,r.right().ceil() as i32,r.bottom().ceil() as i32];
    if slot.as_ref().is_none_or(|v|v.field!=field || v.scale!=z || v.clip!=clip) {
        let mut tiles=Vec::new();
        let error=field.draw(z,clip,|x,y,im|{
            let size=[im.width as usize,im.height as usize];
            let image=egui::ColorImage::from_rgba_premultiplied(size,&im.pixels);
            tiles.push(Tile{
                rect:Rect::from_min_size(pos2(x as f32,y as f32),vec2(im.width as f32,im.height as f32)),
                alpha:im.pixels.chunks_exact(4).map(|c|c[3]).collect(),width:size[0],
                texture:p.ctx().load_texture("SDF Meta",image,egui::TextureOptions::LINEAR),
            });
        }).err();
        *slot=Some(Preview{field,scale:z,clip,tiles,error});
    }
    let Some(view)=slot else {return Ok(false)};
    if let Some(message)=&view.error {return Err(message.clone())}
    let mut hit=false;
    for t in &view.tiles {
        let rect=t.rect.translate(origin.to_vec2());
        p.image(t.texture.id(),rect,Rect::from_min_max(Pos2::ZERO,pos2(1.,1.)),C::WHITE);
        if let Some(m)=mouse.filter(|m|rect.contains(*m)) {
            let d=m-rect.min;
            hit |= t.alpha.get(d.y as usize*t.width+d.x as usize).is_some_and(|&a|a>8);
        }
    }
    Ok(hit)
}

impl Editor {
    pub(super) fn create_sdf(&mut self){
        let layers=&mut self.doc.scenes[self.scene].layers;
        let l=&layers[self.layer];
        if self.native.has_draft() || self.native.owner!=Some((self.scene,self.layer,self.frame))
            || !l.geometry || l.sdf.is_some() || l.locked || !l.visible || self.native.ids.is_empty() {
            self.status="Select NURBS with Shift first".into();return
        }
        let members:Vec<_>=l.key(self.frame).curves.iter().filter(|c|self.native.ids.contains(&c.id))
            .map(|c|Member::new(self.layer,c.id)).collect();
        if !(1..=MAX_COMPONENTS).contains(&members.len()) {
            self.status="Select 1–64 NURBS".into();return
        }
        let mut layer=Layer::new(true);
        let mut number=1;
        while layers.iter().any(|l|l.name==format!("SDF {number}")) {number+=1;}
        layer.name=format!("SDF {number}");
        layer.sdf=Some(Sdf::new(members));
        self.layer=layers.len();
        layers.push(layer);
        self.reset_selection();
        self.fx=false;
        self.row_offset=usize::MAX;
        self.status="SDF Meta · edit sources in Properties".into();
    }
    pub(super) fn sdf_properties(&mut self,ui:&mut Ui){
        let layers=&mut self.doc.scenes[self.scene].layers;
        // Include curves from other spans so a temporarily absent source remains editable.
        let mut tree=Vec::new();
        for (i,l) in layers.iter().enumerate().filter(|(_,l)|l.geometry && l.sdf.is_none()){
            let mut curves=std::collections::BTreeMap::new();
            for c in l.keys.values().flat_map(|k|&k.curves){
                curves.entry(c.id).or_insert_with(||(c.name.clone(),c.fill.unwrap_or(c.stroke),false));
            }
            for c in l.key(self.frame).curves {
                curves.insert(c.id,(c.name,c.fill.unwrap_or(c.stroke),true));
            }
            tree.push((i,l.name.clone(),curves));
        }
        let layer=&mut layers[self.layer];
        let locked=layer.locked;
        let Some(s)=layer.sdf.as_mut() else {return};
        ui.separator();
        ui.heading("SDF Meta");
        ui.add_enabled_ui(!locked,|ui|{
            let button=ui.button(format!("NURBS  {}/{}   ▾",s.members.len(),MAX_COMPONENTS));
            egui::Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui|{
                ui.set_min_width(225.);
                egui::ScrollArea::vertical().max_height(320.).show(ui,|ui|{
                    for (i,name,curves) in &tree {
                        egui::CollapsingHeader::new(name.as_str()).id_salt(("sdf_layer",i)).default_open(true).show(ui,|ui|{
                            for (&id,(label,_,_)) in curves {
                                let mut member=s.contains(*i,id);
                                ui.push_id(id,|ui|{
                                    if ui.add_enabled(member || s.members.len()<MAX_COMPONENTS,egui::Checkbox::new(&mut member,label.as_str())).changed(){
                                        if member {s.members.push(Member::new(*i,id));}
                                        else {s.members.retain(|m|m.layer!=*i || m.curve!=id);}
                                    }
                                });
                            }
                        });
                    }
                });
            });
            let mut remove=None;
            egui::ScrollArea::horizontal().id_salt("sdf_table").show(ui,|ui|{
                egui::Grid::new("sdf_members").spacing(vec2(5.,5.)).show(ui,|ui|{
                    for col in ["On","Layer / NURBS","Weight","Fill",""] {ui.small(col);}
                    ui.end_row();
                    for (idx,m) in s.members.iter_mut().enumerate(){
                        let source=tree.iter().find(|t|t.0==m.layer)
                            .and_then(|(_,l,cs)|cs.get(&m.curve).map(|c|(l,c)));
                        let (label,base)=match source {
                            Some((l,(name,color,active)))=>(format!("{l} / {name}{}",if *active {""}else{" (off frame)"}),*color),
                            None=>(format!("Missing {}/{}",m.layer+1,m.curve),[255;3]),
                        };
                        ui.checkbox(&mut m.enabled,"");
                        ui.add_sized([120.,22.],egui::Label::new(label.clone()).truncate()).on_hover_text(label);
                        ui.add_sized([52.,22.],DragValue::new(&mut m.weight).speed(0.01).range(-16.0..=16.0))
                            .on_hover_text("Negative weights subtract from the field");
                        ui.horizontal(|ui|{
                            let mut custom=m.fill.is_some();
                            if ui.checkbox(&mut custom,"").on_hover_text("Override fill").changed(){m.fill=custom.then_some(base);}
                            let mut color=m.fill.unwrap_or(base);
                            if ui.color_edit_button_srgb(&mut color).changed(){m.fill=Some(color);}
                        });
                        if ui.small_button("×").on_hover_text("Remove source").clicked(){remove=Some(idx);}
                        ui.end_row();
                    }
                });
            });
            if let Some(idx)=remove {s.members.remove(idx);}
            ui.separator();
            ui.label("Pixar / RiBlobby");
            ui.add(DragValue::new(&mut s.radius).range(0.01..=1e6).speed(0.25).prefix("Radius "));
            ui.add(DragValue::new(&mut s.threshold).range(0.01..=16.).speed(0.005).prefix("Threshold "));
            ui.add(DragValue::new(&mut s.detail).range(32..=256).prefix("Detail "));
            if !s.members.iter().any(|m|m.enabled && m.weight>0.) {ui.weak("Enable a positive source to show the field.");}
        });
    }
}
