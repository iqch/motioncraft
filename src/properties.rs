use super::*;
use theme::{section,Section,row};
use kc::{Limits,Link,Effector};
fn degrees(ui:&mut Ui,label:&str,a:&mut f32) {
    let mut deg=a.to_degrees();
    if ui.add(crate::numeric_drag::DragValue::new(&mut deg).speed(0.5).prefix(label).suffix("°")).changed(){*a=deg.to_radians();}
}
fn limits(ui:&mut Ui,label:&str,value:&mut Option<Limits>,angle:bool) {
    let mut on=value.is_some();
    if ui.checkbox(&mut on,label).changed(){
        let a=if angle{std::f32::consts::PI}else{10000.};
        *value=on.then_some(Limits{min:-a,max:a});
    }
    if let Some(l)=value {
        ui.horizontal(|ui|{
            if angle {degrees(ui,"Min ",&mut l.min);degrees(ui,"Max ",&mut l.max);}
            else {ui.add(crate::numeric_drag::DragValue::new(&mut l.min).prefix("Min "));ui.add(crate::numeric_drag::DragValue::new(&mut l.max).prefix("Max "));}
            l.max=l.max.max(l.min);
        });
    }
}
impl Editor {
    fn capture_properties(&mut self,ui:&mut Ui) {
        let Some(Pick::Bone(id))=self.pick else{return};
        let layers=&mut self.doc.scenes[self.scene].layers;
        let rig=layers[self.layer].key(layers[self.layer].edit_frame(self.frame,self.rest)).rig;
        let Some(bone)=rig.bone(id) else{return};
        if !self.rest {return}
        ui.collapsing("Bone capture",|ui|{
            for layer in layers.iter_mut().filter(|l|l.geometry && l.visible && !l.locked) {
                let mut key=layer.key(self.frame);let mut changed=false;
                for curve in &mut key.curves {
                    let Some(bind)=curve.bind.as_mut().filter(|b|b.layer==self.layer && b.bone.is_none()) else{continue};
                    let c=bind.capture(id,bone.head.distance(bone.tail));
                    let mut r=[c.head_inner,c.head_outer,c.tail_inner,c.tail_outer];
                    ui.push_id((layer.name.as_str(),curve.id),|ui|{
                        ui.label(&curve.name);
                        for (j,label) in [(1,"Start outer"),(0,"Start inner"),(3,"End outer"),(2,"End inner")] {
                            let max=if j%2==0 {r[j+1]}else{10000.};
                            if ui.add(crate::numeric_drag::DragValue::new(&mut r[j]).range(0.01..=max).prefix(label).suffix(" px")).changed(){changed=true;r[0]=r[0].min(r[1]);r[2]=r[2].min(r[3]);bind.capture_limits.retain(|v|v.0!=id);bind.capture_limits.push((id,r));}
                        }
                    });
                }
                if changed {layer.keys.insert(self.frame,key);}
            }
        });
    }
    pub(super) fn properties(&mut self,ui:&mut Ui){
        let frozen=self.doc.scenes[self.scene].protected(self.frame as f32);
        if !frozen{self.capture_properties(ui);}
        let s=&mut self.doc.scenes[self.scene];
        section(ui,"tool",Section::Rule,if self.native.build{"Build NURBS"}else if self.native.edit{"Edit NURBS"}else if self.draw{"Bone tool"}else{"Selection tool"},None,|ui|{
            if self.draw {ui.small("Click to add joints. Right click to finish.");}
        });
        if self.pick.is_none() || frozen{
            section(ui,"scene",Section::Band,"Document",None,|ui|{
                row(ui,"Scene",|ui|{ui.text_edit_singleline(&mut s.name);});
                row(ui,"Size",|ui|{
                    ui.add(crate::numeric_drag::DragValue::new(&mut self.doc.width).range(1..=32768).prefix("W "));
                    ui.add(crate::numeric_drag::DragValue::new(&mut self.doc.height).range(1..=32768).prefix("H "));
                });
                row(ui,"Length",|ui|{ui.add(crate::numeric_drag::DragValue::new(&mut s.frames).range(1..=100000).suffix(" fr"));});
                self.frame=self.frame.min(s.frames);
            });
        }
        self.cache.resize_with(s.layers.len(),Playback::default);
        let reserved_bone_names: std::collections::HashSet<String> = s.layers.iter().enumerate().flat_map(|(li, layer)| {
            let selected = if li == self.layer { match self.pick { Some(Pick::Bone(id)) => Some(id), _ => None } } else { None };
            layer.keys.values().flat_map(move |key| key.rig.bones.iter().filter(move |b| Some(b.id) != selected).map(|b| b.display_name()))
        }).collect();
        let l=&mut s.layers[self.layer];
        let title=format!("Layer : {} ({})",l.name,if self.fx{"Effectors"}else if l.sdf.is_some(){"SDF"}else if l.geometry{"Geometry"}else{"Bone layer"});
        section(ui,"layer",Section::Rule,&title,None,|ui|{
            ui.horizontal(|ui|{
                ui.spacing_mut().item_spacing.x=3.;
                let w=(ui.available_width()-142.).max(52.);
                ui.add(egui::TextEdit::singleline(&mut l.name).desired_width(w)).on_hover_text("Layer name");
                let layer_colour=if self.fx{&mut l.fx_header_color}else{&mut l.header_color};
                let mut tint=layer_colour.unwrap_or([128,128,128]);
                if ui.color_edit_button_srgb(&mut tint).changed(){*layer_colour=Some(tint);}
                let renderable=if self.fx{l.fx_renderable}else{l.renders()};
                if ui.selectable_label(renderable,"R").on_hover_text("Renderable").clicked(){
                    if self.fx{l.fx_renderable=!renderable;}else{l.renderable=Some(!renderable);}
                }
                let visible=if self.fx{!l.fx_hidden}else{l.visible};
                if icon_button(ui,"Layer visibility",Some(visible),if visible{Icon::Eye}else{Icon::EyeOff}).clicked(){
                    if self.fx{l.fx_hidden=visible;}else{l.visible=!visible;}
                }
                let locked=if self.fx{l.fx_locked}else{l.locked};
                if icon_button(ui,"Layer lock",Some(locked),if locked{Icon::Lock}else{Icon::Unlock}).clicked(){
                    if self.fx{l.fx_locked=!locked;}else{l.locked=!locked;}
                    self.drag=None;
                }
            });
            if l.geometry && l.sdf.is_none() {
                ui.add_enabled_ui(!l.locked,|ui|{row(ui,"Delta Mush",|ui|{ui.checkbox(&mut l.delta_mush,"Enabled");});});
            }
            if !l.geometry {
                row(ui,"IK solver",|ui|{ui.label("Stable");});
                ui.add_enabled_ui(!l.locked,|ui|{row(ui,"Bend gate",|ui|{ui.add(egui::Slider::new(&mut l.gate,0.0..=30.).suffix("°"));});
                    row(ui,"Gravity direction",|ui|{ui.add(crate::numeric_drag::DragValue::new(&mut l.gravity.direction).suffix("°"));});
                    row(ui,"Gravity strength",|ui|{ui.add(crate::numeric_drag::DragValue::new(&mut l.gravity.strength).range(0.0..=100.).speed(0.01));});});
            }
        });
        if frozen || s.regions.iter().any(|b|b.locked && b.contains(self.frame as f32)){ui.disable();}
        if l.sdf.is_some(){self.sdf_properties(ui);return}
        if l.geometry {if l.locked || !l.visible {ui.label("Show and unlock geometry to edit.");}else{self.native_properties(ui);}return}
        if l.locked && (!self.fx || l.fx_locked) {ui.label("Layer locked");return}
        if self.fx && l.fx_locked {ui.label("Effectors locked");return}
        let f=self.frame;
        let bone_frame=l.edit_frame(f,self.rest);
        let old=l.key(bone_frame);let prev=l.fx(f);
        // An absent target must never fall back to the joint with the same ID.
        if let Some(Pick::Fx(j))=self.pick && !prev.items.iter().any(|e|e.joint==j) {
            self.pick=None;
        }
        let mut key=old.clone();let mut controls=prev.clone();
        if ui.add_enabled(!l.locked && !l.fx_locked,egui::Button::new("Reset pose and targets")).clicked(){
            key.pose=Default::default();
            controls.ik_start=None;
            controls.reset_history=true;
            let segments=kc::stable_ik::segments(&key.rig,&key.pose);
            for e in &mut controls.items {
                let p=key.rig.bones.iter().zip(&segments).find_map(|(b,&(_,tail))|(b.child==e.joint).then_some(tail))
                    .or_else(||key.rig.bones.iter().zip(&segments).find_map(|(b,&(head,_))|(b.parent==e.joint).then_some(head)));
                if let Some(p)=p {e.pos=p;e.rotation=0.;e.scale=1.;}
            }
            self.cache[self.layer]=Playback::default();
            self.drag=None;
            self.playing=None;
            l.keys.insert(bone_frame,key);
            l.controls.insert(f,controls);
            ui.ctx().request_repaint();
            return;
        }
        ui.separator();
        let mut solved_angle=None;
        let segments=if self.rest {key.rig.bones.iter().map(|b|(b.head,b.tail)).collect()}else{
            let (rig,pose)=self.cache[self.layer].sample_at_fps(l,f,self.doc.fps);
            let selected=match self.pick {
                Some(Pick::Bone(id))=>Some(id),
                Some(Pick::Joint(j)|Pick::Fx(j))=>rig.bone_into(j).or_else(||rig.bones.iter().find(|b|b.parent==j)).map(|b|b.id),
                None=>None,
            };
            solved_angle=selected.map(|id|pose.angle(id));
            kc::stable_ik::segments(rig,pose)
        };
        if !self.rest && self.pick.is_some() && ui.add_enabled(!l.locked && !l.fx_locked,egui::Button::new("Reset to T-pose")).on_hover_text("Reset selected branch and effectors; Ctrl: selected target only").clicked() {
            let local=ui.input(|i|i.modifiers.ctrl);
            let rig=&mut key.rig;
            let mut joints=Vec::new();let mut bones=Vec::new();
            match self.pick {
                Some(Pick::Joint(j)|Pick::Fx(j))=>{joints=if local || matches!(self.pick,Some(Pick::Fx(_))){vec![j]}else{rig.branch(j)};if !matches!(self.pick,Some(Pick::Fx(_))){bones.extend(rig.bones.iter().filter(|b|joints.contains(&b.child) || (!local && joints.contains(&b.parent))).map(|b|b.id));}},
                Some(Pick::Bone(id))=>{if let Some(b)=rig.bone(id){joints=if local{vec![b.child]}else{rig.branch(b.child)};bones.extend(rig.bones.iter().filter(|b|b.id==id || (!local && joints.contains(&b.parent))).map(|b|b.id));}},None=>{}
            }
            if !matches!(self.pick,Some(Pick::Fx(_))) {
                for id in bones {key.pose.set(id,0.);key.pose.set_slide(id,V::ZERO);}
                for &j in &joints {key.pose.set_joint_rotation(rig,j,0.);if let Some(p)=rig.pushups.get_mut(&j){p.along=0.;p.normal=0.;p.scale=1.;p.constrain();}}
                for b in &rig.bones {if joints.contains(&b.parent) && rig.bone_into(b.parent).is_none(){key.pose.set_slide(b.id,V::ZERO);}}
            }
            let segments=kc::stable_ik::segments(rig,&key.pose);
            for e in &mut controls.items {if joints.contains(&e.joint){if let Some(p)=rig.bones.iter().zip(&segments).find_map(|(b,&(a,z))|if b.child==e.joint{Some(z)}else if b.parent==e.joint{Some(a)}else{None}){e.pos=p;e.rotation=0.;e.scale=1.;}}}
            controls.ik_start=None;controls.reset_history=true;self.cache[self.layer]=Playback::default();self.drag=None;self.playing=None;l.keys.insert(bone_frame,key);l.controls.insert(f,controls);ui.ctx().request_repaint();return;
        }
        let arm=&mut key.rig;
        let point=|id|arm.bones.iter().zip(&segments).find_map(|(b,&(a,z))|if b.parent==id{Some(a)}else if b.child==id{Some(z)}else{None});
        let bone=match self.pick {
            Some(Pick::Bone(id))=>arm.bone(id),
            Some(Pick::Joint(id)|Pick::Fx(id))=>arm.bone_into(id).or_else(||arm.bones.iter().find(|b|b.parent==id)),
            None=>None,
        };
        let id=bone.map(|b|b.id);
        let joint=match self.pick{Some(Pick::Joint(j)|Pick::Fx(j))=>Some(j),_=>bone.map(|b|b.child)};
        if let Some(j)=joint && let Some(pos)=point(j) {
            let name=arm.joint_name(j);
            let title=if self.pick==Some(Pick::Fx(j)){format!("Effector ({name})")}else{format!("{name} (Joint)")};
            section(ui,"joint",Section::Band,&title,None,|ui|{
            ui.add_enabled_ui(!l.fx_locked,|ui|{
            if let Some(i)=controls.items.iter().position(|v|v.joint==j){
                let e=&mut controls.items[i];
                let mut forced=Vec::new();
                let can_key=!self.rest && !l.fx_locked;
                let menu=|r:egui::Response|ui_scenic::motion::set_key_menu(&r,can_key);
                let state=|name:&str|l.scalar_channels.get(&format!("effector/{j}/{name}")).map(|c|ui_scenic::motion::PropertyState::from_times(true,f as f32,c.keys.times().map(|t|t.get()))).unwrap_or_default();
                row(ui,"Tint",|ui|{ui.color_edit_button_srgb(&mut e.color);ui.colored_label(ACCENT,format!("Δ {:.2} px",pos.distance(e.pos)));});
                row(ui,"Position",|ui|{
                    if menu(ui_scenic::motion::property_widget(ui,state("X"),|ui|ui.add(crate::numeric_drag::DragValue::new(&mut e.pos.x).prefix("X ")))) {forced.push(("X",e.pos.x,false));}
                    if menu(ui_scenic::motion::property_widget(ui,state("Y"),|ui|ui.add(crate::numeric_drag::DragValue::new(&mut e.pos.y).prefix("Y ")))) {forced.push(("Y",e.pos.y,false));}
                });
                row(ui,"Rotation",|ui|{let mut deg=e.rotation.to_degrees();let r=ui_scenic::motion::property_widget(ui,state("rotation"),|ui|ui.add(crate::numeric_drag::DragValue::new(&mut deg).speed(0.5).suffix("°")));if r.changed(){e.rotation=deg.to_radians();}if menu(r){forced.push(("rotation",e.rotation,false));}});
                if menu(ui_scenic::motion::property_widget(ui,state("orient"),|ui|ui.checkbox(&mut e.orient,"Drive joint rotation"))){forced.push(("orient",e.orient as u8 as f32,true));}
                row(ui,"Scale",|ui|{let mut pct=e.scale*100.;let r=ui_scenic::motion::property_widget(ui,state("scale"),|ui|ui.add(crate::numeric_drag::DragValue::new(&mut pct).range(20.0..=800.).suffix(" %")));if r.changed(){e.scale=pct/100.;}if menu(r){forced.push(("scale",e.scale,false));}});
                if menu(ui_scenic::motion::property_widget(ui,state("strength"),|ui|ui.add(egui::Slider::new(&mut e.strength,0.0..=1.).text("Strength")))){forced.push(("strength",e.strength,false));}
                for (name,value,discrete) in forced {kinetic_core::motion::set_property_key(l.scalar_channels.entry(format!("effector/{j}/{name}")).or_default(),f,value,discrete);}
                if ui.button("Remove effector").clicked(){controls.items.remove(i);
                    self.pick=if l.locked {None}else{Some(Pick::Joint(j))};
                    self.fx=l.locked;}
            }else if ui.button("+ Effector").clicked(){
                controls.items.push(Effector{joint:j,pos,strength:1.,scale:1.,rotation:0.,orient:false,color:[255,175,76]});
                self.pick=Some(Pick::Fx(j));self.fx=true;
            }
            });
            if !l.locked {
            let mut style=arm.joint_styles.get(&j).cloned().unwrap_or_default();
            let mut name=arm.joint_name(j);
            row(ui,"Joint name",|ui|{if ui.text_edit_singleline(&mut name).on_hover_text("Unique scene identifier: A-Z, a-z, _, then digits allowed").changed() && kc::armature::valid_rig_identifier(&name){style.name=name;}});
            let mut color=style.color.unwrap_or_else(||arm.bone_into(j).map_or([118,173,157],|b|b.color));
            row(ui,"Joint colour",|ui|{if ui.color_edit_button_srgb(&mut color).changed(){style.color=Some(color);}});
            ui.add_enabled_ui(self.rest,|ui|{
                ui.checkbox(&mut style.dynamic,"Dynamic");
                row(ui,"Mass",|ui|{ui.add(crate::numeric_drag::DragValue::new(&mut style.mass).range(0.001..=10000.).speed(0.01));});
                row(ui,"Stiffness",|ui|{ui.add(crate::numeric_drag::DragValue::new(&mut style.stiffness).range(0.0..=100.).speed(0.01));});
                row(ui,"Damp",|ui|{ui.add(crate::numeric_drag::DragValue::new(&mut style.damp).range(0.0..=1.).speed(0.01));});
            });
            let mut angle=if self.rest {style.rest_rotation}else{key.pose.joint_rotation(arm,j)};
            let before=angle;row(ui,"Joint rotation",|ui|degrees(ui,"",&mut angle));
            if style!=arm.joint_styles.get(&j).cloned().unwrap_or_default(){arm.joint_styles.insert(j,style);}
            if angle!=before {if self.rest {arm.rotate_rest_joint(j,angle);}else{key.pose.set_joint_rotation(arm,j,angle);}}
            if let Some(mut p)=arm.point(j){let before=p;ui.add_enabled_ui(self.rest,|ui|{row(ui,"Joint position",|ui|{ui.add(crate::numeric_drag::DragValue::new(&mut p.x).prefix("X "));ui.add(crate::numeric_drag::DragValue::new(&mut p.y).prefix("Y "));});});if p!=before{arm.move_joint(j,p);}}
            let mut value=arm.pushups.get(&j).copied();
            let mut enabled=value.is_some_and(|v|v.enabled);
            if ui.add_enabled(self.rest || value.is_some(),egui::Checkbox::new(&mut enabled,"Pushup")).changed(){value.get_or_insert_with(kc::pushup::Pushup::default).enabled=enabled;}
            if let Some(v)=&mut value {
                ui.horizontal_wrapped(|ui|{
                    ui.add(crate::numeric_drag::DragValue::new(&mut v.radius).range(1.0..=10000.).prefix("Rest size "));
                    ui.add(crate::numeric_drag::DragValue::new(&mut v.falloff).range(1.0..=10000.).prefix("Falloff radius "));
                });
                ui.horizontal_wrapped(|ui|{
                    ui.add(crate::numeric_drag::DragValue::new(&mut v.along).prefix("Along "));
                    ui.add(crate::numeric_drag::DragValue::new(&mut v.normal).prefix("Normal "));
                    ui.add(crate::numeric_drag::DragValue::new(&mut v.scale).range(0.01..=8.).prefix("Scale "));
                });
                ui.collapsing("Push-up channel limits",|ui|{
                    for (label,limit,low,high) in [("Along",&mut v.along_limits,-10000.,10000.),("Normal",&mut v.normal_limits,-10000.,10000.),("Scale",&mut v.scale_limits,0.05,8.)] {
                        let mut enabled=limit.is_some();if ui.checkbox(&mut enabled,label).changed(){*limit=enabled.then_some(Limits{min:low,max:high});}
                        if let Some(l)=limit {ui.horizontal(|ui|{ui.add(crate::numeric_drag::DragValue::new(&mut l.min).range(low..=l.max).prefix("Min "));ui.add(crate::numeric_drag::DragValue::new(&mut l.max).range(l.min..=high).prefix("Max "));});}
                    }
                });v.constrain();
                let mut reactive=v.muscle.is_some_and(|m|m.enabled);
                if ui.add_enabled((self.rest && arm.bones.len()>1) || v.muscle.is_some(),egui::Checkbox::new(&mut reactive,"Reactive muscle")).changed(){
                    if let Some(m)=&mut v.muscle {m.enabled=reactive;}else if reactive {v.muscle=kc::pushup::Muscle::new(arm,j);}
                }
                if let Some(m)=&mut v.muscle {
                    ui.checkbox(&mut m.chain_enabled,"Viper chain");
                    if m.chain_enabled {
                        ui.checkbox(&mut m.contour_enabled,"Contour support").on_hover_text("Apply an extra contour correction after skinning and optional Delta Mush.");
                        egui::ComboBox::from_id_salt(("viper_curve",j))
                            .selected_text(if m.nurbs {"Open NURBS · degree 2"}else{"Hermite · through joint"})
                            .show_ui(ui,|ui|{
                                ui.selectable_value(&mut m.nurbs,false,"Hermite · through joint");
                                ui.selectable_value(&mut m.nurbs,true,"Open NURBS · degree 2");
                            });
                        if m.nurbs {
                            ui.add(crate::numeric_drag::DragValue::new(&mut m.joint_weight).prefix("Joint weight ").range(0.01..=100.).speed(0.01));
                        }
                        ui.horizontal_wrapped(|ui|{
                            ui.add(egui::DragValue::new(&mut m.links).range(2..=48).prefix("Links "));
                            ui.add(crate::numeric_drag::DragValue::new(&mut m.tension).range(0.0..=1.0).speed(0.01).prefix("Tension "));
                        });
                        ui.collapsing("Radius splines",|ui|{
                            ui.push_id((j,"profile"),|ui|radius_spline(ui,"Along chain · A → B",100.,&mut m.profile));
                            ui.push_id((j,"stretch"),|ui|radius_spline(ui,"Local length · 100% = initial pose",200.,&mut m.response));
                        });
                    }
                    for (i,a) in m.anchors.iter_mut().enumerate(){
                        ui.horizontal_wrapped(|ui|{
                            egui::ComboBox::from_id_salt(("muscle",i)).width(72.0).selected_text(arm.bone(a.bone).map_or_else(||"Missing".into(),|b|b.display_name())).show_ui(ui,|ui|{for b in &arm.bones {ui.selectable_value(&mut a.bone,b.id,b.display_name());}});
                            ui.add(crate::numeric_drag::DragValue::new(&mut a.u).range(0.0..=1.0).speed(0.01).prefix("U "));
                            ui.add(crate::numeric_drag::DragValue::new(&mut a.normal).prefix("Offset "));
                        });
                    }
                    ui.horizontal_wrapped(|ui|{
                        ui.add(crate::numeric_drag::DragValue::new(&mut m.strength).range(0.0..=1.).prefix("Strength "));
                        ui.add(crate::numeric_drag::DragValue::new(&mut m.bulge).range(-2.0..=2.).prefix("Bulge "));
                    });
                    for (label,cfg) in [("Center inertia",&mut m.center_motion),("Radius inertia",&mut m.radius_motion)] {
                        ui.checkbox(&mut cfg.enabled,label);
                        if cfg.enabled {
                            ui.horizontal_wrapped(|ui|{
                                ui.add(crate::numeric_drag::DragValue::new(&mut cfg.lag_ms).range(0.0..=500.).prefix("Lag ms "));
                                ui.add(crate::numeric_drag::DragValue::new(&mut cfg.frequency).range(0.25..=12.).prefix("Freq "));
                                ui.add(crate::numeric_drag::DragValue::new(&mut cfg.damping).range(0.0..=2.).prefix("Damp "));
                            });
                        }
                    }
                }
            }
            if let Some(v)=value {arm.pushups.insert(j,v);}else{arm.pushups.remove(&j);}
            }
            });
        }else{ui.label("B — Bone tool. Select a joint to add an effector.");}
        if l.locked {if !l.fx_locked && controls!=prev {l.controls.insert(f,controls);}return}
        if self.selected_bones.len()>1 {
            section(ui,"multi_bones",Section::Band,"Selected bones",None,|ui|{
                ui.label(format!("{} bones",self.selected_bones.len()));
                if self.selected_bones.len()==2 {
                    let a=self.selected_bones[0];let b=self.selected_bones[1];
                    if let Some((joint,first,second,rest_angle))=arm.angle_link_geometry(a,b) {
                        if !arm.angle_links.iter().any(|v|(v.first,v.second)==(first,second)||(v.second,v.first)==(first,second)) && ui.button("Create Angle Spring").clicked(){
                            arm.angle_links.push(Link{joint,first,second,rest_angle,enabled:true,stiffness:0.5});
                        }
                    }else{ui.label("Bones must share a joint.");}
                }
            });
        }
        if let Some(id)=id {
            let index=arm.bones.iter().position(|b|b.id==id).unwrap();
            let root=arm.bone_into(arm.bones[index].parent).is_none();
            let driven=arm.angle_driven(id,&controls.items);
            let spring_blocked=controls.items.iter().any(|e|arm.branch(arm.bones[index].child).contains(&e.joint));
            let title=format!("{} (Bone)",arm.bones[index].display_name());
            let joint_names=(arm.joint_name(arm.bones[index].parent),arm.joint_name(arm.bones[index].child));
            section(ui,"bone",Section::Band,&title,None,|ui|{
            let b=&mut arm.bones[index];
            ui.horizontal(|ui|{ui.color_edit_button_srgb(&mut b.color);let mut name=b.display_name();if ui.text_edit_singleline(&mut name).on_hover_text("Unique scene identifier: A-Z, a-z, _, then digits allowed").changed() && kc::armature::valid_rig_identifier(&name) && !reserved_bone_names.contains(&name){b.name=name;}});
            ui.label(format!("{} → {}    {:.1} px",joint_names.0,joint_names.1,b.head.distance(b.tail)));
            let mut a=key.pose.angle(id);let start=a;
            if !self.rest {
                ui.add_enabled_ui(!driven,|ui|degrees(ui,"Local angle ",&mut a))
                    .response.on_disabled_hover_text("An effector is assigned on this chain. Use Preferred angle.");
                let actual=solved_angle.unwrap_or(start);
                ui.label(format!("Solved angle  {:.2}°",actual.to_degrees()));
            }
            let source=if self.rest {l.keys.get(&bone_frame).map(|k|&k.pose).unwrap_or(&key.pose)}else{&key.pose};
            let old=source.0.iter().find(|j|j.bone==id).copied().unwrap_or_else(||kc::JointAngle::new(id,start));
            let mut enabled=old.preferred_enabled;
            let mut pref=old.preferred;
            ui.add_enabled_ui(self.rest || driven,|ui|{
                if ui.checkbox(&mut enabled,"Preferred angle").changed() && enabled && pref==0. {
                    pref=solved_angle.unwrap_or(start);
                }
                ui.add_enabled_ui(enabled,|ui|degrees(ui,"Preferred ",&mut pref));
            }).response.on_hover_text("Soft IK preference. Targets, bend direction and limits take priority.");
            if enabled!=old.preferred_enabled || pref!=old.preferred {
                key.pose.set(id,start);
                if let Some(j)=key.pose.0.iter_mut().find(|j|j.bone==id){
                    j.preferred_enabled=enabled;
                    j.preferred=b.allow(pref);
                }
            }
            if self.rest && ["preferred","preferred_enabled"].iter().any(|field|
                l.scalar_channels.get(&format!("bone/{id}/{field}")).is_some_and(|c|!c.keys.is_empty())) {
                ui.weak("Motion Editor keys override the corresponding base values in Pose.");
            }
            limits(ui,"Angle limits",&mut b.limits,true);
            let mut springs=!l.muted_bone_springs.contains(&id);
            row(ui,"Bone spring",|ui|{
                if ui.checkbox(&mut springs,"Enable").on_hover_text("Only this bone, across all keys. Keeps strength and damping.").changed(){
                    if springs {l.muted_bone_springs.remove(&id);} else {l.muted_bone_springs.insert(id);}
                }
            });
            let active=springs;
            let mut sp=key.bone_springs.get(&id).copied().unwrap_or_default();
            ui.add_enabled_ui(self.rest,|ui|{
                for (label,value,hint) in [
                    ("Spring",&mut sp.strength,"Axial stiffness. Higher values resist length changes. Zero locks the rest length."),
                    ("Damping",&mut sp.damping,"Damping along the bone. 100% locks its rest length.")
                ] {
                    row(ui,label,|ui|{
                        let mut percent=*value*100.;
                        if ui.add(crate::numeric_drag::DragValue::new(&mut percent).speed(0.5).range(0.0..=100.).suffix(" %")).on_hover_text(hint).changed(){
                            *value=percent/100.;
                        }
                    });
                }
            });
            if sp==kc::stable_ik::BoneSpring::default(){key.bone_springs.remove(&id);}else{key.bone_springs.insert(id,sp);}
            if sp.strength>0. && sp.damping<1. && active && !spring_blocked {
                ui.weak("Axial spring · 65–150% of rest length");
            }
            if sp.strength>0. && sp.damping<1. && active && spring_blocked {ui.weak("Effector controls this chain. Bone spring suspended.");}
            if a!=start {key.pose.set(id,b.allow(a));}
            if root {
                let parent=b.parent;
                if arm.bones.iter().position(|v|v.parent==parent)==Some(index){
                    let b=&mut arm.bones[index];
                    limits(ui,"Root X limits",&mut b.slide_x,false);
                    limits(ui,"Root Y limits",&mut b.slide_y,false);
                }
            }
            });
            section(ui,"springs",Section::Rule,"Angular springs",None,|ui|{
            for other in &arm.bones {
                if let Some((joint,first,second,rest_angle))=arm.angle_link_geometry(id,other.id)
                    && !arm.angle_links.iter().any(|v|(v.first,v.second)==(first,second)||(v.second,v.first)==(first,second))
                    && ui.button(format!("+ Link to {}",other.display_name())).clicked(){
                    arm.angle_links.push(Link{joint,first,second,rest_angle,enabled:true,stiffness:0.5});
                }
            }
            let mut remove=None;
            for (i,v) in arm.angle_links.iter_mut().enumerate(){
                if v.first!=id && v.second!=id {continue}
                ui.push_id(i,|ui|{
                    ui.horizontal(|ui|{
                        ui.checkbox(&mut v.enabled,format!("{} → {}",v.first,v.second));
                        if ui.button("Remove").clicked(){remove=Some(i);}
                    });
                    degrees(ui,"Rest ",&mut v.rest_angle);
                    ui.add(egui::Slider::new(&mut v.stiffness,0.0..=1.).text("Stiffness"));
                });
            }
            if let Some(i)=remove {arm.angle_links.remove(i);}
            });
            if self.rest && !arm.bones.iter().any(|v|v.parent==arm.bones[index].child) && ui.button("Delete leaf bone").clicked(){
                key.bone_springs.remove(&id);arm.bones.remove(index);arm.angle_links.retain(|v|v.first!=id && v.second!=id);
                key.pose.0.retain(|v|v.bone!=id);
                controls.items.retain(|e|arm.point(e.joint).is_some());self.pick=None;self.selected_bones.clear();self.start=None;
            }
        }
        if !l.locked && key!=old {l.keys.insert(bone_frame,key);}
        if !l.fx_locked && controls!=prev {l.controls.insert(f,controls);}
    }
}

