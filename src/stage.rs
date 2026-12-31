use super::*;
use kc::{Bone,Limits,stable_ik};
#[derive(Clone,Copy)]
struct CaptureDrag { bone:u64, index:usize, center:V, offset:f32 }
#[derive(Clone,Copy)]
struct LimitDrag { bone:u64, upper:bool, center:V, initial:f32 }
pub(super) struct Drag {
    duplicate:Option<(u64,Vec<u64>)>,at:V,tip:V,key:kc::Key,fx:kc::Controls,mode:u8,limit:Option<LimitDrag>,capture:Option<CaptureDrag>,rotation:Option<(u64,V)>,push:Option<(u64,u8,V,V,Pos2)>,
}
fn mirror_name(name:&str,id:u64)->String {
    let normalized=kc::armature::normalize_rig_identifier(name);let name=normalized.as_str();
    for (a,b) in [('R','L'),('r','l'),('L','R'),('l','r')] {if let Some(rest)=name.strip_prefix(a){return format!("{b}{rest}");}}
    format!("{name}_{id}")
}
fn unique_name(names:&mut std::collections::HashSet<String>, base:String)->String {
    if names.insert(base.clone()){return base;}
    let mut n=2u64;
    loop {let candidate=format!("{base}_{n}");if names.insert(candidate.clone()){return candidate;}n+=1;}
}
fn rgb(c:[u8;3])->C {C::from_rgb(c[0],c[1],c[2])}
fn distance(p:Pos2,a:Pos2,b:Pos2)->f32 {
    let v=b-a;
    p.distance(a+v*((p-a).dot(v)/v.length_sq().max(0.001)).clamp(0.,1.))
}
impl Editor {
    fn bone_topology(&mut self,id:u64,axis:Option<V>){
        let mut names:std::collections::HashSet<String>=self.doc.scenes[self.scene].layers.iter().flat_map(|l|l.keys.values()).flat_map(|k|k.rig.bones.iter()).map(|b|b.display_name()).collect();
        let layers=&mut self.doc.scenes[self.scene].layers;
        let l=&mut layers[self.layer];
        if !self.rest || l.locked || l.geometry {return}
        let frame=l.edit_frame(self.frame,true);
        let mut key=l.key(frame);
        let Some(root)=key.rig.bone(id).cloned() else{return};
        let mut next=l.next_id();
        let mut capture_map=Vec::new();
        let selected;
        if let Some(point)=axis {
            let d=point-root.head;let norm=d.dot(d);
            if !norm.is_finite() || norm<0.000001 {self.status="Choose a distinct axis point".into();return}
            let reflect=|v:V|{let q=v-root.head;root.head+d*(2.*q.dot(d)/norm)-q};
            let flip=|v:Limits|Limits{min:-v.max,max:-v.min};
            let branch=key.rig.branch(root.child);
            let originals:Vec<_>=key.rig.bones.iter().filter(|b|b.id==id || branch.contains(&b.parent)).cloned().collect();
            let mut nodes=std::collections::BTreeMap::from([(root.parent,root.parent)]);
            let mut ids=std::collections::BTreeMap::new();
            for b in &originals {ids.insert(b.id,next);nodes.insert(b.child,next+1);next+=2;}
            for mut b in originals {
                let old=b.id;let child=b.child;let length=b.head.distance(b.tail);
                b.id=ids[&old];b.parent=nodes[&b.parent];b.child=nodes[&child];
                b.name=unique_name(&mut names,mirror_name(&b.display_name(),b.id));b.head=reflect(b.head);b.tail=reflect(b.tail);b.limits=b.limits.map(flip);
                if !b.head.is_finite() || !b.tail.is_finite(){return}
                if let Some(mut style)=key.rig.joint_styles.get(&child).cloned(){style.name=mirror_name(&style.name,b.child);style.rest_rotation=-style.rest_rotation;key.rig.joint_styles.insert(b.child,style);}
                if let Some(mut v)=key.rig.pushups.get(&child).copied(){v.normal=-v.normal;if let Some(m)=&mut v.muscle {for a in &mut m.anchors {if let Some(&n)=ids.get(&a.bone){a.bone=n;a.normal=-a.normal;}}m.bulge=-m.bulge;}key.rig.pushups.insert(b.child,v);}
                capture_map.push((old,b.id,length,false));key.rig.bones.push(b);
            }
            for mut link in key.rig.angle_links.clone(){if let (Some(&a),Some(&b),Some(&j))=(ids.get(&link.first),ids.get(&link.second),nodes.get(&link.joint)){link.first=a;link.second=b;link.joint=j;link.rest_angle=-link.rest_angle;key.rig.angle_links.push(link);}}
            for (&old,&new) in &ids {if l.muted_bone_springs.contains(&old){l.muted_bone_springs.insert(new);}if let Some(sp)=key.bone_springs.get(&old).copied(){key.bone_springs.insert(new,sp);}}
            selected=ids[&id];
        }else{
            let length=root.head.distance(root.tail);if length<0.02{return}
            let joint=next;let new_id=next+1;let mid=(root.head+root.tail)*0.5;
            let index=key.rig.bones.iter().position(|b|b.id==id).unwrap();
            key.rig.bones[index].child=joint;key.rig.bones[index].tail=mid;
            let mut second=root.clone();second.id=new_id;second.parent=joint;second.head=mid;second.name=unique_name(&mut names,format!("{}_{}",root.display_name(),new_id));second.limits=None;second.slide_x=None;second.slide_y=None;
            key.rig.ensure_joint_name(joint);key.rig.bones.insert(index+1,second);
            for v in key.rig.pushups.values_mut(){if let Some(m)=&mut v.muscle{for a in &mut m.anchors{if a.bone==id{a.u*=2.;if a.u>1.{a.u-=1.;a.bone=new_id;}}}}}
            for link in &mut key.rig.angle_links {if link.joint==root.child{if link.first==id{link.first=new_id;}if link.second==id{link.second=new_id;}}}
            capture_map.push((id,new_id,length,true));selected=new_id;
        }
        l.keys.insert(frame,key);
        for geom in layers.iter_mut().filter(|g|g.geometry){
            let Some((&start,_))=geom.keys.range(..=self.frame).next_back() else{continue};
            let Some(k)=geom.keys.get_mut(&start) else{continue};
            for curve in &mut k.curves {if let Some(bind)=curve.bind.as_mut().filter(|b|b.layer==self.layer && b.bone.is_none()){
                for &(old,new,length,split) in &capture_map {let c=bind.capture(old,length);let mut a=[c.head_inner,c.head_outer,c.tail_inner,c.tail_outer];let mut b=a;
                    if split {let inner=(a[0]+a[2])*0.5;let outer=(a[1]+a[3])*0.5;a[2]=inner;a[3]=outer;b[0]=inner;b[1]=outer;bind.capture_limits.retain(|v|v.0!=old);bind.capture_limits.push((old,a));}
                    bind.capture_limits.retain(|v|v.0!=new);bind.capture_limits.push((new,b));
                }
            }}
        }
        self.pick=Some(Pick::Bone(selected));self.selected_bones.clear();self.start=None;self.drag=None;self.playing=None;self.cache.clear();
    }
    pub(super) fn stage(&mut self,ui:&mut Ui){
        let (r,p)=ui.allocate_painter(ui.available_size().max(egui::Vec2::ZERO),Sense::click_and_drag());
        let p=p.with_clip_rect(r.rect.intersect(ui.clip_rect()));
        let size=vec2(self.doc.width as f32,self.doc.height as f32);
        let fit=(r.rect.width()/size.x).min(r.rect.height()/size.y)*0.93;
        let fit=if self.doc.scenes[self.scene].regions.iter().any(|b|!b.hidden){
            fit.min((r.rect.height()-44.).max(1.)/size.y).min((r.rect.width()-16.).max(1.)/size.x)
        }else{fit};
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
        let pin_mode=self.pin_pick.is_some();
        let mut curve_hit=None;
        self.native_stage(&mut curve_hit,ui,&r,&p,z,screen,world);
        let layers=&self.doc.scenes[self.scene].layers;
        let pointer=r.interact_pointer_pos().or_else(||r.hover_pos());
        let mouse=if r.drag_started(){ui.input(|i|i.pointer.press_origin())}else{pointer};
        let mut hit=None;let mut fx_context=None;let mut best=10.;
        let mut limit_handle=None;let mut limit_best=9.;let mut rotation_handle=None;let mut capture_handle=None;let mut capture_best=8.;let mut push_handle=None;let mut snap=None;let mut tip=V::ZERO;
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
                if picked && self.rest && let Some(lim)=b.limits {
                    let axis=t-a;
                    let base=axis.y.atan2(axis.x);
                    let radius=(axis.length()*0.65).clamp(32.,100.);
                    let color=C::from_rgb(255,192,80);
                    let sweep=(lim.max-lim.min).clamp(0.,std::f32::consts::TAU);
                    let steps=((sweep/0.10).ceil() as usize).clamp(1,64);
                    let point=|angle:f32,r:f32|a+egui::Vec2::angled(base+angle)*r;
                    for n in 0..steps {p.line_segment([point(lim.min+sweep*n as f32/steps as f32,radius),point(lim.min+sweep*(n+1) as f32/steps as f32,radius)],Stroke::new(2.,color));}
                    for (upper,angle,rad) in [(false,lim.min,radius),(true,lim.max,radius+16.)] {
                        let grip=point(angle,rad);
                        p.line_segment([a,grip],Stroke::new(1.,color));
                        p.circle(grip,5.,T.pasteboard,Stroke::new(2.,color));
                        p.text(grip+vec2(8.,-8.),egui::Align2::LEFT_BOTTOM,if upper{"Max"}else{"Min"},font(Type::Caption),color);
                        if !l.locked && let Some(m)=mouse {let d=m.distance(grip);if d<limit_best {limit_best=d;limit_handle=Some(LimitDrag{bone:b.id,upper,center:head,initial:angle});}}
                    }
                }
                if picked && self.rest {
                    for geom in layers.iter().filter(|g|g.geometry && g.visible) {
                        for curve in geom.key(f).curves {
                            if let Some(bind)=curve.bind.filter(|v|v.layer==i && v.bone.is_none()) {
                                let cap=bind.capture(b.id,b.head.distance(b.tail));
                                attraction_rings(&p,a,screen(tail),[cap.head_inner*z,cap.head_outer*z,cap.tail_inner*z,cap.tail_outer*z],joint_color(b.parent),joint_color(b.child));
                                {
                                    let direction=(t-a).normalized();
                                    let normal=if direction==egui::Vec2::ZERO {vec2(0.,1.)}else{direction.rot90()};
                                    for (index,center,radius,color) in [(0,head,cap.head_inner,joint_color(b.parent)),(1,head,cap.head_outer,joint_color(b.parent)),(2,tail,cap.tail_inner,joint_color(b.child)),(3,tail,cap.tail_outer,joint_color(b.child))] {
                                        let grip=screen(center)+normal*(radius*z*if index%2==0 {-1.}else{1.});
                                        if index%2==0 {p.circle(grip,4.5,C::WHITE,Stroke::new(1.5,color));}
                                        else {let rect=Rect::from_center_size(grip,vec2(9.,9.));p.rect_filled(rect,1.,C::WHITE);p.rect_stroke(rect,1.,Stroke::new(1.5,color),egui::StrokeKind::Outside);}
                                        if !l.locked && let Some(m)=mouse {let d=m.distance(grip);if d<capture_best {capture_best=d;capture_handle=Some(CaptureDrag{bone:b.id,index,center,offset:radius-world(m).distance(center)});}}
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
                    if !l.fx_hidden && effects.items.iter().any(|e|e.joint==id){p.circle_stroke(q,8.,Stroke::new(1.6,joint_color(id)));}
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
            for e in effects.items.iter().filter(|_|!l.fx_hidden) {
                let Some(j)=pt(e.joint) else{continue};
                let q=screen(if self.rest {e.pos}else{self.cache[i].resolved_position(e.joint).unwrap_or(e.pos)});let radius=(10.*e.scale*z).max(5.);
                if self.rest && let Some(pin)=effects.pins.get(&e.joint)
                    && let Some(g)=layers.get(pin.layer).filter(|g|g.visible && g.geometry)
                    && let Some(curve)=g.key(f).curves.into_iter().find(|c|c.id==pin.curve)
                    && let Ok(v)=curve.path.evaluate(pin.u) {
                    let anchor=screen(V::new(v.x as f32,v.y as f32));
                    p.line_segment([q,anchor],Stroke::new(1.,T.selection));
                    p.circle_stroke(anchor,5.,Stroke::new(2.,T.selection));
                }
                let c=rgb(e.color);let angle=if self.rest {e.rotation}else{self.cache[i].resolved_rotation(e.joint).unwrap_or(e.rotation)};let v=egui::Vec2::angled(angle)*radius;
                if !self.rest && q.distance(j)>2. {p.line_segment([j,q],Stroke::new(1.,c.gamma_multiply(0.7)));}
                for d in [v,v.rot90()] {p.line_segment([q-d,q+d],Stroke::new(2.,c));}
                
                if active && self.pick==Some(Pick::Fx(e.joint)) {
                    let side=radius.max(9.)*2.0+4.0;
                    let bounds=Rect::from_center_size(q,vec2(side,side));
                    p.rect_stroke(bounds,0.,Stroke::new(2.,T.selection),egui::StrokeKind::Outside);
                }
                if !l.fx_locked && (!self.rest || r.secondary_clicked() || (active && (self.fx || l.locked) && !self.draw))
                    && let Some(m)=mouse && (m.distance(q)<9. || distance(m,q-v,q+v)<5. || distance(m,q-v.rot90(),q+v.rot90())<5.) {
                    // Keep the active rig when several targets overlap.
                    if active || fx_context.is_none() {fx_context=Some((i,e.joint));}
                }
            }
        }
        regions::stage_marks(&p,stage,&self.doc.scenes[self.scene],f);
        if self.doc.scenes[self.scene].protected(f as f32){return}
        // Capture grips take precedence over posing and joint hit tests.
        if let Some(h)=capture_handle {hit=Some(Pick::Bone(h.bone));}
        if capture_handle.is_some() {rotation_handle=None;push_handle=None;}
        else if let Some((j,_))=rotation_handle {hit=Some(Pick::Joint(j));push_handle=None;}
        if let Some(h)=limit_handle {hit=Some(Pick::Bone(h.bone));capture_handle=None;rotation_handle=None;push_handle=None;fx_context=None;}
        if pin_mode{return}
        let primary = r.clicked_by(egui::PointerButton::Primary) || r.drag_started_by(egui::PointerButton::Primary);
        if ui.is_enabled() && (primary || r.secondary_clicked())
            && !self.native.build && !self.native.edit && !self.native.bind_mode
            && self.mirror_pick.is_none() && let Some((i,id))=fx_context {
            if self.layer!=i || !self.fx {self.reset_selection();}
            self.layer=i;
            self.fx=true;
            self.selected_bones.clear();
            hit=Some(Pick::Fx(id));
            self.pick=hit;
            capture_handle=None;
            push_handle=None;
            rotation_handle=None;
            if self.rest && primary {return}
        }
        // Resolve curve selection after the rig overlays have had first refusal.
        if hit.is_none() && push_handle.is_none() && let Some((i,id))=curve_hit && i!=self.layer {
            self.reset_selection();
            self.layer=i;
            self.fx=false;
            self.native.owner=Some((self.scene,i,f));
            self.native.ids.push(id);
            if r.double_clicked() {self.native.edit=true;self.rest=true;}
            ui.ctx().request_repaint();
            return
        }
        let mut names:std::collections::HashSet<String>=self.doc.scenes[self.scene].layers.iter().flat_map(|l|l.keys.values()).flat_map(|k|k.rig.bones.iter()).map(|b|b.display_name()).collect();
        let layers=&mut self.doc.scenes[self.scene].layers;
        let l=&mut layers[self.layer];
        let bone_frame=l.edit_frame(f,self.rest);
        let rig=l.key(bone_frame).rig;
        self.selected_bones.retain(|id|rig.bone(*id).is_some());
        if matches!(self.pick,Some(Pick::Bone(id)) if rig.bone(id).is_none()) || matches!(self.pick,Some(Pick::Joint(id)|Pick::Fx(id)) if rig.point(id).is_none()){self.pick=None;self.start=None;}
        let target=(self.scene,self.layer,bone_frame);
        if self.mirror_pick.is_some_and(|(a,b,c,id)| !self.rest || l.locked || (a,b,c)!=target || rig.bone(id).is_none()){self.mirror_pick=None;}
        if let Some((_,_,_,id))=self.mirror_pick {
            if let Some(b)=rig.bone(id) {
                if let Some(m)=pointer {p.line_segment([screen(b.head),m],Stroke::new(1.5,ACCENT));}
                if r.secondary_clicked(){self.mirror_pick=None;return}
                if r.clicked_by(egui::PointerButton::Primary) && let Some(m)=pointer {
                    self.mirror_pick=None;self.bone_topology(id,Some(world(m)));return
                }
            }
            return
        }
        if r.secondary_clicked(){
            self.draw=false;self.start=None;
            self.fx_menu=if !l.fx_hidden && !l.fx_locked && l.visible {match hit{Some(Pick::Fx(id))=>Some((self.scene,self.layer,f,id)),_=>None}}else{None};
            self.bone_menu=if self.rest && !l.locked && !l.geometry && l.visible {match hit {Some(Pick::Bone(id))=>Some((target.0,target.1,target.2,id)),_=>None}}else{None};
        }
        if let Some((a,b,c,id))=self.fx_menu.filter(|&(a,b,c,id)| (a,b,c)== (self.scene,self.layer,f) && !l.fx_hidden && !l.fx_locked && l.fx(f).items.iter().any(|e|e.joint==id)) {
            let mut action=0;let pinned=l.fx(f).pins.contains_key(&id);
            r.context_menu(|ui|{if ui.button("Pin to NURBS").clicked(){action=1;ui.close();}if ui.add_enabled(pinned,egui::Button::new("Unpin")).clicked(){action=2;ui.close();}});
            if action==1 {self.fx_menu=None;self.pin_pick=Some((a,b,c,id));self.playing=None;self.status="Click a visible unlocked NURBS. Escape cancels.".into();return}
            if action==2 {let mut fx=l.fx(f);if !self.rest && let Some(e)=fx.items.iter_mut().find(|e|e.joint==id){
                e.pos=self.cache[b].resolved_position(id).unwrap_or(e.pos);
                e.rotation=self.cache[b].resolved_rotation(id).unwrap_or(e.rotation);
            }
            fx.pins.remove(&id);fx.ik_start=None;l.controls.insert(f,fx);self.fx_menu=None;self.cache.clear();return}
        }
        if let Some((a,b,c,id))=self.bone_menu.filter(|&(a,b,c,id)| (a,b,c)==target && self.rest && !l.locked && rig.bone(id).is_some()) {
            let mut action=0;
            r.context_menu(|ui|{
                if ui.button("Split").clicked(){action=1;ui.close();}
                if ui.button("Mirror").clicked(){action=2;ui.close();}
            });
            if action==1 {self.bone_menu=None;self.bone_topology(id,None);return}
            if action==2 {self.bone_menu=None;self.mirror_pick=Some((a,b,c,id));self.status="Choose the second point of the mirror axis. Escape cancels.".into();return}
        }
        if r.secondary_clicked(){return}
        if !ui.is_enabled() || l.geometry || !l.visible {return}
        if l.locked && self.draw {self.start=None;return}
        if self.draw && !(self.rest && ui.input(|i|i.modifiers.ctrl) && matches!(hit,Some(Pick::Joint(_)))) && !self.drag.as_ref().is_some_and(|d|d.duplicate.is_some() && (r.dragged() || r.drag_stopped())) && capture_handle.is_none() && limit_handle.is_none() && !self.drag.as_ref().is_some_and(|d|(d.capture.is_some() || d.limit.is_some()) && (r.dragged_by(egui::PointerButton::Primary)||r.drag_stopped())) {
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
                    k.rig.bones.push(Bone{id:id+1,name:unique_name(&mut names,format!("Bone_{}",id+1)),parent,child,head,tail:at,color:[98,191,174],limits:None,slide_x:range,slide_y:range});
                    l.keys.insert(bone_frame,k);self.start=Some((child,at));self.selected_bones.clear();self.pick=Some(Pick::Joint(child));self.fx=false;
                }else{self.start=Some(snap.unwrap_or((id,at)));self.selected_bones.clear();self.pick=snap.map(|(j,_)|Pick::Joint(j));}
            }
            return
        }
        if r.clicked() || r.drag_started_by(egui::PointerButton::Primary) {
            self.drag=None;
            if capture_handle.is_some() || limit_handle.is_some(){self.start=None;}
            let extend=ui.input(|i|i.modifiers.shift || i.modifiers.ctrl);
            if r.clicked() && extend && capture_handle.is_none() && limit_handle.is_none() && let Some(Pick::Bone(id))=hit {
                if let Some(Pick::Bone(old))=self.pick && !self.selected_bones.contains(&old){self.selected_bones.push(old);}
                if let Some(index)=self.selected_bones.iter().position(|&v|v==id){self.selected_bones.remove(index);}else{self.selected_bones.push(id);}
                self.pick=self.selected_bones.last().copied().map(Pick::Bone);self.fx=false;self.playing=None;return
            }
            self.selected_bones.clear();self.pick=hit;
            // An empty hit clears the object selection, not the active timeline row.
            if let Some(item)=hit {self.fx=matches!(item,Pick::Fx(_));}
            self.playing=None;
            if hit.is_some() && r.drag_started() && let Some(m)=mouse {
                let mode=ui.input(|i|if i.modifiers.alt{1}else if i.modifiers.shift{2}else{0});
                let mut key=l.key(bone_frame);
                let mut duplicate=None;
                if self.rest && !l.locked && ui.input(|i|i.modifiers.ctrl) && capture_handle.is_none() && limit_handle.is_none() && rotation_handle.is_none() && push_handle.is_none() && let Some(Pick::Joint(j))=hit {
                    let branch=key.rig.branch(j);
                    let originals:Vec<_>=key.rig.bones.iter().filter(|b|branch.contains(&b.parent)||b.child==j).cloned().collect();
                    if !originals.is_empty(){
                        let mut next=l.next_id();let mut nodes=std::collections::BTreeMap::new();let mut ids=std::collections::BTreeMap::new();
                        for &old in &branch {nodes.insert(old,next);next+=1;}
                        for b in &originals {ids.insert(b.id,next);next+=1;}
                        for (&old,&new) in &nodes {if let Some(style)=key.rig.joint_styles.get(&old).cloned(){key.rig.joint_styles.insert(new,style);}}
                        for mut b in originals {let old=b.id;let name=b.display_name();b.id=ids[&old];b.parent=nodes.get(&b.parent).copied().unwrap_or(b.parent);b.child=nodes[&b.child];b.name=unique_name(&mut names,name);key.rig.bones.push(b);}
                        for mut link in key.rig.angle_links.clone(){if let (Some(&a),Some(&b),Some(&joint))=(ids.get(&link.first),ids.get(&link.second),nodes.get(&link.joint)){link.first=a;link.second=b;link.joint=joint;key.rig.angle_links.push(link);}}
                        for (&old,&new) in &ids {if l.muted_bone_springs.contains(&old){l.muted_bone_springs.insert(new);}if let Some(sp)=key.bone_springs.get(&old).copied(){key.bone_springs.insert(new,sp);}}
                        for mut angle in key.pose.0.clone(){if let Some(&id)=ids.get(&angle.bone){angle.bone=id;key.pose.0.push(angle);}}
                        let root=nodes[&j];duplicate=Some((root,nodes.values().copied().collect()));self.pick=Some(Pick::Joint(root));
                        l.keys.insert(bone_frame,key.clone());
                    }
                }
                self.drag=Some(Drag{duplicate,at:world(m),tip,key,fx:l.fx(f),mode,limit:limit_handle,capture:capture_handle,rotation:rotation_handle,push:if capture_handle.is_some(){None}else{push_handle}});
                if capture_handle.is_none() && let Some((j,..))=push_handle {self.pick=Some(Pick::Joint(j));self.fx=false;}
            }
        }
        if !(r.dragged_by(egui::PointerButton::Primary)||r.drag_stopped()) {return}
        let (Some(d),Some(m),Some(pick))=(&self.drag,pointer,self.pick) else{return};
        let dest=world(m);let delta=dest-d.at;
        if l.locked && !matches!(pick,Pick::Fx(_)){return}
        if (l.fx_hidden || l.fx_locked) && matches!(pick,Pick::Fx(_)){return}
        if let Some((_,nodes))=&d.duplicate {
            let mut k=d.key.clone();
            for b in &mut k.rig.bones {if nodes.contains(&b.parent){b.head=b.head+delta;}if nodes.contains(&b.child){b.tail=b.tail+delta;}}
            l.keys.insert(bone_frame,k);self.cache[self.layer]=Playback::default();return
        }
        if let Some(h)=d.limit {
            if !self.rest {return}
            let mut k=d.key.clone();
            let a=d.at-h.center;let b=dest-h.center;
            if a.dot(a)>1e-6 && b.dot(b)>1e-6 {
                let delta=(a.x*b.y-a.y*b.x).atan2(a.dot(b));
                if let Some(bone)=k.rig.bones.iter_mut().find(|b|b.id==h.bone) && let Some(lim)=&mut bone.limits {
                    let value=(h.initial+delta).clamp(-std::f32::consts::PI,std::f32::consts::PI);
                    if h.upper {lim.max=value.max(lim.min);}else{lim.min=value.min(lim.max);}
                    l.keys.insert(bone_frame,k);self.cache[self.layer]=Playback::default();
                }
            }
            return
        }
        if let Some(h)=d.capture {
            if !self.rest {return}
            let Some(bone)=rig.bone(h.bone) else{return};
            let length=bone.head.distance(bone.tail);
            let radius=(dest.distance(h.center)+h.offset).clamp(0.01,10000.);
            for geom in layers.iter_mut().filter(|g|g.geometry && g.visible) {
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
                if d.mode==0 && fx.pins.contains_key(&id){return}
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
