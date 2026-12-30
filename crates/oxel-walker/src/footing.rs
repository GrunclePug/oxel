//! What a sole finds under it: how high the ground stays under its load, how
//! well it holds, and which way it faces.
use oxel_ground::{Ground, Underside};
use oxel_systems::math::*;
use std::sync::LazyLock;

/// Boot of size 43: length and width of the sole.
pub const SOLE: [f64; 2] = [0.295, 0.110];
/// One half of the sole, m². It bears all of the weight while somebody walks:
/// first the heel and then the ball. Richmond et al. 2019 count with 52 kPa
/// under a soldier.
pub const AREA: f64 = 0.5 * SOLE[0] * SOLE[1];
/// From the middle of the sole to the middle of each half, m.
pub const HALVES: f64 = 0.25 * SOLE[0];

/// The lower side of the heel or the toes of a boot, seen from the middle of
/// that half.
pub fn sole(left: bool, toes: bool) -> &'static Underside {
    static SOLES: LazyLock<[Underside; 4]> =
        LazyLock::new(|| [0, 1, 2, 3].map(|i| half(i & 1 == 1, i & 2 == 2)));
    &SOLES[usize::from(left) + 2 * usize::from(toes)]
}
/// Outline of the boots of `assets/person.glb` (from `assets/build/sole.py`): metres in
/// front of the middle of the sole, half the width there, how far its middle lies outwards,
/// and how high it is over the ground. A work boot sits flat on both its 25–35 mm heel block
/// and its forefoot lugs (0 mm at ground contact), with a 14–15 mm recessed arch between them.
const BOOT: [[f64; 4]; 17] = [
    [-0.147, 0.007, -0.011, 0.003],
    [-0.143, 0.015, -0.010, 0.001],
    [-0.136, 0.023, -0.009, 0.000],
    [-0.126, 0.029, -0.009, 0.000],
    [-0.097, 0.040, -0.008, 0.000],
    [-0.075, 0.042, -0.006, 0.000],
    [-0.068, 0.044, -0.007, 0.015],
    [-0.029, 0.046, -0.004, 0.014],
    [-0.013, 0.049, -0.003, 0.003],
    [0.005, 0.051, -0.002, 0.000],
    [0.039, 0.054, -0.002, 0.000],
    [0.063, 0.054, -0.003, 0.000],
    [0.087, 0.050, -0.004, 0.001],
    [0.106, 0.045, -0.005, 0.005],
    [0.126, 0.034, -0.006, 0.012],
    [0.141, 0.021, -0.009, 0.017],
    [0.147, 0.005, -0.007, 0.020],
];
fn half(left: bool, toes: bool) -> Underside {
    const ENDS: [f64; 3] = [BOOT[0][0], -0.02, BOOT[BOOT.len() - 1][0]];
    // A print has soft edges. The halves lap over each other, or ground would stay
    // between them.
    const LAP: f64 = 0.006;
    let from = if toes { HALVES } else { -HALVES };
    let [back, front] = if toes {
        [ENDS[1] - LAP, ENDS[2]]
    } else {
        [ENDS[0], ENDS[1] + LAP]
    };
    let shape = move |ahead: f64, aside: f64| {
        let z = ahead + from;
        let k = BOOT
            .iter()
            .position(|b| b[0] > z)
            .unwrap_or(BOOT.len() - 1)
            .max(1);
        let (a, b) = (BOOT[k - 1], BOOT[k]);
        let t = (z - a[0]) / (b[0] - a[0]);
        let [wide, out, rise] = [1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t);
        let x = if left { aside } else { -aside } - out;
        if !(back..=front).contains(&z) || x.abs() > wide {
            return None;
        }
        // Rows of four 4 mm lugs across heel and forefoot, separated by 5 mm grooves.
        let row = (z - if toes { -0.001 } else { -0.097 }) / 0.025;
        let line = 2. * x / wide;
        let groove = [
            0.025 * (row - row.round()).abs(),
            0.5 * wide * (line - line.round().clamp(-1., 1.)).abs(),
        ];
        let open = groove[0].min(groove[1]) < 0.0025 && rise < 0.009;
        Some([rise, if open { 0.004 } else { 0. }])
    };
    Underside::new([[back - from, front - from], [-0.07, 0.07]], shape)
}

/// The ground under one sole. It yields until it bears the load.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Bed {
    /// Elevation of the surface.
    pub top: f64,
    pub normal: Vec3,
    /// How deep the sole goes under `weight`, and the power of the load it goes
    /// with. Firm ground has a depth of 0.
    pub deep: f64,
    power: f64,
    /// The same for less than `weight`. In between that power and proportion,
    /// where the work agrees with what walking in snow costs (Pandolf et al.
    /// 1976).
    soft: f64,
    weight: f64,
}

