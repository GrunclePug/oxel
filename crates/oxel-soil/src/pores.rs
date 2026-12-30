//! How water sits in the pores of the four minerals, how hard it pulls the
//! grains together and how fast it moves through them.
use super::{G, Layer, measured, weighted};
use std::sync::LazyLock;

pub const WATER_DENSITY: f64 = 1000.;

/// Van Genuchten's alpha in 1/m and n, and the share of the pores whose water no
/// longer hangs together. Loam and silty clay loam are the means of Carsel and
/// Parrish 1988, tables 2 and 3. Their sand, the mean of all American sands, pulls
/// half as hard as the moist sand of 0.1 to 0.4 mm that Richefeu, El Youssoufi
/// and Radjaï (2006) sheared: a cohesion of 600 Pa from 3 % of water by weight.
/// Its alpha is set to that. Gravel holds no water that matters.
const RETENTION: [Option<[f64; 3]>; 4] = [
    None,
    Some([6.4, 2.68, 0.10]),
    Some([3.6, 1.56, 0.18]),
    Some([1.0, 1.23, 0.21]),
];
oxel_systems::params! {
    /// Capillary suction and saturated hydraulic conductivity parameters (Rawls et al. 1983).
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct PoreParams {
        /// Capillary cracking suction cap for dry clay, Pa.
        pub hardest_pull_pa: f64 = 20e3, "max capillary suction" [2e3..=100e3, "Pa", 1e3];
        /// Film saturation below which water coats single grains without bridges.
        pub clings: f64 = 0.02, "unbridged moisture film" [0.002..=0.1, "", 0.005];
        /// Wetting-front suction head in sand (Rawls et al. 1983), m.
        pub sand_suction_m: f64 = 0.0495, "sand wetting suction" [0.01..=0.2, "m", 0.005];
        /// Wetting-front suction head in dirt/loam (Rawls et al. 1983), m.
        pub dirt_suction_m: f64 = 0.0889, "dirt wetting suction" [0.02..=0.4, "m", 0.005];
        /// Wetting-front suction head in mud/clay (Rawls et al. 1983), m.
        pub mud_suction_m: f64 = 0.3163, "mud wetting suction" [0.05..=1.0, "m", 0.01];
        /// Packing friction-angle gain from loose to dense (Freitag et al. 1970), deg.
        pub packing_deg: f64 = 2.5, "compaction friction gain" [0.0..=8.0, "°", 0.25];
    }
}

/// Conductivity of full pores in m/s, sand, loam and clay of Rawls, Brakensiek and Miller
/// 1983. Clean gravel is taken as 1 cm/s (Freeze and Cherry 1979, table 2.2).
const CONDUCTIVITY: [f64; 4] = [1e-2, 11.78 / 360_000., 0.34 / 360_000., 0.03 / 360_000.];

/// Water per second and area through full pores under its own weight, m/s. Fines
/// clog coarse grains, so shares count in the logarithm.
#[inline]
pub fn conductivity(fractions: [f64; 4]) -> f64 {
    static LOGS: std::sync::LazyLock<[f64; 4]> =
        std::sync::LazyLock::new(|| CONDUCTIVITY.map(f64::ln));
    match fractions.iter().position(|&f| f == 1.) {
        Some(pure) => CONDUCTIVITY[pure],
        None => weighted(fractions, *LOGS).exp(),
    }
}
/// How much the dry soil below a wetting front pulls, as a height of water in m.
#[inline]
pub fn front_suction(fractions: [f64; 4]) -> f64 {
    front_suction_with(fractions, &PoreParams::default())
}
/// Wetting-front suction head using caller-supplied pore parameters, m.
#[inline]
pub fn front_suction_with(fractions: [f64; 4], p: &PoreParams) -> f64 {
    weighted(
        fractions,
        [0., p.sand_suction_m, p.dirt_suction_m, p.mud_suction_m],
    )
}
/// Conductivity of partly filled pores over that of full ones (Brooks and Corey).
#[inline]
pub fn partly(fractions: [f64; 4], filled: f64) -> f64 {
    if filled >= 1. {
        return 1.;
    }
    filled.max(0.).powf(power(fractions))
}
/// To which power of the filled share of the pores the conductivity goes.
#[inline]
pub fn power(fractions: [f64; 4]) -> f64 {
    // Water leaves gravel almost at once, like the coarsest sand.
    let of = |r: Option<[f64; 3]>| 3. + 2. / (r.map_or(3.5, |[_, n, _]| n) - 1.);
    weighted(fractions, RETENTION.map(of))
}

/// How hard the water in the pores pulls the grains together, Pa. Suction times
/// the share of the pores it fills (Lu, Godt and Wu 2010, eq. 3). It is gone when
/// they are full, and when the last bridges between the grains have dried.
pub fn pull(fractions: [f64; 4], filled: f64) -> [f64; 4] {
    pull_with(fractions, filled, &PoreParams::default())
}

