//! What the ground does to a small face of anything that moves through it.
//!
//! The stress on a face follows from what lies on it, from how it is tilted and
//! from the way it goes. Li, Zhang and Goldman (2013) measured it for plates at
//! every tilt and direction in five kinds of grains. Over the stress on a level
//! plate that goes straight down all five look the same, up to one number that
//! follows from the friction. [`Hold::push`] is a fit to those five maps. It
//! misses them by 6 % of their peak, and by as much for each map that the fit
//! has not seen.
//!
//! The stress on that level plate is the bearing capacity of a deep footing
//! (Brinch Hansen 1970), where cohesion counts like weight. So the same law holds
//! for dry sand, damp soil, clay and rock, with the cohesion, the friction and
//! the weight that [`Strata`](super::Strata) knows at that depth.
//!
//! Not in here: grains that were stirred before hold less, and a body much deeper
//! than ten times its width is held less from below.
use super::Soil;

type Vec3 = [f64; 3];
fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

oxel_systems::params! {
    /// Resistive-force and ploughing parameters for bodies moving through soil (Li et al. 2013).
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct PloughParams {
        /// Base downward-vs-upward face bearing ratio offset.
        pub turn_base: f64 = 0.2, "face tilt base" [0.0..=1.0, "", 0.05];
        /// Friction slope of downward-vs-upward face bearing ratio.
        pub turn_friction: f64 = 2.1, "face tilt friction" [0.5..=5.0, "", 0.1];
        /// Oblique intrusion normal-stress exponent.
        pub askew_base: f64 = 0.5, "oblique thrust power" [0.1..=1.0, "", 0.05];
        /// Reduction of oblique exponent for downward-moving faces.
        pub askew_sink: f64 = 0.3, "downward thrust relief" [0.0..=0.5, "", 0.05];
        /// Exponent blending lateral thrust into upward lifting (Swick 1984, Rahman 2000).
        pub lifts: f64 = 0.7, "upward lift blend" [0.2..=1.5, "", 0.05];
        /// Bearing loss factor for a face leaning over the ground while rising.
        pub rising: f64 = 0.45, "rising face relief" [0.0..=1.0, "", 0.05];
        /// Share of face speed driving upward soil heave along the face.
        pub heave: f64 = 0.7, "soil heave share" [0.0..=1.0, "", 0.05];
        /// Side-wedge cohesion multiplier per depth-to-width ratio (McKyes & Ali 1977).
        pub wedge: f64 = 0.55, "cohesive wedge factor" [0.1..=1.5, "", 0.05];
        /// Dynamic grain-inertia momentum factor (Agarwal et al. 2021).
        pub inertia: f64 = 1.1, "grain inertia factor" [0.2..=3.0, "", 0.1];
        /// Logarithmic rate-hardening slope of mud cohesion (Liu et al. 2023).
        pub hurry_rate: f64 = 0.2, "mud rate hardening" [0.0..=0.8, "", 0.02];
        /// Reference speed above which mud rate hardening applies, m/s.
        pub hurry_mps: f64 = 0.05, "mud rate reference" [0.005..=0.5, "m/s", 0.005];
        /// Suction drag share on retreating faces in soaked mud (Chen et al. 2024).
        pub suck: f64 = 0.7, "soaked mud suction" [0.0..=1.0, "", 0.05];
        /// Retreat-angle share over which a sliding face detaches from soil.
        pub parts: f64 = 0.1, "face separation band" [0.02..=0.4, "", 0.02];
    }
}

/// Of the capacity of a footing.
const LEVEL: f64 = 1.;

