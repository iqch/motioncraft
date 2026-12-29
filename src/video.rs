//! Offline scene export. Uses the same posed NURBS paths as the Stage, with optional rig guides.
use super::*;
use std::{io::{Read, Seek, SeekFrom}, process::{Command, Stdio}, sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering}, mpsc}};

pub(super) struct VideoJob {
    cancel:Arc<AtomicBool>, done:Arc<AtomicU32>, total:u32,
    result:mpsc::Receiver<Result<(),String>>, open_after:bool, path:PathBuf,
}
impl Drop for VideoJob {fn drop(&mut self){self.cancel.store(true,Ordering::Relaxed);}}
pub(super) struct VideoExport {
    open:bool, open_after:bool, quality:usize, scale_index:usize, first:u32, last:u32, executable:Option<PathBuf>, job:Option<VideoJob>,
}
impl Default for VideoExport {fn default()->Self{Self{open:false,open_after:true,quality:2,scale_index:0,first:0,last:0,executable:None,job:None}}}
const QUALITY:[(&str,usize,u32);4]=[("Draft",1,23),("Normal",2,18),("High",4,14),("Ultra",4,10)];
const DIVISORS:[usize;5]=[1,2,3,4,8];
fn video_size(doc:&Document,divisor:usize)->(usize,usize){
    let even=|n:usize| (n/divisor/2*2).max(2);
    (even(doc.width as usize),even(doc.height as usize))
}
impl Editor {
    pub(super) fn open_video(&mut self) {
        self.video.first=1; self.video.last=self.doc.scenes[self.scene].frames; self.video.open=true;
    }
    pub(super) fn video_dialog(&mut self,ctx:&egui::Context) {
        if let Some(job)=&self.video.job {
            match job.result.try_recv() {
                Ok(result)=>{self.status=match result {Ok(())=>{if job.open_after {match open_exported_video(&job.path){Ok(())=>"Video exported".into(),Err(e)=>format!("Video exported, but cannot open it: {e}")}}else{"Video exported".into()}},Err(e)=>e};self.video.job=None;}
                Err(mpsc::TryRecvError::Disconnected)=>{self.status="Video worker stopped unexpectedly".into();self.video.job=None;}
                Err(mpsc::TryRecvError::Empty)=>{}
            }
        }
        if let Some(job)=&self.video.job {
            egui::Modal::new(egui::Id::unique("video_progress")).show(ctx,|ui|{
                ui.heading("Exporting video");
                let done=job.done.load(Ordering::Relaxed);
                ui.add(egui::ProgressBar::new(done as f32/job.total as f32).text(format!("{done} / {}",job.total)));
                if ui.button("Cancel").clicked(){job.cancel.store(true,Ordering::Relaxed);}
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if !self.video.open{return}
        let mut start=false;let mut close=false;
        let max=self.doc.scenes[self.scene].frames;
        egui::Modal::new(egui::Id::unique("video_options")).show(ctx,|ui|{
            ui.heading("Export video");
            ui.horizontal(|ui|{
                ui.label("Resolution scale");
                egui::ComboBox::from_id_salt("video_scale").selected_text(format!("1:{}",DIVISORS[self.video.scale_index])).show_ui(ui,|ui|{
                    for (i,d) in DIVISORS.iter().enumerate(){ui.selectable_value(&mut self.video.scale_index,i,format!("1:{d}"));}
                });
            });
            ui.horizontal(|ui|{
                ui.label("Render quality");
                egui::ComboBox::from_id_salt("video_quality").selected_text(QUALITY[self.video.quality].0).show_ui(ui,|ui|{
                    for (i,(name,_,_)) in QUALITY.iter().enumerate(){ui.selectable_value(&mut self.video.quality,i,*name);}
                });
            });
            let (w,h)=video_size(&self.doc,DIVISORS[self.video.scale_index]);
            ui.label(format!("{w} × {h} · {} fps · MP4 / H.264",self.doc.fps));
            ui.horizontal(|ui|{ui.label("First frame");ui.add(egui::DragValue::new(&mut self.video.first).range(1..=max));});
            ui.horizontal(|ui|{ui.label("Last frame");ui.add(egui::DragValue::new(&mut self.video.last).range(self.video.first..=max));});
            self.video.last=self.video.last.clamp(self.video.first,max);
            ui.label(self.video.executable.as_ref().map_or("FFmpeg: automatic".into(),|p|p.display().to_string()));
            if ui.button("Locate FFmpeg…").clicked(){if let Some(p)=rfd::FileDialog::new().pick_file(){self.video.executable=Some(p);}}
            ui.checkbox(&mut self.video.open_after,"Open video after export");
            ui.horizontal(|ui|{start=ui.button("Export…").clicked();close=ui.button("Cancel").clicked();});
        });
        if close {self.video.open=false;}
        if start && let Some(path)=rfd::FileDialog::new().add_filter("MP4 video",&["mp4"]).set_file_name("scene.mp4").save_file(){
            let path=if path.extension().is_none(){path.with_extension("mp4")}else{path};
            let doc=self.doc.clone();let scene=self.scene;let first=self.video.first;let last=self.video.last;
            let executable=self.video.executable.clone().unwrap_or_else(||{
                let name=if cfg!(windows){"ffmpeg.exe"}else{"ffmpeg"};
                std::env::current_exe().ok().and_then(|p|p.parent().map(|d|d.join(name))).filter(|p|p.is_file()).unwrap_or_else(||PathBuf::from(name))
            });
            let cancel=Arc::new(AtomicBool::new(false));let done=Arc::new(AtomicU32::new(0));let (tx,result)=mpsc::channel();
            let c=cancel.clone();let d=done.clone();let divisor=DIVISORS[self.video.scale_index];let quality=self.video.quality;
            let job_path=path.clone();
            std::thread::spawn(move ||{let _=tx.send(export(&doc,scene,first,last,divisor,quality,&executable,&path,&c,&d));});
            self.video.job=Some(VideoJob{cancel,done,total:last-first+1,result,open_after:self.video.open_after,path:job_path});self.video.open=false;
        }
    }
}
fn open_exported_video(path:&std::path::Path)->std::io::Result<()> {
    #[cfg(windows)]
    let mut cmd={let mut c=Command::new("rundll32.exe");c.arg("url.dll,FileProtocolHandler").arg(path);c};
    #[cfg(target_os="macos")]
    let mut cmd={let mut c=Command::new("open");c.arg(path);c};
    #[cfg(all(not(windows),not(target_os="macos")))]
    let mut cmd={let mut c=Command::new("xdg-open");c.arg(path);c};
    let mut child=cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move ||{let _=child.wait();});
    Ok(())
}
fn export(doc:&Document,scene:usize,first:u32,last:u32,divisor:usize,quality:usize,exe:&std::path::Path,path:&std::path::Path,cancel:&AtomicBool,done:&AtomicU32)->Result<(),String>{
    let (out_w,out_h)=video_size(doc,divisor);
    let (_,ssaa,crf)=QUALITY[quality];
    let (w,h)=(out_w*ssaa,out_h*ssaa);
    let scale=ssaa as f32/divisor as f32;
    if doc.width==0 || doc.height==0 || w.checked_mul(h).is_none_or(|n|n>134_217_728){return Err("Video dimensions exceed the export memory limit".into())}
    let parent=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let output=tempfile::Builder::new().suffix(".mp4").tempfile_in(parent).map_err(|e|e.to_string())?.into_temp_path();
    let output_path: &std::path::Path=output.as_ref();
    let mut errors=tempfile::tempfile().map_err(|e|e.to_string())?;
    let mut cmd=Command::new(exe);
    #[cfg(windows)] {use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
    cmd.args(["-hide_banner","-loglevel","error","-y","-f","rawvideo","-pixel_format","rgb24","-video_size",&format!("{w}x{h}"),"-framerate",&doc.fps.to_string(),"-i","pipe:0","-an","-vf",&format!("scale={out_w}:{out_h}:flags=lanczos"),"-c:v","libx264","-crf",&crf.to_string(),"-preset","slow","-pix_fmt","yuv420p","-movflags","+faststart"])
        .arg(output_path).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::from(errors.try_clone().map_err(|e|e.to_string())?));
    let mut child=cmd.spawn().map_err(|e|format!("Cannot start FFmpeg: {e}. Use Locate FFmpeg in Export video."))?;
    let layers=&doc.scenes[scene].layers;
    let mut cache:Vec<Playback>=(0..layers.len()).map(|_|Playback::default()).collect();
    let mut pixels=vec![0u8;w*h*3];let mut mask=vec![0u8;w*h];
    let result=(||->Result<(),String>{
        let mut input=child.stdin.take().ok_or("FFmpeg stdin unavailable")?;
        for f in 1..=last {
            if cancel.load(Ordering::Relaxed){return Err("Video export cancelled".into())}
            // Advance every rig from frame one, including before the requested range.
            kc::curves::advance_pins(layers,&mut cache,f,doc.fps);
            for (i,l) in layers.iter().enumerate().filter(|(_,l)|!l.geometry){cache[i].sample_at_fps(l,f,doc.fps);}
            if f<first {continue}
            for px in pixels.chunks_exact_mut(3){px.copy_from_slice(&[105,89,89]);}
            let paths=kc::curves::frame_paths(layers,&mut cache,f,doc.fps,false,true);
            for item in kc::sdf::items(layers,&paths,true) {
                    let (layer_index,c,posed)=match item {
                        kc::sdf::Item::Curve(i,c,path,false)=>(i,c,path),
                        kc::sdf::Item::Curve(_,_,_,true)=>continue,
                        kc::sdf::Item::Field(index,field)=>{
                            field.draw(scale,[0,0,w as i32,h as i32],|x,y,tile|{
                                for (dy,row) in tile.pixels.chunks_exact(tile.width as usize*4).enumerate(){
                                    let start=((y as usize+dy)*w+x as usize)*3;
                                    for (dst,src) in pixels[start..].chunks_exact_mut(3).zip(row.chunks_exact(4)){
                                        for ch in 0..3 {
                                            dst[ch]=src[ch].saturating_add(((dst[ch] as u16*(255-src[3] as u16)+127)/255) as u8);
                                        }
                                    }
                                }
                            }).map_err(|e|format!("{} · frame {f}: {e}",layers[index].name))?;
                            continue
                        }
                    };
                    let cap=if posed.is_periodic(){kc::StrokeCap::Round}else{layers[layer_index].keys.range(..=f).next_back().and_then(|(_,k)|k.stroke_caps.get(&c.id)).copied().unwrap_or_default()};
                    kc::curve_render::draw(c,posed,cap,scale,[0,0,w as i32,h as i32],|x,y,tile|{
                        for (dy,row) in tile.pixels.chunks_exact(tile.width as usize*4).enumerate(){
                            let start=((y as usize+dy)*w+x as usize)*3;
                            for (dst,src) in pixels[start..].chunks_exact_mut(3).zip(row.chunks_exact(4)){
                                for ch in 0..3 {dst[ch]=src[ch].saturating_add(((dst[ch] as u16*(255-src[3] as u16)+127)/255) as u8);}
                            }
                        }
                    }).map_err(|e|format!("{} · frame {f}: {e}",layers[layer_index].name))?;
            }
            // Render rig tracks independently of editor visibility and locks.
            for (i,l) in layers.iter().enumerate().filter(|(_,l)|!l.geometry && (l.renders() || l.fx_renderable)) {
                let (arm,pose)=cache[i].sample_at_fps(l,f,doc.fps);
                let segs=kc::stable_ik::segments(arm,pose);
                let mut effects=l.fx(f);
                for e in &mut effects.items {if let Some(v)=arm.joint_effectors.iter().find(|v|v.joint==e.joint){e.pos=v.pos;e.rotation=v.rotation;}}
                let joint_color=|id|arm.joint_styles.get(&id).and_then(|v|v.color).or_else(||arm.bone_into(id).map(|b|b.color)).or_else(||effects.items.iter().find(|e|e.joint==id).map(|e|e.color)).unwrap_or([118,173,157]);
                let joint_at=|id|arm.bones.iter().zip(&segs).find_map(|(b,&(a,t))|if b.child==id{Some(t)}else if b.parent==id{Some(a)}else{None});
                if l.renders(){
                    for (b,&(a,t)) in arm.bones.iter().zip(&segs){
                        let d=t-a;let len=d.length();let dir=d.normalized();let n=dir.perp();
                        let width=(len*0.07).clamp(3.9,8.125);
                        if len>12. {
                            let shoulder=a+dir*(width*1.2).min(len*0.3);let tip=t-dir*4.2;
                            let outline=[a,shoulder+n*width,tip,shoulder-n*width,a].map(|p|p*scale);
                            fill_mask(&outline,w,h,&mut mask);blend(&mut pixels,&mask,joint_color(b.parent),0.3);
                            stroke_mask(&outline,1.2*scale,w,h,&mut mask);blend(&mut pixels,&mask,joint_color(b.parent),1.);
                        }
                        for (q,r,id) in [(a,6.,b.parent),(t,4.2,b.child)]{
                            let circle:Vec<V>=(0..=32).map(|j|{let angle=j as f32*std::f32::consts::TAU/32.;(q+V::new(angle.cos(),angle.sin())*r)*scale}).collect();
                            fill_mask(&circle,w,h,&mut mask);blend(&mut pixels,&mask,joint_color(id),0.8);
                            stroke_mask(&circle,scale,w,h,&mut mask);blend(&mut pixels,&mask,joint_color(id),1.);
                        }
                    }
                    let mut guides=Guides{pixels:&mut pixels,w,h,scale,ss:ssaa as f32};
                    let yellow=[255,255,0];let orange=[255,120,70];
                    for (&joint,v) in &arm.pushups {
                        if !v.enabled {continue}
                        if let Some(nodes)=arm.viper.get(&joint) {
                            for pair in nodes.windows(2){guides.line(pair[0].center,pair[1].center,1.5,yellow);}
                            for node in nodes {
                                guides.ring(node.center,node.radius,1.,orange);
                                guides.dot(node.center,2.,orange);
                            }
                            for node in [nodes.first(),nodes.last()].into_iter().flatten(){
                                guides.dot(node.center,5.,yellow);
                            }
                            continue
                        }
                        let Some(idx)=arm.bones.iter().position(|b|b.child==joint).or_else(||arm.bones.iter().position(|b|b.parent==joint)) else{continue};
                        let (a,t)=segs[idx];let axis=(t-a).normalized();
                        let base=if arm.bones[idx].child==joint{t}else{a};
                        let c=base+axis*v.along+axis.perp()*v.normal;
                        guides.ring(base,v.falloff,1.,[128;3]);
                        guides.ring(c,v.radius*v.scale,1.5,[72,221,190]);
                        if let Some(m)=v.muscle.filter(|m|m.enabled && !m.chain_enabled){
                            let anchor=|a:kc::pushup::Anchor|{
                                let idx=arm.bones.iter().position(|b|b.id==a.bone)?;
                                let b=&arm.bones[idx];
                                let at=|h:V,t:V|h+(t-h)*a.u+(t-h).normalized().perp()*a.normal;
                                Some((at(arm.point(b.parent).unwrap_or(b.head),b.tail),at(segs[idx].0,segs[idx].1)))
                            };
                            let (Some((ra,x)),Some((rb,y)))=(anchor(m.anchors[0]),anchor(m.anchors[1])) else{continue};
                            let rest=ra.distance(rb);let len=x.distance(y);
                            if rest<=1e-4 {continue}
                            let ratio=len/rest;let gain=m.strength.clamp(0.,1.);
                            let goal=c+(y-x).perp()*(v.radius*m.bulge.clamp(-2.,2.)*gain*(1.-ratio).max(0.)/len.max(rest*0.05));
                            let radius=v.radius*(v.scale+gain*(ratio.max(1./64.).sqrt().recip()-1.));
                            let (offset,dr)=m.motion.unwrap_or((V::ZERO,0.));
                            guides.line(x,y,1.5,yellow);
                            for q in [x,y]{guides.dot(q,5.,yellow);}
                            guides.ring(goal,radius,1.,yellow);
                            guides.ring(goal+offset,radius+dr,2.,orange);
                            guides.line(goal,goal+offset,1.5,orange);
                            guides.dot(goal+offset,3.,orange);
                        }
                    }
                    for link in arm.angle_links.iter().filter(|v|v.enabled){
                        let end=|id|arm.bone(id).and_then(|b|joint_at(if b.child==link.joint{b.parent}else{b.child}));
                        let (Some(o),Some(a),Some(b))=(joint_at(link.joint),end(link.first),end(link.second)) else{continue};
                        let (u,v)=(a-o,b-o);
                        let radius=u.length().min(v.length())*0.25;
                        let start=u.y.atan2(u.x);let sweep=u.cross(v).atan2(u.dot(v));
                        let arc=|t:f32|{let ang=start+sweep*t;o+V::new(ang.cos(),ang.sin())*radius};
                        let mid=|id|arm.bone(id).map_or([128;3],|b|mix_rgb(joint_color(b.parent),joint_color(b.child),0.5));
                        let (ca,cb)=(mid(link.first),mid(link.second));
                        for k in 0..32 {
                            let t=k as f32/32.;
                            guides.line(arc(t),arc(t+1./32.),2.,mix_rgb(ca,cb,t));
                        }
                    }
                }
                if l.fx_renderable {
                    for e in &effects.items {
                        if let Some(j)=joint_at(e.joint){
                            let mut guides=Guides{pixels:&mut pixels,w,h,scale,ss:ssaa as f32};
                            guides.ring(j,8.,1.6,joint_color(e.joint));
                            if j.distance(e.pos)>2. {guides.line(j,e.pos,1.,e.color);}
                        }
                        let radius=(10.*e.scale).max(5.);let v=V::new(e.rotation.cos(),e.rotation.sin())*radius;
                        for d in [v,v.perp()]{stroke_mask(&[(e.pos-d)*scale,(e.pos+d)*scale],2.*scale,w,h,&mut mask);blend(&mut pixels,&mask,e.color,1.);}
                    }
                }
            }
            input.write_all(&pixels).map_err(|e|format!("FFmpeg input: {e}"))?;
            done.store(f-first+1,Ordering::Relaxed);
        }
        Ok(())
    })();
    if result.is_err(){let _=child.kill();}
    let status=loop {
        if cancel.load(Ordering::Relaxed){let _=child.kill();let _=child.wait();return Err("Video export cancelled".into())}
        match child.try_wait(){Ok(Some(s))=>break s,Ok(None)=>std::thread::sleep(std::time::Duration::from_millis(30)),Err(e)=>{let _=child.kill();let _=child.wait();return Err(e.to_string())}}
    };
    if result.is_err() || !status.success(){let mut detail=String::new();let _=errors.seek(SeekFrom::Start(0));let _=errors.take(8192).read_to_string(&mut detail);return Err(format!("{}: {}",result.err().unwrap_or_else(||format!("FFmpeg exited with {status}")),detail));}
    output.persist(path).map_err(|e|e.to_string())?;Ok(())
}
fn blend(pixels:&mut [u8],mask:&[u8],color:[u8;3],opacity:f32){
    for (p,&m) in pixels.chunks_exact_mut(3).zip(mask){if m==0{continue}let a=(m as f32/4.)*opacity.clamp(0.,1.);for k in 0..3{p[k]=(p[k] as f32*(1.-a)+color[k] as f32*a).round() as u8;}}
}
// Four subpixel samples; even-odd fill, matching the closed Stage contour.
fn fill_mask(pts:&[V],w:usize,h:usize,mask:&mut [u8]){
    mask.fill(0);let mut xs=Vec::new();
    for y in 0..h {for dy in [0.25,0.75]{let sy=y as f32+dy;xs.clear();
        for e in pts.windows(2){let (a,b)=(e[0],e[1]);if (a.y>sy)!=(b.y>sy){xs.push(a.x+(sy-a.y)*(b.x-a.x)/(b.y-a.y));}}
        xs.sort_by(f32::total_cmp);
        for pair in xs.chunks_exact(2){for dx in [0.25,0.75]{let lo=((pair[0]-dx).ceil() as i64).clamp(0,w as i64) as usize;let hi=((pair[1]-dx).ceil() as i64).clamp(0,w as i64) as usize;for x in lo..hi{mask[y*w+x]+=1;}}}
    }}
}
fn stroke_mask(pts:&[V],width:f32,w:usize,h:usize,mask:&mut [u8]){
    stroke_mask_cap(pts,width,w,h,mask,kc::StrokeCap::Round);
}
fn stroke_mask_cap(pts:&[V],width:f32,w:usize,h:usize,mask:&mut [u8],cap:kc::StrokeCap){
    mask.fill(0);let r=width*0.5;
    let mut points=pts.to_vec();if cap!=kc::StrokeCap::Round {points.dedup_by(|a,b|a.distance(*b)<0.0001);}
    if points.len()<2{return;}
    let last=points.len()-1;
    if cap==kc::StrokeCap::Square {let a=(points[1]-points[0]).normalized();let b=(points[last]-points[last-1]).normalized();points[0]=points[0]-a*r;points[last]=points[last]+b*r;}
    for (index,e) in points.windows(2).enumerate(){let (a,b)=(e[0],e[1]);let v=b-a;let len=v.dot(v).max(1e-12);
        let x0=((a.x.min(b.x)-r).floor() as i64).clamp(0,w as i64) as usize;let x1=((a.x.max(b.x)+r).ceil() as i64).clamp(0,w as i64) as usize;
        let y0=((a.y.min(b.y)-r).floor() as i64).clamp(0,h as i64) as usize;let y1=((a.y.max(b.y)+r).ceil() as i64).clamp(0,h as i64) as usize;
        for y in y0..y1{for x in x0..x1{for (i,(dx,dy)) in [(0.25,0.25),(0.75,0.25),(0.25,0.75),(0.75,0.75)].into_iter().enumerate(){let q=V::new(x as f32+dx,y as f32+dy)-a;let t=q.dot(v)/len;if cap!=kc::StrokeCap::Round && ((index==0 && t<0.) || (index+1==last && t>1.)){continue;}let d=q-v*t.clamp(0.,1.);if d.dot(d)<=r*r{mask[y*w+x]|=1<<i;}}}}
    }
    for m in mask{*m=m.count_ones() as u8;}
}

// Rasterize only the guide's bounding box, without clearing a full frame per node.
struct Guides<'a>{pixels:&'a mut [u8],w:usize,h:usize,scale:f32,ss:f32}
fn mix_rgb(a:[u8;3],b:[u8;3],t:f32)->[u8;3]{
    std::array::from_fn(|i|(a[i] as f32*(1.-t)+b[i] as f32*t).round() as u8)
}
impl Guides<'_>{
    fn line(&mut self,a:V,b:V,width:f32,color:[u8;3]){self.paint(a,b,0.,width,color);}
    fn ring(&mut self,c:V,r:f32,width:f32,color:[u8;3]){
        if r>0.{self.paint(c,c,r,width,color);}
    }
    fn dot(&mut self,c:V,r:f32,color:[u8;3]){self.paint(c,c,0.,2.*r,color);}
    fn paint(&mut self,a:V,b:V,r:f32,width:f32,color:[u8;3]){
        let (a,b,r)=(a*self.scale,b*self.scale,r*self.scale);
        let half=(width*self.scale).max(self.ss)*0.5;
        let pad=r+half+1.;
        let d=b-a;let len=d.dot(d).max(1e-12);
        let x0=(a.x.min(b.x)-pad).floor() as usize;
        let x1=((a.x.max(b.x)+pad).ceil() as usize).min(self.w);
        let y0=(a.y.min(b.y)-pad).floor() as usize;
        let y1=((a.y.max(b.y)+pad).ceil() as usize).min(self.h);
        for y in y0..y1 {for x in x0..x1 {
            let q=V::new(x as f32+0.5,y as f32+0.5)-a;
            let v=q-d*(q.dot(d)/len).clamp(0.,1.);
            let alpha=(half+0.5-(v.length()-r).abs()).clamp(0.,1.);
            if alpha<=0. {continue}
            let i=(y*self.w+x)*3;
            for k in 0..3 {
                let old=self.pixels[i+k] as f32;
                self.pixels[i+k]=(old+(color[k] as f32-old)*alpha).round() as u8;
            }
        }}
    }
}
