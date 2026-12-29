//! Runtime SVG icons, tinted by the UI theme.
use super::*;
use egui::Color32;
#[derive(Clone,Copy,PartialEq)]
pub enum Icon {Nurbs,NurbsEdit,Select,Bone,Zoom,First,Last,Prev,Next,Play,Pause,Loop,Eye,EyeOff,Lock,Unlock,Plus,Trash,InsertKeyframe,ChevronDown,ChevronRight,Layer,Pose,Sdf}
fn filename(icon: Icon) -> &'static str {
    match icon {
        Icon::Nurbs => "nurbs.svg",
        Icon::NurbsEdit => "nurbs-edit.svg",
        Icon::Select => "mouse-pointer-2.svg",
        Icon::Bone => "anicraft-bone.svg",
        Icon::Zoom => "zoom-in.svg",
        Icon::First => "chevrons-left.svg",
        Icon::Last => "chevrons-right.svg",
        Icon::Prev => "chevron-right.svg",
        Icon::Next => "chevron-right.svg",
        Icon::Play => "play.svg",
        Icon::Pause => "pause.svg",
        Icon::Loop => "rotate-cw.svg",
        Icon::Eye => "eye.svg",
        Icon::EyeOff => "eye-off.svg",
        Icon::Lock => "lock.svg",
        Icon::Unlock => "lock-open.svg",
        Icon::Plus => "plus.svg",
        Icon::Trash => "trash.svg",
        Icon::InsertKeyframe => "anicraft-insert-keyframe.svg",
        Icon::ChevronDown => "chevron-down.svg",
        Icon::ChevronRight => "chevron-right.svg",
        Icon::Layer => "anicraft-layer.svg",
        Icon::Pose => "puppet.svg",
        Icon::Sdf => "sdf.svg",
    }
}

fn icon_root() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("MOTIONCRAFT_ICONS_DIR") {
        return dir.into();
    }
    if let Ok(exe) = std::env::current_exe() {
        for parent in exe.ancestors().skip(1) {
            let dir = parent.join("assets/icons");
            if dir.is_dir() { return dir; }
        }
    }
    std::path::PathBuf::from("assets/icons")
}

pub fn paint(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let path = icon_root().join(filename(icon));
    let id = egui::Id::new(("disk-svg-icon", &path));
    let cached = p.ctx().data_mut(|d| d.get_temp::<Option<egui::TextureHandle>>(id));
    let texture = match cached {
        Some(value) => value,
        None => {
            let value = std::fs::read(&path).ok().and_then(|bytes| {
                let mut image = egui_extras::image::load_svg_bytes(&bytes, &Default::default()).ok()?;
                for pixel in &mut image.pixels { *pixel = Color32::from_white_alpha(pixel.a()); }
                Some(p.ctx().load_texture(path.to_string_lossy().into_owned(), image, egui::TextureOptions::LINEAR))
            });
            if value.is_none() { eprintln!("Missing or invalid SVG icon: {}", path.display()); }
            p.ctx().data_mut(|d| d.insert_temp(id, value.clone()));
            value
        }
    };
    if let Some(texture) = texture {
        let uv = if icon == Icon::Prev {
            Rect { min: pos2(1., 0.), max: pos2(0., 1.) }
        } else { Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)) };
        p.image(texture.id(), rect, uv, color);
    } else {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(rect.height() * 0.7), color);
    }
}

/// Ear-clipping triangulation: the cleaned-up vertices and triangles indexing them.
pub(super) fn triangulate(pts: &[Pos2]) -> (Vec<Pos2>, Vec<[u32; 3]>) {
    let mut v: Vec<Pos2> = pts.to_vec();
    v.dedup_by(|a, b| a.distance(*b) < 1e-3);
    if v.len() > 2 && v.first().zip(v.last()).is_some_and(|(a, b)| a.distance(*b) < 1e-3) {
        v.pop();
    }
    let mut tris = Vec::new();
    if v.len() < 3 || v.len() > 4096 {
        return (v, tris);
    }
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let area: f32 = (0..v.len()).map(|i| cross(pos2(0.0, 0.0), v[i], v[(i + 1) % v.len()])).sum();
    let ccw = area > 0.0;
    let mut idx: Vec<usize> = (0..v.len()).collect();
    let mut guard = 0;
    while idx.len() > 3 && guard < 10_000 {
        guard += 1;
        let n = idx.len();
        let mut clipped = false;
        for i in 0..n {
            let (ia, ib, ic) = (idx[(i + n - 1) % n], idx[i], idx[(i + 1) % n]);
            let (a, b, c) = (v[ia], v[ib], v[ic]);
            let turn = cross(a, b, c);
            if (turn > 0.0) != ccw || turn.abs() < 1e-6 {
                continue;
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let q = v[j];
                let (d1, d2, d3) = (cross(a, b, q), cross(b, c, q), cross(c, a, q));
                if ccw { d1 > 0.0 && d2 > 0.0 && d3 > 0.0 } else { d1 < 0.0 && d2 < 0.0 && d3 < 0.0 }
            });
            if !inside {
                tris.push([ia as u32, ib as u32, ic as u32]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if let [a, b, c] = idx[..] {
        tris.push([a as u32, b as u32, c as u32]);
    }
    (v, tris)
}

