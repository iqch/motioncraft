//! Rest-relative 2D Delta Mush for transient, ordered NURBS skin controls.
//!
//! Work entirely in stage coordinates. Smooth rest and posed positions with
//! identical, rest-derived coefficients, then put rest details back in the
//! deformed local tangent frame. The authored controls and keyframes are never
//! edited; this runs only after the bone blend and before drawing the curve.
use crate::Vec2;
use rayon::prelude::*;

const ROUNDS: usize = 5;
const STEP: f32 = 0.42;
const STRENGTH: f32 = 0.85;
const EPS: f32 = 1e-5;

fn smooth(points: &[Vec2], edges: &[(f32, f32)], pinned: &[bool], periodic: bool) -> Vec<Vec2> {
    let n = points.len();
    let mut current = points.to_vec();
    let mut next = current.clone();
    for _ in 0..ROUNDS {
        let update = |(i, out): (usize, &mut Vec2)| {
            if pinned[i] { return; }
            let (left, right) = if periodic { ((i + n - 1) % n, (i + 1) % n) } else { (i.saturating_sub(1), (i + 1).min(n - 1)) };
            if left == i || right == i { return; }
            let (wl, wr) = edges[i];
            let total = wl + wr;
            if total > 0.0 {
                let average = (current[left] * wl + current[right] * wr) * (1.0 / total);
                *out = current[i] + (average - current[i]) * STEP;
            }
        };
        if n >= 256 { next.par_iter_mut().enumerate().for_each(update); }
        else { next.iter_mut().enumerate().for_each(update); }
        std::mem::swap(&mut current, &mut next);
    }
    current
}

fn tangent(points: &[Vec2], i: usize, periodic: bool) -> Option<Vec2> {
    let n = points.len();
    let left = if periodic { (i + n - 1) % n } else { i.saturating_sub(1) };
    let right = if periodic { (i + 1) % n } else { (i + 1).min(n - 1) };
    let dir = points[right] - points[left];
    let norm = dir.dot(dir).sqrt();
    if norm > EPS && norm.is_finite() { Some(dir * (1.0 / norm)) } else { None }
}

struct RestContour {
    points: Vec<Vec2>,
    pinned: Vec<bool>,
    periodic: bool,
    edges: Vec<(f32, f32)>,
    detail: Vec<Option<Vec2>>,
}

thread_local! {
    static REST: std::cell::RefCell<std::collections::VecDeque<RestContour>> = Default::default();
}

fn rest_contour(rest: &[Vec2], pinned: Vec<bool>, periodic: bool) -> RestContour {
    let n = rest.len();
    let edges: Vec<_> = (0..n).map(|i| {
        let left = if periodic { (i + n - 1) % n } else { i.saturating_sub(1) };
        let right = if periodic { (i + 1) % n } else { (i + 1).min(n - 1) };
        (1.0 / rest[i].distance(rest[left]).max(EPS), 1.0 / rest[i].distance(rest[right]).max(EPS))
    }).collect();
    let base = smooth(rest, &edges, &pinned, periodic);
    let detail = (0..n).map(|i| {
        if pinned[i] { return None; }
        let t = tangent(&base, i, periodic)?;
        let d = rest[i] - base[i];
        Some(Vec2::new(d.dot(t), d.dot(Vec2::new(-t.y, t.x))))
    }).collect();
    RestContour { points: rest.to_vec(), pinned, periodic, edges, detail }
}

/// Delta Mush on the derived CV polygon. `bound[i]` says whether the vertex can
/// be influenced by a bone; unbound vertices and open endpoints remain exact.
/// A periodic path wraps the contour, without a fictitious doubled seam.
pub(crate) fn delta_mush_contour(rest: &[Vec2], posed: &[Vec2], bound: &[bool], periodic: bool) -> Vec<Vec2> {
    let n = rest.len();
    if n < 4 || n != posed.len() || n != bound.len() || rest == posed || !rest.iter().chain(posed).all(|p| p.is_finite()) { return posed.to_vec(); }
    let mut pinned: Vec<bool> = bound.iter().map(|&b| !b).collect();
    if !periodic { pinned[0] = true; pinned[n - 1] = true; }
    if pinned.iter().all(|&x| x) { return posed.to_vec(); }
    REST.with(|cache| {
        let mut entries = cache.borrow_mut();
        let hit = entries.iter().position(|e| e.periodic == periodic && e.pinned == pinned && e.points.as_slice() == rest);
        let cached = hit.and_then(|i| entries.remove(i));
        // Rayon may run another contour on this worker while we wait.
        drop(entries);
        let entry = cached.unwrap_or_else(|| rest_contour(rest, pinned, periodic));
        let result = smooth(posed, &entry.edges, &entry.pinned, periodic);
        // Finish reading neighbouring tangents before overwriting any points.
        let restore = |(i, &p): (usize, &Vec2)| {
            let Some(detail) = entry.detail[i] else { return p; };
            let Some(t) = tangent(&result, i, periodic) else { return p; };
            let restored = result[i] + t * detail.x + Vec2::new(-t.y, t.x) * detail.y;
            let q = p + (restored - p) * STRENGTH;
            if q.is_finite() { q } else { p }
        };
        let output = if n >= 256 { posed.par_iter().enumerate().map(restore).collect() }
            else { posed.iter().enumerate().map(restore).collect() };
        let mut entries = cache.borrow_mut();
        entries.truncate(11);
        entries.push_front(entry);
        output
    })
}

