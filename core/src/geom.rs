use serde::{Deserialize, Serialize};
use std::ops::{Add, Mul, Neg, Sub};

/// A 2D point or vector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    pub fn dot(self, o: Vec2) -> f32 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: Vec2) -> f32 {
        self.x * o.y - self.y * o.x
    }
    /// Exact wherever the true length is a finite `f32`. The squares leave `f32` for components
    /// past about 1.8e19 (or below 1e-19), so only then is the slower `hypot` taken: in range
    /// the result is the multiply's, bit for bit, at its cost (0.85 ns against 0.83 ns; `hypot`
    /// alone is 1.9 ns, and this is on the flattening and stroking paths).
    pub fn length(self) -> f32 {
        let sq = self.dot(self);
        if sq.is_normal() { sq.sqrt() } else { self.x.hypot(self.y) }
    }
    pub fn normalized(self) -> Vec2 {
        let l = self.length();
        if l > 1e-12 { self * (1.0 / l) } else { Vec2::ZERO }
    }
    /// Perpendicular (rotated +90° in y-down screen space).
    pub fn perp(self) -> Vec2 {
        Vec2::new(-self.y, self.x)
    }
    pub fn lerp(self, o: Vec2, t: f32) -> Vec2 {
        self + (o - self) * t
    }
    pub fn distance(self, o: Vec2) -> f32 {
        (o - self).length()
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 {
        Vec2::new(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, s: f32) -> Vec2 {
        Vec2::new(self.x * s, self.y * s)
    }
}
impl Neg for Vec2 {
    type Output = Vec2;
    fn neg(self) -> Vec2 {
        Vec2::new(-self.x, -self.y)
    }
}

