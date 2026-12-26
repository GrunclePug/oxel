//! Effective RGB atmosphere in the clear optical profiles.
use glam::DVec3;
use std::f64::consts::PI;

pub(crate) const SCALE: f64 = 32768.;
const SUN: DVec3 = DVec3::new(146070.50066, 130006.33744, 125540.07240);
const MOLECULAR: DVec3 = DVec3::new(0.025622169, 0.062343411, 0.177148084);
const ABSORPTION: DVec3 = DVec3::new(0.015288539, 0.009508808, 0.);
const MULTIPLE: DVec3 = DVec3::new(0.236619976, 0.320185077, 0.458007077);

/// Sunlight above the air, in the units of the picture.
pub(crate) fn above() -> DVec3 {
    SUN / SCALE
}

#[derive(Clone, Copy)]
pub struct Column {
    pub sine: f64,
    aerosol: DVec3,
    tau: DVec3,
    transmission: DVec3,
    incident: DVec3,
}

impl Column {
    pub fn new(sine: f64, thin: bool) -> Self {
        // Effective RGB optical depths. Each profile uses the same angular
        // law. The thinner profile has lower fitted aerosol optical depth.
        let aerosol = if thin {
            DVec3::new(0.02119677, 0.02969991, 0.04153429)
        } else {
            DVec3::new(0.05952533, 0.08340408, 0.11663771)
        };
        let tau = MOLECULAR + aerosol + ABSORPTION;
        let transmission = (-tau / sine).exp();
        let incident = SUN * ((if thin { 1.006996313 } else { 1. }) / SCALE);
        Self {
            sine,
            aerosol,
            tau,
            transmission,
            incident,
        }
    }
    pub fn beam(self) -> DVec3 {
        self.incident * self.transmission
    }

    pub fn sky(self, up: f64, cos_angle: f64) -> DVec3 {
        // Analytic path integral through a vertically mixed column. The two
        // path lengths can be equal. Factor out transmission along the
        // shorter ray to avoid multiplying zero by infinity near sunrise.
        let eye = 1. / up.max(0.01);
        let solar = 1. / self.sine;
        let nearer = if eye < solar {
            (-self.tau * eye).exp()
        } else {
            self.transmission
        };
        let delta = self.tau * (eye - solar).abs();
        let path = delta.map(|d| {
            if d.abs() < 1e-8 {
                1. - d * 0.5
            } else {
                -(-d).exp_m1() / d
            }
        }) * eye
            * nearer;
        let hg = |g: f64| (1. - g * g) / (1. + g * g - 2. * g * cos_angle).powf(1.5);
        let fraction = 0.130449220;
        let suspended =
            self.aerosol * (fraction * hg(0.859154350) + (1. - fraction) * hg(0.547188658));
        let air = MOLECULAR * (0.75 * (1. + cos_angle * cos_angle));
        let bounced = (MOLECULAR + self.aerosol)
            * (MULTIPLE - (DVec3::ONE - self.transmission) * 0.123559051);
        self.incident * path * (air + suspended + bounced) / (4. * PI)
    }
    pub fn extinction(self) -> DVec3 {
        MOLECULAR / 8000. + self.aerosol / 1200.
    }
}

/// Sunlight at some metres over the sea, where the sun stands at this sine over
/// the plane there. The same law as `globe_sunlight` in `globe.wgsl`.
pub(crate) fn beam(radius: f64, height: f64, sine: f64) -> DVec3 {
    let slant = |thins: f64| {
        let x = (radius + height) / thins;
        let k = (PI * x / 2.).sqrt();
        if sine >= 0. {
            return k / ((k - 1.) * sine + 1.);
        }
        let s = (1. - sine * sine).max(1e-6).sqrt();
        2. * (PI * x * s / 2.).sqrt() * (x * sine * sine / (1. + s)).min(40.).exp()
            - k / ((k - 1.) * -sine + 1.)
    };
    let specks = Column::new(1., false).aerosol;
    let ozone = ((4e4 - height) / 3e4).clamp(0., 1.);
    // The ground is before a sun that is too low, and the planet's shade has a soft rim.
    let lowest = (radius + height) * (1. - sine * sine).max(0.).sqrt() - radius;
    let past = if sine < 0. {
        ((lowest + 3e3) / 3e3).clamp(0., 1.)
    } else {
        1.
    };
    let tau = MOLECULAR * ((-height / 8000.).exp() * slant(8000.))
        + specks * ((-height / 1200.).exp() * slant(1200.))
        + ABSORPTION * (ozone * slant(8000.));
    SUN / SCALE * (-tau).exp() * past
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_of_the_ball_is_that_of_the_flat_air_on_the_ground_and_whole_in_space() {
        // Low light comes through less air on a ball.
        for (sine, off) in [(0.2_f64, 0.13), (0.5, 0.02), (1., 0.001)] {
            let (flat, round) = (Column::new(sine, false).beam(), beam(6.38e6, 0., sine));
            assert!(
                (round / flat - DVec3::ONE).abs().max_element() < off,
                "{flat} and {round}"
            );
        }
        assert!(
            (beam(6.38e6, 2e5, -0.1) / (SUN / SCALE) - DVec3::ONE)
                .abs()
                .max_element()
                < 1e-3
        );
        for height in [2e5_f64, 4e5, 8e5, 4e8] {
            let edge = -(1. - (6.38e6 / (6.38e6 + height)).powi(2)).sqrt();
            assert!(
                beam(6.38e6, height, edge - 0.01).max_element() < 1e-6,
                "the sun shines through the planet from {height} m"
            );
            assert!(
                (beam(6.38e6, height, edge + 0.1) / (SUN / SCALE) - DVec3::ONE)
                    .abs()
                    .max_element()
                    < 1e-3
            );
        }
    }

    #[test]
    fn low_sun_and_equal_ray_lengths_have_a_finite_limit() {
        for thin in [false, true] {
            for sine in [1e-8, 1e-5, 0.01, 0.64, 1.] {
                let column = Column::new(sine, thin);
                let radiance = column.sky(1., 0.);
                assert!(
                    radiance.is_finite() && radiance.min_element() > 0.,
                    "sun={sine}: {radiance:?}"
                );
                if sine >= 0.01 {
                    let aligned = column.sky(sine, 1.);
                    for y in [sine.next_down(), sine.next_up().min(1.)] {
                        assert!(
                            (column.sky(y, 1.) / aligned - DVec3::ONE)
                                .abs()
                                .max_element()
                                < 1e-12
                        );
                    }
                }
            }
        }
    }
}
