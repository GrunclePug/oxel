//! Wind near the ground. Dust, spray and snow ask one function for the air at
//! their place, and nobody else knows the law behind it.
use oxel_systems::{CELL, Location, keep};
use std::f64::consts::TAU;

/// The wind of a whole map: a mean at 10 m above open ground, what the ground
/// does to it below, and its gusts. A weather system may change it every tick.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Wind {
    /// Mean speed 10 m above the ground in m/s. 3 is a usual day on land, 6 a
    /// fresh one, 10 moves sand and snow, 17 is a gale.
    pub speed: f64,
    /// Where it blows to, in radians from +Z towards +X.
    pub towards: f64,
    /// Roughness of the surroundings in m: 0.001 for flat sand or snow, 0.005
    /// for bare dirt, 0.01 for gravel and short grass, 0.1 for boulders.
    pub roughness: f64,
}

impl Default for Wind {
    fn default() -> Self {
        Self {
            speed: 0.,
            towards: 0.,
            roughness: 0.005,
        }
    }
}

/// Waves that drift with the air and carry most of its swing: crests per km
/// towards +X and +Z, and phase in radians. They are 1800 to 58 m long, each
/// 1.63 times shorter than the one before, and lie 22.5 degrees apart, so that a
/// wind from anywhere meets most of them.
pub const GUSTS: [[f64; 3]; 8] = [
    [0.547, 0.096, 0.],
    [0.158, -0.894, 2.1],
    [1.214, -0.850, 4.4],
    [-1.389, -1.984, 1.3],
    [3.862, -0.856, 5.2],
    [-1.399, -6.308, 3.4],
    [5.671, -8.902, 0.7],
    [-14.541, -9.264, 2.8],
];
/// Height of each wave in standard deviations of the wind.
const GUST: f64 = 0.4447;
/// The law holds up to here, and what is higher moves like this, m.
const TOP_M: f64 = 100.;
/// No faster and no rougher than this. The logarithm of height was found in
/// tropical cyclones too (Powell and others 2003), and 50 m/s is a strong one.
/// Among obstacles that make land rougher than 0.5 m, there is no such law at
/// the height of a trail. Smooth ice has 0.01 mm.
const FASTEST: f64 = 50.;
const ROUGH: [f64; 2] = [1e-5, 0.5];

/// The wind over one place at one time. Good for some metres around it, as
/// the shortest gust is 58 m long.
#[derive(Clone, Copy, Debug, Default)]
pub struct Breeze {
    /// Mean per unit of the logarithm of height, and the swing at 2 m.
    mean: [f64; 2],
    swing: [f64; 2],
    per_rough: f64,
    /// Logarithm of height at 2 m.
    low: f64,
}

/// The wind of a world at this moment. Its gusts are fixed in the air, and the
/// air has come `drift` from where it was, so a change of the wind changes how
/// they move on and not where they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Flow {
    wind: Wind,
    drift: Location,
    /// What the wind turns into, evenly, in so many seconds.
    next: Wind,
    left: f64,
}

keep!(Wind {
    speed,
    towards,
    roughness
});
keep!(Flow {
    wind,
    drift,
    next,
    left
});

impl Wind {
    /// The mean at a height over open ground, over that at 10 m.
    pub fn share(&self, above: f64) -> f64 {
        (above / self.roughness).ln_1p() / (10. / self.roughness).ln_1p()
    }
    /// Velocity in m/s without gusts, `above` metres over the ground.
    pub fn mean(&self, above: f64) -> [f64; 3] {
        let [x, z] = self.way().map(|k| k * self.share(above) * self.speed);
        [x, 0., z]
    }
    /// Friction speed in m/s, the scale of all its turbulence.
    pub fn friction(&self) -> f64 {
        0.4 * self.speed / (10. / self.roughness).ln_1p()
    }
    fn way(&self) -> [f64; 2] {
        self.towards.sin_cos().into()
    }
    /// Refuses what is no wind and caps what the law does not hold for.
    fn checked(self) -> Self {
        let Wind {
            speed,
            towards,
            roughness,
        } = self;
        assert!(speed >= 0. && speed.is_finite(), "a wind of {speed} m/s");
        assert!(towards.is_finite(), "a wind towards {towards} radians");
        assert!(
            roughness > 0. && roughness.is_finite(),
            "a wind over land with a roughness of {roughness} m"
        );
        Wind {
            speed: speed.min(FASTEST),
            towards,
            roughness: roughness.clamp(ROUGH[0], ROUGH[1]),
        }
    }
    /// Part of the way to another wind, straight from one arrow to the other.
    fn part(&self, to: &Self, share: f64) -> Self {
        let (a, b) = (self.way(), to.way());
        let [x, z] = [0, 1].map(|k| (1. - share) * self.speed * a[k] + share * to.speed * b[k]);
        let speed = x.hypot(z);
        Self {
            speed,
            towards: if speed > 0. { x.atan2(z) } else { to.towards },
            roughness: self.roughness * (to.roughness / self.roughness).powf(share),
        }
    }
}

