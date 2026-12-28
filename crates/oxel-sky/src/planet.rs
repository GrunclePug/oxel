//! What a planet is to its sky: pull, size, sunlight, days, years and gases.
use crate::air::{Grey, Heat, Upper};
use crate::gas::{self, Mix};
use std::f64::consts::TAU;

/// One g by definition, m/s2. Tables of falling rain and the like were measured under it.
pub const STANDARD_GRAVITY: f64 = 9.80665;

/// Where a planet stands: tilt and place on its orbit give the height of the sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    /// Sunlight at the mean distance, W/m2.
    pub sun: f64,
    /// Degrees between its axis and that of its orbit.
    pub tilt: f64,
    pub stretch: f64,
    /// Solar longitude of the point nearest to the sun, degrees from northern spring.
    pub near: f64,
    /// When it is there, s.
    pub near_at: f64,
    /// From noon to noon, s. Negative where the sun rises in the west.
    pub day: f64,
    /// s
    pub year: f64,
}

/// The sun as the ground sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sun {
    /// Sunlight across the beam above the air, W/m2.
    pub beam: f64,
    /// Where it stands: east, up and north, of length one.
    pub at: [f64; 3],
}

impl Orbit {
    /// Solar longitude at a time, degrees from northern spring. Second order in
    /// `stretch`: within 0.01 degrees for Earth and 0.1 for Mars.
    pub fn season(&self, time: f64) -> f64 {
        let m = TAU * ((time - self.near_at) / self.year).rem_euclid(1.);
        let e = self.stretch;
        self.near + (m + 2. * e * m.sin() + 1.25 * e * e * (2. * m).sin()).to_degrees()
    }
    /// Sunlight across the beam, W/m2, and sine and cosine of the latitude
    /// where the sun stands overhead.
    pub fn light(&self, season: f64) -> (f64, f64, f64) {
        let s = self.tilt.to_radians().sin() * season.to_radians().sin();
        let near = (1. + self.stretch * (season - self.near).to_radians().cos())
            / (1. - self.stretch * self.stretch);
        (self.sun * near * near, s, (1. - s * s).sqrt())
    }
    /// The sun over a latitude in degrees. `hour` runs from 0 to 1, 0.5 is noon.
    pub fn stands(&self, latitude: f64, season: f64, hour: f64) -> Sun {
        let (beam, s, c) = self.light(season);
        let (sl, cl) = latitude.to_radians().sin_cos();
        let (sh, ch) = (TAU * hour).sin_cos();
        Sun {
            beam,
            // Before noon the sun is in the east.
            at: [c * sh, sl * s - cl * c * ch, cl * s + sl * c * ch],
        }
    }
    /// The sun at a time. Time 0 is midnight at longitude 0. Clocks are off from
    /// the sun by up to a quarter of an hour on Earth, which is left out.
    pub fn sun(&self, latitude: f64, longitude: f64, time: f64) -> Sun {
        self.stands(latitude, self.season(time), self.hour(longitude, time))
    }
    /// Time of day, 0 to 1, 0.5 is noon.
    pub fn hour(&self, longitude: f64, time: f64) -> f64 {
        (time / self.day + longitude / 360.).rem_euclid(1.)
    }
    /// Twice the spin around the vertical of a latitude, 1/s.
    pub fn coriolis(&self, latitude: f64) -> f64 {
        2. * TAU * (1. / self.day + 1. / self.year) * latitude.to_radians().sin()
    }
}

/// Time 0 is the first of January.
pub const EARTH: Orbit = Orbit {
    sun: 1361.,
    tilt: 23.44,
    stretch: 0.0167,
    near: 283.,
    near_at: 3.5 * 86_400.,
    day: 86_400.,
    year: 365.24 * 86_400.,
};
/// Time 0 is the start of northern spring.
pub const MARS: Orbit = Orbit {
    sun: 589.,
    tilt: 25.19,
    stretch: 0.0934,
    near: 251.,
    near_at: 485.3 * 88_775.,
    day: 88_775.,
    year: 668.6 * 88_775.,
};