/// How much of a body is in the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// Of its lowest point, m.
    pub depth: f64,
    /// Its longest direction, level, of unit length.
    pub axis: [f64; 2],
    /// Along that and across it, m.
    pub sizes: [f64; 2],
}
/// A face that touches the ground, for the size of the whole.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    /// Its middle, m, the way it looks, and m².
    pub at: Vec3,
    pub out: Vec3,
    pub area: f64,
    /// Of its middle below the surface, m.
    pub depth: f64,
}
impl Reach {
    /// Of all faces together that move as one.
    pub fn of(faces: impl Iterator<Item = Touch> + Clone) -> Self {
        let (mut sum, mut mean) = (0., [0.; 2]);
        for f in faces.clone() {
            sum += f.area;
            mean = [mean[0] + f.area * f.at[0], mean[1] + f.area * f.at[2]];
        }
        let mean = mean.map(|v| v / sum);
        let (mut xx, mut zz, mut xz, mut depth) = (0., 0., 0., 0_f64);
        for f in faces.clone() {
            let (x, z) = (f.at[0] - mean[0], f.at[2] - mean[1]);
            (xx, zz, xz) = (
                xx + f.area * x * x,
                zz + f.area * z * z,
                xz + f.area * x * z,
            );
            depth = depth.max(f.depth + 0.5 * f.area.sqrt() * f.out[0].hypot(f.out[2]));
        }
        // The first main axis of all their places.
        let (s, c) = (0.5 * (2. * xz).atan2(xx - zz)).sin_cos();
        let mut span = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        for f in faces {
            for (span, d) in span.iter_mut().zip([[c, s], [-s, c]]) {
                let at = f.at[0] * d[0] + f.at[2] * d[1];
                let tilt = f.out[0] * d[0] + f.out[2] * d[1];
                let half = 0.5 * f.area.sqrt() * (1. - tilt * tilt).max(0.).sqrt();
                *span = [span[0].min(at - half), span[1].max(at + half)];
            }
        }
        Self {
            depth,
            axis: [c, s],
            sizes: span.map(|[a, b]| (b - a).max(1e-4)),
        }
    }
    /// How wide the body is for a face that looks along `out`, m.
    fn across(&self, out: Vec3) -> f64 {
        let size = out[0].hypot(out[2]);
        if size < 1e-6 {
            return self.sizes[0].min(self.sizes[1]);
        }
        let along = ((out[2] * self.axis[0] - out[0] * self.axis[1]) / size).abs();
        self.sizes[0] * along + self.sizes[1] * (1. - along * along).max(0.).sqrt()
    }
}

/// How a face holds on to the soil, over how the soil does to itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// Friction.
    pub rubs: f64,
    /// Adhesion over the cohesion.
    pub sticks: f64,
}
impl Grip {
    /// Of a surface with this share of the friction. Smooth steel has half of the
    /// friction and a quarter of the cohesion, rough steel 0.7 and half (Potyondy
    /// 1961, Géotechnique 11, 339, table 10).
    pub fn rough(rubs: f64) -> Self {
        Self {
            rubs,
            sticks: rubs * rubs,
        }
    }
}

