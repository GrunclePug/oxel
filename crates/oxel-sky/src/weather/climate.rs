//! What the weather has to know of a planet beyond [`Planet`]: how grey its air
//! is, what its clouds do, what its ground and its sea store.
use super::grid::Grid;
use crate::planet::{Orbit, Planet};
use std::f64::consts::TAU;

/// Freezing point of the sea, K.
pub const SEA_FREEZE: f64 = 271.35;

/// Turns kg/m2 into shares of 1e5 Pa of the air of Earth, m2/kg.
pub const BAR: f64 = crate::planet::STANDARD_GRAVITY / 1e5;

/// The numbers a planet needs for its weather.
#[derive(Clone, Debug, PartialEq)]
pub struct Climate {
    /// Heat radiation comes in three bands. The first is where only vapour stops
    /// it, with an optical depth over 1e5 Pa of Earth of `[0] + [1] ln(1 + [2] q)`,
    /// `q` in kg of vapour per kg.
    pub vapour: [f64; 3],
    /// The window from 8 to 14 micrometres: its share of the heat, and its depth
    /// as `[1] + [2] q + [3] q^2`.
    pub window: [f64; 4],
    /// The band of carbon dioxide around 15 micrometres: its share, and its
    /// depth beyond that of vapour.
    pub carbon: [f64; 2],
    /// Share of the sunlight that the highest layer takes in.
    pub ozone: f64,
    /// Optical depth of the clear air for sunlight, and the share it sends back.
    pub sun_absorbed: f64,
    pub sun_scattered: f64,
    /// Reflection of dry and of wet ground.
    pub ground_albedo: [f64; 2],
    /// Thermal inertia of the ground, J/(m2 K s^1/2).
    pub inertia: f64,
    /// Whether there is vapour, rain and ice.
    pub water: bool,
    /// Relative humidity of a layer at which its first cloud forms, and the
    /// water of a cloud, kg/kg, where the air is so warm that all the heat it
    /// loses by rising comes back from its vapour.
    pub cloud_from: f64,
    pub cloud_water: f64,
    /// Rising air: time to act, s, and relative humidity it leaves.
    pub rise_time: f64,
    pub rise_humidity: f64,
    /// Waves that hills and storms send up break where the air is thin and slow
    /// the wind there (Palmer and others 1986): how fast at the top, 1/s, and
    /// from which share of the surface pressure upwards.
    pub waves: [f64; 2],
    /// Depth of the mixed sea, m, and how fast eddies spread its heat, m2/s.
    pub sea_depth: f64,
    pub sea_mixing: f64,
    /// Heat that currents bring to a sea colder than `sea`, W/(m2 K). They take
    /// as much from the other seas, so they warm no planet.
    pub currents: f64,
    /// Warmth of the sea every 10 degrees from the south pole on, K: its mean,
    /// and the parts that follow the cosine and the sine of the time of year.
    pub sea: [[f64; 3]; 19],
    /// First guess of the land, K: at the equator, and how much colder the poles
    /// are.
    pub start: [f64; 2],
}

/// The sea of the Earth: zonal means of ERSST v5 (Huang and others 2017), months
/// of 1991 to 2020. No sea reaches the south pole.
#[expect(clippy::approx_constant, reason = "3.14 K")]
const SEA: [[f64; 3]; 19] = [
    [271.5, 0.16, 0.06],
    [271.5, 0.16, 0.06],
    [271.7, 0.32, 0.41],
    [274.4, 0.65, 1.07],
    [279.9, 0.78, 1.31],
    [287.7, 1.3, 2.11],
    [293.9, 1.43, 2.29],
    [297.8, 0.9, 1.74],
    [300.3, 0.43, 1.21],
    [301.0, -0.06, 0.64],
    [301.2, -0.51, -0.43],
    [299.5, -0.97, -1.45],
    [295.8, -1.92, -3.14],
    [289.3, -2.78, -4.39],
    [282.0, -2.42, -3.67],
    [279.0, -2.46, -3.11],
    [274.5, -1.31, -1.89],
    [272.0, -0.38, -0.56],
    [271.4, 0., 0.],
];

impl Climate {
    /// Warmth of the sea at a latitude in radians and a part of the year, K.
    pub(super) fn sea_at(&self, latitude: f64, year: f64) -> f64 {
        let (s, c) = (TAU * year).sin_cos();
        let row = |i: usize| self.sea[i][0] + self.sea[i][1] * c + self.sea[i][2] * s;
        let x = latitude.to_degrees() / 10. + 9.;
        let i = (x.max(0.) as usize).min(self.sea.len() - 2);
        row(i) + (row(i + 1) - row(i)) * (x - i as f64)
    }

    /// What was fitted was fitted to numbers of `data/expected.json`, in runs of a
    /// season or a year.
    pub fn earth() -> Self {
        Self {
            // Geen and others 2016, fitted to a line-by-line model, as given in
            // Vallis and others 2018. One grey band (Byrne 2014) gives a polar
            // tropopause of 185 K, and a jet of its own over it at 50 degrees.
            vapour: [0.1, 23.8, 254.],
            window: [0.3732, 0.215, 147.11, 1.0814e4],
            // The share of 13 to 17 micrometres at 255 K. The band is black
            // within a layer: with twice the depth nothing changed.
            carbon: [0.18, 15.],
            // Measured, 2 to 3 %.
            ozone: 0.02,
            // Shortwave absorption and scattering constants for the Earth climate; no primary paper cited.
            sun_absorbed: 0.35,
            sun_scattered: 0.07,
            ground_albedo: [0.3, 0.15],
            inertia: 1500.,
            water: true,
            // Fitted to keep as much sunlight as heat leaves at 288 K. 1e-5 more
            // water loses 7 W/m2.
            cloud_from: 0.87,
            cloud_water: 3.6e-5,
            // Fitted to `w-storms-s`: 3.7 hPa with 2 hours, 4.3 with 4. That is one
            // year each, and years differ by 0.4.
            rise_time: 14_400.,
            rise_humidity: 0.7,
            // Fitted to `w-jet-lat`: without it the wind over the pole does not
            // end with the air below. 2 days instead of 10 leave a jet of 25 m/s.
            waves: [0.1 / 86_400., 0.13],
            sea_depth: 50.,
            sea_mixing: 6e4,
            // Brings a sea back in 4 months. Without it the air at 80 N is 8 K too
            // cold and that at 60 S 7 K too warm.
            currents: 20.,
            sea: SEA,
            start: [300.5, 37.],
        }
    }

