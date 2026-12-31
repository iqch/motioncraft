//! Layer hierarchy and Motion channel summaries.
use super::*;
use std::time::Duration;
impl Editor {
    pub(super) fn toggle_play(&mut self){
        if self.playing.is_some(){self.stop_play();}else{
            if self.native.has_draft(){self.status="Finish the current NURBS first".into();return;}
            if self.frame==self.doc.scenes[self.scene].frames {self.frame=1;}
            self.bone_menu=None;self.mirror_pick=None;self.fx_menu=None;self.pin_pick=None;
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
        let graph=ui.data(|d|d.get_temp::<egui::Id>(egui::Id::unique("scenic_graph_focus")));
        let graph_focused=motion && graph.is_some_and(|id|ui.memory(|m|m.has_focus(id)));
        if ui.is_enabled() && !self.native.has_draft()
            && (graph_focused || (!keyboard_owned && !ui.ctx().egui_wants_keyboard_input())) {
            let key=|k|ui.input_mut(|i|i.consume_key(egui::Modifiers::NONE,k));
            let space=ui.input(|i|i.events.iter().any(|e|matches!(e,egui::Event::Key{key:egui::Key::Space,pressed:true,repeat:false,..})));
            if space && key(egui::Key::Space) {self.toggle_play();}
            if key(egui::Key::Comma){self.seek(self.frame.saturating_sub(1));}
            if key(egui::Key::Period){self.seek(self.frame.saturating_add(1));}
        }
        if let Some(t)=self.playing {
            let tick=Duration::from_secs_f64(1./self.doc.fps);
            if t.elapsed()>=tick {if self.once && self.frame==frames {self.stop_play();}else{self.frame=self.frame%frames+1;self.playing=Some(t+tick);}}
            if let Some(t)=self.playing {ui.ctx().request_repaint_after(tick.saturating_sub(t.elapsed()));}
        }

    }

    pub(super) fn timeline_controls(&mut self,ui:&mut Ui,motion:bool)->Option<(ui_scenic::Layer<()>,ui_scenic::motion_editor::ChannelChoices)>{
        let mut prepared=None;
        egui::ScrollArea::horizontal().id_salt(("transport",self.tab_id)).show(ui,|ui|ui.horizontal(|ui|{
            ui.spacing_mut().item_spacing.x=3.;
            let mut selected=self.scene;
            egui::ComboBox::from_id_salt("scene").selected_text(&self.doc.scenes[selected].name).show_ui(ui,|ui|{
                for (i,s) in self.doc.scenes.iter().enumerate(){ui.selectable_value(&mut selected,i,&s.name);}
            });
            if ui.button("+ Scene").clicked(){selected=self.doc.scenes.len();self.doc.scenes.push(Scene::new(selected+1));}
            let delete=ui.add_enabled(self.doc.scenes.len()>1,egui::Button::new("− Scene")).clicked();
            if delete {self.doc.scenes.remove(self.scene);selected=0;}
            if selected!=self.scene || delete {
                self.scene=selected;self.layer=0;self.fx=false;self.frame=1;self.sdf_cache.clear();self.cache.clear();self.reset_selection();
            }
            ui.separator();
        let frames=self.doc.scenes[self.scene].frames;
            if ui_scenic::icons::button(ui,"chevrons-left","First frame",false){self.seek(1);}
            if ui_scenic::icons::button(ui,"chevron-left","Previous frame",false){self.seek(self.frame-1);}
            let playing=self.playing.is_some();
            let play=ui_scenic::icons::button(ui,if playing{"pause"}else{"play"},"Play / Pause (Space)",false);
            if play {self.toggle_play();ui.ctx().request_repaint();}
            if ui_scenic::icons::button(ui,"chevron-right","Next frame",false){self.seek(self.frame+1);}
            if ui_scenic::icons::button(ui,"chevrons-right","Last frame",false){self.seek(frames);}
            if ui_scenic::icons::button(ui,"rotate-cw","Loop",!self.once){self.once=!self.once;}
            ui.separator();
            ui.add(egui::DragValue::new(&mut self.doc.fps).speed(0.001).max_decimals(6).range(1.0..=240.0).suffix(" fps"));
            ui.monospace(format!("{:.2} s",(self.frame-1) as f64/self.doc.fps));
            let scene=&self.doc.scenes[self.scene];
            let layer=&scene.layers[self.layer];
            let mut path=layer.name.clone();
            if !layer.geometry && let Some((_,owner))=scene.layers.iter().enumerate().find(|(i,l)|l.geometry && scene.assigned_track(*i)==Some(self.layer)){
                path=format!("{} / {}",owner.name,path);
            }
            if self.fx{path.push_str(" / Effectors");}
            ui.separator();
            ui.label(path);
            if motion {
                let layer=&mut self.doc.scenes[self.scene].layers[self.layer];
                let locked=if self.fx{&mut layer.fx_locked}else{&mut layer.locked};
                if ui_scenic::icons::button(ui,if *locked{"lock"}else{"lock-open"},"Lock / unlock active track",*locked){*locked=!*locked;}
                if *locked {ui.label("Locked");}
                let (view,choices)=self.motion_view();
                ui_scenic::motion_editor::channel_menu(ui,self.motion_filter_id(),&view.animation,self.frame);
                prepared=Some((view,choices));
            }
        }));
        prepared
    }

    pub(super) fn timeline(&mut self,ui:&mut Ui){
        let rect=ui.available_rect_before_wrap();
        ui.allocate_rect(rect,Sense::hover());
        let mut body=ui.new_child(egui::UiBuilder::new().id_salt(("tracks",self.tab_id,self.scene)).max_rect(rect));
        body.set_clip_rect(rect.intersect(ui.clip_rect()));
        let actions=Rect::from_min_size(rect.min,vec2(rect.width().min(160.),28.));
        let mut tools=ui.new_child(egui::UiBuilder::new().id_salt("track_actions").max_rect(actions));
        tools.set_clip_rect(actions.intersect(ui.clip_rect()));
        tools.horizontal(|ui|{
            ui.spacing_mut().item_spacing.x=2.;
            if self.native.has_draft(){ui.disable();body.disable();}
            let frozen=self.doc.scenes[self.scene].protected(self.frame as f32);
            if ui_scenic::icons::button(ui,"plus","New geometry layer",false) && !frozen{
                let layers=&mut self.doc.scenes[self.scene].layers;
                self.layer=layers.len();
                let mut l=Layer::new(true);
                l.name=format!("Geometry_{}",1+layers.iter().filter(|l|l.geometry).count());
                layers.push(l);self.fx=false;self.reset_selection();self.reveal_layer=true;
            }
            let layers=&mut self.doc.scenes[self.scene].layers;
            if ui_scenic::icons::button(ui,"trash","Delete active layer and its tracks (Undo available)",false) && !frozen && layers.len()>1 && !layers[self.layer].locked && !layers[self.layer].fx_locked {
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
            let groups=self.doc.scenes[self.scene].layer_groups();
            let mut rows=Vec::new();
            let mut tracks=ui_scenic::MotionTracks{reveal:std::mem::take(&mut self.reveal_layer),..Default::default()};
            let scene=&self.doc.scenes[self.scene];
            tracks.bands=regions::bands(scene);
            let mut view=ui_scenic::Scene::new(scene.name.clone(),());
            view.frames=scene.frames;
            view.layers.clear();
            for (group,g) in groups.iter().enumerate(){
                let hidden=g.iter().any(|&i|scene.layers[i].geometry && scene.layers[i].children_collapsed);
                for &i in g {
                    let l=&scene.layers[i];
                    if hidden && !l.geometry{continue}
                    for fx in [false,true] {
                        if fx && (l.geometry || l.children_collapsed){continue}
                        let mut row=ui_scenic::Layer::new(if fx{"Effectors".to_owned()}else{l.name.clone()},());
                        row.visible=if fx{!l.fx_hidden}else{l.visible};
                        row.locked=if fx{l.fx_locked}else{l.locked};
                        row.header_color=if fx{l.fx_header_color}else{l.header_color};
                        view.layers.push(row);
                        tracks.depth.push(usize::from(!l.geometry && g.len()>1)+usize::from(fx));
                        tracks.expanded.push((!fx && (!l.geometry || g.len()>1)).then_some(!l.children_collapsed));
                        tracks.derived.push(fx);
                        tracks.times.push(l.scalar_channels.iter().filter(|(name,_)|name.starts_with("effector/")==fx)
                            .flat_map(|(_,curve)|curve.keys.times().map(|t|t.frame())).collect());
                        rows.push((i,fx,group));
                    }
                }
            }
            if rows.is_empty(){return}
            let mut active=rows.iter().position(|&(i,fx,_)|(i,fx)==(self.layer,self.fx))
                .or_else(||rows.iter().position(|&(_,_,g)|groups[g].contains(&self.layer))).unwrap_or(0);
            let previous=active;
            let mut frame=self.frame;
            if self.cell==0.{self.cell=14.;}
            ui_scenic::motion_timeline(&mut body,ui,&mut view,&mut active,&mut frame,&mut self.cell,&mut tracks);
            if self.native.has_draft(){return}
            for (row,&(i,fx,_)) in view.layers.into_iter().zip(&rows){
                let l=&mut self.doc.scenes[self.scene].layers[i];
                if fx{
                    l.fx_hidden=!row.visible;l.fx_locked=row.locked;l.fx_header_color=row.header_color;
                }else{
                    l.name=row.name;l.visible=row.visible;l.locked=row.locked;l.header_color=row.header_color;
                }
            }
            if active!=previous {
                self.reset_selection();
                self.layer=rows[active].0;self.fx=rows[active].1;
            }
            if frame!=self.frame{self.seek(frame);}
            if let Some(&(i,_,_))=tracks.toggle.and_then(|j|rows.get(j)){
                let l=&mut self.doc.scenes[self.scene].layers[i];
                l.children_collapsed=!l.children_collapsed;
                self.layer=i;self.fx=false;self.reset_selection();
            }
            if let Some((j,from,to))=tracks.retime && let Some(&(i,fx,_))=rows.get(j){
                let l=&mut self.doc.scenes[self.scene].layers[i];
                if !(if fx{l.fx_locked}else{l.locked}) && !tracks.times[j].contains(&to){
                    for (name,c) in &mut l.scalar_channels{
                        if name.starts_with("effector/")!=fx {continue}
                        let times:Vec<_>=c.keys.times().copied().filter(|t|t.frame()==from).collect();
                        for t in times{
                            let dest=t.get()+(to as f32-from as f32);
                            if !tracks.bands.iter().any(|b|b.locked && ((b.start<=t.get() && t.get()<=b.end)||(b.start<=dest && dest<=b.end))) && (1.0..=view.frames as f32).contains(&dest) && let Some(k)=c.keys.remove(&t){
                                c.keys.insert(kc::motion::Time::new(dest),k);
                            }
                        }
                    }
                    self.seek(to);
                }
            }
            let movement=tracks.reorder.map(|(a,b)|(rows[a].2,rows[b].2));
            if let Some((from,to))=movement && !frozen && from!=to {
                let mut order=groups;
                let group=order.remove(from);
                order.insert(to,group);
                let order:Vec<_>=order.into_iter().flatten().collect();
                let remap=self.doc.scenes[self.scene].reorder_layers(&order);
                self.layer=remap[self.layer];
                if let Some((scene,layer,_))=&mut self.native.owner && *scene==self.scene {*layer=remap[*layer];}
                self.cache.clear();self.sdf_cache.clear();self.start=None;self.drag=None;
            }
        });
    }
}
