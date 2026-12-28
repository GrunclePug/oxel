//! What air does to a body at any speed: forces from patches of its skin, and
//! the heat it takes in.
use crate::air::Air;
use oxel_systems::math::{cross, dot};
use std::f64::consts::PI;

pub type V3 = [f64; 3];

/// A piece of skin: middle (m), outward normal, area (m2). The same patches
/// that feel water and ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub at: V3,
    pub normal: V3,
    pub area: f64,
}

/// Pressure where the flow stands still, over the dynamic pressure. Exact for
/// a gas of constant heat capacity: isentropic below Mach 1, Rayleigh above.
pub fn stopped(mach: f64, gamma: f64) -> f64 {
    let (m2, g) = (mach * mach, gamma);
    if mach < 1e-3 {
        return 1.;
    }
    let ratio = if mach < 1. {
        (1. + (g - 1.) / 2. * m2).powf(g / (g - 1.))
    } else {
        let shock = (g + 1.).powi(2) * m2 / (4. * g * m2 - 2. * (g - 1.));
        shock.powf(g / (g - 1.)) * (1. - g + 2. * g * m2) / (g + 1.)
    };
    (ratio - 1.) * 2. / (g * m2)
}

/// 0 in ordinary air, 1 in free flow. Knudsen number is the free path over the
/// width of the body. Half way at 0.3.
pub fn thin(knudsen: f64) -> f64 {
    let x = (0.5 + 0.35 * (knudsen / 0.3).log10()).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// How the air meets a body: the way it moves in, as the body sees it, of
/// length one, its Mach number, and [`thin`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meets {
    pub wind: V3,
    pub mach: f64,
    pub gamma: f64,
    pub thin: f64,
}

impl Meets {
    /// Pressure and shear on a patch over the dynamic pressure. `facing` is the
    /// cosine between the oncoming air and the patch, 1 when it stands square.
    fn skin(&self, stopped: f64, facing: f64) -> (f64, f64) {
        // Below the speed of sound air speeds up around the shoulders and pulls
        // there. From Mach 1.2 on only the angle counts (Newton, Lees).
        let s = ((self.mach - 0.6) / 0.6).clamp(0., 1.);
        let around = 0.96 * (1. - s * s * (3. - 2. * s));
        // Suction behind, never more than 0.6 of a vacuum. 0.32 fits the ball
        // at Mach 0.3.
        let vacuum = 1.2 / (self.gamma * self.mach * self.mach).max(1e-9);
        let behind = -(0.32f64).min(vacuum);
        if facing <= 0. {
            // The pull grows as the face turns away. It is all there at 12
            // degrees, about as Ackeret has it at Mach 1.5. A step at zero would
            // tear at the sides of a rocket that flies straight.
            let level = (-stopped * around).max(behind);
            return (
                (level + (behind - level) * (-facing / 0.2).min(1.)) * (1. - self.thin),
                0.,
            );
        }
        let f2 = facing * facing;
        let thick = (stopped * (f2 - around * (1. - f2))).max(behind);
        // Every molecule gives all it has and leaves slowly.
        let (free, drag) = (2. * f2, 2. * facing * (1. - f2).sqrt());
        (thick + (free - thick) * self.thin, drag * self.thin)
    }

    /// Force on one patch over the dynamic pressure, m2, for a body that spins
    /// or has to know what each part of it bears. `stopped` is the function of
    /// that name at this Mach number.
    pub fn push(&self, stopped: f64, p: &Patch) -> V3 {
        let facing = -dot(p.normal, self.wind);
        let (push, rub) = self.skin(stopped, facing);
        let along: V3 = std::array::from_fn(|i| self.wind[i] + facing * p.normal[i]);
        let length = dot(along, along).sqrt().max(1e-12);
        std::array::from_fn(|i| p.area * (-push * p.normal[i] + rub * along[i] / length))
    }

    /// Force and moment about `centre`, over the dynamic pressure (m2, m3).
    pub fn loads(&self, patches: &[Patch], centre: V3) -> (V3, V3) {
        let (mut force, mut moment) = ([0.; 3], [0.; 3]);
        let stopped = stopped(self.mach, self.gamma);
        for p in patches {
            let f = self.push(stopped, p);
            let m = cross(std::array::from_fn(|i| p.at[i] - centre[i]), f);
            for i in 0..3 {
                force[i] += f[i];
                moment[i] += m[i];
            }
        }
        (force, moment)
    }
}