    /// Dry carbon dioxide without dust, frost or relief.
    pub fn mars() -> Self {
        Self {
            vapour: [0.13 * 3.71 / 610. / BAR, 0., 0.],
            window: [0.; 4],
            carbon: [0.; 2],
            ozone: 0.,
            sun_absorbed: 0.,
            sun_scattered: 0.,
            ground_albedo: [0.25, 0.25],
            inertia: 250.,
            water: false,
            sea_depth: 0.,
            sea_mixing: 0.,
            currents: 0.,
            start: [220., 40.],
            ..Self::earth()
        }
    }
}

/// The planet as the weather computes with it.
#[derive(Clone)]
pub struct Facts {
    pub radius: f64,
    pub gravity: f64,
    /// Gas constant and heat capacity at constant pressure, J/(kg K).
    pub gas: f64,
    pub heat: f64,
    /// At height 0, Pa.
    pub pressure: f64,
    pub orbit: Orbit,
    pub climate: Climate,
}

impl Facts {
    /// `None` where there is no air.
    pub fn new(planet: &Planet, climate: Climate) -> Option<Self> {
        let air = planet.air.as_ref()?;
        let mean = climate.start[0] - climate.start[1] / 3.5;
        let here = air.mix.air(air.p, mean, 0.);
        Some(Self {
            radius: planet.radius,
            gravity: planet.gravity,
            gas: here.gas,
            heat: air.mix.capacity(mean),
            pressure: air.p,
            orbit: planet.orbit,
            climate,
        })
    }

    #[cfg(test)]
    pub fn earth() -> Self {
        Self::new(&Planet::earth(), Climate::earth()).unwrap()
    }

    /// Turns per second against the stars, as an angular speed.
    pub fn spin(&self) -> f64 {
        TAU * (1. / self.orbit.day + 1. / self.orbit.year)
    }

    /// Gas constant over heat capacity, the power of the exner function.
    pub fn kappa(&self) -> f64 {
        self.gas / self.heat
    }
}

/// What lies at a place: open water or land, and its height, m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub sea: bool,
    pub height: f64,
}

/// Land and heights of the Earth at a latitude and a longitude in degrees, from
/// a table of 1.9 degrees.
pub fn earth() -> impl Fn(f64, f64) -> Site {
    let rows: Vec<(f64, Vec<f64>)> = include_str!("../../data/earth.csv")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let mut n = l.split(',').map(|v| v.parse().expect("a number"));
            (n.next().expect("latitude"), n.collect())
        })
        .collect();
    // Rows run from north to south, columns from 0 degrees eastwards.
    move |latitude, longitude| {
        let lat = latitude.clamp(rows[rows.len() - 1].0, rows[0].0);
        let r = rows.partition_point(|r| r.0 > lat).clamp(1, rows.len() - 1);
        let s = (rows[r - 1].0 - lat) / (rows[r - 1].0 - rows[r].0);
        let n = rows[r].1.len();
        let x = longitude.rem_euclid(360.) / 360. * n as f64;
        let (c, f) = (x as usize % n, x.fract());
        let value = |of: fn(f64) -> f64| {
            let row = |r: usize| of(rows[r].1[c]) * (1. - f) + of(rows[r].1[(c + 1) % n]) * f;
            row(r - 1) * (1. - s) + row(r) * s
        };
        Site {
            sea: value(|h| f64::from(h >= 0.)) < 0.5,
            height: value(|h| h.max(0.)),
        }
    }
}

/// Means over each cell from 16 places.
pub fn sites(grid: &Grid, radius: f64, land: impl Fn(f64, f64) -> Site) -> Vec<Site> {
    let mean = |cell: &super::grid::Cell| {
        let half = cell.area.sqrt() / radius / 2.;
        let at = [-0.75, -0.25, 0.25, 0.75].map(|s| s * half);
        let (mut sea, mut height) = (0., 0.);
        for a in at {
            for b in at {
                let place = [cell.lat + a, cell.lon + b / cell.lat.cos()];
                let site = land(place[0].to_degrees(), place[1].to_degrees());
                sea += f64::from(site.sea) / 16.;
                height += site.height / 16.;
            }
        }
        Site {
            sea: sea > 0.5,
            height,
        }
    };
    let raw: Vec<Site> = grid.cells.iter().map(mean).collect();
    // One pass of smoothing takes out what alternates from cell to cell,
    // which the pressure gradient cannot see.
    let smooth = |(i, c): (usize, &super::grid::Cell)| Site {
        height: raw[i].height / 2. + c.near.iter().map(|&n| raw[n].height).sum::<f64>() / 8.,
        ..raw[i]
    };
    grid.cells.iter().enumerate().map(smooth).collect()
}
