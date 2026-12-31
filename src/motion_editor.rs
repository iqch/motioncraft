//! Bridge between MotionCraft's evaluated channels and the shared editor.
use super::*;
use kc::motion as core_motion;
use ui_scenic::{motion as scenic_motion, motion_editor as shared};

// Convert only the active track. The playback crate stays independent of egui.
macro_rules! convert_curve {
    ($function:ident, $src:ident, $dst:ident) => {
        fn $function(source:&$src::ScalarCurve)->$dst::ScalarCurve {
            let extrapolate=|mode|match mode {
                $src::PostExtrapolation::Hold=>$dst::PostExtrapolation::Hold,
                $src::PostExtrapolation::Slope=>$dst::PostExtrapolation::Slope,
            };
            $dst::ScalarCurve{
                constant:source.constant,
                pre:extrapolate(source.pre),
                post:extrapolate(source.post),
                discrete:source.discrete,
                keys:source.keys.iter().map(|(&time,k)|{
                    let interpolation=match k.interpolation {
                        $src::Interpolation::Bezier=>$dst::Interpolation::Bezier,
                        $src::Interpolation::Linear=>$dst::Interpolation::Linear,
                        $src::Interpolation::Hold=>$dst::Interpolation::Hold,
                    };
                    ($dst::Time::new(time.get()),$dst::ScalarKey{split:k.split,value:k.value,interpolation,incoming:k.incoming,outgoing:k.outgoing})
                }).collect(),
            }
        }
    }
}
convert_curve!(to_editor,core_motion,scenic_motion);
convert_curve!(to_model,scenic_motion,core_motion);

impl Editor {
    pub(super) fn motion_filter_id(&self)->egui::Id {
        egui::Id::unique(("mc_motion",self.tab_id,self.scene,self.layer,self.fx))
    }
    pub(super) fn motion_view(&self)->(ui_scenic::Layer<()>,shared::ChannelChoices){
        let frame=self.frame;
        let fx=self.fx;
        let layer=& self.doc.scenes[self.scene].layers[self.layer];
        let name=if fx{format!("{} / Effectors",layer.name)}else{layer.name.clone()};
        let mut view=ui_scenic::Layer::new(name,());
        view.locked=if fx{layer.fx_locked}else{layer.locked};
        let mut values=if fx{layer.fx(frame).channel_values()}else{layer.key(frame).channel_values()};
        if fx {
            for key in layer.controls.values(){
                for (n,v) in key.channel_values(){values.entry(n).or_insert(v);}
            }
        }else{
            for key in layer.keys.values(){
                for (n,v) in key.channel_values(){values.entry(n).or_insert(v);}
            }
        }
        for (n,c) in &layer.scalar_channels{
            if n.starts_with("effector/")==fx && let Some(v)=c.sample(frame){
                values.entry(n.clone()).or_insert(v);
            }
        }
        let mut choices=shared::ChannelChoices::new();
        if !fx && !layer.geometry {
            let rig=layer.key(frame).rig;
            let controls=layer.fx(frame);
            for id in rig.driven_bones(controls.items.iter().map(|e|e.joint)){
                values.remove(&format!("bone/{id}/angle"));
            }
            for n in values.keys().filter(|n|kc::enum_channel(n)){
                choices.insert(n.clone(),rig.bones.iter().map(|b|(b.id,b.display_name())).collect());
            }
        }
        for name in values.keys(){
            let mut curve=layer.scalar_channels.get(name).map(to_editor).unwrap_or_default();
            curve.discrete|=kc::discrete_channel(name);
            view.animation.scalar_channels.insert(name.clone(),curve);
        }
        view.animation.defaults=values;
        (view,choices)
    }
    pub(super) fn motion_editor(&mut self,ui:&mut Ui,mut view:ui_scenic::Layer<()>,choices:shared::ChannelChoices){
        let id=self.motion_filter_id();
        let frame=self.frame;
        let frames=self.doc.scenes[self.scene].frames;
        let bands=regions::bands(&self.doc.scenes[self.scene]);
        let layer=&mut self.doc.scenes[self.scene].layers[self.layer];
        let before=view.animation.scalar_channels.clone();
        let mut current=frame;
        let mut child=ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(ui.available_rect_before_wrap()));
        shared::show_regions(&mut child,&mut view,&mut current,frames,&choices,id,&bands);
        if !view.locked {
            for (name,curve) in view.animation.scalar_channels {
                if before.get(&name)==Some(&curve){continue}
                let model=to_model(&curve);
                layer.scalar_channels.insert(name,model);
            }
        }
        if current!=frame {
            self.frame=current.clamp(1,frames);
            self.stop_play();self.start=None;self.drag=None;
        }
    }
}
