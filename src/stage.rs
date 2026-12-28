use super::*;
use kc::{Bone,Limits,stable_ik};
#[derive(Clone,Copy)]
struct CaptureDrag { bone:u64, index:usize, center:V, offset:f32 }
pub(super) struct Drag {
    at:V,tip:V,key:kc::Key,fx:kc::Controls,mode:u8,capture:Option<CaptureDrag>,rotation:Option<(u64,V)>,push:Option<(u64,u8,V,V,Pos2)>,
}
fn rgb(c:[u8;3])->C {C::from_rgb(c[0],c[1],c[2])}
fn distance(p:Pos2,a:Pos2,b:Pos2)->f32 {
    let v=b-a;
    p.distance(a+v*((p-a).dot(v)/v.length_sq().max(0.001)).clamp(0.,1.))
}
impl Editor {
    pub(super) fn stage(&mut self,ui:&mut Ui){
        let (r,p)=ui.allocate_painter(ui.available_size().max(egui::Vec2::ZERO),Sense::click_and_drag());
        let p=p.with_clip_rect(r.rect.intersect(ui.clip_rect()));
        let size=vec2(self.doc.width as f32,self.doc.height as f32);
        let fit=(r.rect.width()/size.x).min(r.rect.height()/size.y)*0.93;
        let center=r.rect.center();
        if r.dragged_by(egui::PointerButton::Middle) {self.pan+=ui.input(|i|i.pointer.delta());}
        if let Some(pt)=r.hover_pos(){
            let old=self.zoom;
            self.zoom=(old*(ui.input(|i|i.smooth_scroll_delta.y)*0.002).exp()).clamp(0.1,20.);
            self.pan+=(pt-center-self.pan)*(1.-self.zoom/old);
        }
        let z=fit*self.zoom;
        if z<=0. {return}
        let origin=center+self.pan-size*(z*0.5);
        let screen=|v:V|origin+vec2(v.x,v.y)*z;
        let world=|pt:Pos2|V::new((pt.x-origin.x)/z,(pt.y-origin.y)/z);
        p.rect_filled(r.rect,0.,T.pasteboard);
        let stage=Rect::from_min_size(origin,size*z);
        p.rect_filled(stage.translate(vec2(3.,4.)),0.,T.stage_shadow);
        p.rect_filled(stage,0.,C::from_rgb(105,89,89));
        p.rect_stroke(stage,0.,Stroke::new(1.,T.stage_edge),egui::StrokeKind::Inside);
        p.text(r.rect.right_bottom()-vec2(6.,5.),egui::Align2::RIGHT_BOTTOM,format!("{:.0}%",z*100.),font(Type::Caption),T.text_dim);
        self.cache.resize_with(self.doc.scenes[self.scene].layers.len(),Playback::default);
        self.native_stage(ui,&r,&p,z,screen,world);
        let layers=&mut self.doc.scenes[self.scene].layers;
        let pointer=r.interact_pointer_pos().or_else(||r.hover_pos());
        let mouse=if r.drag_started(){ui.input(|i|i.pointer.press_origin())}else{pointer};
        let mut hit=None;let mut best=10.;
        let mut rotation_handle=None;let mut capture_handle=None;let mut capture_best=8.;let mut push_handle=None;let mut snap=None;let mut tip=V::ZERO;
        let f=self.frame;
        for (i,l) in layers.iter().enumerate(){
            if !l.visible || l.geometry {continue}
            let active=i==self.layer;
            let key=l.key(l.edit_frame(f,self.rest));
            let mut display_rig=None;
            let segs=if self.rest {key.rig.bones.iter().map(|b|(b.head,b.tail)).collect::<Vec<_>>()}else{
                let (rig,pose)=self.cache[i].sample_at_fps(l,f,self.doc.fps);
                display_rig=Some(rig.clone());
                stable_ik::segments(rig,pose)
            };
            let arm=display_rig.as_ref().unwrap_or(&key.rig);
            let effects=l.fx(f);
            let joint_color=|j|arm.joint_styles.get(&j).and_then(|v|v.color).map(rgb).or_else(||arm.bone_into(j).map(|b|rgb(b.color))).or_else(||effects.items.iter().find(|v|v.joint==j).map(|v|rgb(v.color))).unwrap_or(C::from_rgb(118,173,157));
            let pt=|j|arm.bones.iter().zip(&segs).find_map(|(b,&(a,t))|if b.child==j{Some(screen(t))}else if b.parent==j{Some(screen(a))}else{None});
            for (b,&(head,tail)) in arm.bones.iter().zip(&segs) {
                let (a,t)=(screen(head),screen(tail));
                let picked=active && (self.pick==Some(Pick::Bone(b.id)) || self.selected_bones.contains(&b.id));
                let guide=|id|if picked{C::WHITE}else if active{joint_color(id)}else{joint_color(id).gamma_multiply(0.5)};
                wedge_gradient(&p,a,t,guide(b.parent),guide(b.child),picked,1.);
                if picked && self.rest {
                    for geom in layers.iter().filter(|g|g.geometry && g.visible) {
                        for curve in geom.key(f).curves {
                            if let Some(bind)=curve.bind.filter(|v|v.layer==i && v.bone.is_none()) {
                                let cap=bind.capture(b.id,b.head.distance(b.tail));
                                attraction_rings(&p,a,screen(tail),[cap.head_inner*z,cap.head_outer*z,cap.tail_inner*z,cap.tail_outer*z],joint_color(b.parent),joint_color(b.child));
                                if !geom.locked && !l.locked && !self.draw && self.pick==Some(Pick::Bone(b.id)) {
                                    let direction=(t-a).normalized();
                                    let normal=if direction==egui::Vec2::ZERO {vec2(0.,1.)}else{direction.rot90()};
                                    for (index,center,radius,color) in [(0,head,cap.head_inner,joint_color(b.parent)),(1,head,cap.head_outer,joint_color(b.parent)),(2,tail,cap.tail_inner,joint_color(b.child)),(3,tail,cap.tail_outer,joint_color(b.child))] {
                                        let grip=screen(center)+normal*(radius*z*if index%2==0 {-1.}else{1.});
                                        if index%2==0 {p.circle(grip,4.5,C::WHITE,Stroke::new(1.5,color));}
                                        else {let rect=Rect::from_center_size(grip,vec2(9.,9.));p.rect_filled(rect,1.,C::WHITE);p.rect_stroke(rect,1.,Stroke::new(1.5,color),egui::StrokeKind::Outside);}
                                        if let Some(m)=mouse {let d=m.distance(grip);if d<capture_best {capture_best=d;capture_handle=Some(CaptureDrag{bone:b.id,index,center,offset:radius-world(m).distance(center)});}}
                                    }
                                }

                            }
                        }
                    }
                }

                if active && !l.locked && let Some(m)=mouse {
                    let d=distance(m,a,t);
                    if d<best {best=d;tip=tail;hit=Some(Pick::Bone(b.id));}
                }
            }
            for (&joint,v) in &arm.pushups {
                if !v.enabled {continue}
                let Some((idx,b))=arm.bones.iter().enumerate().find(|(_,b)|b.child==joint).or_else(||arm.bones.iter().enumerate().find(|(_,b)|b.parent==joint)) else{continue};
                let (a,t)=segs[idx];let axis=(t-a).normalized();let base=if b.child==joint{t}else{a};
                let q=screen(base);let c=screen(base+axis*v.along+axis.perp()*v.normal);
                let chain=kc::pushup::viper::sections(arm,joint,&segs);
                if let Some(nodes)=&chain {
                    let color=C::from_rgb(255,120,70);
                    for pair in nodes.windows(2) {
                        p.line_segment([screen(pair[0].center),screen(pair[1].center)],Stroke::new(1.5,C::YELLOW));
                    }
                    for (index,node) in nodes.iter().enumerate() {
                        let pos=screen(node.center);
                        p.circle_stroke(pos,node.radius*z,Stroke::new(1.,color));
                        if index==0 || index+1==nodes.len(){p.circle_filled(pos,5.,C::YELLOW);}else{p.circle_filled(pos,2.,color);}
                    }
                } else {
                p.circle_stroke(q,v.falloff*z,Stroke::new(1.,C::GRAY));p.circle_stroke(c,v.radius*v.scale*z,Stroke::new(1.5,ACCENT));
                if v.muscle.is_some_and(|m|m.enabled) {
                    if let Some(m)=v.muscle.filter(|m|m.enabled) {
                        let anchor=|a:kc::pushup::Anchor| {let i=arm.bones.iter().position(|b|b.id==a.bone)?;let b=&arm.bones[i];let (h,t)=segs[i];let rh=arm.point(b.parent).unwrap_or(b.head);Some((rh+(b.tail-rh)*a.u+(b.tail-rh).normalized().perp()*a.normal,h+(t-h)*a.u+(t-h).normalized().perp()*a.normal))};
                        if let (Some((ra,x)),Some((rb,y)))=(anchor(m.anchors[0]),anchor(m.anchors[1])) {
                            let rest=ra.distance(rb);let len=x.distance(y);
                            if rest>1e-4 && len.is_finite() {
                                let ratio=len/rest;let gain=m.strength.clamp(0.,1.);
                                let extra=(y-x).perp()*(v.radius*m.bulge.clamp(-2.,2.)*gain*(1.-ratio).max(0.)/len.max(rest*0.05));
                                let target=base+axis*v.along+axis.perp()*v.normal+extra;
                                let radius=v.radius*(v.scale+gain*(ratio.max(1./64.).sqrt().recip()-1.));
                                let (offset,dr)=m.motion.unwrap_or((V::ZERO,0.));
                                let actual=screen(target+offset);let goal=screen(target);
                                p.line_segment([screen(x),screen(y)],Stroke::new(1.5,C::YELLOW));
                                p.circle_filled(screen(x),5.,C::YELLOW);
                                p.circle_filled(screen(y),5.,C::YELLOW);
                                p.circle_stroke(goal,radius.max(0.)*z,Stroke::new(1.,C::YELLOW));
                                p.circle_stroke(actual,(radius+dr).max(0.)*z,Stroke::new(2.,C::from_rgb(255,120,70)));
                                p.line_segment([goal,actual],Stroke::new(1.5,C::from_rgb(255,120,70)));
                                p.circle_filled(actual,3.,C::from_rgb(255,120,70));
                            }
                        }
                    }
                }

                }
                if active && (matches!(self.pick,Some(Pick::Joint(j)|Pick::Fx(j)) if j==joint) || matches!(self.pick,Some(Pick::Bone(id)) if arm.bone(id).is_some_and(|b|b.child==joint))) {
                    if self.rest {
                        for geom in layers.iter().filter(|g|g.geometry && g.visible) {
                            for curve in &geom.key(f).curves {
                                if !curve.bind.as_ref().is_some_and(|b|b.layer==i){continue}
                                let path=curve.binding_points(arm).map(|(p,_)|p).unwrap_or_else(||curve.path.clone());
                                for cp in path.controls(){let point=kc::curves::point(cp);let t=chain.as_ref().map_or_else(||(1.-point.distance(base)/v.falloff.max(1.)).clamp(0.,1.),|nodes|kc::pushup::viper::deformation(nodes,point,v).1);if t>0. {p.circle_filled(screen(point),2.+3.*t,joint_color(joint).gamma_multiply(0.28+0.72*t));}}
                            }
                        }
                    }
                    let handles=[(c,0),(c+vec2(v.radius*v.scale*z,0.),1),(q+vec2(0.,-v.falloff*z),2)];
                    for (h,mode) in handles {p.circle_filled(h,4.,ACCENT);if !l.locked && mouse.is_some_and(|m|m.distance(h)<8.) {push_handle=Some((joint,mode,axis,base,c));}}
                    if let Some(muscle)=v.muscle.filter(|m|m.enabled) {for (n,anchor) in muscle.anchors.iter().enumerate(){if let Some(i)=arm.bones.iter().position(|b|b.id==anchor.bone){let (h,t)=segs[i];let q=screen(h+(t-h)*anchor.u+(t-h).normalized().perp()*anchor.normal);p.circle_filled(q,5.,C::YELLOW);if !l.locked && self.rest && mouse.is_some_and(|m|m.distance(q)<8.){push_handle=Some((joint,3+n as u8,axis,base,c));}}}}
                }
            }
            for link in arm.angle_links.iter().filter(|v|v.enabled) {
                let end=|id|arm.bone(id).and_then(|b|pt(if b.child==link.joint{b.parent}else{b.child}));
                if let (Some(o),Some(a),Some(b))=(pt(link.joint),end(link.first),end(link.second)){
                    let (u,v)=(a-o,b-o);
                    let radius=u.length().min(v.length())*0.25;
                    let start=u.y.atan2(u.x);
                    let sweep=(u.x*v.y-u.y*v.x).atan2(u.x*v.x+u.y*v.y);
                    let steps=((sweep.abs()/0.13).ceil() as usize).clamp(6,32);
                    let arc=|i:usize|o+egui::Vec2::angled(start+sweep*i as f32/steps as f32)*radius;
                    let mid=|id|arm.bone(id).map_or(T.icon,|b|spring_gradient_color(joint_color(b.parent),joint_color(b.child),0.5));
                    let (first,second)=(mid(link.first),mid(link.second));
                    for n in 0..steps{
                        p.line_segment([arc(n),arc(n+1)],Stroke::new(2.,spring_gradient_color(first,second,(n as f32+0.5)/steps as f32)));
                    }
                }
            }
            for (b,&(a,t)) in arm.bones.iter().zip(&segs){
                for (id,v) in [(b.parent,a),(b.child,t)] {
                    let q=screen(v);
                    if effects.items.iter().any(|e|e.joint==id){p.circle_stroke(q,8.,Stroke::new(1.6,joint_color(id)));}
                    if active && self.pick==Some(Pick::Joint(id)){
                        p.circle_stroke(q,8.,Stroke::new(1.5,C::WHITE));
                        let h=q+vec2(24.,0.);
                        p.circle_stroke(q,24.,Stroke::new(1.,C::WHITE));
                        p.circle(h,5.,T.pasteboard,Stroke::new(1.5,C::WHITE));
                        if !l.locked && mouse.is_some_and(|m|m.distance(h)<9.) {rotation_handle=Some((id,v));}
                    }
                    if active && !l.locked && let Some(m)=mouse && m.distance(q)<10. {
                        snap=Some((id,v));tip=v;hit=Some(Pick::Joint(id));
                    }
                }
            }
            for e in &effects.items {
                let Some(j)=pt(e.joint) else{continue};
                let q=screen(e.pos);let radius=(10.*e.scale*z).max(5.);
                let c=rgb(e.color);let v=egui::Vec2::angled(e.rotation)*radius;
                if !self.rest && q.distance(j)>2. {p.line_segment([j,q],Stroke::new(1.,c.gamma_multiply(0.7)));}
                for d in [v,v.rot90()] {p.line_segment([q-d,q+d],Stroke::new(2.,c));}
                
                if active && self.pick==Some(Pick::Fx(e.joint)){p.rect_stroke(Rect::from_center_size(q,vec2(radius,radius)*2.),0.,Stroke::new(1.,T.selection),egui::StrokeKind::Outside);p.circle(q,4.,C::WHITE,Stroke::new(1.,T.ink));}
                if active && !l.fx_locked && !self.rest && let Some(m)=mouse && (m.distance(q)<9. || distance(m,q-v,q+v)<5. || distance(m,q-v.rot90(),q+v.rot90())<5.) {
                    hit=Some(Pick::Fx(e.joint));
                }
            }
        }
        // Capture grips take precedence over posing and joint hit tests.
        if let Some(h)=capture_handle {hit=Some(Pick::Bone(h.bone));}
        if let Some((j,_))=rotation_handle {hit=Some(Pick::Joint(j));capture_handle=None;push_handle=None;}
        let l=&mut layers[self.layer];
        let bone_frame=l.edit_frame(f,self.rest);
        let rig=l.key(bone_frame).rig;
        self.selected_bones.retain(|id|rig.bone(*id).is_some());
        if matches!(self.pick,Some(Pick::Bone(id)) if rig.bone(id).is_none()) || matches!(self.pick,Some(Pick::Joint(id)|Pick::Fx(id)) if rig.point(id).is_none()){self.pick=None;self.start=None;}
        if r.secondary_clicked(){self.draw=false;self.start=None;return}
        if !ui.is_enabled() || l.geometry || !l.visible {return}
        if l.locked && self.draw {self.start=None;return}
        if self.draw {
            if let Some((_,a))=self.start && let Some(m)=r.hover_pos(){p.line_segment([screen(a),m],Stroke::new(1.,ACCENT));}
            if r.clicked() && let Some(m)=pointer {
                let id=l.next_id();let at=world(m);
                if let Some((parent,head))=self.start {
                    if head.distance(at)<1. {return}
                    let mut k=l.key(bone_frame);
                    let root=k.rig.bone_into(parent).is_none();
                    let range=root.then_some(Limits{min:-10000.,max:10000.});
                    let child=id+2;
                    k.rig.ensure_joint_name(parent);
                    k.rig.ensure_joint_name(child);
                    k.rig.bones.push(Bone{id:id+1,name:format!("Bone {}",id+1),parent,child,head,tail:at,color:[98,191,174],limits:None,slide_x:range,slide_y:range});
                    l.keys.insert(bone_frame,k);self.start=Some((child,at));self.selected_bones.clear();self.pick=Some(Pick::Joint(child));self.fx=false;
                }else{self.start=Some(snap.unwrap_or((id,at)));self.selected_bones.clear();self.pick=snap.map(|(j,_)|Pick::Joint(j));}
            }
            return
        }
        if r.clicked() || r.drag_started_by(egui::PointerButton::Primary) {
            self.drag=None;
            let extend=ui.input(|i|i.modifiers.shift || i.modifiers.ctrl);
            if r.clicked() && extend && let Some(Pick::Bone(id))=hit {
                if let Some(Pick::Bone(old))=self.pick && !self.selected_bones.contains(&old){self.selected_bones.push(old);}
                if let Some(index)=self.selected_bones.iter().position(|&v|v==id){self.selected_bones.remove(index);}else{self.selected_bones.push(id);}
                self.pick=self.selected_bones.last().copied().map(Pick::Bone);self.fx=false;self.playing=None;return
            }
            self.selected_bones.clear();self.pick=hit;self.fx=matches!(hit,Some(Pick::Fx(_)));self.playing=None;
            if hit.is_some() && r.drag_started() && let Some(m)=mouse {
                let mode=ui.input(|i|if i.modifiers.alt{1}else if i.modifiers.shift{2}else{0});
                self.drag=Some(Drag{at:world(m),tip,key:l.key(bone_frame),fx:l.fx(f),mode,capture:capture_handle,rotation:rotation_handle,push:if capture_handle.is_some(){None}else{push_handle}});
                if capture_handle.is_none() && let Some((j,..))=push_handle {self.pick=Some(Pick::Joint(j));self.fx=false;}
            }
        }
        if !(r.dragged_by(egui::PointerButton::Primary)||r.drag_stopped()) {return}
        let (Some(d),Some(m),Some(pick))=(&self.drag,pointer,self.pick) else{return};
        let dest=world(m);let delta=dest-d.at;
        if l.locked && !matches!(pick,Pick::Fx(_)){return}
        if l.fx_locked && matches!(pick,Pick::Fx(_)){return}
        if let Some(h)=d.capture {
            if !self.rest {return}
            let Some(bone)=rig.bone(h.bone) else{return};
            let length=bone.head.distance(bone.tail);
            let radius=(dest.distance(h.center)+h.offset).clamp(0.01,10000.);
            for geom in layers.iter_mut().filter(|g|g.geometry && g.visible && !g.locked) {
                let mut key=geom.key(f);let mut changed=false;
                for curve in &mut key.curves {
                    let Some(bind)=curve.bind.as_mut().filter(|b|b.layer==self.layer && b.bone.is_none()) else{continue};
                    let c=bind.capture(h.bone,length);
                    let mut values=[c.head_inner,c.head_outer,c.tail_inner,c.tail_outer];
                    values[h.index]=if h.index%2==0 {radius.min(values[h.index+1])}else{radius};
                    values[0]=values[0].min(values[1]);values[2]=values[2].min(values[3]);
                    bind.capture_limits.retain(|v|v.0!=h.bone);bind.capture_limits.push((h.bone,values));changed=true;
                }
                if changed {geom.keys.insert(f,key);}
            }
            return
        }
        let mut k=d.key.clone();let mut fx=d.fx.clone();
        if let Some((j,center))=d.rotation {
            let a=d.at-center;let b=dest-center;
            if a.dot(a)>1e-6 && b.dot(b)>1e-6 {
                let delta=(a.x*b.y-a.y*b.x).atan2(a.dot(b));
                if self.rest {let angle=k.rig.joint_styles.get(&j).map_or(0.,|s|s.rest_rotation);k.rig.rotate_rest_joint(j,angle+delta);}
                else {let angle=k.pose.joint_rotation(&k.rig,j);k.pose.set_joint_rotation(&k.rig,j,angle+delta);}
                if !l.fx_locked {fx.ik_start=None;fx.reset_history=true;l.controls.insert(f,fx);}l.keys.insert(bone_frame,k);self.cache[self.layer]=Playback::default();
            }
            return
        }
        if let Some((j,mode,axis,base,c))=d.push {
            if let Some(v)=k.rig.pushups.get_mut(&j){match mode {
                0=>{v.along+=delta.dot(axis);v.normal+=delta.dot(axis.perp());},
                1=>{let radius=(m-c).length()/z;if self.rest {v.radius=(radius/v.scale.max(0.05)).clamp(1.,10000.);}else{v.scale=(radius/v.radius.max(1.)).clamp(0.05,8.);}},
                2=>v.falloff=dest.distance(base).clamp(1.,10000.),
                3|4=>{if let Some(a)=v.muscle.as_mut().map(|m|&mut m.anchors[(mode-3) as usize]) {if let Some(b)=rig.bone(a.bone){let axis=b.tail-b.head;let len=axis.dot(axis);if len>1e-6 {a.u=(dest-b.head).dot(axis)/len;a.normal=(dest-b.head).dot(axis.normalized().perp());}}}},
                _=>{}
            }v.constrain();}
            l.keys.insert(bone_frame,k);return
        }
        match pick {
            Pick::Fx(id)=>{
                if let Some(e)=fx.items.iter_mut().find(|v|v.joint==id){
                    match d.mode {
                        1=>e.rotation+=delta.x*z*0.02,
                        2=>e.scale=(e.scale*(delta.x*z*0.01).exp()).clamp(0.2,8.),
                        _=>e.pos=e.pos+delta,
                    }
                    if f==1 && d.mode==0 {
                        if fx.items==l.fx(f).items {return}
                        self.cache[self.layer].anchor_first(l,&mut fx);
                    } else {fx.ik_start=None;}
                    l.controls.insert(f,fx);
                }
            }
            Pick::Bone(_) | Pick::Joint(_)=>{
                let id=match pick{Pick::Bone(n)=>k.rig.bone(n).unwrap().child,Pick::Joint(n)=>n,_=>return};
                if self.rest {
                    let at=k.rig.point(id).unwrap();
                    k.rig.move_joint(id,at+delta);
                    if !l.fx_locked && let Some(e)=fx.items.iter_mut().find(|v|v.joint==id){
                        e.pos=e.pos+(k.rig.point(id).unwrap()-at);l.controls.insert(f,fx);
                    }
                }else if let Some(b)=k.rig.bone_into(id).cloned(){
                    if k.rig.angle_driven(b.id,&fx.items){return}
                    k.rig.joint_effectors=fx.items;
                    if let Some(result)=stable_ik::solve_drag(&k.rig,&d.key.pose,b.id,b.tail,d.tip+delta,Some(delta),l.gate){
                        let mut edited=result.pose.allowed(&k.rig);
                        let driven=k.rig.driven_bones(k.rig.joint_effectors.iter().map(|e|e.joint));
                        for j in &mut edited.0 {
                            if driven.contains(&j.bone) {
                                j.angle=d.key.pose.angle(j.bone);
                            }
                        }
                        k.pose=edited;
                    }
                    k.rig.joint_effectors.clear();
                }else{
                    for b in k.rig.bones.iter().filter(|b|b.parent==id){k.pose.set_slide(b.id,b.allow_slide(d.key.pose.slide(b.id)+delta));}
                }
                l.keys.insert(bone_frame,k);
            }
        }
    }
}