/// Ground that gives way by less than this counts as firm, m.
const FIRM: f64 = 0.003;

impl Bed {
    /// Look at a place, for somebody whose weight is `weight` newtons.
    pub fn under(ground: &dyn Ground, x: f64, z: f64, weight: f64) -> Self {
        let s = ground.sample(x, z);
        // On an edge a stiff sole stands on its flatter half.
        let half = 0.4 * SOLE[0];
        let slope = |a: f64, b: f64| {
            let front = (ground.height(x + a, z + b) - s.height) / half;
            let back = (s.height - ground.height(x - a, z - b)) / half;
            if front * back <= 0. {
                0.
            } else if front.abs() < back.abs() {
                front
            } else {
                back
            }
        };
        let normal = unit_or([-slope(half, 0.), 1., -slope(0., half)], Y);
        let sink = |load: f64| {
            let pressure = load / AREA;
            if s.snow_depth > 0.004 {
                (s.height - ground.loaded(x, z, pressure, SOLE[1])).clamp(0., s.snow_depth)
            } else if s.soil_depth > 0. {
                let whole = ground
                    .strength(x, z, pressure, SOLE[1])
                    .map_or(0., |k| k.sinkage);
                // The surface already lies lower where somebody stood before.
                (whole - ground.rut(x, z)).clamp(0., s.soil_depth)
            } else {
                0.
            }
        };
        let deep = sink(weight);
        if deep < FIRM {
            return Self {
                top: s.height,
                normal,
                deep: 0.,
                power: 1.,
                soft: 1.,
                weight,
            };
        }
        let more = sink(2.2 * weight).max(deep);
        let power = ((more / deep).ln() / 2.2_f64.ln()).clamp(0.15, 2.);
        let soft = 0.5 * (1. + power.min(1.));
        Self {
            top: s.height,
            normal,
            deep,
            power,
            soft,
            weight,
        }
    }
    pub fn deck(top: f64, normal: Vec3) -> Self {
        Self {
            top,
            normal,
            power: 1.,
            soft: 1.,
            weight: 1.,
            deep: 0.,
        }
    }
    /// Depth at which the ground bears a load.
    pub fn depth(&self, load: f64) -> f64 {
        let part = load.max(0.) / self.weight;
        self.deep * part.powf(if part > 1. { self.power } else { self.soft })
    }
    /// Load that the ground bears at a depth.
    pub fn bears(&self, depth: f64) -> f64 {
        if self.deep <= 0. {
            return f64::INFINITY;
        }
        let part = depth.max(0.) / self.deep;
        self.weight * part.powf(1. / if part > 1. { self.power } else { self.soft })
    }
    /// Elevation of the sole of somebody who stands here on one leg.
    pub fn floor(&self) -> f64 {
        self.top - self.deep
    }
}

/// Largest force along the ground in N that a sole holds with, `load` being the
/// force across it.
pub fn grip(ground: &dyn Ground, x: f64, z: f64, load: f64, sink: f64) -> f64 {
    if load <= 0. {
        return 0.;
    }
    let pressure = load / AREA;
    let surface = match ground.strength(x, z, pressure, SOLE[1]) {
        Some(s) => s.shear_pa * AREA,
        None => {
            let s = ground.sample(x, z);
            load * if s.snow_depth > 0.004 {
                // Boots on packed snow hold with 0.3, on ice with 0.1.
                let ice = ((s.snow_density - 550.) / 300.).clamp(0., 1.);
                0.32 - 0.22 * ice
            } else if s.moisture > 0.3 || s.water_depth > 0. {
                0.6
            } else {
                0.8
            }
        }
    };
    // The sole also leans against the wall of its own hole. That wall yields at
    // the pressure under the sole at its foot, and at nothing at its top.
    surface + 0.5 * load * (sink / SOLE[0]).min(1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A print has edges as soft as its texels are wide. Where both halves only met, a
    /// thin ridge of ground stood between them.
    #[test]
    fn heel_and_toes_leave_nothing_between_them() {
        for left in [false, true] {
            for ahead in (-60..=20).map(|k| 0.001 * f64::from(k)) {
                let deepest = [(false, -HALVES), (true, HALVES)]
                    .map(|(toes, from)| {
                        sole(left, toes).at(ahead - from, 0.).map_or(1., |u| u.away)
                    })
                    .into_iter()
                    .fold(1., f32::min);
                assert!(
                    deepest < -0.0055,
                    "{ahead} m ahead of the middle lies {deepest} m from the edge"
                );
            }
        }
    }
}