/// The air of a planet where nothing changes it: the mean that weather, day and
/// night move about.
#[derive(Clone, Debug)]
pub struct Cover {
    pub mix: Mix,
    /// Pressure at height 0, Pa.
    pub p: f64,
    pub heat: Heat,
    pub upper: Option<Upper>,
}

#[derive(Clone, Debug)]
pub struct Planet {
    /// At height 0, m/s2.
    pub gravity: f64,
    /// m
    pub radius: f64,
    pub orbit: Orbit,
    pub air: Option<Cover>,
}

impl Planet {
    /// The US standard atmosphere of 1976, and the sun's storms as the usual
    /// 1000 K far up.
    pub fn earth() -> Self {
        // Its heights are geopotential below 86 km.
        let risen = |h: f64| 6_356_766. * h / (6_356_766. - h);
        let mut n: Vec<_> = [
            (0., 288.15),
            (11e3, 216.65),
            (20e3, 216.65),
            (32e3, 228.65),
            (47e3, 270.65),
            (51e3, 270.65),
            (71e3, 214.65),
            (84_852., 186.946),
        ]
        .map(|(h, t)| (risen(h), t))
        .to_vec();
        n.push((91e3, 186.8673));
        n.extend((1..=19).map(|i| {
            let z = f64::from(i);
            let t = 263.1905 - 76.3232 * (1. - (z / 19.9429).powi(2)).sqrt();
            (91e3 + z * 1e3, t)
        }));
        n.push((120e3, 360.));
        Self {
            gravity: STANDARD_GRAVITY,
            radius: 6_356_766.,
            orbit: EARTH,
            air: Some(Cover {
                mix: Mix::earth(),
                p: 101_325.,
                heat: Heat::Nodes(n),
                upper: Some(Upper {
                    mixed_to: 86e3,
                    base: 120e3,
                    // Shares at 120 km. Hydrogen is set so that the molar mass
                    // at 1000 km fits.
                    mix: Mix::new(&[
                        (&gas::N2, 0.7295),
                        (&gas::O, 0.1816),
                        (&gas::O2, 0.08605),
                        (&gas::AR, 0.002674),
                        (&gas::HE, 7.61e-5),
                        (&gas::H, 6e-7),
                    ]),
                    t_far: 1000.,
                    slope: 0.012,
                }),
            }),
        }
    }
    /// Temperatures of Viking 1, smoothed by hand to eight points. `p` and `t`
    /// are those of the ground, 762 Pa and 237 K where it landed. The ground
    /// sets the lowest 5 km. Above, one profile serves everywhere.
    pub fn mars(p: f64, t: f64) -> Self {
        Self {
            gravity: 3.7255,
            radius: 3_389_500.,
            orbit: MARS,
            air: Some(Cover {
                mix: Mix::mars(),
                p,
                heat: Heat::Nodes(vec![
                    (0., t),
                    (5e3, 219. + 0.2 * (t - 237.)),
                    (15e3, 195.),
                    (25e3, 190.),
                    (45e3, 152.),
                    (60e3, 140.),
                    (72e3, 146.),
                    (100e3, 146.),
                    (125e3, 146.),
                ]),
                upper: Some(Upper {
                    mixed_to: 110e3,
                    base: 125e3,
                    mix: Mix::new(&[
                        (&gas::CO2, 0.93),
                        (&gas::N2, 0.03),
                        (&gas::AR, 0.015),
                        (&gas::O, 0.025),
                    ]),
                    t_far: 200.,
                    slope: 0.001,
                }),
            }),
        }
    }
    /// Its air is made from sunlight alone, with the split of Robinson and
    /// Catling 2012.
    pub fn venus() -> Self {
        Self::made(
            (8.8694, 6.052e6),
            Orbit {
                sun: 2601.,
                tilt: 2.64,
                stretch: 0.0068,
                near: 0.,
                near_at: 0.,
                day: -116.75 * 86_400.,
                year: 224.7 * 86_400.,
            },
            Mix::venus(),
            |mix| Grey::new(mix, 9.22e6, 731., [(0., 1.), (160., 0.)], 1., 1.),
        )
    }
    /// The seven points that a designer would give it, from Huygens.
    pub fn titan() -> Self {
        Self {
            gravity: 1.354,
            radius: 2.5747e6,
            orbit: Orbit {
                sun: 14.8,
                tilt: 26.7,
                stretch: 0.054,
                near: 278.,
                near_at: 0.,
                day: 15.95 * 86_400.,
                year: 10_759. * 86_400.,
            },
            air: Some(Cover {
                mix: Mix::titan(),
                p: 146_600.,
                heat: Heat::Nodes(vec![
                    (0., 93.5),
                    (42e3, 70.4),
                    (55e3, 72.),
                    (70e3, 117.),
                    (100e3, 146.),
                    (150e3, 165.),
                    (250e3, 187.),
                ]),
                upper: None,
            }),
        }
    }
    pub fn moon() -> Self {
        Self {
            gravity: 1.622,
            radius: 1_737_400.,
            orbit: Orbit {
                tilt: 1.54,
                day: 29.53 * 86_400.,
                ..EARTH
            },
            air: None,
        }
    }
    /// A planet nobody has measured. `grey` makes its air from its mix.
    pub fn made(
        (gravity, radius): (f64, f64),
        orbit: Orbit,
        mix: Mix,
        grey: impl FnOnce(&Mix) -> Grey,
    ) -> Self {
        let grey = grey(&mix);
        Self {
            gravity,
            radius,
            orbit,
            air: Some(Cover {
                mix,
                p: grey.p0,
                heat: Heat::Made(grey),
                upper: None,
            }),
        }
    }
    /// Pull at a height, m/s2.
    pub fn pull(&self, height: f64) -> f64 {
        self.gravity * (self.radius / (self.radius + height)).powi(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_rises_in_the_east_and_stands_in_the_south_at_noon() {
        let spring = |hour| EARTH.stands(45., 0., hour).at;
        let [e, up, _] = spring(0.25);
        assert!(e > 0.999 && up.abs() < 1e-9, "{e} {up}");
        let [e, up, n] = spring(0.5);
        assert!(e.abs() < 1e-9 && (up - 0.5f64.sqrt()).abs() < 1e-9 && n < 0.);
        // Midsummer: overhead at the tropic, and never down beyond the circle.
        assert!((EARTH.stands(23.44, 90., 0.5).at[1] - 1.).abs() < 1e-9);
        assert!(EARTH.stands(67., 90., 0.).at[1] > 0.);
        for h in 0..24 {
            let at = EARTH.stands(-31., 200., f64::from(h) / 24.).at;
            assert!((at.iter().map(|x| x * x).sum::<f64>() - 1.).abs() < 1e-12);
        }
    }

    #[test]
    fn seasons_begin_on_their_days() {
        // Solstice of 21 June and equinox of 23 September, days 171.5 and 265.
        for (day, season) in [(79., 0.), (171.8, 90.), (265.3, 180.), (355.1, 270.)] {
            let got = EARTH.season(day * 86_400.).rem_euclid(360.);
            let off = (got - season + 180.).rem_euclid(360.) - 180.;
            assert!(off.abs() < 1.2, "day {day}: {got}");
        }
        // Mars: spring and summer of the north take 371 of its 668.6 days.
        let mut half = 0;
        for sol in 0..6686 {
            let s = MARS
                .season(f64::from(sol) * 0.1 * MARS.day)
                .rem_euclid(360.);
            half += usize::from(s < 180.);
        }
        assert!((half as f64 * 0.1 - 371.).abs() < 2., "{half}");
        assert!((MARS.season(0.).rem_euclid(360.) + 1.) % 360. < 2.);
    }
}
