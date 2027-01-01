//! What a piece of ground is made of and how steep its rivers and slopes are.
//! The same law serves the globe at 10 km and the last valley at 20 m.
use crate::terrain::globe::{CAUSES, Cause, Flow};
use crate::terrain::noise::{floor, floor32, hash, part, ramp};
use crate::terrain::sphere::V3;
use std::f32::consts::{LN_2, SQRT_2};

/// Sea level at the last glacial maximum, to which rivers cut their beds.
pub const LOW_SEA: f64 = -130.;
/// The river network ends where the continental slope meets the deep floor.
pub const FOOT: f64 = -3300.;
/// Below this no swells are added to the sea floor.
const SMOOTH: f64 = FOOT - 500.;
/// Catchment below which slopes no longer depend on it: hillslopes, not
/// valleys. 0.03 km² on lidar of nine American sites.
pub const HILL: f64 = 3e4;
/// Steepest long slope, 33 degrees. Gully heads get steeper.
const REPOSE: f64 = 0.65;
const GULLY: f32 = 0.09;

#[derive(Clone, Copy, Debug, Default)]
pub struct Ground {
    /// Surface without erosion, m.
    pub top: f32,
    /// Uplift, mm per year.
    pub lift: f32,
    /// Steepness of this rock and its climate against average rock under 1 m
    /// of rain a year.
    pub rock: f32,
    /// Water that leaves the land, m per year.
    pub runoff: f32,
    /// Strength of flat hard beds, and the height where a bed begins.
    pub beds: f32,
    pub datum: f32,
    /// Deep sea floor below this height takes no part in the network.
    pub foot: f32,
    /// Rain in m per year and air temperature at sea level in °C.
    pub rain: f32,
    pub warm: f32,
    pub swing: f32,
    /// Distance from the edge of the continent in km, negative at sea.
    pub inland: f32,
}

/// Fu's form of the Budyko curve: rain that does not evaporate.
pub fn runoff(rain: f64, celsius: f64) -> f64 {
    let need = (0.055 * (celsius + 5.)).clamp(0.05, 2.1);
    if rain <= 0. {
        return 0.;
    }
    let f = need / rain;
    let p = |x: f64, k: f32| exp2(k * log2(x as f32)) as f64;
    (rain * (p(1. + p(f, 2.6), 1. / 2.6) - f)).max(0.)
}

/// Causes and slow noises at one place, to be interpolated between places.
pub const SLOW: usize = CAUSES + 7;
/// Detail of the causes that the coarse globe cannot hold: (salt, longest
/// wave in m, octaves, gain).
const NOISES: [(u64, f64, u32, f64); 7] = [
    (60, 2.2e5, 5, 0.42), // bends of folds and faults
    (61, 4e5, 3, 0.5),    // phase of long folds
    (62, 3e5, 3, 0.5),    // phase of short folds
    (63, 6e4, 9, 0.52),   // swells of old land
    (64, 2.4e4, 9, 0.58), // flat coast
    (65, 9e4, 11, 0.72),  // hard and soft rock
    (66, 1.5e5, 3, 0.4),  // tilt of flat beds
];

/// Everything longer than `cut` metres.
pub fn slow(seed: u64, p: V3, c: &Cause, cut: f64) -> [f32; SLOW] {
    with(c, &noises(seed, p, cut))
}
/// The slow noises alone, which are most of the work.
pub fn noises(seed: u64, p: V3, cut: f64) -> [f32; SLOW - CAUSES] {
    NOISES.map(|(salt, wave, octaves, gain)| {
        part(hash(seed, salt), p, wave, octaves, gain, cut..f64::MAX) as f32
    })
}
/// Causes with their noises.
pub fn with(c: &Cause, noises: &[f32; SLOW - CAUSES]) -> [f32; SLOW] {
    let mut a = [0.; SLOW];
    a[..CAUSES].copy_from_slice(&c.array());
    a[CAUSES..].copy_from_slice(noises);
    a
}
/// Whether no noise reaches the ground here: on deep sea floor only its height
/// counts, and that has none.
pub fn plain(c: &Cause) -> bool {
    f64::from(c.top) < SMOOTH && c.fold <= 0.
}

