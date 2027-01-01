//! Cloth in a steady wind.
use super::{Rows, all};
use crate::tick;
use glam::{DVec3, Vec3A};
use oxel_bodies::cloth::{Cloth, Fabric, Sheet, Weave, place::MOST};

const AIR: f64 = 1.2;

/// A sheet that hangs from its top edge or flies from a pole.
#[derive(Clone, Copy)]
struct Flag {
    long: f64,
    wide: f64,
    weight: f64,
    bend: f64,
    hangs: bool,
    cells: usize,
}
struct Seen {
    /// Mean angle of the tip from the way it hangs, degrees.
    angle: f64,
    /// Of the tip: rms swing in degrees, or reach across the wind over the length.
    swing: f64,
    reach: f64,
    /// Hz.
    pitch: f64,
    /// Force along the wind on the cloth, over dynamic pressure and its area.
    drag: f64,
}
impl Flag {
    /// Watches it for `time` seconds, the last half of which count. Things this
    /// small move four times in a tick.
    fn fly(&self, wind: f64, time: f64) -> Seen {
        let h = 0.25 * tick();
        let f = Fabric {
            stretch: [1e4; 2],
            crimp: 0.,
            dry: [0., 1.],
            loss: [1e-2, 1e-4],
            ..Fabric::woven(self.weight, 1e-3, [self.bend; 3], 4e3)
        };
        let cell = self.long / self.cells as f64;
        let clamped = usize::from(!self.hangs);
        let along = self.cells + clamped;
        let nv = (self.wide / cell).round() as usize + 1;
        let sheet = Sheet::rectangle([along + 1, nv], cell, &f);
        // The wind blows along x. A small lean to one side starts it.
        // A clamped flag keeps one extra cell behind x = 0 so its free length stays `self.long`.
        let mut c = Cloth::new(Weave::new(sheet, f), |p| {
            let x = p.x + 0.5 * along as f64 * cell - clamped as f64 * cell;
            let s = (x / self.long).max(0.);
            if self.hangs {
                DVec3::new(0., -s * self.long, p.y)
            } else {
                DVec3::new(x, p.y, 0.02 * (3. * s).sin() * s * self.long)
            }
        });
        for j in 0..nv {
            for i in 0..=clamped {
                let k = c.weave.at(i, j);
                c.weave.weigh(k, 0.);
                if !self.hangs {
                    c.x[k].z = 0.;
                }
            }
        }
        let g = Vec3A::Y * if self.hangs { -9.81 } else { 0. };
        c.air.density = AIR as f32;
        let tip = c.weave.at(along, nv / 2);
        let steps = (time / h) as usize;
        let (mut seen, mut drag) = (vec![], 0.);
        for k in 0..steps {
            // The wind comes up within a tenth of the time.
            let u = wind * (10. * k as f64 / steps as f64).min(1.);
            c.air.wind.x.fill(u as f32);
            c.tick(h as f32, MOST, g, &mut []);
            if 2 * k < steps {
                continue;
            }
            let p = c.x[tip];
            seen.push(if self.hangs {
                p.x.atan2(-p.y).to_degrees()
            } else {
                p.z / self.long
            });
            drag += c.air.push.x as f64 / h;
        }
        let n = seen.len() as f64;
        let mean = seen.iter().sum::<f64>() / n;
        let ups = seen
            .windows(2)
            .filter(|p| p[0] < mean && p[1] >= mean)
            .count() as f64;
        Seen {
            angle: mean,
            swing: (seen.iter().map(|a| (a - mean).powi(2)).sum::<f64>() / n).sqrt(),
            reach: seen.iter().map(|a| (a - mean).abs()).fold(0., f64::max),
            pitch: ups / (n * h),
            drag: drag / n / (0.5 * AIR * wind * wind * self.long * self.wide),
        }
    }
}

/// Dou et al.: a square of silicone rubber hung in a wind tunnel.
fn silicone(thick: bool) -> Flag {
    let (weight, bend) = if thick {
        (1.2, 11.2e-5)
    } else {
        (0.74, 2.53e-5)
    };
    Flag {
        long: 0.075,
        wide: 0.075,
        weight,
        bend,
        hangs: true,
        cells: 10,
    }
}
const NAMES: [&str; 2] = ["thin", "thick"];

/// Error of the angle at which it leans, rms over five winds.
pub fn leans() -> Rows {
    let seen = [[9.1, 17.9, 32.9, 47.4, 59.2], [4.4, 10.6, 23.2, 33.5, 43.6]];
    let runs = (0..10).map(|k| (k / 5, [1.3, 2.2, 3.1, 4.2, 5.6][k % 5], seen[k / 5][k % 5]));
    let off = all(runs, |(thick, wind, angle)| {
        silicone(thick == 1).fly(wind, 3.).angle - angle
    });
    let rms = |off: &[f64]| (off.iter().map(|o| o * o).sum::<f64>() / 5.).sqrt();
    NAMES
        .iter()
        .zip(off.chunks(5))
        .map(|(name, off)| (format!("wind.lean.{name}"), rms(off)))
        .collect()
}
/// The first of these winds in which it swings by more than `least`.
fn onset(flag: Flag, winds: &[f64], least: f64) -> f64 {
    let seen = all(winds.iter().copied(), |u| {
        let s = flag.fly(u, 3.);
        if flag.hangs { s.swing } else { s.reach }
    });
    winds
        .iter()
        .zip(seen)
        .find(|(_, s)| *s > least)
        .map_or(f64::INFINITY, |(u, _)| *u)
}
pub fn flutter() -> Rows {
    let winds = [
        vec![3., 3.5, 4., 4.5, 5., 5.5, 6., 6.5, 7., 7.5],
        (4..=14).map(f64::from).collect(),
    ];
    let row = |k: usize| {
        (
            format!("wind.flutter.{}", NAMES[k]),
            onset(silicone(k == 1), &winds[k], 3.),
        )
    };
    vec![row(0), row(1)]
}
/// Raynaud and Mulleners: a paper flag on a pole.
pub fn flag() -> Rows {
    let f = Flag {
        long: 0.16,
        wide: 0.145,
        weight: 0.08,
        bend: 3.4e-4,
        hangs: false,
        cells: 8,
    };
    let winds = [3., 3.5, 4., 4.5, 5., 5.5, 6., 6.5, 7., 8., 9.];
    let first = onset(f, &winds, 0.1);
    let k = winds
        .iter()
        .position(|u| *u == first)
        .unwrap_or(winds.len() - 1);
    // Two rungs on, where it has grown to its full swing.
    let after = winds[(k + 2).min(winds.len() - 1)];
    let s = f.fly(after, 3.);
    vec![
        (
            "flag.onset".into(),
            first * f.long * (f.weight / f.bend).sqrt(),
        ),
        ("flag.pitch".into(), s.pitch * f.long / after),
        ("flag.swing".into(), s.reach),
        ("flag.drag".into(), s.drag),
    ]
}
