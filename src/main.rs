#![cfg_attr(not(debug_assertions),windows_subsystem="windows")]
use eframe::egui::{self,Color32 as C,Pos2,Rect,Sense,Stroke,Ui,pos2,vec2};
use kinetic_core::{self as kc,Document,Scene,Layer,Playback,Vec2 as V};
use std::{path::PathBuf,time::Instant,io::Write};
mod stage;
mod sdf;
mod recents;
mod native_tool;
mod numeric_drag;
mod theme;
mod icons;
mod buttons;
use theme::{T,font,Type};
use icons::Icon;
use buttons::icon_button;
mod properties;
mod timeline;
mod motion_editor;
mod video;

const ACCENT:C=C::from_rgb(72,221,190);
fn main()->eframe::Result<()> {
    let icon=image::load_from_memory(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/", env!("MOTIONCRAFT_ICON")))).expect("embedded application icon").into_rgba8();
    let (width,height)=icon.dimensions();
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_icon(egui::IconData{rgba:icon.into_raw(),width,height}).with_inner_size([1350.,850.]).with_min_inner_size([880.,610.]),..Default::default()};
    eframe::run_native("MotionCraft",options,Box::new(|cc|{theme::restyle(&cc.egui_ctx,T);egui_extras::install_image_loaders(&cc.egui_ctx); 
        let mut editor=Editor{recents:recents::load(),..Default::default()};
        let requested=std::env::args_os().skip(1)
            .find(|arg|!arg.is_empty() && !arg.to_string_lossy().starts_with('-'))
            .map(PathBuf::from);
        if let Some(path)=requested.or_else(||editor.recents.first().filter(|p|p.is_file()).cloned()) {
            let path=std::path::absolute(&path).unwrap_or(path);
            editor.load(std::fs::read_to_string(&path),Some(path));
        }
        Ok(Box::new(editor))
    }))
}
#[derive(Clone,Copy,PartialEq)]
enum Pick {Bone(u64),Joint(u64),Fx(u64)}
enum Pending { Quit, New, Open(PathBuf), Demo }
#[derive(Default)]
struct Editor {
    sdf_cache:Vec<Option<sdf::Preview>>,
    video:video::VideoExport,
    recents:Vec<PathBuf>,
    pending:Option<Pending>,allow_close:bool,save_error:Option<String>,
    request_bones:bool,
    native:native_tool::Native,
    doc:Document,path:Option<PathBuf>,dirty:bool,status:String,
    scene:usize,layer:usize,fx:bool,frame:u32,playing:Option<Instant>,restore_rest_after_play:bool,cache:Vec<Playback>,
    fx_menu:Option<(usize,usize,u32,u64)>, pin_pick:Option<(usize,usize,u32,u64)>,
    bone_menu:Option<(usize,usize,u32,u64)>, mirror_pick:Option<(usize,usize,u32,u64)>,
    rest:bool,draw:bool,start:Option<(u64,V)>,pick:Option<Pick>,selected_bones:Vec<u64>,drag:Option<stage::Drag>,
    timeline_keys:Vec<(usize,bool,u32)>, timeline_drag:Option<(u32,i32)>,
    once:bool,grid_width:f32,scroll:f32,cell:f32,row_offset:usize,undo:Vec<Document>,redo:Vec<Document>,group:bool,zoom:f32,pan:egui::Vec2,
}
impl Editor {
    fn restore_play_mode(&mut self) {
        if self.playing.is_none() && std::mem::take(&mut self.restore_rest_after_play) {self.rest=true;}
    }
    fn stop_play(&mut self) {
        self.playing=None;
        self.restore_play_mode();
    }
    fn toggle_rest(&mut self) {
        if self.native.has_draft(){self.status="Finish the current NURBS first".into();return;}
        let next=!self.rest;
        self.reset_selection();
        self.rest=next;
    }
    fn reset_selection(&mut self) {
        self.timeline_keys.clear();self.timeline_drag=None;self.bone_menu=None;self.mirror_pick=None;self.fx_menu=None;self.pin_pick=None;
        self.native=Default::default();
        self.pick=None;self.selected_bones.clear();self.start=None;self.drag=None;self.draw=false;self.stop_play();
    }
    fn bone_tool(&mut self) {
        let scene=&mut self.doc.scenes[self.scene];
        if scene.layers[self.layer].sdf.is_some(){self.status="Select a source geometry layer to add bones".into();return}
        if scene.layers[self.layer].geometry {
            if scene.layers[self.layer].locked || !scene.layers[self.layer].visible {
                self.status="Show and unlock the geometry layer first".into();
                return
            }
            self.layer=scene.ensure_track(self.layer);
            self.cache.clear();
            self.reset_selection();
        }
        self.native=Default::default();
        self.start=match self.pick {Some(Pick::Joint(id))=>self.doc.scenes[self.scene].layers[self.layer].key(self.frame).rig.point(id).map(|p|(id,p)),_=>None};
        self.drag=None;self.stop_play();self.draw=true;self.rest=true;self.fx=false;
    }
    fn confirm_action(&mut self,ctx:&egui::Context) {
        if self.pending.is_none(){return}
        self.stop_play();
        let mut go=!self.dirty && !self.native.has_draft();
        if !go {
            let mut save=false;
            let mut save_as=false;
            let mut cancel=ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Escape));
            let name=self.path.as_ref().and_then(|p|p.file_name()).and_then(|s|s.to_str()).unwrap_or("Untitled");
            egui::Modal::new(egui::Id::unique("kc_save_changes")).show(ctx,|ui|{
                ui.set_width(380.);
                ui.heading("Unsaved changes");
                ui.label(format!("Save changes to {name} before closing?"));
                if self.native.has_draft(){ui.label("Saving will finish the current NURBS curve.");}
                if let Some(error)=&self.save_error {ui.colored_label(C::LIGHT_RED,error);}
                ui.separator();
                ui.horizontal(|ui|{
                    save=ui.button("Save").clicked();
                    if self.save_error.is_some(){save_as=ui.button("Save as…").clicked();}
                    go=ui.button("Don't Save").clicked();
                    cancel|=ui.button("Cancel").clicked();
                });
            });
            if cancel {
                self.pending=None;self.save_error=None;ctx.request_repaint();return
            }
            if save || save_as {
                self.status.clear();
                let backup=self.native.has_draft().then(||self.doc.clone());
                if let Err(error)=self.commit_draft_for_save(){
                    self.save_error=Some(error.into());ctx.request_repaint();return
                }
                self.dirty=true;
                self.save(save_as);
                if self.dirty {
                    if let Some(doc)=backup {self.doc=doc;}
                    if self.status.is_empty(){self.pending=None;self.save_error=None;}
                    else {self.save_error=Some(self.status.clone());}
                    ctx.request_repaint();return
                }
                if let Some(doc)=backup {
                    self.undo.push(doc);self.redo.clear();self.native=Default::default();
                }
                go=true;
            }
        }
        if go {
            self.save_error=None;
            match self.pending.take() {
                Some(Pending::Quit)=>{self.allow_close=true;ctx.send_viewport_cmd(egui::ViewportCommand::Close);}
                Some(Pending::New)=>*self=Self{recents:std::mem::take(&mut self.recents),frame:1,zoom:1.,..Default::default()},
                Some(Pending::Open(p))=>self.load(std::fs::read_to_string(&p),Some(p)),
                Some(Pending::Demo)=>self.load(Ok(include_str!("../examples/wberry.kinetic").into()),None),
                None=>{}
            }
            ctx.request_repaint();
        }
    }
    fn load(&mut self,data:Result<String,std::io::Error>,path:Option<PathBuf>) {
        match data.map_err(|e|e.to_string()).and_then(|s|serde_json::from_str::<Document>(&s).map_err(|e|e.to_string())) {
            Ok(mut doc) if doc.valid()=>{
                kc::curves::upgrade_pins(&mut doc);
                let mut renamed=false;
                for scene in &mut doc.scenes {
                    for i in 0..scene.layers.len() {if scene.layers[i].geometry && scene.layers[i].bone_track.is_none() {let track=scene.assigned_track(i);scene.layers[i].bone_track=track;renamed |= track.is_some();}}
                    renamed |= scene.unique_bone_names();renamed |= scene.unique_curve_names();
                }
                *self=Self{doc,path,recents:std::mem::take(&mut self.recents),frame:1,zoom:1.,..Default::default()};
                self.remember_file();
                self.dirty=renamed;
            }
            Ok(doc) if doc.scenes.iter().any(|s|!s.exclusive_tracks())=>self.status="Invalid Bones ownership: each rig must belong to only one Geometry layer".into(),
            Ok(_)=>self.status="Invalid scene, skeleton or format version".into(),
            Err(e)=>self.status=e,
        }
    }
    fn save(&mut self,as_new:bool) {
        let Some(mut path)=self.path.clone().filter(|_|!as_new).or_else(||rfd::FileDialog::new().add_filter("MotionCraft",&["kinetic"]).set_file_name("Scene.kinetic").save_file()) else{return};
        if path.extension().is_none(){path.set_extension("kinetic");}
        let write=||->Result<(),Box<dyn std::error::Error>>{
            if !self.doc.valid(){return Err("Invalid document".into())}
            let mut tmp=tempfile::NamedTempFile::new_in(path.parent().unwrap_or(std::path::Path::new(".")))?;
            serde_json::to_writer_pretty(&mut tmp,&self.doc)?;
            tmp.flush()?;tmp.as_file().sync_all()?;tmp.persist(&path)?;
            Ok(())
        };
        match write(){
            Ok(())=>{self.path=Some(path);self.dirty=false;self.status="Saved".into();self.remember_file();}
            Err(e)=>self.status=e.to_string(),
        }
    }
    fn history(&mut self,redo:bool) {
        let (src,dst)=if redo{(&mut self.redo,&mut self.undo)}else{(&mut self.undo,&mut self.redo)};
        if let Some(doc)=src.pop(){
            dst.push(std::mem::replace(&mut self.doc,doc));
            self.scene=self.scene.min(self.doc.scenes.len()-1);
            let s=&self.doc.scenes[self.scene];self.layer=self.layer.min(s.layers.len()-1);
            self.frame=self.frame.min(s.frames);self.fx=false;self.cache.clear();self.dirty=true;self.reset_selection();
        }
    }
    fn files(&mut self,ui:&mut Ui) {
        let save=ui.is_enabled() && ui.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::S));
        if save {self.save(false);}
        if ui.is_enabled() && !ui.ctx().egui_wants_keyboard_input(){
            if ui.input_mut(|i|i.consume_key(egui::Modifiers::COMMAND,egui::Key::Z)){self.history(false);}
            if ui.input(|i|!i.modifiers.command && i.key_pressed(egui::Key::V)){self.reset_selection();}
            if ui.input(|i|i.key_pressed(egui::Key::N) && !i.modifiers.command){self.activate_native(!ui.input(|i|i.modifiers.shift));}
            if ui.input(|i|i.key_pressed(egui::Key::B)){self.request_bones=true;}
        }
        egui::MenuBar::new().ui(ui,|ui|{
            ui.add_space(10.);
            ui.menu_button("File",|ui|{
                if ui.button("New").clicked(){ui.close();self.pending=Some(Pending::New);}
                if ui.button("Open").clicked() && let Some(p)=rfd::FileDialog::new().add_filter("MotionCraft",&["kinetic"]).pick_file(){
                    ui.close();self.pending=Some(Pending::Open(p));
                }
                self.recent_menu(ui);
                if ui.button("Wberry demo").clicked(){ui.close();self.pending=Some(Pending::Demo);}
                ui.separator();
                if ui.button("Save").clicked(){ui.close();self.save(false);}
                if ui.button("Save as").clicked(){ui.close();self.save(true);}
                ui.separator();
                ui.menu_button("Export",|ui|{if ui.button("Video…").clicked(){self.open_video();ui.close();}});
                ui.separator();
                if ui.button("Exit").clicked(){ui.close();self.pending=Some(Pending::Quit);}
            });
            ui.menu_button("Edit",|ui|{
                if ui.button("Undo    Ctrl+Z").clicked(){self.history(false);ui.close();}
                if ui.button("Redo").clicked(){self.history(true);ui.close();}
            });
            ui.menu_button("View",|ui|{
                if ui.button("Fit in Window").clicked(){self.zoom=1.;self.pan=egui::Vec2::ZERO;ui.close();}
                for z in [0.5,1.,2.] {if ui.button(format!("{}% of fit",100.*z)).clicked(){self.zoom=z;ui.close();}}
            });
            ui.menu_button("Insert",|ui|{
                if ui.button("Bone tool    B").clicked(){self.request_bones=true;ui.close();}
                if ui.button("Scene").clicked(){self.undo.push(self.doc.clone());self.redo.clear();self.scene=self.doc.scenes.len();self.doc.scenes.push(Scene::new(self.scene+1));self.frame=1;self.layer=0;self.fx=false;self.reset_selection();self.cache.clear();self.dirty=true;ui.close();}
            });
            ui.menu_button("Modify",|ui|{
                if ui.selectable_label(self.rest,"T-pose    T").clicked(){self.toggle_rest();ui.close();}
            });
            ui.menu_button("Control",|ui|{
                let play=ui.button("Play / Stop");
                if play.clicked_by(egui::PointerButton::Primary){self.toggle_play();ui.close();}
                ui.checkbox(&mut self.once,"Play once");
            });
            ui.menu_button("Help",|ui|{
                ui.label("B    Draw bones • Right click to finish");
                ui.label("V    Select • F6    Insert keyframe");
                ui.label("Alt drag    Rotate • Shift drag    Scale");
                ui.label("Middle drag    Pan • Wheel    Zoom");
            });
        });
        let name=self.path.as_ref().and_then(|p|p.file_name()).and_then(|n|n.to_str()).unwrap_or("Untitled");
        let (r,_)=ui.allocate_exact_size(vec2((name.chars().count() as f32*8.+52.).min(ui.available_width()),30.),Sense::hover());
        let close_r=Rect::from_center_size(pos2(r.right()-14.,r.center().y),vec2(20.,20.));
        let close=ui.interact(close_r,ui.scope_id().with("close"),Sense::click());
        let p=ui.painter();
        p.rect_filled(r,theme::SQUARE,T.panel);
        theme::accent_bar(p,Rect::from_min_max(r.left_top(),pos2(r.right(),r.top()+2.)));
        let mut left=r.left()+10.;
        if self.dirty {p.circle_filled(pos2(left+3.5,r.center().y),3.5,T.accent);left+=12.;}
        p.with_clip_rect(r.intersect(Rect::from_min_max(r.min,close_r.left_bottom()))).text(pos2(left,r.center().y),egui::Align2::LEFT_CENTER,name,font(Type::Body),T.text);
            if close.hovered() {
                p.rect_filled(close_r, T.rc(), T.hover);
            }
            let (c, d) = (close_r.center(), 4.0);
            let ink = Stroke::new(1.5, if close.hovered() || close.has_focus() { T.icon_hot } else { T.icon });
            p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], ink);
            p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], ink);
        if close.clicked(){self.pending=Some(Pending::New);}
    }
}
impl eframe::App for Editor {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        numeric_drag::raw_input(ctx, raw);
    }
    fn ui(&mut self,ui:&mut egui::Ui,_:&mut eframe::Frame){
        let ctx=ui.ctx().clone();
        // Capture focus before text editors can surrender it on Enter.
        let keyboard_owned=ctx.egui_wants_keyboard_input();
        let mode_before=self.rest;
        if self.frame==0 {self.frame=1;self.zoom=1.;}
        if self.allow_close {return}
        if ctx.input(|i|i.viewport().close_requested()) {
            if self.pending.is_none() && !self.dirty && !self.native.has_draft(){return}
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.pending.is_none(){self.pending=Some(Pending::Quit);}
        }
        self.restore_play_mode();
        if self.pending.is_some(){ui.disable();}
        let graph_focus=ctx.data(|d|d.get_temp::<egui::Id>(egui::Id::unique("kc_graph_focus"))).is_some_and(|id|ctx.memory(|m|m.has_focus(id)));
        if self.pending.is_none() && (!keyboard_owned || graph_focus) && ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::T)) {
            self.toggle_rest();ctx.request_repaint();
        }
        if self.pending.is_none() && !self.native.build && !ctx.egui_wants_keyboard_input() && ctx.input(|i|i.key_pressed(egui::Key::Escape)){self.reset_selection();}
        egui::Panel::top("file").frame(egui::Frame::NONE.fill(T.chrome)).show(ui,|ui|self.files(ui));
        let before=self.doc.clone();
        if std::mem::take(&mut self.request_bones){self.bone_tool();}
        egui::Panel::bottom("info").show(ui,|ui|{
            ui.horizontal(|ui|{
                ui.colored_label(ACCENT,"Stable IK");
                ui.label(if self.native.build{"C • Closed   Del • Undo point   Enter / Esc / RMB • Finish"}else if self.native.edit{"Ctrl drag • Weight   Shift click • Multi-select"}else if self.draw{"Click to add joints. Right click to finish."}else{"Click to select, drag to move. Alt: rotate, Shift: scale."});
                ui.separator();ui.label(&self.status);
            });
        });
        egui::Panel::left("tools").exact_size(48.).resizable(false).show(ui,|ui|{
            if buttons::tool(ui,Icon::Select,!self.draw && !self.native.build && !self.native.edit,"Selection tool (V)").clicked(){self.reset_selection();}
            if buttons::tool(ui,Icon::Bone,self.draw,"Bone tool (B)").clicked(){self.bone_tool();}
            if buttons::tool(ui,Icon::Nurbs,self.native.build,"Build NURBS (N)").clicked(){self.activate_native(true);}
            if buttons::tool(ui,Icon::NurbsEdit,self.native.edit,"Edit NURBS (Shift+N)").clicked(){self.activate_native(false);}
            if buttons::tool(ui,Icon::Sdf,false,"Создать SDF · Create SDF from selected NURBS").clicked(){self.create_sdf();}
            ui.separator();
            if buttons::tool(ui,Icon::Pose,self.rest,"T-pose (T)").clicked(){self.toggle_rest();ctx.request_repaint();}
            if buttons::tool(ui,Icon::Zoom,false,"Fit in Window").clicked(){self.zoom=1.;self.pan=egui::Vec2::ZERO;}
        });
        // Resolve pinned targets before Properties samples the current pose.
        if !self.rest {
            let layers=&self.doc.scenes[self.scene].layers;
            self.cache.resize_with(layers.len(),Playback::default);
            kc::curves::advance_pins(layers,&mut self.cache,self.frame,self.doc.fps);
        }
        let properties_before=self.doc.clone();
        let properties_max=(ui.available_width()-360.).clamp(255.,720.);
        egui::Panel::right("properties").default_size(350.).size_range(255.0..=properties_max).show(ui,|ui|{
            dock_title(ui,"Properties",false);
            ui.separator();
            egui::ScrollArea::vertical().show(ui,|ui|self.properties(ui));
        });
        for (layer,old) in self.doc.scenes[self.scene].layers.iter_mut().zip(&properties_before.scenes[self.scene].layers){layer.finish_user_edit(old,self.frame,self.rest);}
        self.restore_play_mode();
        // Keep the divider independent of the minimum size requested by timeline widgets.
        let height_id=egui::Id::unique("kc_timeline_height");
        let max_height=(ui.available_height()-100.).max(1.);
        let min_height=246_f32.min(max_height);
        let requested=ctx.data(|d|d.get_temp::<f32>(height_id)).unwrap_or(280.);
        let height=requested.clamp(min_height,max_height);
        egui::Panel::bottom("time").resizable(false).exact_size(height).show(ui,|ui|{
            ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
            let panel_rect=ui.max_rect();
            ui.set_max_height(panel_rect.height());
            let (grip,response)=ui.allocate_exact_size(vec2(ui.available_width().max(0.),6.),Sense::drag());
            let response=response.on_hover_and_drag_cursor(egui::CursorIcon::ResizeVertical);
            ui.painter().rect_filled(grip,0.,if response.hovered() || response.dragged(){T.accent_dim}else{T.separator});
            if response.dragged(){
                let next=(height-ui.input(|i|i.pointer.delta().y)).clamp(min_height,max_height);
                ctx.data_mut(|d|d.insert_temp(height_id,next));
                ctx.request_repaint();
            }
            let id=egui::Id::unique("kc_motion_tab");
            let mut motion=ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false);
            let base=T.panel;
            let header=self.doc.scenes.get(self.scene).and_then(|s|s.layers.get(self.layer)).and_then(|l|if self.fx{l.fx_header_color}else{l.header_color}).map_or(base,|tint|{
                let mix=|a:u8,b:u8|(0.7*a as f32+0.3*b as f32).round() as u8;
                C::from_rgb(mix(base.r(),tint[0]),mix(base.g(),tint[1]),mix(base.b(),tint[2]))
            });
            egui::Frame::NONE.fill(header).show(ui,|ui|{
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui|{ui.selectable_value(&mut motion,false,"Timeline");ui.selectable_value(&mut motion,true,"Motion Editor");});
            });
            ctx.data_mut(|d|d.insert_temp(id,motion));
            let body=Rect::from_min_max(ui.cursor().min,panel_rect.max);
            let mut child=ui.new_child(egui::UiBuilder::new().max_rect(body));
            child.set_clip_rect(body.intersect(ui.clip_rect()));
            self.transport(&mut child,keyboard_owned,motion);
            if motion {self.motion_editor(&mut child);} else {self.timeline(&mut child);}
            ui.allocate_rect(body,Sense::hover());
        });
        self.restore_play_mode();
        if before!=self.doc {self.cache.clear();}
        let stage_before=self.doc.clone();
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(T.pasteboard)).show(ui,|ui|self.stage(ui));
        for (layer,old) in self.doc.scenes[self.scene].layers.iter_mut().zip(&stage_before.scenes[self.scene].layers){layer.finish_user_edit(old,self.frame,self.rest);}
        if before!=self.doc {self.doc.scenes[self.scene].unique_bone_names();self.doc.scenes[self.scene].unique_curve_names();}
        let down=ctx.input(|i|i.pointer.primary_down());
        if before!=self.doc {
            if !self.group {
                if self.undo.len()>=64 {self.undo.remove(0);}
                self.undo.push(before);
            }
            self.group=down;self.redo.clear();self.dirty=true;self.cache.clear();self.stop_play();
            self.status.clear();ctx.request_repaint();
        }
        if !down {self.group=false;self.drag=None;}
        self.restore_play_mode();
        self.confirm_action(&ctx);
        self.video_dialog(&ctx);
        if mode_before!=self.rest {ctx.request_repaint();}
        let file=self.path.as_ref().and_then(|p|p.file_name()).and_then(|p|p.to_str()).unwrap_or("Untitled");
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("MotionCraft   /   {file}{}   [{}]",if self.dirty{" *"}else{""},include_str!("../REVISION").trim())));
    }
}

// Single-panel adaptation of AniCraft dock_ui::tab_widget.
fn dock_title(ui:&mut Ui,name:&str,bottom:bool){
    let galley=ui.painter().layout_no_wrap(name.into(),font(Type::Heading),T.text);
    let (r,_)=ui.allocate_exact_size(vec2(galley.rect.width()+20.,28.),Sense::hover());
    let p=ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    if bottom {p.rect_filled(r,T.rc(),T.accent_dim);}
    else {theme::accent_bar(&p,Rect::from_min_max(pos2(r.left()+6.,r.bottom()-2.),pos2(r.right()-6.,r.bottom())));}
    p.galley_with_override_text_color(pos2(r.left()+10.,r.center().y-galley.rect.height()*0.5),galley,theme::color(Type::Heading));
}
