//! Ground that a jet carries away grain by grain.
//!
//! A grain that leaves takes speed from the gas. So the gas carries away as
//! many grains as it can give that speed to, with the shear beyond what the
//! ground bears (Owen 1964). One speed holds from a tube of 8 mm over a tray of
//! sand to a lander over the Moon.
use crate::burn::plume::{Footprint, Plume};
use oxel_systems::Air;
use std::f64::consts::PI;

/// m/s along the ground that each grain takes from the gas at the ground. Fitted
/// to the rates of Haehnel and Dade (2008) and the volumes of Alexander, Roberds
/// and Scott (1966), which alone ask for 0.75 and 0.4.
pub const TAKES: f64 = 0.58;

/// Loose ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Soil {
    /// m, which makes the ground rough.
    pub grain: f64,
    /// kg/m³ at the surface, far below, and the depth in m over which it packs.
    pub loose: f64,
    pub packed: f64,
    pub scale: f64,
    /// Pa of shear at which grains start to leave the surface.
    pub onset: f64,
    /// Share of that which holds grains to each other, not their weight, and
    /// the packing in kg/m³ that multiplies this share by e.
    pub sticks: f64,
    pub stiffen: f64,
}
/// The Moon. The onset was fitted to the height at which Apollo 16 raised its
/// first dust. How it packs and stiffens is from Metzger (2024, arXiv 2403.18584).
pub const MOON: Soil = Soil {
    grain: 70e-6,
    loose: 1300.,
    packed: 1800.,
    scale: 0.08,
    onset: 0.3294,
    sticks: 0.4,
    stiffen: 37.4,
};
impl Soil {
    /// Dry sand with grains of a width in m and a density, and that of the heap,
    /// where `pull` is gravity (Shao and Lu 2000). Their grains stick with 1.65 to
    /// 5e-4 N/m.
    pub fn sand(grain: f64, solid: f64, heap: f64, pull: f64) -> Self {
        let onset = 0.0123 * (solid * pull * grain + 3e-4 / grain);
        Self {
            grain,
            loose: heap,
            packed: heap,
            scale: 1.,
            onset,
            sticks: 0.,
            stiffen: 1.,
        }
    }
    /// kg/m³ at a depth.
    pub fn density(&self, depth: f64) -> f64 {
        self.packed - (self.packed - self.loose) * (-depth / self.scale).exp()
    }
    /// Pa of shear that ground bears where `depth` metres have gone.
    pub fn bears(&self, depth: f64) -> f64 {
        let dense = self.density(depth);
        let sticks = self.sticks * ((dense - self.loose) / self.stiffen).exp();
        // The energy that gas brings goes with the square of its shear.
        self.onset * ((1. - self.sticks) * dense / self.loose + sticks).sqrt()
    }
    /// kg/(m² s) that leave under a shear in Pa.
    pub fn rate(&self, shear: f64, depth: f64) -> f64 {
        (shear - self.bears(depth)).max(0.) / TAKES
    }
}

/// kg/m³ of common air, for tests that give a friction speed of wind.
const WIND: f64 = 1.2;
/// Pa of shear at which bare dirt starts to leave. Dirt that a wheel or a foot
/// broke up goes at a friction speed of 0.2 to 0.6 m/s (Gillette and others
/// 1982), an untouched crust at 3.76 (Belnap and Gillette 1997). In between it
/// grows by equal ratios with `compaction` from 0 to 1, by assumption.
pub fn dirt_onset(compaction: f64) -> f64 {
    let speed = 0.4 * (3.76f64 / 0.4).powf(compaction.clamp(0., 1.));
    WIND * speed * speed
}
/// How much more shear moist ground bears than dry: `water` in kg per kg of dry
/// ground, of which `clay` as a share by mass holds some without a skin between
/// the grains (Fécan and others 1999).
pub fn damp(water: f64, clay: f64) -> f64 {
    let (water, clay) = (100. * water, 100. * clay);
    let held = 0.0014 * clay * clay + 0.17 * clay;
    1. + 1.21 * (water - held).max(0.).powf(0.68)
}

/// Pa of shear that intact root-bound meadow turf bears before tearing (`turf` in `0..=1`,
/// calibrated smoothly from 0 on bare dirt to 300 Pa for dense grass sod; Temple 1987, Prosser 1995).
pub fn turf_onset(turf: f64) -> f64 {
    if !turf.is_finite() {
        return 0.;
    }
    let cover = turf.clamp(0., 1.);
    (1. + 2.) * 1e2 * cover * cover
}