/// Capillary suction stress using caller-supplied pore parameters, Pa.
pub fn pull_with(fractions: [f64; 4], filled: f64, p: &PoreParams) -> [f64; 4] {
    let filled = filled.clamp(0., 1.);
    std::array::from_fn(|i| {
        let Some([alpha, n, residual]) = RETENTION[i] else {
            return 0.;
        };
        if fractions[i] <= 0. || filled <= p.clings || filled >= 1. {
            return 0.;
        }
        let head = (filled.powf(n / (1. - n)) - 1.).powf(1. / n) / alpha;
        let bridged = ((filled - p.clings) / (residual - p.clings)).clamp(0., 1.);
        (WATER_DENSITY * G * filled * head).min(p.hardest_pull_pa) * bridged
    })
}

/// Share of the pores that water fills where it has had time to rise `head`
/// metres from the ground water below.
pub fn rises(fractions: [f64; 4], head: f64) -> f64 {
    let share = |r: Option<[f64; 3]>| {
        r.map_or(0., |[alpha, n, _]| {
            (1. + (alpha * head.max(0.)).powf(n)).powf(1. / n - 1.)
        })
    };
    weighted(fractions, RETENTION.map(share))
}

/// Least friction of any soil, that of clay. More of it comes only with packing.
const SMOOTHEST: f64 = 0.40;

/// Friction between the grains of each mineral at its loosest, as slopes.
pub(super) const LOOSEST: [f64; 4] = [0.781285627, measured::DRY_SAND_TAN, 0.839099631, SMOOTHEST];

impl Layer {
    /// Share of a packed layer that is pores.
    pub fn porosity(&self) -> f64 {
        let h = self.depth();
        if h > 0. {
            (1. - self.mass_per_area() / (measured::QUARTZ_DENSITY * h)).max(0.)
        } else {
            0.
        }
    }
    /// Friction between its grains at the loosest, which is the least that it can have.
    pub fn least_friction(&self) -> f64 {
        weighted(self.fractions(), LOOSEST)
    }
    /// Friction between its grains, dry or wet, at the slope where they start to
    /// slide, 0 for what is not in it. Clay grains are smooth. Seen with the weight that its water carries,
    /// 0.40 becomes the 0.18 of the soaked clay in the plate tests.
    pub fn grain_friction(&self) -> [f64; 4] {
        self.grain_friction_with(&PoreParams::default())
    }
    /// Grain friction using caller-supplied pore parameters.
    pub fn grain_friction_with(&self, p: &PoreParams) -> [f64; 4] {
        static ANGLES: LazyLock<[f64; 4]> = LazyLock::new(|| LOOSEST.map(f64::atan));
        self.rubs(&ANGLES, p)
    }
    /// The same for sand that slides already.
    pub fn sliding_friction(&self) -> [f64; 4] {
        self.sliding_friction_with(&PoreParams::default())
    }
    /// Sliding grain friction using caller-supplied pore parameters.
    pub fn sliding_friction_with(&self, p: &PoreParams) -> [f64; 4] {
        static ANGLES: LazyLock<[f64; 4]> = LazyLock::new(|| {
            let [gravel, _, dirt, mud] = LOOSEST;
            [gravel, super::FLOWING_SAND, dirt, mud].map(f64::atan)
        });
        self.rubs(&ANGLES, p)
    }
    fn rubs(&self, angles: &[f64; 4], p: &PoreParams) -> [f64; 4] {
        // Yuma sand has 34.5° at its loosest and 37° at its densest (Freitag,
        // Green and Melzer 1970, fig. 26). The other soils follow it.
        let packed = (p.packing_deg * self.compaction.clamp(0., 1.)).to_radians();
        // What it has none of counts for nothing.
        std::array::from_fn(|i| {
            if self.soil[i] > 0. {
                (angles[i] + packed).tan()
            } else {
                0.
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAND: [f64; 4] = [0., 1., 0., 0.];

    #[test]
    fn moist_sand_sticks_as_much_as_measured_over_a_wide_range() {
        let cohesion = |wet: f64| pull(SAND, wet)[1] * measured::DRY_SAND_TAN;
        for wet in [0.2, 0.35, 0.5, 0.7] {
            assert!(
                (480. ..720.).contains(&cohesion(wet)),
                "{} Pa at {wet}",
                cohesion(wet)
            );
        }
        assert_eq!((cohesion(0.), cohesion(1.)), (0., 0.));
        assert!(
            cohesion(0.02) == 0. && (50. ..150.).contains(&cohesion(0.04)),
            "{} Pa",
            cohesion(0.04)
        );
    }
    #[test]
    fn water_rises_until_the_pull_carries_it() {
        for (i, high) in [(1, 0.2), (2, 0.5), (3, 1.2)] {
            let soil = std::array::from_fn(|k| f64::from(k == i));
            let filled = rises(soil, high);
            let carries = pull(soil, filled)[i] / filled;
            assert!((carries / (WATER_DENSITY * G * high) - 1.).abs() < 1e-9);
        }
        assert_eq!(rises(SAND, 0.), 1.);
    }
    #[test]
    fn fines_let_less_water_through() {
        assert!((conductivity(SAND) * 360_000. - 11.78).abs() < 1e-9);
        // 40 % gravel in loamy sand let 1 mm/s through (Iverson, Reid and LaHusen 1997).
        let flume = conductivity([0.4, 0.6, 0., 0.]);
        assert!((1e-4..1e-2).contains(&flume), "{flume} m/s");
        assert!(partly(SAND, 0.5) < 0.1 && partly([0., 0., 1., 0.], 0.5) < partly(SAND, 0.5));
    }
}