impl Flow {
    pub fn wind(&self) -> Wind {
        self.wind
    }
    /// How far the air 10 m above the ground has come since the beginning, m along X
    /// and Z.
    pub fn way(&self) -> [f64; 2] {
        let [x, _, z] = self.drift.relative_to(Location::default());
        [x, z]
    }
    /// Normalized along-wind gust fluctuation (~N(0, 1)) at `place`, using the same
    /// drifting wave bank that moves trees, dust, and spray.
    pub fn gust_along(&self, place: impl Into<Location>) -> f64 {
        let place = place.into();
        let mut along = 0.;
        for [to_x, to_z, phase] in GUSTS {
            let per_m = [to_x * 1e-3, to_z * 1e-3];
            let crests = turns(place, per_m) - turns(self.drift, per_m);
            along += GUST * (TAU * crests.fract() + phase).sin();
        }
        along
    }
    /// Exact wrapped phases (rad) of the 8 gust waves at `anchor`, so shaders evaluate
    /// the identical gust field without far-from-origin precision loss.
    pub fn gust_phases(&self, anchor: Location) -> [f32; 8] {
        std::array::from_fn(|i| {
            let [to_x, to_z, phase] = GUSTS[i];
            let per_m = [to_x * 1e-3, to_z * 1e-3];
            let crests = turns(anchor, per_m) - turns(self.drift, per_m);
            (TAU * crests.fract() + phase).rem_euclid(TAU) as f32
        })
    }
    /// Copy of this flow rewound by `lag_s` seconds along the current mean wind so
    /// interpolated rendering evaluates gusts at the exact same timestamp as waves.
    pub fn rewound(&self, lag_s: f64) -> Self {
        let mut out = *self;
        if lag_s > 0. && out.wind.speed > 0. {
            let [x, z] = out.wind.way();
            let d = out.wind.speed * lag_s;
            out.drift = out.drift.translated([-x * d, 0., -z * d]);
        }
        out
    }
    /// A new wind from now on. Refuses what is none and caps what the law does
    /// not hold for.
    pub fn set(&mut self, wind: Wind) {
        self.wind = wind.checked();
        self.left = 0.;
    }
    /// The wind becomes another one little by little, over so many seconds.
    pub fn turn(&mut self, wind: Wind, seconds: f64) {
        (self.next, self.left) = (wind.checked(), seconds);
        if seconds <= 0. {
            self.wind = self.next;
        }
    }
    /// Time goes on. One long step ends where many short ones do.
    pub fn pass(&mut self, dt: f64) {
        let turning = dt.min(self.left);
        if turning > 0. {
            let then = self.wind.part(&self.next, turning / self.left);
            self.carry([self.wind, then], turning);
            self.left -= turning;
            self.wind = if self.left > 0. { then } else { self.next };
        }
        self.carry([self.wind; 2], dt - turning);
    }
    fn carry(&mut self, ends: [Wind; 2], dt: f64) {
        let [a, b] = ends.map(|w| w.way().map(|k| k * w.speed));
        let [x, z] = [0, 1].map(|k| 0.5 * (a[k] + b[k]) * dt);
        self.drift = self.drift.translated([x, 0., z]);
    }
    /// Velocity in m/s, `above` metres over the soil, snow or water there.
    pub fn at(&self, place: impl Into<Location>, above: f64) -> [f64; 3] {
        self.over(place).at(above)
    }
    pub fn over(&self, place: impl Into<Location>) -> Breeze {
        let (wind, place) = (self.wind, place.into());
        let [x, z] = wind.way();
        let [mut along, mut across] = [0.; 2];
        for [to_x, to_z, phase] in GUSTS {
            let per_m = [to_x * 1e-3, to_z * 1e-3];
            let crests = turns(place, per_m) - turns(self.drift, per_m);
            let (a, b) = (TAU * crests.fract() + phase).sin_cos();
            along += GUST * a;
            // The same wave across the wind runs 1.7 radians ahead.
            across += GUST * (a * 1.7_f64.cos() + b * 1.7_f64.sin());
        }
        let u = wind.friction();
        let (along, across) = (2.4 * u * along, 1.9 * u * across);
        let mean = wind.speed / (10. / wind.roughness).ln_1p();
        Breeze {
            mean: [x * mean, z * mean],
            swing: [x * along + z * across, z * along - x * across],
            per_rough: 1. / wind.roughness,
            low: (2. / wind.roughness).ln_1p(),
        }
    }
}