// Adapted from AniCraft fx_spline::canvas (monotone profile).
fn radius_spline(ui:&mut Ui,title:&str,span:f32,s:&mut kc::pushup::viper::Spline) {
    ui.label(title);
    let (rect,response)=ui.allocate_exact_size(vec2(ui.available_width().max(64.),185.),Sense::click_and_drag());
    let plot=rect.shrink(14.);
    let pos=|[x,y]:[f32;2]|pos2(plot.left()+plot.width()*x,plot.bottom()-plot.height()*y/3.);
    let inv=|q:Pos2|[((q.x-plot.left())/plot.width()).clamp(0.,1.),((plot.bottom()-q.y)/plot.height()).clamp(0.,1.)];
    let key=response.id.with("point");
    let drag=key.with("drag");
    let mut selected=ui.data_mut(|d|d.get_temp::<usize>(key)).unwrap_or(0).min(s.points().len()-1);
    let nearest=|q:Pos2,points:&[[f32;2]]|points.iter().enumerate()
        .map(|(i,p)|(i,pos(*p).distance(q))).filter(|a|a.1<=14.).min_by(|a,b|a.1.total_cmp(&b.1)).map(|a|a.0);
    if let Some(q)=response.interact_pointer_pos(){
        if response.drag_started(){
            let origin=ui.input(|i|i.pointer.press_origin()).unwrap_or(q);
            let hit=nearest(origin,s.points());
            ui.data_mut(|d|d.insert_temp(drag,hit.is_some()));
            if let Some(i)=hit {selected=i;}
        }
        if response.double_clicked(){
            if let Some(i)=s.insert(inv(q)[0]){selected=i;}
        }else if response.secondary_clicked(){
            if let Some(i)=nearest(q,s.points()){s.remove(i);selected=i.min(s.points().len()-1);}
        }else if response.clicked(){
            if let Some(i)=nearest(q,s.points()){selected=i;}
        }else if response.dragged() && ui.data_mut(|d|d.get_temp::<bool>(drag)).unwrap_or(false){
            s.set(selected,inv(q));
        }
    }
    response.on_hover_text("Double-click to insert · Drag a point in X/Y · Right-click to remove");
    let painter=ui.painter_at(rect);
    painter.rect_filled(rect,4.,ui.visuals().extreme_bg_color);
    let grid=Stroke::new(0.8,ui.visuals().widgets.noninteractive.bg_stroke.color);
    for i in 0..=4 {
        let x=i as f32/4.;
        painter.line_segment([pos([x,0.]),pos([x,1.])],grid);
    }
    for i in 0..=4 {
        let y=i as f32/4.;
        painter.line_segment([pos([0.,y]),pos([1.,y])],if i==4{Stroke::new(1.,C::GRAY)}else{grid});
    }
    let color=C::from_rgb(255,145,78);
    let path=(0..=256).map(|i|{let x=i as f32/256.;pos([x,s.at(x)])}).collect();
    painter.add(egui::Shape::line(path,Stroke::new(2.8,color)));
    for (i,&p) in s.points().iter().enumerate(){
        painter.circle_filled(pos(p),if i==selected{5.6}else{4.},if i==selected{C::WHITE}else{color});
        painter.circle_stroke(pos(p),5.7,Stroke::new(1.3,color));
    }
    ui.horizontal_wrapped(|ui|{
        let n=s.points().len();
        ui.label(format!("Point {} / {}",selected+1,n));
        let edge=selected==0 || selected+1==n;
        if ui.add_enabled(n<kc::pushup::viper::MAX_POINTS,egui::Button::new("+")).clicked(){
            let gap=|p:&[[f32;2]]|p[1][0]-p[0][0];
            let pair=s.points().windows(2).max_by(|a,b|gap(a).total_cmp(&gap(b))).unwrap();
            let x=(pair[0][0]+pair[1][0])*0.5;
            if let Some(i)=s.insert(x){selected=i;}
        }
        if ui.add_enabled(!edge,egui::Button::new("−")).clicked(){s.remove(selected);selected=selected.min(s.points().len()-1);}
        if ui.small_button("Reset").clicked(){*s=Default::default();selected=0;}
    });
    ui.horizontal_wrapped(|ui|{
        let [x,mut y]=s.points()[selected];
        let mut percent=x*span;
        let edge=selected==0 || selected+1==s.points().len();
        let moved=ui.add_enabled(!edge,crate::numeric_drag::DragValue::new(&mut percent).prefix("X % ").speed(0.1).range(0.0..=span)).changed();
        let mut size=y*100.;
        let resized=ui.add(crate::numeric_drag::DragValue::new(&mut size).prefix("Y % ").speed(0.1).range(0.0..=100.)).changed();
        if resized {y=size*0.01;}
        if moved || resized {s.set(selected,[if moved{percent/span}else{x},y]);}
    });
    ui.data_mut(|d|d.insert_temp(key,selected));
}
