//! ISO metric threads from diameter and pitch, the surface of the bolt as an
//! equation, and the points of the nut that can touch it.
use glam::{DVec2, DVec3 as V};
use std::f64::consts::{PI, TAU};

/// Slope of a flank of 30 degrees.
pub const FLANK: f64 = 0.577_350_269_189_625_8;

/// What a player or a designer names: "M12x1.5, left hand". Metres.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub d: f64,
    pub pitch: f64,
    pub starts: u32,
    pub left: bool,
    /// Where in 6H/6g the pair lies, 0 for the tightest and 1 for the loosest.
    pub fit: f64,
}
pub const fn m(d_mm: f64, pitch_mm: f64) -> Size {
    Size {
        d: d_mm * 1e-3,
        pitch: pitch_mm * 1e-3,
        starts: 1,
        left: false,
        fit: 0.5,
    }
}

/// Limits in mm: major and pitch diameter of the bolt at 6g, pitch and minor
/// diameter of the nut at 6H, each with its largest and smallest value.
/// ISO 965-1 formulas, before the table rounds them.
pub fn limits(size: Size) -> [[f64; 2]; 4] {
    let (d, p) = (size.d * 1e3, size.pitch * 1e3);
    let step = [0.99, 1.4, 2.8, 5.6, 11.2, 22.4, 45., 90., 180., 355.];
    let k = step
        .iter()
        .rposition(|s| *s < d)
        .unwrap_or(0)
        .min(step.len() - 2);
    let middle = (step[k] * step[k + 1]).sqrt();
    let es = 1e-3 * (15. + 11. * p);
    let td = 1e-3 * (180. * p.powf(2. / 3.) - 3.15 / p.sqrt());
    let td2 = 0.09 * p.powf(0.4) * middle.powf(0.1);
    let td1 = 1e-3
        * if p < 1. {
            433. * p - 190. * p.powf(1.22)
        } else {
            230. * p.powf(0.7)
        };
    let d2 = d - 0.75 * 3f64.sqrt() / 2. * p;
    let d1 = d - 1.25 * 3f64.sqrt() / 2. * p;
    [
        [d - es, d - es - td],
        [d2 - es, d2 - es - td2],
        [d2 + 1.32 * td2, d2],
        [d1 + td1, d1],
    ]
}

/// A cut thread. Radii in metres.
#[derive(Clone, Copy, Debug)]
pub struct Thread {
    pub pitch: f64,
    /// Teeth on each metre.
    pub turns: f64,
    /// Travel per turn, negative for a left-hand thread.
    pub lead: f64,
    pub starts: u32,
    /// Bolt: outside, at the pitch line, and the core.
    pub crest: f64,
    pub middle: f64,
    pub core: f64,
    /// Nut: at the pitch line, and the edge of its teeth.
    pub nut_middle: f64,
    pub nut_edge: f64,
}
impl Size {
    pub fn cut(self) -> Thread {
        let [d, d2, n2, n1] = limits(self);
        let at = |[max, min]: [f64; 2], fit: f64| 0.5e-3 * (max + (min - max) * fit);
        let turn = self.pitch * f64::from(self.starts);
        Thread {
            pitch: self.pitch,
            turns: 1. / self.pitch,
            lead: if self.left { -turn } else { turn },
            starts: self.starts,
            crest: at(d, self.fit),
            middle: at(d2, self.fit),
            core: 0.5 * (self.d - 1.226_869 * self.pitch) - 0.5e-3 * (15e-3 + 11. * self.pitch),
            nut_middle: at([n2[1], n2[0]], self.fit),
            nut_edge: at([n1[1], n1[0]], self.fit),
        }
    }
}
/// The whole number next to a small one. `round` is a slow call on old
/// processors.
fn nearest(x: f64) -> f64 {
    (x + 0.5f64.copysign(x)) as i64 as f64
}
impl Thread {
    /// Half the thickness of a tooth of the bolt at a radius.
    fn bolt_half(&self, r: f64) -> f64 {
        0.25 * self.pitch - (r - self.middle) * FLANK
    }
    fn nut_half(&self, r: f64) -> f64 {
        0.25 * self.pitch + (r - self.nut_middle) * FLANK
    }

