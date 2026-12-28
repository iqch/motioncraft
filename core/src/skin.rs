//! AC-R415 skin.rs, adapted to KC scene coordinates and bone IDs.
use crate::{Vec2, BoneId};
use serde::{Serialize,Deserialize};
#[derive(Clone,Copy)]
pub enum FillRule { NonZero, EvenOdd }
#[derive(Clone)]
pub struct Polyline { pub points:Vec<Vec2>,pub closed:bool }
fn lerp(a:f32,b:f32,t:f32)->f32 {a+(b-a)*t}
fn segment_distance(p:Vec2,a:Vec2,b:Vec2)->f32 {
    let v=b-a;
    p.distance(a+v*((p-a).dot(v)/v.dot(v).max(1e-12)).clamp(0.,1.))
}
use std::cell::RefCell;
use std::collections::VecDeque;
use rayon::prelude::*;

#[path = "skin_surface.rs"]
mod surface;
#[path = "skin_cache.rs"]
mod cache;
pub use surface::geodesic_surface_bindings;

pub fn surface_harmonic_with_capture(points: &[Vec2], contours: &[crate::skin::Polyline], rule: crate::skin::FillRule, segments: &[(BoneId, Vec2, Vec2)], captures: &[Capture], iterations: u16) -> Option<Vec<Binding>> {
    surface::harmonic_surface_bindings_with_capture(points, contours, rule, segments, captures, iterations)
}

/// Create a temporary planar envelope for an open centreline; used only to
/// compute weights. No additional authored NURBS or shape geometry is made.
pub fn open_curve_binding_domain(points: &[Vec2], width: f32) -> Option<crate::skin::Polyline> {
    surface::open_ribbon(points, width)
}
pub fn surface_geodesic_with_attraction(points: &[Vec2], contours: &[crate::skin::Polyline], rule: crate::skin::FillRule, segments: &[(BoneId, Vec2, Vec2)], radii: &[(BoneId, f32, f32)]) -> Option<Vec<Binding>> {
    surface::geodesic_surface_bindings_with_attraction(points, contours, rule, segments, radii)
}

pub fn surface_geodesic_with_capture(points: &[Vec2], contours: &[crate::skin::Polyline], rule: crate::skin::FillRule, segments: &[(BoneId, Vec2, Vec2)], captures: &[Capture]) -> Option<Vec<Binding>> {
    surface::geodesic_surface_bindings_with_capture(points, contours, rule, segments, captures)
}

/// Most bones one anchor follows.
pub const MAX_INFLUENCES: usize = 4;
/// Most anchors a shape with bones may have (a hand-drawn shape has tens to a few thousand).
pub const MAX_SKIN_POINTS: usize = 20_000;
/// Distances below this count as this (px), so an anchor on a bone has a finite weight.
const NEAR: f32 = 0.5;
/// A bone whose share is below this after normalising is dropped from the anchor.
const FAINT: f32 = 0.01;

/// One bone's share of an anchor: `[bone, weight]` in files.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Influence(pub BoneId, pub f32);

/// The bones one anchor follows. Weights are positive and sum to 1; an anchor with none stays
/// where it was drawn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bones: Vec<Influence>,
    /// Set with the Bind tool: automatic binding (after adding or removing a bone) leaves it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
}

impl Binding {
    /// The share bone `b` has of this anchor (0 when it doesn't follow it).
    pub fn weight(&self, b: BoneId) -> f32 {
        self.bones.iter().find(|i| i.0 == b).map_or(0.0, |i| i.1)
    }