/// Bearing capacity of the ground at a depth, over the weight on it.
#[derive(Clone, Copy, Debug)]
pub struct Bearing {
    soil: Soil,
    reach: Reach,
    /// Of a strip on the surface.
    base: f64,
    /// Growth with the depth over the width.
    deeper: f64,
}
impl Bearing {
    pub fn new(soil: Soil, reach: Reach) -> Self {
        let mu = soil.friction.max(0.02);
        let secant = (1. + mu * mu).sqrt();
        let base = (std::f64::consts::PI * mu).exp() * (secant + mu).powi(2);
        Self {
            soil: Soil {
                friction: mu,
                ..soil
            },
            reach,
            base,
            deeper: 2. * mu * (1. - mu / secant).powi(2),
        }
    }
    /// For a face that looks along `out`, with y up. `soaked` is the share of the
    /// ground that is mud with its pores full.
    pub fn hold(&self, out: Vec3, grip: Grip, soaked: f64) -> Hold {
        self.hold_with(out, grip, soaked, &PloughParams::default())
    }
    /// Face resistance using caller-supplied ploughing parameters.
    pub fn hold_with(&self, out: Vec3, grip: Grip, soaked: f64, p: &PloughParams) -> Hold {
        let Soil {
            cohesion,
            friction,
            stress,
            density,
        } = self.soil;
        let (stress, level) = (stress.max(0.), out[1] * out[1]);
        let deep = |t: f64| self.base * (1. + self.deeper * t.atan());
        let [short, long] = [
            self.reach.sizes[0].min(self.reach.sizes[1]),
            self.reach.sizes[0].max(self.reach.sizes[1]),
        ];
        let down = deep(self.reach.depth / short) * (1. + friction * short / long);
        // A tine that is narrow for its depth breaks a wide wedge out of soil that
        // sticks together (McKyes and Ali 1977: s/d of 0.6 to 1 in Swick 1984).
        // In loose grains the width hardly counts (Albert and others 1999). There
        // the root and its end are a fit to that rod and to the plate of Gravish
        // and others (2010).
        let narrow = self.reach.depth / self.reach.across(out);
        let wall = deep(narrow);
        let side = [
            wall * (1. + friction * narrow.min(3.).sqrt()),
            1. + (wall - 1.) * (1. + p.wedge * narrow.min(5.)),
        ];
        let turn = p.turn_base + p.turn_friction * friction;
        let up = out[1].max(0.);
        let tilt = LEVEL * (-turn * (1. + out[1].min(0.))).exp();
        let [weight, sticks] =
            side.map(|side| tilt * (side + (down - side) * if up > 0. { 0. } else { level } - 1.));
        // What looks up lifts the soil that lies on it, and drags its rim along
        // (Meyerhof and Adams 1968). Loose sand gave 1.0 of that friction and no more
        // beyond 5 widths of depth (Bouazza 1990, tables 4-3 to 4-6).
        let rim = 2. * (self.reach.depth / short).min(5.);
        let lifts = up.powf(p.lifts);
        let weight = weight.powf(1. - lifts) * (1. + rim * friction).powf(lifts);
        let sticks = (sticks / friction).powf(1. - lifts) * rim.powf(lifts);
        Hold {
            grains: weight * stress,
            sticks: sticks * cohesion,
            sucks: p.suck * soaked,
            rest: stress,
            rub: grip.rubs * friction,
            stick: grip.sticks * cohesion,
            density,
            hurry: p.hurry_rate,
        }
    }
}

