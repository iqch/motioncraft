//! AC-R417 timeline ruler, layered cells, held spans, tween arrows and playhead.
use super::*;
use egui::{Align2,StrokeKind};
use theme::{TARGET,SQUARE,color};
use std::time::Duration;
#[derive(Clone)]
struct InlineRename { scene:usize, layer:usize, original:String, text:String, focus:bool }
const ROW_H: f32 = TARGET;
const RULER_H: f32 = 24.0;
/// Frame cell width at 100 % zoom, and the zoom range (Ctrl+wheel over the frames, or the
/// slider in the timeline header).
pub const CELL_DEFAULT: f32 = 12.0;
pub const CELL_RANGE: std::ops::RangeInclusive<f32> = 3.0..=48.0;
/// Width of the playhead's number flag (wider only for long frame numbers).
const HEAD_W: f32 = 22.0;

/// Room before frame 1: what the playhead's flag needs when centred on frame 1, plus `extra`
/// points. Fixed on screen: it shrinks to a hairline once frames are wider than the flag, and
/// never grows with the zoom.
fn start_pad(cell_w: f32, extra: f32) -> f32 {
    (HEAD_W * 0.5 - cell_w * 0.5).max(0.0) + 1.0 + extra
}

/// The pixel column through the middle of a frame whose cell starts at `cell_left`: ruler
/// ticks, their numbers and the playhead line all use it, so they always line up.
fn frame_center(cell_left: f32, cell_w: f32) -> f32 {
    (cell_left + cell_w * 0.5).round() + 0.5
}
impl Editor {
    pub(super) fn toggle_play(&mut self){
        if self.playing.is_some(){self.stop_play();}else{
            if self.native.has_draft(){self.status="Finish the current NURBS first".into();return;}
            self.timeline_drag=None;self.bone_menu=None;self.mirror_pick=None;self.fx_menu=None;self.pin_pick=None;
            self.start=None;self.drag=None;self.draw=false;
            self.restore_rest_after_play=self.rest;self.rest=false;self.playing=Some(Instant::now());
        }
    }
    fn seek(&mut self,n:u32){
        self.frame=n.clamp(1,self.doc.scenes[self.scene].frames);
        self.stop_play();self.start=None;self.drag=None;
    }
    pub(super) fn transport(&mut self,ui:&mut Ui,keyboard_owned:bool,motion:bool) {
        let frames=self.doc.scenes[self.scene].frames.max(1);
        let graph=ui.data(|d|d.get_temp::<egui::Id>(egui::Id::unique("kc_graph_focus")));
        let graph_focused=motion && graph.is_some_and(|id|ui.memory(|m|m.has_focus(id)));
        if ui.is_enabled() && !self.native.has_draft()
            && (graph_focused || (!keyboard_owned && !ui.ctx().egui_wants_keyboard_input())) {
            let key=|k|ui.input_mut(|i|i.consume_key(egui::Modifiers::NONE,k));
            if key(egui::Key::Space) {self.toggle_play();}
            if key(egui::Key::Comma){self.seek(self.frame.saturating_sub(1));}
            if key(egui::Key::Period){self.seek(self.frame.saturating_add(1));}
        }
        if let Some(t)=self.playing {
            let tick=Duration::from_secs_f64(1./self.doc.fps as f64);
            if t.elapsed()>=tick {if self.once && self.frame==frames {self.stop_play();}else{self.frame=self.frame%frames+1;self.playing=Some(t+tick);}}
            if let Some(t)=self.playing {ui.ctx().request_repaint_after(tick.saturating_sub(t.elapsed()));}
        }

    }
    pub(super) fn timeline(&mut self,ui:&mut Ui) {
        ui.horizontal(|ui|{
            let mut selected=self.scene;
            egui::ComboBox::from_id_salt("scene").selected_text(&self.doc.scenes[selected].name).show_ui(ui,|ui|{
                for (i,s) in self.doc.scenes.iter().enumerate(){ui.selectable_value(&mut selected,i,&s.name);}
            });
            if ui.button("+ Scene").clicked(){selected=self.doc.scenes.len();self.doc.scenes.push(Scene::new(selected+1));}
            let delete=self.doc.scenes.len()>1 && ui.button("Delete scene").clicked();
            if delete {self.doc.scenes.remove(self.scene);selected=0;}
            if selected!=self.scene || delete {
                self.scene=selected;self.layer=0;self.fx=false;self.frame=1;self.scroll=0.;self.row_offset=0;self.cache.clear();self.reset_selection();
            }
            ui.separator();
            let scene=&self.doc.scenes[self.scene];
            let l=&scene.layers[self.layer];
            let mut path=l.name.clone();
            if !l.geometry {
                if let Some((_,owner))=scene.layers.iter().enumerate().find(|(i,owner)|owner.geometry && scene.assigned_track(*i)==Some(self.layer)) {path=format!("{} / {}",owner.name,path);}
            }
            if self.fx {path.push_str(" / Effectors");}
            ui.label(&path).on_hover_text(&path);

        });
        let frames=self.doc.scenes[self.scene].frames;
        let renaming=ui.data(|d|d.get_temp::<InlineRename>(egui::Id::unique("mc_inline_layer_rename"))).is_some();
        ui.horizontal_wrapped(|ui|{
            ui.spacing_mut().item_spacing.x=4.;
            if icon_button(ui,"First frame",None,Icon::First).clicked(){self.seek(1);}
            if icon_button(ui,"Previous frame",None,Icon::Prev).clicked(){self.seek(self.frame-1);}
            let playing=self.playing.is_some();
            let play=icon_button(ui,"Play / Stop (Space)",Some(playing),if playing{Icon::Pause}else{Icon::Play});
            if play.clicked_by(egui::PointerButton::Primary) {self.toggle_play();ui.ctx().request_repaint();}
            if icon_button(ui,"Next frame",None,Icon::Next).clicked(){self.seek(self.frame+1);}
            if icon_button(ui,"Last frame",None,Icon::Last).clicked(){self.seek(frames);}
            if icon_button(ui,"Loop playback",Some(!self.once),Icon::Loop).clicked(){self.once=!self.once;}
            ui.separator();
            let mut f=self.frame;
            if ui.add(crate::numeric_drag::DragValue::new(&mut f).range(1..=frames)).changed(){self.seek(f);}
            ui.add(crate::numeric_drag::DragValue::new(&mut self.doc.fps).range(1..=240).suffix(" fps"));
            ui.monospace(format!("{:.2} s",(self.frame-1) as f32/self.doc.fps as f32));
            ui.separator();
            let l=&mut self.doc.scenes[self.scene].layers[self.layer];
            ui.add_enabled_ui(if self.fx{!l.fx_locked}else{!l.locked},|ui|{
                let f=self.frame;
                let add=icon_button(ui,"Insert keyframe (F6)",None,Icon::InsertKeyframe).clicked() || (ui.is_enabled() && !renaming && !ui.ctx().egui_wants_keyboard_input() && ui.input(|i|i.key_pressed(egui::Key::F6)&& !i.modifiers.shift));
                let del=f>1 && (icon_button(ui,"Remove keyframe (Shift+F6)",None,Icon::Trash).clicked() || (ui.is_enabled() && !renaming && !ui.ctx().egui_wants_keyboard_input() && ui.input(|i|i.key_pressed(egui::Key::F6)&& i.modifiers.shift)));
                if self.fx {
                    if add && !l.controls.contains_key(&f) {let k=l.fx(f);l.controls.insert(f,k);}
                    if del {l.controls.remove(&f);}
                    if let Some((_,k))=l.controls.range_mut(..=f).next_back(){crate::motion_editor::mode(ui,&mut k.tween,&mut k.motion);}
                }else{
                    if add && !l.keys.contains_key(&f) {let k=l.key(f);l.keys.insert(f,k);}
                    if del {l.keys.remove(&f);}
                    if let Some((_,k))=l.keys.range_mut(..=f).next_back(){crate::motion_editor::mode(ui,&mut k.tween,&mut k.motion);}
                }
                if add || del {self.timeline_keys.clear();self.timeline_drag=None;self.start=None;self.pick=None;self.selected_bones.clear();}
            });
        });
        self.grid(ui);
        ui.horizontal(|ui|{
            if icon_button(ui,"Create or select bones for this geometry (B)",None,Icon::Bone).clicked(){
                self.bone_tool();
            }
            if icon_button(ui,"New geometry layer",None,Icon::Plus).clicked(){
                let layers=&mut self.doc.scenes[self.scene].layers;
                self.layer=layers.len();
                let mut l=Layer::new(true);
                l.name=format!("Geometry {}",1+layers.iter().filter(|l|l.geometry).count());
                layers.push(l);self.fx=false;self.reset_selection();self.row_offset=usize::MAX;
            }
            let layers=&mut self.doc.scenes[self.scene].layers;
            if icon_button(ui,"Delete active layer and its tracks (Undo available)",None,Icon::Trash).clicked() && layers.len()>1 && !layers[self.layer].locked && !layers[self.layer].fx_locked {
                let owner=layers.iter().position(|l|l.bone_track==Some(self.layer));
                layers.remove(self.layer);
                for l in layers.iter_mut(){
                    for c in l.controls.values_mut(){c.pins.retain(|_,p|{if p.layer==self.layer{return false}if p.layer>self.layer{p.layer-=1;}true});}
                    if let Some(s)=&mut l.sdf {s.remove_layer(self.layer);}
                    l.bone_track=l.bone_track.and_then(|i|match i.cmp(&self.layer){
                        std::cmp::Ordering::Less=>Some(i),
                        std::cmp::Ordering::Equal=>None,
                        std::cmp::Ordering::Greater=>Some(i-1),
                    });
                }
                for c in layers.iter_mut().flat_map(|l|l.keys.values_mut()).flat_map(|k|&mut k.curves){
                    if c.bind.as_ref().is_some_and(|b|b.layer==self.layer){c.bind=None;}
                    else if let Some(b)=&mut c.bind && b.layer>self.layer {b.layer-=1;}
                }
                self.layer=owner.map(|i|if i>self.layer{i-1}else{i}).unwrap_or(self.layer).min(layers.len()-1);self.fx=false;self.reset_selection();
            }
            let width=ui.available_width().max(0.);
            let max=(frames as f32*self.cell+start_pad(self.cell,0.)-self.grid_width).max(0.);
            let gap=ui.spacing().item_spacing.x;
            if width>=80.+gap {
                let zoom_width=(width*0.30).clamp(30.,90.);
                ui.spacing_mut().slider_width=(width-zoom_width-gap).max(1.);
                ui.add(egui::Slider::new(&mut self.scroll,0.0..=max).show_value(false)).on_hover_text("Scroll frames");
                ui.spacing_mut().slider_width=zoom_width;
                ui.add(egui::Slider::new(&mut self.cell,CELL_RANGE).show_value(false)).on_hover_text(format!("Frame width: {:.0}%",self.cell/CELL_DEFAULT*100.));
            }
        });
    }
    fn grid(&mut self,ui:&mut Ui){
        let footer=ui.spacing().interact_size.y+ui.spacing().item_spacing.y;
        let (resp,painter)=ui.allocate_painter(vec2(ui.available_width().max(0.),(ui.available_height()-footer).max(0.)),Sense::click_and_drag());
        let painter=painter.with_clip_rect(resp.rect.intersect(ui.clip_rect()));
        let body=resp.rect;
        let split=body.left()+(body.width()*0.35).clamp(180.,282.).min(body.width().max(0.));
        let grid=Rect::from_min_max(pos2(split,body.top()),body.max);
        self.grid_width=grid.width();
        let ruler=Rect::from_min_size(grid.min,vec2(grid.width(),RULER_H));
        let rows_top=ruler.bottom();
        let rh=ROW_H;
        let frames=self.doc.scenes[self.scene].frames;
        if self.cell==0. {self.cell=CELL_DEFAULT;}
        let groups=self.doc.scenes[self.scene].layer_groups();
        let layers=&mut self.doc.scenes[self.scene].layers;
        let mut rows=Vec::new();
        let mut boundaries=vec![0usize];
        for g in &groups {
            let hide_bones=g.iter().any(|&i|layers[i].geometry && layers[i].children_collapsed);
            for &i in g {
                if layers[i].geometry {rows.push((i,false));}
                else if !hide_bones {
                    rows.push((i,false));
                    if !layers[i].children_collapsed {rows.push((i,true));}
                }
            }
            boundaries.push(rows.len());
        }
        let rename_id=egui::Id::unique("mc_inline_layer_rename");
        let mut rename=ui.data(|d|d.get_temp::<InlineRename>(rename_id)).filter(|r|r.scene==self.scene && layers.get(r.layer).is_some_and(|l|l.name==r.original));
        let drag_id=resp.id.with(("layer_reorder",self.scene));
        let mut layer_drag=ui.data(|d|d.get_temp::<usize>(drag_id));
        if !resp.dragged() && !resp.drag_stopped(){layer_drag=None;}

        if resp.hovered(){
            let (wheel,ctrl)=ui.input(|i|(i.smooth_scroll_delta,i.modifiers.ctrl));
            if ctrl {self.cell=(self.cell*(wheel.y*0.003).exp()).clamp(3.,48.);}
            else {self.scroll-=wheel.x;self.row_offset=self.row_offset.saturating_add_signed(-wheel.y.signum() as isize * (wheel.y!=0.) as isize);}
        }
        let cell_w=self.cell;
        let pad=start_pad(cell_w,0.);
        let visible_cols=(grid.width()/cell_w).ceil() as u32+1;
        if self.playing.is_some(){
            let x=(self.frame-1) as f32*cell_w;
            if x<self.scroll || x+cell_w+pad>self.scroll+grid.width(){self.scroll=x;}
        }
        self.scroll=self.scroll.clamp(0.,(frames as f32*cell_w+pad-grid.width()).max(0.));
        let origin=grid.left()+pad-self.scroll;
        let x_of=|f:u32|origin+f as f32*cell_w;
        let first=(self.scroll/cell_w) as u32;
        let gp=painter.with_clip_rect(grid);
        painter.rect_filled(body,0.,T.panel);
        painter.rect_filled(Rect::from_min_max(body.min,ruler.right_bottom()),0.,T.panel_alt);
        painter.text(body.min+vec2(4.,4.),Align2::LEFT_TOP,"Layers",font(Type::Heading),T.text);
        let cap=((body.bottom()-rows_top)/rh).floor().max(0.) as usize;
        self.row_offset=self.row_offset.min(rows.len().saturating_sub(cap));
        if let Some(m)=resp.hover_pos().filter(|m|m.y>=rows_top && m.x<split){
            let offset=split-m.x;
            if offset<108. {
                let hint=if offset<30.{"Lock / unlock layer"}else if offset<56.{"Show / hide layer"}else if offset<82.{"Layer colour"}else{"Renderable: include in video export"};
                resp.clone().on_hover_text(hint);
            }
        }
        let press=resp.interact_pointer_pos().filter(|_|resp.clicked()||resp.dragged());
        let frame_at=|x:f32|(((x-origin)/cell_w).floor() as u32+1).min(frames);
        let key_at=|m:Pos2|->Option<(usize,bool,u32)>{
            if m.x<split || m.y<rows_top{return None}
            let &(i,fx)=rows.get(self.row_offset+((m.y-rows_top)/rh) as usize)?;
            let f=frame_at(m.x);let l=&layers[i];
            (if fx{l.controls.contains_key(&f)}else{l.keys.contains_key(&f)}).then_some((i,fx,f))
        };
        if rename.is_none() && ui.is_enabled() && resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(m)=resp.interact_pointer_pos(){
                let start=ui.input(|i|i.pointer.press_origin()).unwrap_or(m-resp.drag_delta());
                if start.x<split-108. && start.y>=rows_top {
                    if let Some(&(i,_))=rows.get(self.row_offset+((start.y-rows_top)/rh) as usize) {
                        layer_drag=groups.iter().position(|g|g.contains(&i));
                        self.timeline_drag=None;self.playing=None;
                    }
                } else if let Some(k)=key_at(start){
                    if !self.timeline_keys.contains(&k){if !ui.input(|i|i.modifiers.shift||i.modifiers.ctrl){self.timeline_keys.clear();}self.timeline_keys.push(k);}
                    self.timeline_drag=Some((k.2,0));self.playing=None;
                }
            }
        }
        if ui.is_enabled() && resp.clicked() {
            if let Some(m)=resp.interact_pointer_pos(){
                if let Some(k)=key_at(m){
                    let (shift,ctrl)=ui.input(|i|(i.modifiers.shift,i.modifiers.ctrl));
                    if ctrl {if let Some(j)=self.timeline_keys.iter().position(|v|*v==k){self.timeline_keys.remove(j);}else{self.timeline_keys.push(k);}}
                    else if shift {if !self.timeline_keys.contains(&k){self.timeline_keys.push(k);}}
                    else {self.timeline_keys=vec![k];}
                }else if m.x>=split {self.timeline_keys.clear();}
            }
        }
        if let Some((anchor,delta))=&mut self.timeline_drag {
            if let Some(m)=resp.interact_pointer_pos(){*delta=frame_at(m.x) as i32-*anchor as i32;}
            let d=*delta;
            let valid=d!=0 && self.timeline_keys.iter().all(|&(i,fx,f)|{
                let l=&layers[i];let n=f as i64+d as i64;
                if f==1 || n<2 || n>frames as i64 || (if fx{l.fx_locked}else{l.locked}) {return false}
                let n=n as u32;
                let exists=if fx{l.controls.contains_key(&n)}else{l.keys.contains_key(&n)};
                !exists || self.timeline_keys.contains(&(i,fx,n))
            });
            if resp.drag_stopped(){
                if valid && ui.is_enabled(){
                    let mut selected=self.timeline_keys.clone();
                    selected.sort_by_key(|k|k.2);if d>0{selected.reverse();}
                    for (i,fx,f) in selected {let n=(f as i64+d as i64) as u32;let l=&mut layers[i];if fx{if let Some(k)=l.controls.remove(&f){l.controls.insert(n,k);}}else if let Some(k)=l.keys.remove(&f){l.keys.insert(n,k);}}
                    for k in &mut self.timeline_keys{k.2=(k.2 as i64+d as i64) as u32;}
                    self.frame=(self.frame as i64+d as i64).clamp(1,frames as i64) as u32;self.cache.clear();
                }
                self.timeline_drag=None;
            }
        }
        if layer_drag.is_none() && self.timeline_drag.is_none() && let Some(m)=press.filter(|m|m.x>=split){
            self.frame=frame_at(m.x);self.playing=None;self.start=None;self.drag=None;
        }
    let step = [1u32, 2, 5, 10, 20, 50, 100, 200, 500].into_iter().find(|s| *s as f32 * cell_w >= 28.0).unwrap_or(1000);
    let minor = if cell_w >= 6.0 { 1 } else { step / 5 }.max(1);
    for f in first..first + visible_cols + 1 {
        let x = x_of(f);
        let n = f + 1;
        // Ticks and numbers sit on the frame's centre, where the playhead line and the
        // keyframe dots are, so "1" is exactly under the playhead on frame 1 at any zoom.
        let cx = frame_center(x, cell_w);
        if n % step == 0 || n == 1 {
            gp.line_segment([pos2(cx, ruler.bottom() - 6.0), pos2(cx, ruler.bottom())], Stroke::new(1.0, T.text_faint));
            gp.text(pos2(cx, ruler.top() + 3.0), Align2::CENTER_TOP, n.to_string(), font(Type::DataSmall), color(Type::DataSmall));
        } else if n % minor == 0 {
            gp.line_segment([pos2(cx, ruler.bottom() - 3.0), pos2(cx, ruler.bottom())], Stroke::new(1.0, T.border));
        }
    }