    /// Keeps positive, finite weights of bones in `keep` (one each, the strongest
    /// [`MAX_INFLUENCES`]) and scales them to sum to 1. Returns whether anything changed.
    pub fn normalize(&mut self, keep: impl Fn(BoneId) -> bool) -> bool {
        let before = self.bones.clone();
        let mut seen = Vec::with_capacity(self.bones.len());
        self.bones.retain(|i| i.1.is_finite() && i.1 > 0.0 && keep(i.0) && !seen.contains(&i.0) && {
            seen.push(i.0);
            true
        });
        self.bones.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.bones.truncate(MAX_INFLUENCES);
        let sum: f32 = self.bones.iter().map(|i| i.1).sum();
        if sum > 0.0 && sum.is_finite() {
            // Weights that already sum to 1 (to rounding) are left as they are: normalising a
            // loaded binding again must not move its numbers, or a file would change on re-save.
            if (sum - 1.0).abs() > 1e-6 {
                for i in &mut self.bones {
                    i.1 /= sum;
                }
            }
        } else {
            self.bones.clear();
        }
        self.bones != before
    }
}
pub fn auto_binding(segments: &[(BoneId, Vec2, Vec2)], p: Vec2) -> Binding {
    let mut bones: Vec<Influence> = segments
        .iter()
        .map(|&(id, a, b)| {
            let d = segment_distance(p, a, b).max(NEAR);
            Influence(id, 1.0 / (d * d * d * d))
        })
        .filter(|i| i.1.is_finite() && i.1 > 0.0)
        .collect();
    // Weighed relative to the nearest bone, so a far-away shape keeps finite numbers.
    let top = bones.iter().map(|i| i.1).fold(0.0f32, f32::max);
    if top > 0.0 {
        for i in &mut bones {
            i.1 /= top;
        }
    }
    let mut out = Binding { bones, manual: false };
    out.normalize(|_| true);
    let before = out.bones.len();
    out.bones.retain(|i| i.1 >= FAINT);
    if out.bones.len() != before {
        out.normalize(|_| true);
    }
    out
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Capture {
    pub bone: BoneId,
    pub head_inner: f32,
    pub head_outer: f32,
    pub tail_inner: f32,
    pub tail_outer: f32,
}

impl Capture {
    pub fn from_legacy(bone: BoneId, head: f32, tail: f32) -> Self {
        Self { bone, head_inner: head * 0.6, head_outer: head, tail_inner: tail * 0.6, tail_outer: tail }
    }

    fn is_valid(self) -> bool {
        [self.head_inner, self.head_outer, self.tail_inner, self.tail_outer].iter().all(|r| r.is_finite() && *r > 0.0)
            && self.head_inner <= self.head_outer && self.tail_inner <= self.tail_outer
    }

    pub(crate) fn outer(self) -> f32 { self.head_outer.max(self.tail_outer) }
}

/// Only the bone-local capture region is eligible. The raw score fades smoothly
/// between the two radii; normalized weights remain relative to other bones.
/// A lone bone therefore keeps weight 1 until the outer boundary, then becomes
/// unbound. No implicit rest-pose influence is added.
pub(crate) fn attraction_score_soft(point: Vec2, distance: f32, head: Vec2, tail: Vec2, area: Capture) -> f32 {
    if !distance.is_finite() || !area.is_valid() { return 0.0; }
    // A geodesic cannot be shorter than a direct segment distance. This
    // necessary-condition gate eliminates every definitely unaffected CV.
    if segment_distance(point, head, tail) >= area.outer() { return 0.0; }
    let direction = tail - head;
    let length_sq = direction.dot(direction);
    let along = if length_sq > 1e-10 { ((point - head).dot(direction) / length_sq).clamp(0.0, 1.0) } else { 0.0 };
    // The same interpolated profile is drawn in the T-pose overlay. The
    // geodesic distance still follows the filled region, not an exterior gap.
    let inner = crate::skin::lerp(area.head_inner, area.tail_inner, along);
    let outer = crate::skin::lerp(area.head_outer, area.tail_outer, along);
    let cost = distance.max(NEAR);
    if cost >= outer { return 0.0; }
    if cost <= inner { return 1.0; }
    let u = ((outer - cost) / (outer - inner).max(NEAR)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Geodesic skin mapping on a connected control contour. The path graph is the
/// editable polygonal control network, not a straight-line Euclidean radius:
/// an influence travels along adjacent vertices, not across disconnected
/// islands. Every control site seeds its direct distance to the bone,
/// then shortest-path propagation follows the contour edges in both directions.
/// Closed contours use the shorter of their two possible routes. This also
/// handles open native NURBS control polygons without inventing a closed edge.
/// A full interior geodesic for a filled polygon requires a triangulated
/// interior mesh; this method intentionally operates on its authoring graph.
pub fn geodesic_polyline_bindings(points: &[Vec2], segments: &[(BoneId, Vec2, Vec2)], closed: bool) -> Vec<Binding> {
    geodesic_polyline_bindings_with_attraction(points, segments, closed, &[])
}

thread_local! {
    static POLY_CACHE: RefCell<VecDeque<cache::CachedScores>> = const { RefCell::new(VecDeque::new()) };
}

pub fn geodesic_polyline_bindings_with_attraction(points: &[Vec2], segments: &[(BoneId, Vec2, Vec2)], closed: bool, radii: &[(BoneId, f32, f32)]) -> Vec<Binding> {
    let captures: Vec<Capture> = radii.iter().map(|&(id, head, tail)| Capture::from_legacy(id, head, tail)).collect();
    geodesic_polyline_bindings_with_capture(points, segments, closed, &captures)
}

/// An incremental control-contour binder: unchanged bones reuse their scores,
/// and only the union of vertices whose raw scores changed gets renormalized.
/// The already-connected CV graph has a direct nearest-segment seed at EVERY
/// vertex; triangle inequality means propagation cannot lower any seed, so we
/// do not run redundant full-contour shortest-path passes for these sites.
pub fn geodesic_polyline_bindings_with_capture(points: &[Vec2], segments: &[(BoneId, Vec2, Vec2)], closed: bool, captures: &[Capture]) -> Vec<Binding> {
    if points.is_empty() { return Vec::new(); }
    let mut key = Vec::with_capacity(points.len() * 2 + 2);
    key.extend([points.len() as u32, u32::from(closed)]);
    for p in points { key.extend([p.x.to_bits(), p.y.to_bits()]); }
    let mut saved = POLY_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.iter().position(|item| item.key == key).and_then(|at| cache.remove(at))
    }).unwrap_or_else(|| cache::CachedScores::new(key, points.len()));
    let specs: Vec<(BoneId, Vec<u32>)> = segments.iter().map(|&(id, head, tail)| {
        let area = captures.iter().find(|area| area.bone == id);
        let mut stamp = vec![head.x.to_bits(), head.y.to_bits(), tail.x.to_bits(), tail.y.to_bits()];
        if let Some(a) = area { stamp.extend([a.head_inner.to_bits(), a.head_outer.to_bits(), a.tail_inner.to_bits(), a.tail_outer.to_bits()]); }
        (id, stamp)
    }).collect();
    if !saved.is_current(&specs) {
        let dirty = saved.dirty(&specs);
        let compute = |&j: &usize| {
            let (id, head, tail) = segments[j];
            let area = captures.iter().find(|a| a.bone == id).copied();
            let mut scores = vec![0.0; points.len()];
            for (i, &p) in points.iter().enumerate() {
                if let Some(a) = area {
                    if segment_distance(p, head, tail) >= a.outer() { continue; }
                }
                let d = segment_distance(p, head, tail).max(NEAR);
                let score = if let Some(a) = area { attraction_score_soft(p, d, head, tail, a) } else { 1.0 / d.powi(4) };
                if score.is_finite() { scores[i] = score; }
            }
            (id, scores)
        };
        let changed: Vec<_> = if dirty.len() >= 3 && points.len() >= 64 { dirty.par_iter().map(compute).collect() } else { dirty.iter().map(compute).collect() };
        saved.apply(&specs, changed);
    }
    let result = saved.bindings();
    POLY_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.push_front(saved);
        while cache.len() > 12 { cache.pop_back(); }
    });
    result
}