/// How the ground holds one face at its depth and tilt, in Pa.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    /// Against a face that comes head on: from weight and friction, and from
    /// cohesion.
    grains: f64,
    sticks: f64,
    sucks: f64,
    /// On a face that only slides along.
    rest: f64,
    rub: f64,
    stick: f64,
    density: f64,
    hurry: f64,
}
impl Hold {
    /// Of snow that gives way at `crush` Pa. It gets denser under the face and does
    /// not flow around it, so neither the tilt nor the depth counts.
    pub fn snow(crush: f64, density: f64, rub: f64) -> Self {
        Self {
            sticks: crush,
            density,
            rub,
            ..Self::default()
        }
    }
    /// Pa against a face that comes head on and slowly.
    pub fn head(&self) -> f64 {
        self.grains + self.sticks
    }
    /// Pa on a face that looks along `out` and moves at `velocity` m/s against the
    /// ground, with y up. It never points along the velocity.
    pub fn push(&self, out: Vec3, velocity: Vec3) -> Vec3 {
        self.push_with(out, velocity, &PloughParams::default())
    }
    /// Stress on a moving face using caller-supplied ploughing parameters.
    pub fn push_with(&self, out: Vec3, velocity: Vec3, p: &PloughParams) -> Vec3 {
        let speed = dot(velocity, velocity).sqrt();
        if speed <= 0. {
            return [0.; 3];
        }
        let way = velocity.map(|v| v / speed);
        let into = dot(way, out);
        let hurry = if speed > p.hurry_mps {
            1. + self.hurry * (speed / p.hurry_mps).ln()
        } else {
            1.
        };
        let sticks = self.sticks * hurry;
        if into <= -p.parts {
            // On the way up the ground lets go of what comes out of it.
            let suck = self.sucks * sticks * into.abs().sqrt();
            return out.map(|n| n * suck);
        }
        // What still touches: all of it, or less on a side that leaves.
        let near = (1. + into / p.parts).min(1.);
        let press = if into > 0. {
            let [sinks, rises] = [-way[1], way[1]].map(|v| v.max(0.));
            let askew = into.powf(p.askew_base - p.askew_sink * sinks);
            (self.grains + sticks) * askew * (1. - p.rising * (1. - out[1]) * rises)
        } else {
            0.
        };
        let press = press.max(self.rest * near);
        let rub = self.rub * press + self.stick * hurry * near;
        let total = press + p.inertia * self.density * (speed * into.max(0.)).powi(2);
        // The ground slides past the face, and up along it where it is pushed.
        let heave = p.heave * into.max(0.);
        let slip: Vec3 = std::array::from_fn(|k| {
            way[k] - into * out[k] - heave * (f64::from(k == 1) - out[1] * out[k])
        });
        let push: Vec3 = std::array::from_fn(|k| -total * out[k] - rub * slip[k]);
        // Friction along a face that rises may help it on, but not more than the
        // pressure holds it back.
        let gain = dot(push, way).max(0.);
        std::array::from_fn(|k| push[k] - gain * way[k])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLASS: Soil = Soil {
        cohesion: 0.,
        friction: 0.45,
        stress: 1450. * 9.81 * 0.05,
        density: 1450.,
    };
    /// The plate of Li and others, 38 mm by 25 mm.
    const PLATE: Reach = Reach {
        depth: 0.05,
        axis: [0., 1.],
        sizes: [0.0381, 0.0254],
    };

    const STEEL: Grip = Grip {
        rubs: 0.5,
        sticks: 0.25,
    };

    #[test]
    fn a_level_plate_in_loose_glass_needs_what_was_measured() {
        // 0.24 N/cm³ (table S3), at 5 cm.
        let hold = Bearing::new(GLASS, PLATE).hold([0., -1., 0.], STEEL, 0.);
        let up = hold.push([0., -1., 0.], [0., -0.01, 0.])[1];
        assert!((up / 12_000. - 1.).abs() < 0.2, "{up} Pa");
    }
    #[test]
    fn no_face_ever_gains_energy() {
        let bearing = Bearing::new(
            Soil {
                cohesion: 3000.,
                friction: 0.7,
                stress: 2000.,
                density: 1700.,
            },
            PLATE,
        );
        let turn = |i: usize, n: usize| std::f64::consts::TAU * i as f64 / n as f64;
        for i in 0..24 {
            let (s, c) = turn(i, 24).sin_cos();
            for (out, soaked) in [([s, c, 0.], 0.), ([s * 0.8, c, s * 0.6], 1.)] {
                let hold = bearing.hold(out, Grip::rough(1.), soaked);
                for j in 0..24 * 12 {
                    let ((a, b), (e, f)) = (turn(j / 24, 12).sin_cos(), turn(j % 24, 24).sin_cos());
                    let way = [0.3 * a * e, 0.3 * b, 0.3 * a * f];
                    let push = hold.push(out, way);
                    assert!(dot(push, way) <= 1e-9, "{out:?} {way:?} {push:?}");
                }
            }
        }
    }
    #[test]
    fn a_blade_slides_and_cuts_with_little_and_ploughs_with_much() {
        let bearing = Bearing::new(GLASS, PLATE);
        let side = bearing.hold([1., 0., 0.], STEEL, 0.);
        let along = -side.push([1., 0., 0.], [0., 0., 0.01])[2];
        let ahead = -side.push([1., 0., 0.], [0.01, 0., 0.])[0];
        assert!(along > 0. && ahead > 15. * along, "{ahead} and {along} Pa");
        // Yawed by 45° it keeps 84 % of the push (Treers, Cao and Stuart 2021).
        let half = 0.01 * 0.5_f64.sqrt();
        let yawed = -side.push([1., 0., 0.], [half, 0., half])[0];
        assert!((yawed / ahead - 0.84).abs() < 0.05, "{}", yawed / ahead);
    }
}
