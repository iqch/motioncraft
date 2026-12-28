use crate::{BoneId,Vec2};
use crate::skin::{Binding,Influence,auto_binding};
/// `b` with bone `bone`'s share set to `w` (clamped to 0…1) and the point's other bones sharing
/// the rest in their old proportions; when it has no other bones, `fallback` names the bones
/// that take the rest (by weight). Normalised (the strongest four, summing to 1) and hand-bound.
/// With no other bone at all the bone keeps the whole point, or none of it when `w` is 0.
pub fn with_share(b: &Binding, bone: BoneId, w: f32, fallback: impl FnOnce() -> Vec<Influence>) -> Binding {
    let w = if w.is_finite() { w.clamp(0.0, 1.0) } else { b.weight(bone) };
    let mut others: Vec<Influence> = b.bones.iter().copied().filter(|i| i.0 != bone && i.1.is_finite() && i.1 > 0.0).collect();
    if others.is_empty() && w < 1.0 {
        others = fallback().into_iter().filter(|i| i.0 != bone && i.1.is_finite() && i.1 > 0.0).collect();
    }
    let rest: f32 = others.iter().map(|i| i.1).sum();
    let mut out = Binding { bones: Vec::with_capacity(others.len() + 1), manual: true };
    if w > 0.0 {
        out.bones.push(Influence(bone, w));
    }
    if rest > 0.0 && rest.is_finite() {
        out.bones.extend(others.iter().map(|i| Influence(i.0, i.1 / rest * (1.0 - w))));
    }
    out.normalize(|_| true);
    out
}

/// The bones automatic binding gives a point at `p` (as drawn) leaving out `bone`: who takes a
/// point's weight when the only bone it followed gives some up.
pub fn others_at(segments: &[(BoneId, Vec2, Vec2)], bone: BoneId, p: Vec2) -> Vec<Influence> {
    let without: Vec<(BoneId, Vec2, Vec2)> = segments.iter().copied().filter(|s| s.0 != bone).collect();
    if without.is_empty() {
        return Vec::new();
    }
    auto_binding(&without, p).bones
}


pub fn falloff(d: f32, r: f32) -> f32 {
    if !(r > 0.0 && d.is_finite()) || d >= r {
        return 0.0;
    }
    let x = d / r;
    let u = 1.0 - x * x;
    u * u
}

