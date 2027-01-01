//! Project the guide rail through the stem. Between the entry and the hinge
//! use the secant of both the taper and the bowed centre line. Their cut by
//! the plane is an ellipse whose midpoint can drift to one side of the bar.
use super::{Bow, Cut, Tree, segment};
use crate::math::*;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Sweep {
    centre: f64,
    radius: f64,
    stretch: f64,
    shift: [f64; 2],
}

impl Sweep {
    pub fn new(tree: &Tree, bow: &Bow, cut: Cut) -> Self {
        let [x, z] = cut.way;
        let forward = dvec3(x, 0., z);
        let side = forward.cross(DVec3::Y);
        let h = cut.height;
        let r = 0.5 * tree.diameter(h);
        let dh = cut.depth * cut.climbs;
        let dh = if dh.abs() < 1e-6 { 1e-6 } else { dh };
        let drift = (bow.at(false, h + dh) - bow.at(false, h)) / dh;
        let slope = dvec3(
            drift.dot(forward),
            drift.dot(side),
            (r - 0.5 * tree.diameter(h + dh)) / dh,
        );
        // In (advance, rail, radius) the surface is x² + y² − r² = 0.
        // Substitute the plane p + s*u + t*v and complete the square in t.
        let p = dvec3(-r, 0., r);
        let u = DVec3::X - cut.climbs * slope;
        let v = DVec3::Y - cut.bank * slope;
        let dot = |a: DVec3, b: DVec3| a.x * b.x + a.y * b.y - a.z * b.z;
        let a = dot(v, v);
        let shift = [-dot(p, v) / a, -dot(u, v) / a];
        let scale = dot(u, u) / a - shift[1].powi(2);
        let centre = (shift[0] * shift[1] - dot(p, u) / a) / scale;
        let radius = (centre.powi(2) + shift[0].powi(2) / scale).sqrt();
        Self {
            centre,
            radius,
            stretch: scale.sqrt(),
            shift,
        }
    }

    fn middle(self, at: f64) -> f64 {
        self.shift[0] + self.shift[1] * at
    }

    /// Distance from t = 0 to the bark on the requested side.
    pub fn chord(self, at: f64, side: f64) -> f64 {
        let x = at - self.centre;
        let half = self.stretch * (self.radius.powi(2) - x * x).max(0.).sqrt();
        (half + side * self.middle(at)).max(0.)
    }

    /// Maximum side * t over both rails and the sprocket. The peak of
    /// the ellipse is displaced from its centre by its linear drift.
    pub fn widest(self, low: f64, high: f64, side: f64) -> f64 {
        let slope = self.shift[1] * side;
        let peak = self.centre + self.radius * slope / slope.hypot(self.stretch);
        self.chord(peak.clamp(low, high), side)
    }

    /// Maximum half span, including a moving midpoint, measured along the bar.
    pub fn reach(self, cut: Cut) -> f64 {
        let drift = self.middle(0.).abs().max(self.middle(cut.depth).abs());
        (self.radius * self.stretch + drift) * (1. + cut.bank.powi(2)).sqrt()
    }

    /// Area swept out to this depth, in the projection normal to the trunk.
    pub fn area(self, at: f64, half: bool, side: f64) -> f64 {
        let from = self.radius - self.centre;
        let full =
            self.stretch * (segment(2. * self.radius, from + at) - segment(2. * self.radius, from));
        if half {
            0.5 * full + side * at * self.middle(0.5 * at)
        } else {
            full
        }
    }
}