    /// How deep a point lies in the bolt, negative outside, and the way out.
    /// The bolt stands along Y, its thread passes +Z at height zero and ends
    /// at `end` in a cone of 45 degrees. One line of the tooth's section is as
    /// good as the solid, because the section repeats along the helix.
    /// `near` is one over its distance from the axis and `angle` its angle from
    /// +Z towards +X, where whole turns do not matter.
    pub fn depth(&self, p: V, near: f64, angle: f64, end: f64) -> (f64, V) {
        let r = near * (p.x * p.x + p.z * p.z);
        let out = DVec2::new(p.x, p.z) * near;
        let climb = self.lead * (1. / TAU);
        let u = p.y - climb * angle;
        let u = u - self.pitch * nearest(u * self.turns);
        let (rise, side) = (climb * near, if u < 0. { -1. } else { 1. });
        let small = 1. / (1. + FLANK * FLANK + rise * rise).sqrt();
        let flank = (self.bolt_half(r) - side * u) * small;
        let cone = (self.core + end - p.y - r) * std::f64::consts::FRAC_1_SQRT_2;
        let crest = self.crest - r;
        if flank <= crest && flank <= cone {
            let along = -side * rise;
            (
                flank,
                V::new(
                    FLANK * out.x + along * out.y,
                    side,
                    FLANK * out.y - along * out.x,
                ) * small,
            )
        } else if crest <= cone {
            (crest, V::new(out.x, 0., out.y))
        } else {
            (
                cone,
                V::new(out.x, 1., out.y) * std::f64::consts::FRAC_1_SQRT_2,
            )
        }
    }
}

/// Points on the teeth of a nut, about its centre, thread along Y. Each
/// station has an edge point and one near the bolt's crest, on both flanks.
pub fn nut_points(t: &Thread, height: f64, per_turn: f64) -> Vec<V> {
    let mut points = vec![];
    // A countersink of 120 degrees, as wide as the outside of the thread.
    let sink = |y: f64| t.crest * 1.04 - (0.5 * height - y.abs()) * 3f64.sqrt();
    let outer = t.crest - 0.2 * (t.crest - t.nut_edge);
    for start in 0..t.starts {
        let turns = height / t.lead.abs();
        let n = (turns * per_turn).ceil() as usize;
        for i in 0..n {
            let y = height * ((i as f64 + 0.5) / n as f64 - 0.5);
            // The groove lies half a pitch above the tooth of the bolt.
            let phase = TAU * (y - 0.5 * t.pitch - f64::from(start) * t.pitch) / t.lead;
            let inner = t.nut_edge.max(sink(y));
            if inner >= outer {
                continue;
            }
            for r in [inner, outer] {
                for side in [-1., 1.] {
                    points.push(V::new(
                        r * phase.sin(),
                        y + side * t.nut_half(r),
                        r * phase.cos(),
                    ));
                }
            }
        }
    }
    points
}

/// Hex nut of steel by its thread, height and width across flats: mass in kg
/// and moments of inertia about its axis and across it.
pub fn nut_body(t: &Thread, height: f64, flats: f64) -> (f64, [f64; 2]) {
    let area = flats * flats * 0.75f64.sqrt();
    let hole = PI * t.nut_middle * t.nut_middle;
    let mass = 7850. * height * (area - hole);
    let side = flats / 3f64.sqrt();
    // A hexagon has 5/12 of its area times the square of its side.
    let axial =
        7850. * height * (area * 5. / 12. * side * side - hole * 0.5 * t.nut_middle * t.nut_middle);
    (mass, [axial, 0.5 * axial + mass * height * height / 12.])
}
