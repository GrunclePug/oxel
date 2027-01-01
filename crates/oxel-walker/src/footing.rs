//! What a sole finds under it: how high the ground stays under its load, how
//! well it holds, and which way it faces.
use oxel_ground::Ground;
use oxel_systems::math::*;
pub use oxel_systems::person::boot::{AREA, HALVES, SOLE, sole};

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
        Self::fit(s.height, normal, weight, |load| {
            oxel_systems::person::boot::sink(ground, s, x, z, load / AREA, SOLE[1])
        })
    }
    /// The same under something else than a sole. `sink` tells how deep it goes
    /// under a load in newtons.
    pub(crate) fn fit(top: f64, normal: Vec3, weight: f64, sink: impl Fn(f64) -> f64) -> Self {
        let deep = sink(weight);
        if deep < FIRM {
            return Self {
                top,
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
            top,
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
