#![cfg_attr(not(debug_assertions),windows_subsystem="windows")]
use eframe::egui::{self,Color32 as C,Pos2,Rect,Sense,Stroke,Ui,pos2,vec2};
use kinetic_core::{self as kc,Document,Scene,Layer,Playback,Vec2 as V};
use std::{path::PathBuf,time::Instant,io::Write};
mod stage;
mod sdf;
mod recents;
mod native_tool;
use ui_scenic::numeric_drag;
use ui_scenic::theme;
mod icons;
mod buttons;
use theme::{T,font,Type};
use icons::Icon;
use buttons::icon_button;
mod properties;
mod timeline;
mod motion_editor;
mod regions;
mod video;
mod scenic_io;
mod mdi;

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
        Ok(Box::new(mdi::Workspace::new(editor)))
    }))
}
#[derive(Clone,Copy,PartialEq)]
enum Pick {Bone(u64),Joint(u64),Fx(u64)}
enum Pending { Quit, Close, New, Open(PathBuf), Demo }
#[derive(Default)]
struct Editor {
    tab_id:u64, other_files:Vec<PathBuf>,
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
    once:bool,cell:f32,reveal_layer:bool,undo:Vec<Document>,redo:Vec<Document>,group:bool,zoom:f32,pan:egui::Vec2,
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
        self.bone_menu=None;self.mirror_pick=None;self.fx_menu=None;self.pin_pick=None;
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
                self.save(save_as);
                if self.dirty || self.native.has_draft() {
                    if self.status.is_empty(){self.pending=None;self.save_error=None;}
                    else {self.save_error=Some(self.status.clone());}
                    ctx.request_repaint();return
                }
                go=true;
            }
        }
        if go {self.allow_close=true;self.save_error=None;ctx.request_repaint();}
    }
    fn load(&mut self,data:Result<String,std::io::Error>,path:Option<PathBuf>) {
        match data.map_err(|e|e.to_string()).and_then(|s|scenic_io::decode(&s).map_err(|e|e.to_string())) {
            Ok(mut doc) if doc.valid()=>{
                kc::curves::upgrade_pins(&mut doc);
                let mut renamed=false;
                for scene in &mut doc.scenes {
                    for i in 0..scene.layers.len() {if scene.layers[i].geometry && scene.layers[i].bone_track.is_none() {let track=scene.assigned_track(i);scene.layers[i].bone_track=track;renamed |= track.is_some();}}
                    renamed |= scene.unique_bone_names();renamed |= scene.unique_curve_names();
                }
                scenic_io::normalize(&mut doc);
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
        self.status.clear();
        let name=self.path.as_ref().map(|p|p.with_extension("scenic")).and_then(|p|p.file_name().map(|s|s.to_string_lossy().into_owned())).unwrap_or_else(||"Scene.scenic".into());
        let Some(mut path)=self.path.clone().filter(|p|!as_new && p.extension().is_some_and(|e|e.eq_ignore_ascii_case("scenic")))
            .or_else(||rfd::FileDialog::new().add_filter("Scenic",&["scenic"]).set_file_name(name).save_file()) else{return};
        if path.extension().is_none(){path.set_extension("scenic");}
        if path.extension().is_none_or(|e|!e.eq_ignore_ascii_case("scenic")){
            self.status="Choose a .scenic filename".into();return
        }
        if self.other_files.iter().any(|p|mdi::same(p,&path)){self.status="Already open in another tab".into();return}
        let backup=self.doc.clone();
        let draft=self.native.has_draft();
        if self.native.has_draft() && self.doc.scenes[self.scene].protected(self.frame as f32){self.status="Locked timing region".into();return}
        if let Err(e)=self.commit_draft_for_save(){self.status=e.into();return}
        scenic_io::normalize(&mut self.doc);
        let write=||->Result<(),Box<dyn std::error::Error>>{
            if !self.doc.valid(){return Err("Invalid document".into())}
            let mut tmp=tempfile::NamedTempFile::new_in(path.parent().unwrap_or(std::path::Path::new(".")))?;
            tmp.write_all(scenic_io::encode(&self.doc)?.as_bytes())?;
            tmp.flush()?;tmp.as_file().sync_all()?;tmp.persist(&path)?;
            Ok(())
        };
        match write(){
            Ok(())=>{if draft {self.undo.push(backup);self.redo.clear();self.native=Default::default();}self.path=Some(path);self.dirty=false;self.status="Saved".into();self.remember_file();}
            Err(e)=>{self.doc=backup;self.status=e.to_string();},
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
                if ui.button("Open").clicked() && let Some(p)=rfd::FileDialog::new().add_filter("MotionCraft",&["scenic","kinetic"]).pick_file(){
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
                if ui.button("Close    Ctrl+W").clicked(){ui.close();self.pending=Some(Pending::Close);}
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
                if ui.button("Scene").clicked(){self.undo.push(self.doc.clone());self.redo.clear();self.scene=self.doc.scenes.len();self.doc.scenes.push(Scene::new(self.scene+1));scenic_io::normalize(&mut self.doc);self.frame=1;self.layer=0;self.fx=false;self.reset_selection();self.cache.clear();self.dirty=true;ui.close();}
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
                ui.label("V    Select • Motion records changed channels");
                ui.label("Alt drag    Rotate • Shift drag    Scale");
                ui.label("Middle drag    Pan • Wheel    Zoom");
            });
        });
    }
    fn content(&mut self,ui:&mut Ui){
        let ctx=ui.ctx().clone();
        // Capture focus before text editors can surrender it on Enter.
        let keyboard_owned=ctx.egui_wants_keyboard_input();
        let mode_before=self.rest;
        if self.frame==0 {self.frame=1;self.zoom=1.;}
        self.restore_play_mode();
        if self.pending.is_some(){ui.disable();}
        let graph_focus=ctx.data(|d|d.get_temp::<egui::Id>(egui::Id::unique("scenic_graph_focus"))).is_some_and(|id|ctx.memory(|m|m.has_focus(id)));
        if self.pending.is_none() && (!keyboard_owned || graph_focus) && ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::T)) {
            self.toggle_rest();ctx.request_repaint();
        }
        if self.pending.is_none() && !self.native.build && !ctx.egui_wants_keyboard_input() && ctx.input(|i|i.key_pressed(egui::Key::Escape)){self.reset_selection();}

        let before=self.doc.clone();
        let frozen=self.doc.scenes[self.scene].protected(self.frame as f32);
        if std::mem::take(&mut self.request_bones) && !frozen{self.bone_tool();}
        egui::Panel::bottom("info").show(ui,|ui|{
            ui.horizontal(|ui|{
                ui.colored_label(ACCENT,"Stable IK");
                ui.label(if self.native.build{"C • Closed   Del • Undo point   Enter / Esc / RMB • Finish"}else if self.native.edit{"Ctrl drag • Weight   Shift click • Multi-select"}else if self.draw{"Click to add joints. Right click to finish."}else{"Click to select, drag to move. Alt: rotate, Shift: scale."});
                ui.separator();ui.label(&self.status);
            });
        });
        egui::Panel::left("tools").exact_size(48.).resizable(false).show(ui,|ui|{
            if frozen{ui.disable();}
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
            egui::ScrollArea::vertical().show(ui,|ui|{self.properties(ui);});
        });
        for (layer,old) in self.doc.scenes[self.scene].layers.iter_mut().zip(&properties_before.scenes[self.scene].layers){layer.finish_user_edit(old,self.frame,self.rest);}
        self.doc.scenes[self.scene].guard_edit(&before.scenes[self.scene],self.frame);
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
            let id=egui::Id::unique(("kc_motion_tab",self.tab_id));
            let mut motion=ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false);
            let l=&self.doc.scenes[self.scene].layers[self.layer];
            let header=ui_scenic::layer_header(if self.fx{l.fx_header_color}else{l.header_color},true);
            ui.painter().rect_filled(Rect::from_min_size(ui.cursor().min,vec2(ui.available_width(),28.)),0.,header);
            let panel_id=id.with("regions");
            let mut opened=ctx.data(|d|d.get_temp::<bool>(panel_id)).unwrap_or(false);
            ui.horizontal(|ui|{
                ui.selectable_value(&mut motion,false,"Timeline");
                ui.selectable_value(&mut motion,true,"Motion Editor");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                    if ui_scenic::icons::button(ui,"timeranges","Regions",opened){opened=!opened;}
                });
            });
            ctx.data_mut(|d|d.insert_temp(panel_id,opened));
            ctx.data_mut(|d|d.insert_temp(id,motion));
            let body=Rect::from_min_max(ui.cursor().min,panel_rect.max);
            ui.allocate_rect(body,Sense::hover());
            let side=if opened{242_f32.min(body.width()*0.46)}else{0.};
            let split=body.right()-side;
            let left=Rect::from_min_max(body.min,pos2(split,body.bottom()));
            let mut child=ui.new_child(egui::UiBuilder::new().max_rect(left));
            child.set_clip_rect(left.intersect(ui.clip_rect()));
            self.transport(&mut child,keyboard_owned,motion);
            if let Some((view,choices))=self.timeline_controls(&mut child,motion){self.motion_editor(&mut child,view,choices);} else {self.timeline(&mut child);}
            if opened && side>18. && body.height()>20.{
                let area=Rect::from_min_max(pos2(split,body.top()),body.max);
                ui.painter().vline(split,area.y_range(),Stroke::new(1.,T.separator));
                let mut panel=ui.new_child(egui::UiBuilder::new().id_salt(panel_id).max_rect(area.shrink2(vec2(0.,2.))));
                panel.set_clip_rect(area.intersect(ui.clip_rect()));
                self.regions_panel(&mut panel);
            }
        });
        self.restore_play_mode();
        if before!=self.doc {self.cache.clear();}
        let stage_before=self.doc.clone();
        let stage_locked=self.doc.scenes[self.scene].protected(self.frame as f32);
        if stage_locked{self.pin_pick=None;self.drag=None;self.start=None;self.fx_menu=None;self.bone_menu=None;}
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(T.pasteboard)).show(ui,|ui|{self.stage(ui);});
        for (layer,old) in self.doc.scenes[self.scene].layers.iter_mut().zip(&stage_before.scenes[self.scene].layers){layer.finish_user_edit(old,self.frame,self.rest);}
        self.doc.scenes[self.scene].guard_edit(&stage_before.scenes[self.scene],self.frame);
        if before!=self.doc {self.doc.scenes[self.scene].unique_bone_names();scenic_io::normalize(&mut self.doc);}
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

        self.video_dialog(&ctx);
        if mode_before!=self.rest {ctx.request_repaint();}
        let file=self.path.as_ref().and_then(|p|p.file_name()).and_then(|p|p.to_str()).unwrap_or("Untitled");
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("MotionCraft   /   {file}{}   [{} | {}]",if self.dirty || self.native.has_draft(){" *"}else{""},include_str!("../REVISION").trim(),ui_scenic::REVISION.trim())));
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