/// Lift and drag of a thin wing at any angle and speed. The flow follows it up
/// to the stall and tears off beyond. `stall` in radians, `flat` is the drag at
/// zero lift. Supersonic lift is Ackeret's 4 a / sqrt(M2 - 1).
pub fn wing(angle: f64, mach: f64, stall: f64, flat: f64) -> (f64, f64) {
    let a = angle.sin().abs().asin();
    let torn = 1. / (1. + (-(a - stall - 0.03) / 0.015).exp());
    let slope = if mach < 0.85 {
        2. * PI / (1. - mach * mach).sqrt()
    } else if mach < 1.25 {
        2. * PI / 0.527
    } else {
        4. / (mach * mach - 1.).sqrt()
    };
    let held = slope * a.sin();
    // Hoerner's plate, with the 1.8 of a wing section standing square.
    let across = 1.8 * a.sin() / (0.56 + 0.44 * a.sin());
    let lift = held * a.cos() * (1. - torn) + across * a.cos() * torn;
    let drag = flat + 0.01 * held * held * (1. - torn) + across * a.sin() * torn;
    (lift * angle.sin().signum() * angle.cos().signum(), drag)
}

/// Heat into the nose of a cold body at high speed is k sqrt(rho/r) V3, W/m2
/// (Sutton and Graves 1971). This is k, from (share of the mass, their constant
/// in kg/(s m^1.5 atm^0.5)) of each gas.
pub fn nose_constant(shares: &[(f64, f64)]) -> f64 {
    let k = shares.iter().map(|(c, k)| c / (k * k)).sum::<f64>();
    k.powf(-0.5) / (2. * 101_325f64.sqrt())
}

/// Light of the hot air ahead of a nose, W/m2 (Tauber and Sutton 1991), in the
/// air of Earth only.
pub fn nose_light(rho: f64, speed: f64, radius: f64) -> f64 {
    const F: [(f64, f64); 9] = [
        (9., 1.5),
        (9.5, 9.7),
        (10., 35.),
        (10.5, 81.),
        (11., 151.),
        (12., 359.),
        (13., 660.),
        (14., 1065.),
        (16., 2040.),
    ];
    let v = speed / 1e3;
    let i = F.partition_point(|&(x, _)| x <= v).clamp(1, F.len() - 1);
    let ((a, fa), (b, fb)) = (F[i - 1], F[i]);
    let f = (fa + (fb - fa) * (v - a) / (b - a)).max(0.);
    let power = (1.072e6 * speed.powf(-1.88) * rho.powf(-0.325)).min(1.);
    1e4 * 4.736e4 * radius.powf(power) * rho.powf(1.22) * f
}

/// Heat between a body and air it moves through slowly, W/(m2 K). Whitaker's
/// law for a ball of width `d`, close enough for anything that is not long.
pub fn touch(a: &Air, speed: f64, d: f64) -> f64 {
    let re = a.density() * speed * d / a.viscosity;
    let stirred = (0.4 * re.sqrt() + 0.06 * re.powf(2. / 3.)) * 0.71f64.powf(0.4);
    (2. + stirred) * a.conducts() / d
}

/// Speed at which a ball of width `d` falls steadily, m/s. Drag of Clift and
/// Gauvin.
pub fn falling(a: &Air, gravity: f64, d: f64, density: f64) -> f64 {
    let mut v = 1.;
    for _ in 0..60 {
        let re = a.density() * v * d / a.viscosity;
        let drag = 24. / re * (1. + 0.15 * re.powf(0.687)) + 0.42 / (1. + 42_500. * re.powf(-1.16));
        v = 0.5 * (v + (4. / 3. * d * density / a.density() * gravity / drag).sqrt());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planet::STANDARD_GRAVITY;

    #[test]
    fn a_side_along_the_wind_feels_no_step_when_it_turns_a_hair() {
        for mach in [0.3, 0.8, 0.95, 1.1, 1.3, 3., 10.] {
            let meets = Meets {
                wind: [0., -1., 0.],
                mach,
                gamma: 1.4,
                thin: 0.,
            };
            let press = |facing: f64| meets.skin(stopped(mach, 1.4), facing).0;
            let step = press(1e-4) - press(-1e-4);
            assert!(step.abs() < 1e-3, "{step} at Mach {mach}");
        }
    }

    /// Large drops fall as the root of gravity, the finest in proportion to it (Stokes).
    #[test]
    fn drops_fall_slower_on_the_moon() {
        let share = 1.62 / STANDARD_GRAVITY;
        let slower = |d: f64| {
            let falls = |g: f64| falling(&Air::default(), g, d, 1000.);
            falls(1.62) / falls(STANDARD_GRAVITY)
        };
        let [mist, hail] = [1e-5, 2e-2].map(slower);
        assert!((mist / share - 1.).abs() < 0.02, "{mist}");
        assert!((hail / share.sqrt() - 1.).abs() < 0.05, "{hail}");
    }
}