/// `[along, up]` launch velocity in m/s for fine dust lifted from a surface into a radial
/// wall jet of speed `gas_speed` m/s, shear `shear` Pa, and gas density `dense` kg/m³.
/// Keeps entrained ejecta in a shallow ~2° sheet along the ground (Metzger et al. 2011)
/// rather than launching nearly vertically on `TAKES`. Returns `[0., 0.]` for non-positive
/// or non-finite flow inputs.
pub fn eject(shear: f64, dense: f64, gas_speed: f64) -> [f64; 2] {
    if !(shear > 0. && dense > 0. && gas_speed > 0.)
        || !shear.is_finite()
        || !dense.is_finite()
        || !gas_speed.is_finite()
    {
        return [0., 0.];
    }
    let along = 0.5 * gas_speed;
    let shakes = RISES * (shear / dense).sqrt();
    let tilt = 2.0_f64.to_radians().tan();
    [along, shakes.min(tilt * along)]
}

/// Degrees from which gas that comes up out of a hollow lets go of the ground
/// behind the rim. Over hills it stays at 10 and leaves at 20, over dunes at 14.
/// This and the share below were fitted to the craters of `data/craters.tsv`.
const LETS_GO: f64 = 20.;
/// Share of the shear that is left where the ground turns away from under the
/// gas by this many radians.
pub fn follows(turn: f64) -> f64 {
    (-(turn.max(0.) / LETS_GO.to_radians()).powi(2)).exp()
}
/// Mean speed upwards of the grains that leave, over the friction speed of the
/// gas, sqrt(shear over density). Their speeds spread like the waits for a bus.
const RISES: f64 = 0.63;
/// Share of the grains that get out of a hollow of `depth` m under a shear in Pa
/// of gas of `dense` kg/m³. The others are too slow and fall back.
pub fn escapes(shear: f64, dense: f64, depth: f64, pull: f64) -> f64 {
    let needs = (2. * pull * depth.max(0.)).sqrt();
    if needs == 0. {
        return 1.;
    }
    (-needs / (RISES * (shear / dense.max(1e-12)).sqrt()).max(1e-9)).exp()
}
/// Degrees at which the walls of a crater stand for as long as the jet blows on
/// them, from 45 to 60 in tests (Metzger and others 2009).
pub const STANDS: f64 = 55.;

/// Ground as rings around the point below a jet that blows straight down.
#[derive(Clone, Debug)]
pub struct Rings {
    pub soil: Soil,
    /// Gravity, m/s², that grains must climb against to leave the hollow. 0 where
    /// it is so wide that they fly out.
    pub climb: f64,
    pub width: f64,
    /// m
    pub depth: Vec<f64>,
    /// kg
    pub taken: Vec<f64>,
}
impl Rings {
    pub fn new(soil: Soil, climb: f64, width: f64, n: usize) -> Self {
        Self {
            soil,
            climb,
            width,
            depth: vec![0.; n],
            taken: vec![0.; n],
        }
    }
    pub fn area(&self, i: usize) -> f64 {
        PI * self.width * self.width * (2 * i + 1) as f64
    }
    /// Blows for `dt` seconds from a height above the untouched ground. Returns
    /// the kg that left and the force on the rings.
    pub fn step(&mut self, plume: &Plume, height: f64, air: &Air, dt: f64) -> [f64; 2] {
        if self.depth.is_empty() {
            return [0., 0.];
        }
        let soil = self.soil;
        let f: Footprint = plume.below(height + self.depth[0], air, soil.grain);
        let [mut lifted, mut force] = [0.; 2];
        let before = self.depth.clone();
        let n = before.len();
        for i in 0..n {
            let [a, b] = [i, i + 1].map(|i| i as f64 * self.width);
            force += plume.force * (f.within(b) - f.within(a));
            let touch = f.higher(before[0] - before[i], 0.5 * (a + b));
            // The steepest way up from anywhere behind, against the way here.
            let rise = |j: usize| (before[j] - before[i]) / ((i - j) as f64 * self.width);
            let behind = (0..i).map(rise).fold(f64::NEG_INFINITY, f64::max);
            let here = if i > 0 && i + 1 < n {
                (before[i - 1] - before[i + 1]) / (2. * self.width)
            } else {
                0.
            };
            let shear = touch.shear * follows(behind.atan() - here.atan());
            let out = escapes(shear, touch.dense, before[i], self.climb);
            let gone = soil.rate(shear, before[i]) * out * dt;
            self.depth[i] += gone / soil.density(self.depth[i]);
            self.taken[i] += gone * self.area(i);
            lifted += gone * self.area(i);
        }
        [lifted, force]
    }
    /// Lets slopes steeper than `steepest` (rise over run) slide.
    pub fn slide(&mut self, steepest: f64) {
        if self.depth.len() < 2 {
            return;
        }
        let limit = steepest * self.width;
        for _ in 0..40 {
            let mut still = true;
            for i in 0..self.depth.len() - 1 {
                let gap = self.depth[i] - self.depth[i + 1];
                let over = gap.abs() - limit;
                if over > 1e-3 * limit {
                    still = false;
                    let [a, b] = [i, i + 1].map(|i| (2 * i + 1) as f64);
                    let moved = over * a * b / (a + b) * gap.signum();
                    self.depth[i] -= moved / a;
                    self.depth[i + 1] += moved / b;
                }
            }
            if still {
                break;
            }
        }
    }
}