/// Ground at one cell. Nothing finer than two cells is added, so that a coarse
/// level sees the mean of a finer one.
pub fn ground(seed: u64, p: V3, slow: &[f32; SLOW], cut: f64, pitch: f64) -> Ground {
    let c = Cause::from(
        slow[..CAUSES]
            .try_into()
            .expect("a slice of CAUSES numbers"),
    );
    let n = |k: usize| {
        let (salt, wave, octaves, gain) = NOISES[k];
        slow[CAUSES + k] as f64
            + if wave >= 2. * pitch {
                part(hash(seed, salt), p, wave, octaves, gain, 2. * pitch..cut)
            } else {
                0.
            }
    };
    let (mut top, mut lift) = (c.top as f64, c.lift as f64);
    let fold = ((c.fold as f64 - 0.02) / 0.98).max(0.);
    let mut band = 0.;
    if fold > 0. && pitch < 2e4 {
        // Folds and thrusts run along the belt and end after some 100 km.
        // Each block is tilted: a steep front along its fault, a long back,
        // and a basin before the next one.
        let x = c.across as f64 + 36. * n(0);
        let mut row = |km: f64, k: usize| {
            if km * 1e3 < 3. * pitch {
                return 0.;
            }
            let q = n(k);
            // Beds stand on end here, so that hard ones run along the blocks.
            if k == 2 && pitch < 2e3 {
                band = fold * (3. * cosine(x / 8.5 + 1.3 * q)).clamp(-1., 1.)
            }
            block(x / km + 0.795_775 * q, (2e-3 * pitch).max(1.6) / km) * ramp(-0.5, 0.6, q)
        };
        let r = 1.2 * row(47., 1) + 0.5 * row(17., 2);
        // A belt as a whole rises as fast as before: its basins stand still.
        lift *= exp2((std::f64::consts::LOG2_E * fold * (r - 0.5)) as f32) as f64;
        top += fold * 420. * r * ramp(200., 1500., top);
    }
    let tilt = n(6);
    // Flat country shows its beds one after the other, in belts.
    band += (1. - fold) * (3. * cosine(2.2 * tilt)).clamp(-1., 1.) * (1. - ramp(3e3, 1.2e4, pitch));
    let rough = n(3);
    if c.inland > 0. && top > LOW_SEA {
        // Old land: gentle swells. The coast stays near its ramp.
        let k = ramp(-60., 400., top);
        top += (12. + 0.035 * top.max(0.)) * rough * k + 4. * n(4) * (1. - k);
    } else if top > SMOOTH {
        top += 45. * rough * ramp(-150., -600., top);
    }
    let celsius = c.warm as f64 - 0.0065 * 0.6 * top.max(0.);
    Ground {
        top: top as f32,
        lift: lift as f32,
        inland: c.inland,
        // Water cuts, not land: a river that gets half the rain needs twice the
        // land for the same slope (Adams et al. 2020, Himalaya). Hard bands are
        // 1.9 times as steep as soft ones. That contrast is set by eye.
        rock: exp2((0.5 * n(5) + 0.45 * band) as f32) * small_power(c.rain.clamp(0.15, 3.)),
        runoff: runoff(c.rain as f64, celsius) as f32,
        // Beds show where a cell climbs less than one of them.
        beds: c.beds * ramp(LOW_SEA, 150., top) as f32 * (1. - ramp(20., 60., pitch)) as f32,
        datum: (70. * tilt) as f32,
        // Canyons cut the edges of continents. Far from them only the tops of
        // volcanoes shed anything.
        foot: (FOOT + (-1100. - FOOT) * ramp(-260., -420., c.inland as f64)) as f32,
        rain: c.rain,
        warm: c.warm,
        swing: c.swing,
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Slope {
    pub cut: f32,
    pub carry: f32,
    /// Slope of the reach that still climbs back from the low sea.
    pub back: f32,
    /// Slope of a submarine canyon and its walls.
    pub wall: f32,
}

impl Ground {
    pub fn deep(&self) -> bool {
        self.top < self.foot
    }
    /// Floor of a basin that no river leaves: far below the land around it, but
    /// high up it is filled with what its rivers could not take away. Lakes in
    /// Tibet lie at 4.4 to 5 km, those of the Altiplano at 3.7.
    pub fn floor(&self) -> f32 {
        let z = self.top * (0.3 + 0.5 * ramp(300., 3000., self.top as f64) as f32);
        z / (1. + (z / 6000.).powi(2)).sqrt()
    }
    pub fn sunk(&self) -> bool {
        (self.top as f64) < LOW_SEA
    }

    /// Slopes of a cell with this catchment: the one that carries away what
    /// the crust lifts and what comes from upstream,
    /// S = ks (A + A0)^-0.45 with ks = 257 E^0.45 and E in mm per year, and
    /// the one that the load alone needs to travel on. `load` is the mean
    /// uplift of the catchment. Half of it settles again on its way (G = 1).
    pub fn slope(&self, area: f32, load: f32) -> Slope {
        if self.sunk() {
            return Slope {
                wall: canyon(area),
                ..Slope::default()
            };
        }
        // Even sinking plains were cut a little when the sea was low.
        let e = (0.5 * (self.lift + load)).max(2e-4);
        let a = small_power(area + HILL as f32);
        // Valleys above the bend at `HILL`. Below it slopes hardly depend on
        // the catchment, just enough to gather water in shallow hollows.
        let gully = exp2(-GULLY * log2((area + 200.) / (area + HILL as f32)));
        let cut = (257. * power(e) * self.rock * a * gully).clamp(1e-5, REPOSE as f32 * gully);
        // Large rivers have ground their gravel to sand and need less slope.
        let sand = 0.2 + 0.8 / (1. + area * 4e-10);
        // Only what arrives beyond the rock that rises here can settle here.
        let carry = 257. * power((0.5 * (load - self.lift.max(0.))).max(1e-6)) * a * sand;
        let back = 1.3e-3 * exp2(-0.22 * (log2(area + 1.) - 29.9).max(0.));
        let wall = if self.top < 900. { canyon(area) } else { 0.15 };
        Slope {
            cut,
            carry: carry.min(0.12).min(cut),
            back,
            wall,
        }
    }

    /// Height of a cell that drains over `far` metres to a bed at `z`.
    pub fn climb(&self, z: f32, slope: Slope, far: f32) -> f32 {
        let sea = LOW_SEA as f32;
        let (mut z, mut far) = (z, far);
        if self.sunk() || z < sea {
            // The lower of the old surface and the canyon, rounded. Heads of
            // canyons eat into the shelf, and into land where that is narrow.
            let (a, b) = (self.top, z + slope.wall * far);
            if self.sunk() || b < sea {
                let low = 0.5 * (a + b - ((a - b) * (a - b) + 400.).sqrt());
                return low.max(z + 1e-5 * far);
            }
            far -= (sea - z) / slope.wall;
            z = sea;
        }
        let base = sea - 1.;
        // Young valleys have not reached the old surface yet: slopes fade
        // towards it, and what is left of it keeps a low relief.
        let span = self.top - base;
        let t = ((z - base) / span).clamp(0., 1.);
        let q = 1. - t * t * t * t;
        let g = (q * q.sqrt().sqrt()).max(0.07);
        let mut cut = slope.cut * self.bed(z);
        if z < 0. && self.top > 0. {
            // The cut from the low sea has worked its way inland for only
            // some 10,000 years, farther along large rivers.
            cut = cut.max(slope.back * (-z / 130.).min(1.) + 1e-4);
        }
        // Rubble may pile up above the old surface as far as its own slope
        // carries it: fans and plains in front of mountains.
        let pile = slope.carry * far;
        (z + (g * cut * far).max(pile)).min(self.top.max(z + (0.07 * cut * far).max(pile)))
    }

    /// Half the width of the flat floor of a valley with this catchment, m.
    /// Rivers that cut fast have no time to widen their valleys, and those cut
    /// from the low sea are young.
    pub fn valley(&self, area: f32, z: f32) -> f32 {
        if self.sunk() {
            return 0.;
        }
        let calm = (0.1 / self.lift.max(0.02)).min(3.);
        let young = 1. - 0.8 * (-z / 50.).clamp(0., 1.);
        0.08 * exp2(0.46 * log2(area)) * calm.sqrt() * young
    }

    /// Half the width of the trough that a glacier left. In the last ice age
    /// it was 8 degrees colder, and ice came down to where the year's mean
    /// was near freezing.
    pub fn trough(&self, area: f32, z: f32) -> f32 {
        if self.sunk() || area < 2e6 {
            return 0.;
        }
        let ice = ramp(1.5, -3., (self.warm - 8. - 0.0065 * z.max(0.)) as f64)
            * ramp(0.03, 0.3, self.runoff as f64);
        1100. * exp2(0.35 * log2(area.min(4e9) * 1e-9)) * ice as f32
    }

    /// Mud and sand that settled since the sea came back. Small valleys on
    /// the shelf are gone, large ones are more than half full.
    pub fn drape(&self, z: f32) -> f32 {
        if z >= 0. {
            return z;
        }
        let deep = (self.top.min(0.) - z).max(0.);
        let full = 20. * (-z * 0.1).min(1.);
        let left = 0.5 * (deep - full + ((deep - full) * (deep - full) + 25.).sqrt());
        let left = left * (0.4 + 0.6 * ramp(-90., -200., self.top as f64) as f32);
        z.max(self.top.min(0.) - left.min(deep))
    }

    /// Height of the mud and sand that a river has laid into its drowned
    /// valley in the 7000 years since the sea came to rest. Rivers from high
    /// mountains have filled theirs and build deltas, those of old lowland
    /// still end in long bays.
    pub fn silt(&self, z: f32, f: &Flow) -> f32 {
        if z >= 1. || self.sunk() || z < -150. {
            return f32::MIN;
        }
        let back = 1.3e-3 * exp2(-0.22 * (log2(f.area + 1.) - 29.9).max(0.));
        let deep = 1. - z;
        // A flat floor between slopes of 5 degrees, as long as the bed takes
        // to climb out of the sea.
        let need = deep * 2. * (self.valley(f.area, z) + 12. * deep) * 0.5 * deep / back;
        // Beyond the coast the same load spreads out, and a canyon that
        // reaches the river takes it all.
        let full = (5e3 * f.load / need).min(2.)
            * exp2(self.top.min(0.) / 12.)
            * ramp(-150., -110., z as f64) as f32;
        z + full.min(1.) * (1. - z)
    }

    /// Hard beds stand as cliffs, soft ones lie as benches between them.
    pub fn bed(&self, z: f32) -> f32 {
        if self.beds <= 0.02 {
            return 1.;
        }
        let part = |x: f64| x - floor(x);
        let x = part((z - self.datum) as f64 / 145.);
        let y = part((z - self.datum) as f64 / 52. + 0.3);
        let hard =
            |x: f64, at: f64| ramp(at - 0.1, at - 0.04, x) * (1. - ramp(at + 0.04, at + 0.1, x));
        let k = 0.62 + 1.7 * hard(x, 0.5) + 0.8 * hard(y, 0.4);
        1. + self.beds * (k as f32 - 1.)
    }
}

/// Slope of a valley floor whose edge is still `left` metres away. Wide floors
/// are flat, and their edges rise to the foot of the hills.
pub fn floor_slope(left: f32) -> f32 {
    (4. / (left + 200.)).max(2e-4)
}
/// What a floor rises over its whole half width.
pub fn floor_rise(wide: f64) -> f64 {
    4. * (1. + wide / 200.).ln()
}

/// Turbidity currents and slides cut canyons. Their beds are less hollow than
/// those of rivers: 5 degrees where 10 km2 flow together, 1.5 for a system of
/// 5000, and walls of 16.
fn canyon(area: f32) -> f32 {
    2.3 * exp2(-0.2 * log2(area + 3e4))
}

/// x^-0.45 for positive x, from plain arithmetic: the same bits everywhere.
/// Relative error below 3e-4.
pub fn small_power(x: f32) -> f32 {
    exp2(-0.45 * log2(x))
}
/// x^0.45.
pub fn power(x: f32) -> f32 {
    exp2(0.45 * log2(x))
}
pub fn log2(x: f32) -> f32 {
    let b = x.to_bits();
    let e = (b >> 23) as i32 - 127;
    let m = f32::from_bits(b & 0x7f_ffff | 0x3f80_0000);
    let t = (m - SQRT_2) / (m + SQRT_2);
    let q = t * t;
    e as f32 + 0.5 + t * (2.885_39 + q * (0.961_8 + q * 0.598_98))
}
pub fn exp2(x: f32) -> f32 {
    let i = floor32(x);
    let f = x - i;
    let m = 1. + f * (LN_2 + f * (0.240_226 + f * (0.055_504 + f * (0.009_618 + f * 0.001_505))));
    f32::from_bits(((i as i32 + 127) << 23) as u32) * m
}

/// Height of a row of tilted blocks: from -1 to 1 within the share `front` of
/// a turn, and slowly back. The middle of the front stays where it is, however
/// wide a coarse cell has to make it.
fn block(turns: f64, front: f64) -> f64 {
    let front = front.min(0.5);
    let t = turns + 0.5 * front;
    let t = t - floor(t);
    let s = if t < front {
        t / front
    } else {
        (1. - t) / (1. - front)
    };
    s * s * (6. - 4. * s) - 1.
}

/// Cosine of an angle in full turns, from plain arithmetic.
fn cosine(turns: f64) -> f64 {
    let x = (turns - floor(turns + 0.5)) * std::f64::consts::PI;
    let q = x * x;
    let s = x * (1. - q / 6. * (1. - q / 20. * (1. - q / 42. * (1. - q / 72. * (1. - q / 110.)))));
    1. - 2. * s * s
}

/// Height that a coarse cell adds to its bed to give the mean of its land.
/// Beside a river the finer cells stand above it, except on its flat floor. A
/// hillside climbs more steeply where catchments get smaller, but it also gets
/// shorter, because the finer river winds towards it.
pub fn rise(g: &Ground, f: &Flow, pitch: f64) -> f32 {
    if g.sunk() || f.area <= 0. {
        return 0.;
    }
    let load = f.load / f.area * 1e3;
    let mut h = pitch as f32;
    let floor = g.valley(f.area, f.z).max(g.trough(f.area, f.z));
    let mut river = (1. - h * h / f.area).max(0.);
    let mut bank = BESIDE * (1. - 2. * floor / h).max(0.).powi(2);
    let mut steep = g.slope(h * h, load).cut;
    let mut sum = 0.;
    while h > 20. {
        let s = g.slope(0.25 * h * h, load).cut;
        sum += h * (river * bank * s + (1. - river) * (CLOSER * s - steep));
        (h, steep, river, bank) = (0.5 * h, s, SHARE, BESIDE);
    }
    if sum < 0. {
        sum
    } else {
        g.climb(
            f.z,
            Slope {
                cut: 1.,
                ..Slope::default()
            },
            sum,
        ) - f.z
    }
}
/// Mean distance of finer cells from the river of their coarse cell, and the
/// length of a hillside link in the finer level. Both in coarse cells, and
/// measured on tiles.
const BESIDE: f32 = 0.31;
const CLOSER: f32 = 0.67;
/// Share of cells that a river passes through rather than starts in.
const SHARE: f32 = 0.4;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn powers_are_close_enough() {
        for k in -40..60 {
            let x = 1.7f32.powi(k);
            assert!((small_power(x) / x.powf(-0.45) - 1.).abs() < 1e-3, "{x}");
            assert!((power(x) / x.powf(0.45) - 1.).abs() < 1e-3, "{x}");
        }
    }
    #[test]
    fn the_cosine_is_close_enough() {
        for k in -300..300 {
            let t = k as f64 * 0.013;
            assert!(
                (cosine(t) - (std::f64::consts::TAU * t).cos()).abs() < 1e-6,
                "{t}"
            );
        }
    }
    #[test]
    fn steepness_follows_measured_rivers() {
        // Marder and Gallen 2023: 90 m^0.9 at 0.1 mm per year, 257 at 1.
        for (e, ks) in [(0.01f32, 32f32), (0.1, 90.), (1., 257.)] {
            let g = Ground {
                top: 9e3,
                lift: e,
                rock: 1.,
                ..Ground::default()
            };
            let a = 1e9f32;
            let got = g.slope(a, e).cut * a.powf(0.45);
            assert!((got / ks - 1.).abs() < 0.12, "{e}: {got}");
        }
    }
}
