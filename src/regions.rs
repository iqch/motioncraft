use super::*;

pub(super) fn bands(scene:&kc::Scene)->Vec<ui_scenic::motion_editor::Band>{
    scene.regions.iter().map(|b|ui_scenic::motion_editor::Band{
        start:b.start.unwrap_or(1) as f32,end:b.end.unwrap_or(scene.frames) as f32,
        hidden:b.hidden,open_start:b.start.is_none(),open_end:b.end.is_none(),name:b.name.clone(),color:b.color,locked:b.locked,
    }).collect()
}

impl Editor {
    pub(super) fn regions_panel(&mut self,ui:&mut Ui){
        let scene=&mut self.doc.scenes[self.scene];
        let now=self.frame;
        let last=scene.frames.max(1);
        let colors=[[83,186,240],[251,166,86],[77,205,149],[210,125,238],[240,98,123]];
        let regions=&mut scene.regions;
        ui.spacing_mut().item_spacing.x=3.;
        let width=ui.available_width();
        egui::ScrollArea::vertical().id_salt("region_rows").auto_shrink([false,false]).show(ui,|ui|{
            ui.horizontal(|ui|{
                for (label,start,end) in [("+ Range",Some(now),Some(now)),("+ From",Some(now),None),("+ Until",None,Some(now))]{
                    if ui.button(label).clicked(){
                        let i=regions.len();
                        regions.push(kc::TimingRegion{hidden:false,name:format!("Region_{}",i+1),color:colors[i%colors.len()],start,end,locked:false});
                    }
                }
            });
            let mut remove=None;
            for (i,b) in regions.iter_mut().enumerate(){
                ui.push_id(i,|ui|{
                    let [r,g,blue]=b.color;
                    let active=b.contains(now as f32);
                    let fill=if active{C::from_rgba_unmultiplied(r,g,blue,58)}else{T.panel_alt};
                    let row=egui::Frame::NONE.fill(fill).inner_margin(2).show(ui,|ui|{
                        ui.set_width((width.min(ui.available_width()+4.)-4.).max(120.));
                        ui.horizontal(|ui|{
                            ui.add_space(3.);
                            if ui_scenic::icons::button(ui,if b.hidden{"eye-off"}else{"eye"},"Show on Timeline and Motion Editor",!b.hidden){b.hidden=!b.hidden;}
                            ui.color_edit_button_srgb(&mut b.color);
                            ui.add(egui::TextEdit::singleline(&mut b.name).desired_width((ui.available_width()-74.).max(28.)));
                            if ui_scenic::icons::button(ui,if b.locked{"lock"}else{"lock-open"},"Protect frames and keys",b.locked){b.locked=!b.locked;}
                            if ui_scenic::icons::button(ui,"trash","Delete region",false){remove=Some(i);}
                        });
                        ui.horizontal(|ui|{
                            ui.add_space(3.);
                            let mut start=b.start.is_some();
                            if ui.add_enabled(b.end.is_some(),egui::Checkbox::new(&mut start,"Start")).changed(){
                                b.start=start.then_some(now.min(b.end.unwrap_or(last)));
                            }
                            if let Some(t)=&mut b.start{
                                let max=b.end.unwrap_or(last.max(*t)).max(1);
                                ui.add(egui::DragValue::new(t).range(1..=max));
                            }
                            let mut end=b.end.is_some();
                            if ui.add_enabled(b.start.is_some(),egui::Checkbox::new(&mut end,"End")).changed(){
                                b.end=end.then_some(now.max(b.start.unwrap_or(1)));
                            }
                            if let Some(t)=&mut b.end{
                                let min=b.start.unwrap_or(1);
                                let max=last.max(min).max(*t);
                                ui.add(egui::DragValue::new(t).range(min..=max));
                            }
                        });
                    }).response.rect;
                    if active{ui.painter().vline(row.left()+1.,row.y_range(),Stroke::new(3.,C::from_rgb(r,g,blue)));}
                });
            }
            if let Some(i)=remove{regions.remove(i);}
        });
    }
}

pub(super) fn stage_marks(p:&egui::Painter,stage:Rect,scene:&kc::Scene,frame:u32){
    let clip=p.clip_rect();
    let mut label_x=stage.right().min(clip.right()-42.)-5.;
    let mut right_y=stage.bottom().min(clip.bottom()-8.);
    for (i,b) in scene.regions.iter().filter(|b|!b.hidden && b.contains(frame as f32)).enumerate(){
        let [r,g,blue]=b.color;
        let color=C::from_rgb(r,g,blue);
        let stroke=Stroke::new(if b.locked{1.5}else{3.5},color);
        let outer=stage.expand(5.+i as f32*5.);
        let len=20_f32.min(outer.width()*0.3).min(outer.height()*0.3);
        for (q,dx,dy) in [(outer.left_top(),len,len),(outer.right_top(),-len,len),(outer.left_bottom(),len,-len),(outer.right_bottom(),-len,-len)]{
            p.line_segment([q,q+vec2(dx,0.)],stroke);
            p.line_segment([q,q+vec2(0.,dy)],stroke);
        }
        let bottom=stage.bottom()+13.;
        let y=if bottom+8.<=clip.bottom(){bottom}else{stage.top()-13.};
        let name=p.layout_no_wrap(b.name.clone(),egui::FontId::proportional(12.),color);
        let width=name.size().x;
        let right=stage.right()+12.;
        if right>=clip.left() && right+width+20.<=clip.right() && right_y>=clip.top()+7.{
            p.galley(pos2(right,right_y-name.size().y*0.5),name,color);
            if b.locked{ui_scenic::icons::draw(p,Rect::from_center_size(pos2(right+width+10.,right_y),vec2(14.,14.)),"lock",color);}
            right_y-=16.;
        }else if y>=clip.top()+7. && y<=clip.bottom()-7.{
            label_x-=width+if b.locked{18.}else{0.};
            p.galley(pos2(label_x,y-name.size().y*0.5),name,color);
            if b.locked{ui_scenic::icons::draw(p,Rect::from_center_size(pos2(label_x+width+10.,y),vec2(14.,14.)),"lock",color);}
            label_x-=12.;
        }else if clip.right()-stage.right()>22.{
            let at=pos2(stage.right()+7.+i as f32*16.,stage.bottom().min(clip.bottom())-10.);
            p.add(egui::epaint::TextShape::new(at,name,color).with_angle(-std::f32::consts::FRAC_PI_2));
            if b.locked{ui_scenic::icons::draw(p,Rect::from_center_size(at-vec2(0.,width+10.),vec2(13.,13.)),"lock",color);}
        }
    }
}