/// How many waves with `per_m` crests per metre lie between the origin and a
/// place, modulo one. Cells are counted in fixed point, so that a place 2^100
/// cells away sees the same wave as its neighbour.
fn turns(place: Location, per_m: [f64; 2]) -> f64 {
    const ONE: f64 = (1_u128 << 64) as f64;
    let part = |cell: i128, k: f64| {
        let step = (CELL * k).rem_euclid(1.) * ONE;
        (cell as u64).wrapping_mul(step as u64)
    };
    let whole = part(place.cell[0], per_m[0]).wrapping_add(part(place.cell[1], per_m[1]));
    whole as f64 / ONE + place.local[0] * per_m[0] + place.local[2] * per_m[1]
}

impl Breeze {
    pub fn at(&self, above: f64) -> [f64; 3] {
        let height = (above.clamp(0., TOP_M) * self.per_rough).ln_1p();
        let share = (height / self.low).min(1.);
        let [x, z] = [0, 1].map(|k| self.mean[k] * height + self.swing[k] * share);
        [x, 0., z]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Location = Location {
        chart: 0,
        cell: [0; 2],
        local: [0.; 3],
    };
    fn far(cell: i128) -> Location {
        Location {
            cell: [cell, -3 * cell],
            ..HERE
        }
    }
    const FRESH: Wind = Wind {
        speed: 5.,
        towards: 0.7,
        roughness: 0.0003,
    };

    fn air(wind: Wind) -> Flow {
        let mut air = Flow::default();
        air.set(wind);
        air
    }
    /// What a mast at the origin feels, along and across the wind, every 0.7 s.
    fn mast(mut air: Flow, above: f64, samples: usize) -> impl Iterator<Item = [f64; 2]> {
        let [x, z] = air.wind.way();
        (0..samples).map(move |_| {
            air.pass(0.7);
            let [u, _, w] = air.at(HERE, above);
            [u * x + w * z, u * z - w * x]
        })
    }

    #[test]
    fn it_grows_with_height_as_measured_and_is_zero_at_the_ground() {
        // Simiu et al. (2019): 4.2 m/s at 2 m under 5 m/s at 10 m over flat
        // open ground.
        let mean = |above| {
            mast(air(FRESH), above, 20_000)
                .map(|v| v[0] / 2e4)
                .sum::<f64>()
        };
        assert!((mean(10.) - 5.).abs() < 0.05, "{}", mean(10.));
        assert!((mean(2.) - 4.2).abs() < 0.13, "{}", mean(2.));
        assert_eq!(air(FRESH).at(HERE, 0.), [0.; 3]);
        assert_eq!(Flow::default().at(HERE, 5.), [0.; 3]);
    }

    #[test]
    fn gusts_swing_nearly_as_much_as_measured_whatever_the_direction() {
        // Simiu et al. (2019) have 2.4 friction speeds along the wind and 1.9
        // across, over all gusts. Ours lack those shorter than 58 m.
        for step in 0..16 {
            let wind = Wind {
                towards: 0.4 * f64::from(step),
                ..FRESH
            };
            for (axis, measured) in [(0, 2.4), (1, 1.9)] {
                let (mean, square) = mast(air(wind), 2., 40_000)
                    .map(|v| v[axis] / 200.)
                    .fold((0., 0.), |(a, b), v| (a + v / 200., b + v * v));
                let share = (square - mean * mean).sqrt() / wind.friction() / measured;
                assert!(
                    (0.86..0.9).contains(&share),
                    "{share} of the swing measured"
                );
            }
        }
    }

    #[test]
    fn neighbours_feel_the_same_gust_however_far_from_the_origin() {
        for cell in [0, 1 << 40, -(1 << 105)] {
            let at = far(cell);
            for seconds in [0., 3600. * 24.] {
                let mut air = air(FRESH);
                air.pass(seconds);
                let here = air.at(at, 2.);
                let there = air.at(at.translated([0.5, 0., -0.5]), 2.);
                let gap = here[0] - there[0] + here[2] - there[2];
                assert!(gap.abs() < 0.03, "{here:?} beside {there:?}");
            }
        }
    }

    #[test]
    fn a_change_of_the_wind_moves_no_gust() {
        // The phase of a gust used to be speed times time. After an hour, a
        // change of 0.01 m/s moved the air at 2 m by up to 1.8 m/s.
        for cell in [0, 1 << 40, -(1 << 105)] {
            let at = far(cell);
            let mut now = air(FRESH);
            now.pass(3600.);
            let before = now.at(at, 2.);
            for (speed, towards) in [(0.01, 0.), (0., 0.002)] {
                let mut next = now;
                next.set(Wind {
                    speed: FRESH.speed + speed,
                    towards: FRESH.towards + towards,
                    ..FRESH
                });
                let after = next.at(at, 2.);
                let jump = (after[0] - before[0]).hypot(after[2] - before[2]);
                assert!(jump < 0.02, "{jump} m/s at once, {cell} cells away");
            }
        }
    }

    #[test]
    fn a_wind_that_turns_does_so_the_same_in_one_step_or_in_many() {
        let to = Wind {
            speed: 9.,
            towards: -1.1,
            roughness: 0.01,
        };
        let turned = |steps: u32| {
            let mut air = air(FRESH);
            air.turn(to, 40.);
            (0..steps).for_each(|_| air.pass(60. / f64::from(steps)));
            air
        };
        let (one, many) = (turned(1), turned(3600));
        assert_eq!((one.wind, many.wind), (to, to));
        let gap = one.drift.relative_to(many.drift);
        assert!(gap[0].hypot(gap[2]) < 1e-9, "{gap:?}");
        // Half way it blows along the middle of the two arrows.
        let mut half = air(FRESH);
        half.turn(to, 40.);
        half.pass(20.);
        let [x, _, z] = half.wind.mean(10.);
        let ends = [FRESH, to].map(|w| w.mean(10.));
        assert!((x - 0.5 * (ends[0][0] + ends[1][0])).abs() < 1e-9);
        assert!((z - 0.5 * (ends[0][2] + ends[1][2])).abs() < 1e-9);
    }

    #[test]
    fn what_is_no_wind_is_refused_and_too_much_is_capped() {
        for bad in [f64::NAN, f64::INFINITY, -1.] {
            let speed = Wind {
                speed: bad,
                ..FRESH
            };
            let rough = Wind {
                roughness: bad,
                ..FRESH
            };
            for wind in [speed, rough] {
                assert!(std::panic::catch_unwind(|| air(wind)).is_err(), "{wind:?}");
            }
        }
        for towards in [f64::NAN, f64::NEG_INFINITY] {
            let wind = Wind { towards, ..FRESH };
            assert!(std::panic::catch_unwind(|| air(wind)).is_err(), "{wind:?}");
        }
        let storm = air(Wind {
            speed: 1e20,
            towards: 1e9,
            roughness: 1e9,
        });
        assert_eq!(
            (storm.wind.speed, storm.wind.roughness),
            (FASTEST, ROUGH[1])
        );
        let [x, _, z] = storm.at(HERE, 10.);
        assert!(x.hypot(z) < 1.7 * FASTEST, "{x} and {z} m/s");
    }
}