        let mut rename_visible=false;
        for (row,&(i,fx)) in rows.iter().skip(self.row_offset).take(cap).enumerate(){
            let y=rows_top+row as f32*rh;
            let child=layers.iter().any(|l|l.geometry && l.bone_track==Some(i));
            let has_children=!fx && (!layers[i].geometry || groups.iter().any(|g|g.contains(&i) && g.iter().any(|&j|!layers[j].geometry)));
            let l=&mut layers[i];
            let is_active=i==self.layer && fx==self.fx;
            let left=Rect::from_min_max(pos2(body.left(),y),pos2(split,y+rh));
            let base=if is_active{T.accent_dim}else{T.panel};
            let header=(if fx{l.fx_header_color}else{l.header_color}).map_or(base,|tint|{
                let mix=|a:u8,b:u8| (0.7*a as f32+0.3*b as f32).round() as u8;
                egui::Color32::from_rgb(mix(base.r(),tint[0]),mix(base.g(),tint[1]),mix(base.b(),tint[2]))
            });
            painter.rect_filled(left,0.,header);
            painter.rect_filled(Rect::from_min_size(left.min,vec2(4.,rh)),0.,T.span);
            let marker=|x:f32,icon|icons::paint(&painter,Rect::from_center_size(pos2(x,y+rh*0.5),vec2(16.,16.)),icon,T.icon);
            let indent=body.left()+if fx{47.}else if child{34.}else{21.};
            marker(indent,if l.geometry||fx{Icon::Layer}else{Icon::Bone});
            let fold_rect=Rect::from_center_size(pos2(indent-12.,y+rh*0.5),vec2(10.,rh));
            if has_children {
                let c=fold_rect.center();
                let points=if l.children_collapsed {vec![c+vec2(-2.,-4.),c+vec2(2.,0.),c+vec2(-2.,4.)]}else{vec![c+vec2(-4.,-2.),c+vec2(0.,2.),c+vec2(4.,-2.)]};
                painter.add(egui::Shape::line(points,Stroke::new(1.2,T.icon)));
            }
            let name_rect=Rect::from_min_max(pos2(indent+14.,y+2.),pos2((split-108.).max(indent+15.),y+rh-2.));
            if !fx && ui.is_enabled() && resp.double_clicked_by(egui::PointerButton::Primary) && resp.interact_pointer_pos().is_some_and(|m|name_rect.contains(m)) {
                rename=Some(InlineRename{scene:self.scene,layer:i,original:l.name.clone(),text:l.name.clone(),focus:true});
                layer_drag=None;self.timeline_drag=None;
            }
            if !fx && rename.as_ref().is_some_and(|r|r.layer==i) {
                rename_visible=true;
                let mut r=rename.take().unwrap();
                let cancel=ui.input_mut(|input|input.consume_key(egui::Modifiers::NONE,egui::Key::Escape));
                let enter=ui.input(|input|input.key_pressed(egui::Key::Enter));
                let field=ui.put(name_rect,egui::TextEdit::singleline(&mut r.text).id(rename_id.with((self.scene,i))).desired_width(name_rect.width()).char_limit(128));
                if r.focus {
                    field.request_focus();
                    if let Some(mut state)=egui::TextEdit::load_state(ui.ctx(),field.id){
                        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0),egui::text::CCursor::new(r.text.chars().count()))));
                        state.store(ui.ctx(),field.id);
                    }
                    r.focus=false;rename=Some(r);
                }else if cancel {field.surrender_focus();}
                else if enter || field.lost_focus() || ui.input(|input|input.pointer.any_pressed() && input.pointer.interact_pos().is_some_and(|m|!name_rect.contains(m))) {
                    field.surrender_focus();
                    if !r.text.trim().is_empty(){l.name=r.text;}
                }else{rename=Some(r);}
            }else{
                painter.with_clip_rect(Rect::from_min_max(left.min,pos2(split-108.,y+rh))).text(pos2(indent+14.,y+rh*0.5),Align2::LEFT_CENTER,if fx{"Effectors"}else{&l.name},font(Type::Body),T.text);
            }
            painter.text(pos2(split-95.,y+rh*0.5),Align2::CENTER_CENTER,"R",font(Type::Body),if if fx{l.fx_renderable}else{l.renders()}{T.accent_text}else{T.text_faint});
            if fx {marker(split-17.,if l.fx_locked{Icon::Lock}else{Icon::Unlock});}
            if !fx {
                marker(split-43.,if l.visible{Icon::Eye}else{Icon::EyeOff});
                marker(split-17.,if l.locked{Icon::Lock}else{Icon::Unlock});
            }
            let colour_rect=Rect::from_center_size(pos2(split-69.,y+rh*0.5),vec2(24.,rh));
            {
                let layer_colour=if fx{&mut l.fx_header_color}else{&mut l.header_color};
                let mut tint=layer_colour.unwrap_or([128,128,128]);
                let picker_id=egui::Id::new(("timeline_colour_picker",self.scene,i,fx));
                let mut colour_ui=ui.new_child(egui::UiBuilder::new().id_salt(("timeline_layer_colour",self.scene,i,fx)).max_rect(colour_rect).layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)));
                let swatch=egui::Color32::from_rgb(tint[0],tint[1],tint[2]);
                let swatch_rect=Rect::from_center_size(colour_rect.center(),vec2(13.,13.));
                let colour_response=colour_ui.interact(swatch_rect,picker_id.with("button"),egui::Sense::click()).on_hover_text("Choose layer colour");
                painter.rect_filled(swatch_rect,2.,swatch);
                painter.rect_stroke(swatch_rect,2.,Stroke::new(1.,if colour_response.hovered(){T.text}else{T.icon}),egui::StrokeKind::Inside);
                let mut opened=ui.data(|d|d.get_temp::<bool>(picker_id).unwrap_or(false));
                if colour_response.clicked(){opened=!opened;}
                colour_response.context_menu(|ui|{if ui.button("Reset colour").clicked(){*layer_colour=None;opened=false;ui.close();}});
                if opened {
                    let mut picked=swatch;
                    let mut done=false;
                    egui::Window::new("Layer colour").id(picker_id.with("window")).collapsible(false).resizable(false).default_pos(colour_response.rect.left_bottom()).open(&mut opened).show(ui.ctx(),|ui|{
                        if egui::color_picker::color_picker_color32(ui,&mut picked,egui::color_picker::Alpha::Opaque){
                            tint=[picked.r(),picked.g(),picked.b()];*layer_colour=Some(tint);
                        }
                        if ui.button("Done").clicked(){done=true;}
                    });
                    if done{opened=false;}
                }
                ui.data_mut(|d|d.insert_temp(picker_id,opened));
            }
            if layer_drag.is_none() && let Some(m)=press.filter(|m|m.y>=y && m.y<y+rh && !colour_rect.contains(*m)){
                if ui.is_enabled() && resp.clicked() && has_children && fold_rect.contains(m) {
                    l.children_collapsed=!l.children_collapsed;
                    self.timeline_drag=None;
                }
                else if resp.clicked() && m.x<split && m.x>=split-30. {if fx{l.fx_locked=!l.fx_locked;}else{l.locked=!l.locked;}self.drag=None;self.timeline_drag=None;}
                else if resp.clicked() && !fx && m.x<split && m.x>=split-56. {l.visible=!l.visible;}
                else if resp.clicked() && m.x>=split-108. && m.x<split-82. {if fx{l.fx_renderable=!l.fx_renderable;}else{l.renderable=Some(!l.renders());}}
                else {
                    if self.layer!=i || self.fx!=fx {self.draw=false;self.pick=None;self.selected_bones.clear();self.start=None;self.drag=None;}
                    self.layer=i;self.fx=fx;
                }
            }
            let cells=Rect::from_min_size(pos2(split,y),vec2(grid.width(),rh));
            let cp=gp.with_clip_rect(cells);
        cp.rect_filled(cells, 0.0, if is_active { T.row_active } else { T.panel });
        for f in first..first + visible_cols + 1 {
            let x = x_of(f);
            if (f + 1) % 5 == 0 && cell_w >= 6.0 {
                cp.rect_filled(Rect::from_min_size(pos2(x, y), vec2(cell_w, rh)), 0.0, T.cell_tint);
            }
            // Cell lines thin out with the ruler when zoomed out, so rows never turn to hatching.
            if (f + 1) % minor == 0 {
                cp.line_segment([pos2(x + cell_w - 0.5, y), pos2(x + cell_w - 0.5, y + rh)], Stroke::new(1.0, T.separator));
            }
        }

            let marks:Vec<_>=if fx{l.controls.iter().map(|(&n,k)|(n-1,k.tween,k.motion.is_some(),k.items.is_empty())).collect()}else{l.keys.iter().map(|(&n,k)|(n-1,k.tween,k.motion.is_some(),if l.geometry{l.sdf.is_none() && k.curves.is_empty()}else{k.rig.bones.is_empty()})).collect()};
            for (ki,&(start,tween,motion,empty)) in marks.iter().enumerate(){
                let end=marks.get(ki+1).map_or(frames,|m|m.0);
                if end<=first || start>first+visible_cols {continue}
                let (x0,x1)=(x_of(start),x_of(end));
                let span=Rect::from_min_max(pos2(x0,y+3.),pos2(x1-1.,y+rh-3.));
                let tweened=tween && !motion && ki+1<marks.len();
                let fill=if motion{T.tween_motion}else if tweened{T.tween}else if empty{T.span_empty}else{T.span};
            let mark = if empty && !tweened && !motion { T.text } else { T.ink };
            cp.rect_filled(span, SQUARE, fill);

                let kc=pos2(x0+cell_w*0.5,y+rh*0.5);
                if !motion && tweened && end-start>1 {
                let end = pos2(x1 - cell_w * 0.5 - 4.0, kc.y);
                cp.line_segment([kc + vec2(5.0, 0.0), end], Stroke::new(1.5, T.tween_line));
                cp.add(egui::Shape::convex_polygon(vec![end + vec2(0.0, -3.5), end + vec2(5.0, 0.0), end + vec2(0.0, 3.5)], T.tween_line, Stroke::NONE));
            } else if !motion && tween && end-start>1 {
                let mut x=(kc.x+6.).max(cells.left());
                let stop=(x1-6.).min(cells.right());
                while x<stop {
                    cp.line_segment([pos2(x,kc.y),pos2((x+3.).min(stop),kc.y)],Stroke::new(1.3,mark));
                    x+=6.;
                }
            } else if !motion && end-start > 1 {
                let er = Rect::from_center_size(pos2(x1 - cell_w * 0.5 - 1.0, kc.y + 2.0), vec2(5.0, 7.0));
                cp.rect_stroke(er, 0.0, Stroke::new(1.2, mark), StrokeKind::Inside);
            }
            if self.timeline_keys.contains(&(i,fx,start+1)) {
                cp.rect_stroke(Rect::from_min_size(pos2(x0,y+1.),vec2(cell_w,rh-2.)),0.,Stroke::new(2.,T.selection),StrokeKind::Inside);
                if let Some((_,d))=self.timeline_drag {let x=x0+d as f32*cell_w;cp.rect_stroke(Rect::from_min_size(pos2(x,y+1.),vec2(cell_w,rh-2.)),0.,Stroke::new(2.,T.accent_text),StrokeKind::Inside);}
            }
            if empty {
                cp.circle_stroke(kc, 3.5, Stroke::new(1.5, mark));
            } else {
                cp.circle_filled(kc, 4.0, mark);
            }

            }
            // One marker per time, restricted to this track and the visible range.
            let mut times=std::collections::BTreeSet::new();
            for (name,c) in &l.scalar_channels {
                if name.starts_with("effector/")!=fx {continue}
                times.extend(c.keys.range(first+1..=first+visible_cols+1).map(|(&t,_)|t));
            }
            for t in times {
                if t>frames {continue}
                let explicit=if fx{l.controls.contains_key(&t)}else{l.keys.contains_key(&t)};
                let center=pos2(x_of(t-1)+cell_w*0.5,if explicit{y+4.}else{y+rh*0.5});
                let r=if explicit{2.5}else{(cell_w*0.35).clamp(2.5,4.5)};
                cp.add(egui::Shape::convex_polygon(vec![center-vec2(0.,r),center+vec2(r,0.),center+vec2(0.,r),center-vec2(r,0.)],T.ink,Stroke::new(0.8,T.text)));
            }
        }
        if !rename_visible {rename=None;}
        ui.data_mut(|d|{if let Some(r)=rename{d.insert_temp(rename_id,r);}else{d.remove::<InlineRename>(rename_id);}});
        if let Some(source)=layer_drag.filter(|&i|i<groups.len()) {
            if let Some(m)=resp.interact_pointer_pos().or_else(||ui.input(|i|i.pointer.latest_pos())) {
                let target=self.row_offset as f32+(m.y-rows_top)/rh;
                let slot=boundaries.iter().enumerate().min_by(|(_,a),(_,b)|((**a as f32-target).abs()).total_cmp(&(**b as f32-target).abs())).map(|(i,_)|i).unwrap_or(0);
                let y=rows_top+(boundaries[slot] as f32-self.row_offset as f32)*rh;
                let top=rows_top+(boundaries[source] as f32-self.row_offset as f32)*rh;
                let bottom=rows_top+(boundaries[source+1] as f32-self.row_offset as f32)*rh;
                let overlay=painter.with_clip_rect(Rect::from_min_max(pos2(body.left(),rows_top),body.max));
                overlay.rect_filled(Rect::from_min_max(pos2(body.left(),top),pos2(body.right(),bottom)),0.,T.accent_dim.gamma_multiply(0.35));
                if slot!=source && slot!=source+1 && m.x>=body.left() && m.x<split && m.y>=rows_top && m.y<=body.bottom(){
                    overlay.line_segment([pos2(body.left(),y),pos2(body.right(),y)],Stroke::new(2.,T.accent_text));
                    if resp.drag_stopped() && ui.is_enabled(){
                        let mut reordered=groups.clone();let moved=reordered.remove(source);
                        reordered.insert(if slot>source{slot-1}else{slot},moved);
                        let order:Vec<_>=reordered.into_iter().flatten().collect();
                        let remap=self.doc.scenes[self.scene].reorder_layers(&order);
                        self.layer=remap[self.layer];
                        if let Some((scene,layer,_))=&mut self.native.owner {if *scene==self.scene {*layer=remap[*layer];}}
                        for k in &mut self.timeline_keys {k.0=remap[k.0];}
                        self.cache.clear();self.sdf_cache.clear();self.start=None;self.drag=None;
                        layer_drag=None;
                    }
                }
            }
        }
        if resp.drag_stopped(){layer_drag=None;}
        ui.data_mut(|d|{if let Some(i)=layer_drag{d.insert_temp(drag_id,i);}else{d.remove::<usize>(drag_id);}});
        let px=x_of(self.frame-1);
        if px+cell_w>grid.left() && px<grid.right(){
            let cx=frame_center(px,cell_w);
            let (label,role)=(self.frame.to_string(),Type::DataSmall);
        let tw = painter.layout_no_wrap(label.clone(), font(role), T.ink).rect.width();
        let head = Rect::from_center_size(pos2(cx, ruler.center().y), vec2((tw + 8.0).max(HEAD_W), RULER_H - 4.0));
        // The frame's band, centred on the same pixel column as the line and the flag: an odd
        // whole-pixel width around a half-pixel centre puts both edges on pixel boundaries,
        // equally far from the line.
        let band = (cell_w.round() as i32 | 1) as f32;
        painter.with_clip_rect(grid).rect_filled(Rect::from_min_max(pos2(cx - band * 0.5, rows_top), pos2(cx + band * 0.5, body.bottom())), 0.0, T.playhead.gamma_multiply(0.12));
        painter.with_clip_rect(grid).line_segment([pos2(cx, ruler.bottom()), pos2(cx, body.bottom())], Stroke::new(1.5, T.playhead));
        painter.with_clip_rect(grid).rect_filled(head, T.rc(), T.playhead);
        painter.with_clip_rect(grid).text(head.center(), Align2::CENTER_CENTER, label, font(role), T.ink);
    }

    }
}