/// How much more gas a broken grain catches than a ball of its volume: more
/// area for its volume, and flat sides.
const ANGULAR: f64 = 1.5;
/// Speed of a grain of `size` m and `density` kg/m³ that starts at rest at
/// `from` metres from the middle and is blown out to `to`.
pub fn fling(f: &Footprint, size: f64, density: f64, from: f64, to: f64) -> f64 {
    if size <= 0. || density <= 0. || from >= to {
        return 0.;
    }
    let (mut r, mut v) = (from.max(0.), 1.);
    for _ in 0..100_000 {
        if r >= to {
            break;
        }
        let k = f.touch(r);
        let gap = k.speed - v;
        // Drag of a ball in thin fast gas is 2 times its section.
        let push = 1.5 * ANGULAR * k.dense * gap * gap.abs() / (density * size);
        let dt = (0.02 / v.max(1e-3)).min(0.05 * v.max(10.) / push.abs().max(1.));
        v = if push >= 0. {
            (v + push * dt).min(k.speed.max(v))
        } else {
            (v + push * dt).max(k.speed.max(0.))
        };
        if v <= 1e-3 && k.speed <= 1e-3 {
            return k.speed.max(0.);
        }
        v = v.max(1e-3);
        r += v * dt;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deeper_ground_bears_more() {
        assert!((MOON.bears(0.) - MOON.onset).abs() < 1e-12);
        assert!(MOON.bears(0.05) > 3. * MOON.onset);
        let sand = Soil::sand(3e-4, 2650., 1550., 9.81);
        assert_eq!(sand.bears(0.5), sand.onset);
    }

    #[test]
    fn water_and_wheels_change_what_ground_bears() {
        assert_eq!(damp(0.005, 0.1), 1.);
        assert!((damp(0.0284, 0.1) - 2.21).abs() < 0.01);
        assert!((dirt_onset(0.) - 0.192).abs() < 1e-3);
        assert!(dirt_onset(1.) > 80. * dirt_onset(0.));
    }

    #[test]
    fn sliding_keeps_the_sand() {
        let mut k = Rings::new(MOON, 1.62, 0.01, 30);
        k.depth[..3].fill(0.2);
        let sum = |k: &Rings| (0..30).map(|i| k.depth[i] * k.area(i)).sum::<f64>();
        let before = sum(&k);
        for _ in 0..50 {
            k.slide(0.6);
        }
        assert!((sum(&k) / before - 1.).abs() < 1e-12);
        assert!(
            k.depth
                .windows(2)
                .all(|w| (w[0] - w[1]).abs() <= 0.6 * 0.01 * 1.01)
        );
    }

    #[test]
    fn empty_and_single_rings_do_not_panic() {
        let plume = Plume::pipe(0.05, 100., 1.4, &Air::default());
        let mut empty = Rings::new(MOON, 1.62, 0.1, 0);
        assert_eq!(empty.step(&plume, 5., &Air::default(), 0.1), [0., 0.]);
        empty.slide(0.6);
        let mut one = Rings::new(MOON, 1.62, 0.1, 1);
        let _ = one.step(&plume, 5., &Air::default(), 0.1);
        one.slide(0.6);
    }

    #[test]
    fn fling_handles_slow_and_zero_gas_without_exploding() {
        let air = Air::default();
        let gentle = Plume::pipe(0.05, 0.5, 1.4, &air).below(5., &air, MOON.grain);
        let v = fling(&gentle, 30e-6, 3000., 0.5, 2.);
        assert!(
            v.is_finite() && (0.0..=2.).contains(&v),
            "slow gas flung at {v}"
        );
    }

    #[test]
    fn eject_stays_flat_along_wall_jet_and_turf_onset_scales_smoothly() {
        assert_eq!(eject(0., 1.2, 80.), [0., 0.]);
        assert_eq!(eject(500., f64::NAN, 120.), [0., 0.]);
        assert_eq!(eject(500., 0., 120.), [0., 0.]);
        assert_eq!(eject(500., -1., 120.), [0., 0.]);
        assert_eq!(eject(500., 1.2, 0.), [0., 0.]);
        assert_eq!(eject(500., 1.2, -5.), [0., 0.]);
        let [along, up] = eject(500., 0.4, 120.);
        assert!(along >= 50., "fast horizontal wall jet carry: {along}");
        assert!(
            up > 0. && up / along <= 0.04,
            "shallow ~2 deg sheet: along={along} up={up}"
        );
        assert_eq!(turf_onset(0.), 0.);
        assert_eq!(turf_onset(f64::NAN), 0.);
        assert!((turf_onset(1.) - 300.).abs() < 1e-9);
        assert!(turf_onset(0.5) > 0. && turf_onset(0.5) < turf_onset(1.));
    }
}
