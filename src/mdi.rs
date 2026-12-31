use super::*;
use std::path::Path;

pub(super) fn same(a:&Path,b:&Path)->bool {
    let canonical=|p:&Path|p.canonicalize().unwrap_or_else(|_|p.to_path_buf());
    let (a,b)=(canonical(a),canonical(b));
    a==b || (cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
}

pub(super) struct Workspace {
    tabs:Vec<Editor>, active:usize, next:u64, closing:bool,
}

impl Workspace {
    pub(super) fn new(editor:Editor)->Self{
        Self{tabs:vec![editor],active:0,next:1,closing:false}
    }
    fn select(&mut self,index:usize){
        let old=&mut self.tabs[self.active];
        old.stop_play();
        old.drag=None;
        old.group=false;
        let recent=old.recents.clone();
        self.active=index;
        self.tabs[index].recents=recent;
    }
    fn add(&mut self,action:Pending){
        let mut e=Editor{recents:self.tabs[self.active].recents.clone(),frame:1,zoom:1.,..Default::default()};
        match action {
            Pending::Open(path)=>{
                if let Some(i)=self.tabs.iter().position(|t|t.path.as_ref().is_some_and(|p|same(p,&path))){
                    self.select(i);return
                }
                e.load(std::fs::read_to_string(&path),Some(path));
                if e.path.is_none(){self.tabs[self.active].status=format!("Open failed: {}",e.status);return}
            }
            Pending::Demo=>e.load(Ok(include_str!("../examples/wberry.kinetic").into()),None),
            Pending::New=>{},
            _=>return,
        }
        e.tab_id=self.next;
        self.next+=1;
        self.tabs[self.active].recents=e.recents.clone();
        self.tabs.push(e);
        self.select(self.tabs.len()-1);
    }
    fn process(&mut self,ctx:&egui::Context){
        let i=self.active;
        match self.tabs[i].pending.take(){
            None=>return,
            Some(action @ (Pending::New|Pending::Open(_)|Pending::Demo))=>self.add(action),
            Some(action)=>{
                let quitting=matches!(action,Pending::Quit);
                self.tabs[i].pending=Some(action);
                self.tabs[i].confirm_action(ctx);
                if self.tabs[i].pending.is_none(){
                    for t in &mut self.tabs {t.allow_close=false;}
                }else if self.tabs[i].allow_close {
                    self.tabs[i].pending=None;
                    if quitting {
                        if let Some(j)=self.tabs.iter().position(|t|!t.allow_close && (t.dirty || t.native.has_draft())){
                            self.select(j);
                            self.tabs[j].pending=Some(Pending::Quit);
                        }else{
                            self.closing=true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }else{
                        if self.tabs.len()==1{self.add(Pending::New);}
                        let old=self.tabs.remove(i);
                        self.active=i.min(self.tabs.len()-1);
                        self.tabs[self.active].recents=old.recents;
                    }
                }else{return}
            }
        }
        ctx.request_repaint();
    }
}

impl eframe::App for Workspace {
    fn raw_input_hook(&mut self,ctx:&egui::Context,raw:&mut egui::RawInput){
        numeric_drag::raw_input(ctx,raw);
    }
    fn ui(&mut self,ui:&mut Ui,_:&mut eframe::Frame){
        if self.closing{return}
        let ctx=ui.ctx().clone();
        if ctx.input(|i|i.viewport().close_requested()){
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.tabs[self.active].pending=Some(Pending::Quit);
        }
        let busy=self.tabs[self.active].pending.is_some();
        let mut switch=None;
        let mut close=false;
        egui::Panel::top("file").frame(egui::Frame::NONE.fill(T.chrome)).show(ui,|ui|{
            if busy{ui.disable();}
            let i=self.active;
            let paths=self.tabs.iter().enumerate().filter(|(j,_)|*j!=i).filter_map(|(_,e)|e.path.clone()).collect();
            let e=&mut self.tabs[i];
            e.other_files=paths;
            if !busy {
                let key=|k|ui.input_mut(|input|input.consume_key(egui::Modifiers::COMMAND,k));
                if key(egui::Key::N){e.pending=Some(Pending::New);}
                if key(egui::Key::W){e.pending=Some(Pending::Close);}
                if key(egui::Key::O){e.pending=rfd::FileDialog::new().add_filter("MotionCraft",&["scenic","kinetic"]).pick_file().map(Pending::Open);}
            }
            e.files(ui);
            egui::ScrollArea::horizontal().max_height(36.).show(ui,|ui|{
                ui.horizontal(|ui|{
                    for (j,t) in self.tabs.iter().enumerate(){
                        let name=t.path.as_ref().and_then(|p|p.file_name()?.to_str()).unwrap_or("Untitled");
                        let label=format!("{name}{}",if t.dirty||t.native.has_draft(){" *"}else{""});
                        ui.push_id(t.tab_id,|ui|{
                            let r=ui.selectable_label(j==i,label);
                            if j==i {theme::accent_bar(ui.painter(),Rect::from_min_size(r.rect.min,vec2(r.rect.width(),2.)));}
                            if r.clicked(){switch=Some(j);}
                            if ui.small_button("×").clicked() || r.middle_clicked(){switch=Some(j);close=true;}
                        });
                    }
                    if ui.button("+").clicked(){self.tabs[i].pending=Some(Pending::New);}
                });
            });
        });
        if let Some(i)=switch {
            self.select(i);
            if close {self.tabs[i].pending=Some(Pending::Close);}
            ctx.request_repaint();return
        }
        let e=&mut self.tabs[self.active];
        {
            let mut child=ui.new_child(egui::UiBuilder::new().id_salt(("document",e.tab_id)).max_rect(ui.available_rect_before_wrap()));
            e.content(&mut child);
        }
        self.process(&ctx);
    }
}
