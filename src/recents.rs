use super::*;
use std::{env,fs,io};

const LIMIT:usize=10;

fn location_for(app:&str)->Option<PathBuf>{
    let base=["APPDATA","XDG_CONFIG_HOME","LOCALAPPDATA"].into_iter()
        .filter_map(env::var_os).map(PathBuf::from).find(|p|p.is_absolute())
        .or_else(||env::var_os("HOME").map(|p|PathBuf::from(p).join(".config")))?;
    Some(base.join(app).join("recents.json"))
}

pub(super) fn load()->Vec<PathBuf>{
    let mut paths:Vec<PathBuf>=location_for("MotionCraft").and_then(|p|match fs::read(p) {
        Ok(bytes)=>Some(bytes),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>location_for("KineticCraft").and_then(|old|fs::read(old).ok()),
        Err(_)=>None,
    })
        .and_then(|bytes|serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    paths.truncate(LIMIT);
    paths
}

fn persist(paths:&[PathBuf])->io::Result<()>{
    let file=location_for("MotionCraft").ok_or_else(||io::Error::other("No user configuration directory"))?;
    let dir=file.parent().expect("MotionCraft configuration directory");
    fs::create_dir_all(dir)?;
    let mut tmp=tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp,paths).map_err(io::Error::other)?;
    tmp.flush()?;
    tmp.persist(file).map_err(|e|e.error)?;
    Ok(())
}

impl Editor {
    pub(super) fn remember_file(&mut self){
        let Some(path)=self.path.clone() else{return};
        let path=std::path::absolute(&path).unwrap_or(path);
        self.recents.retain(|old|old!=&path && !(cfg!(windows) && old.as_os_str().eq_ignore_ascii_case(path.as_os_str())));
        self.recents.insert(0,path);
        self.recents.truncate(LIMIT);
        self.store_recents();
    }

    fn store_recents(&mut self){
        if let Err(e)=persist(&self.recents){self.status=format!("Could not save recent files list: {e}");}
    }

    pub(super) fn recent_menu(&mut self,ui:&mut Ui){
        let mut selected=None;
        ui.menu_button("Recents",|ui|{
            if self.recents.is_empty(){ui.label("No recent files");return}
            for (i,path) in self.recents.iter().enumerate(){
                let name=path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
                let folder=path.parent().and_then(|p|p.file_name()).unwrap_or_default().to_string_lossy();
                let label=if folder.is_empty(){format!("{}. {name}",i+1)}else{format!("{}. {name}   ·   {folder}",i+1)};
                if ui.button(label).on_hover_text(path.display().to_string()).clicked(){
                    selected=Some(path.clone());
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Clear Recents").clicked(){
                self.recents.clear();
                self.store_recents();
                ui.close();
            }
        });
        if let Some(path)=selected{
            ui.close();
            self.pending=Some(Pending::Open(path));
        }
    }
}