use egui::Color32;
const JOINT:f32=6.;const END:f32=4.2;const WIDE:f32=12.5;
fn wedge_gradient(painter: &egui::Painter, a: Pos2, b: Pos2, start: Color32, end: Color32, strong: bool, thickness: f32) {
    let d = b - a;
    let len = d.length();
    // Keep the default Stage overlay slimmer than the pre-R212 wedge; the layer multiplier still applies.
    let width = (if strong { 2.8 } else { 0.85 }) * thickness;
    if len > JOINT * 2.0 {
        let dir = d / len;
        let n = egui::vec2(-dir.y, dir.x);
        let w = (len * 0.07).clamp(JOINT * 0.65, WIDE * 0.65) * thickness;
        let shoulder = a + dir * (w * 1.2).min(len * 0.3);
        // Finish beneath the end disc, not beyond the visible joint.
        let tip = b - dir * END;
        let mut mesh = egui::Mesh::default();
        for (point, color) in [(a, start), (shoulder + n * w, start), (tip, end), (shoulder - n * w, start)] {
            mesh.colored_vertex(point, color.gamma_multiply(0.30));
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(egui::Shape::mesh(mesh));
        for from in [shoulder + n * w, shoulder - n * w] {
            painter.line_segment([a, from], Stroke::new(width, start));
            painter.line_segment([from, tip], Stroke::new(width, end));
        }
    }
    painter.circle(a, JOINT, start.gamma_multiply(0.8), Stroke::new(width, start));
    painter.circle(b, END, end.gamma_multiply(0.8), Stroke::new(width, end));
}

fn spring_gradient_color(start: Color32, end: Color32, t: f32) -> Color32 {
    let mix = |a: u8, b: u8| (a as f32 * (1.0 - t) + b as f32 * t).round() as u8;
    Color32::from_rgba_unmultiplied(mix(start.r(), end.r()), mix(start.g(), end.g()), mix(start.b(), end.b()), mix(start.a(), end.a()))
}


// AC bone_tool::attraction_rings, adapted to KC legacy capture radii.
fn attraction_rings(p:&egui::Painter,a:Pos2,b:Pos2,r:[f32;4],first:C,last:C) {
    let side=(b-a).normalized().rot90();
    for (h,t,dashed,color) in [(r[1],r[3],false,first),(r[0],r[2],true,last)] {
        for sign in [-1.,1.] {
            let start=a+side*(h*sign);let end=b+side*(t*sign);
            if dashed {for step in (0..24).step_by(3) {p.line_segment([start+(end-start)*(step as f32/24.),start+(end-start)*((step+2) as f32/24.)],Stroke::new(1.1,color));}}
            else {p.line_segment([start,end],Stroke::new(1.4,color));}
        }
    }
    for (center,inner,radius,color) in [(a,r[0],r[1],first),(b,r[2],r[3],last)] {
        p.circle_stroke(center,radius,Stroke::new(1.4,color));
        for step in (0..48).step_by(3) {let at=|n:usize|center+egui::Vec2::angled(std::f32::consts::TAU*n as f32/48.)*inner;p.line_segment([at(step),at(step+2)],Stroke::new(1.1,color));}
    }
}
