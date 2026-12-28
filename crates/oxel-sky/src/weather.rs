//! The weather of a whole planet: moving air in seven layers over cells of about
//! 400 km, with sun, heat, vapour, cloud, rain, snow, ice and a sea. It makes
//! lows that travel, a jet, trade winds, dry belts and seasons. What happens
//! inside a cell is for [`Pattern`](crate::Pattern), and what happens near the
//! ground for [`near`](crate::near).
//!
//! It steps slowly, on whatever threads are free, and gives the same numbers for
//! any count of them. [`Weather::over`] reads it at any place.
//!
//! # Steps
//!
//! [`Weather::step`] takes any length. Runs of a year at 900, 1800 and 3600 s
//! agree within 0.4 K, 0.6 m/s of jet and 1 % of rain. What the planet gains
//! moves with the step, by -0.9, 0.0 and +0.9 W/m2, probably because clouds are
//! seen after the rain of a step and before its evaporation. So the clouds are
//! fitted at 1800 s, longer steps are split into such ones, and a run of many
//! years wants that step. At it, nine years stay between 287.7 and 288.0 K.
//! Days do not care. Below 900 s nothing was measured.
mod climate;
mod column;
mod flow;
pub(crate) mod grid;
mod lanes;

pub use climate::{Climate, Site, earth};

use crate::planet::Planet;
use climate::{Facts, SEA_FREEZE};
use column::{Ground, Grounds, Skies, Sky, VAPORISE};
use flow::{Air, Airs, CHUNK, Flow, Levels, P0};
use grid::{Cell, Grid, V3, at, cross, dot};
use oxel_systems::{Keep, Tape};
use rayon::prelude::*;
use std::array::from_fn;

/// Layers of air.
pub const LAYERS: usize = 7;
/// Where they end, as shares of the pressure at the surface, highest first. The
/// jets need thin ones around the tropopause: one layer from 140 to 360 hPa has
/// to be warm like the air below it and cold like the air above it at once.
const BASES: [f64; LAYERS] = [0.08, 0.18, 0.3, 0.45, 0.66, 0.87, 1.];

/// The weather of a planet and everything it remembers.
pub struct Weather {
    facts: Facts,
    grid: Grid,
    levels: Levels<LAYERS>,
    sites: Vec<Site>,
    /// Height of the ground times gravity.
    relief: Vec<f64>,
    air: Airs<LAYERS>,
    ground: Grounds,
    sky: Skies<LAYERS>,
    /// What each cell adds to [`Weather::over`], made after each step.
    shown: Vec<Shown>,
    flow: Flow<LAYERS>,
    /// s
    time: f64,
    /// Longest step that the moving air holds, s.
    longest: f64,
    /// Water of the sea against the start, kg/m2 of the planet. One number, as
    /// the sea is level.
    sea: f64,
}

/// The weather over one place, SI units. Winds are in m/s to the east and to
/// the north, vapour is in kg per kg of air.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aloft {
    /// Height of the ground above the sea as the weather knows it, m. Its hills
    /// are as wide as its cells, so the real ground may lie above or below.
    pub ground: f64,
    /// Pressure at that ground, and what it would be at height 0, Pa.
    pub pressure: f64,
    pub sea_level: f64,
    /// 2 m above that ground.
    pub temperature: f64,
    pub humidity: f64,
    /// 10 m above that ground.
    pub wind: [f64; 2],
    /// kg/(m2 s), means of the cell. `Pattern::rain` shares them out.
    pub rain: f64,
    pub snow: f64,
    /// Share of the sky that clouds cover, as seen from the ground.
    pub cover: f64,
    /// On level ground, W/m2: sunlight below the clouds, a mean over the
    /// step, and heat radiation from air and clouds.
    pub sunlight: f64,
    pub glow: f64,
    /// Sunlight that ground and air keep, and heat radiation that leaves for
    /// space, W/m2.
    pub kept: f64,
    pub sent: f64,
    /// Lowest first.
    pub layers: [Layer; LAYERS],
}

/// One layer of [`Aloft`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layer {
    /// Heights above the sea, m: where the layer begins, and where its values hold.
    pub base: f64,
    pub height: f64,
    pub pressure: f64,
    pub temperature: f64,
    pub humidity: f64,
    pub wind: [f64; 2],
    /// Share of the layer that clouds cover, and their water where there is
    /// cloud, kg/m2.
    pub cover: f64,
    pub water: f64,
}

/// The numbers of [`Aloft`] and of its layers in the order in which they are
/// taken apart, winds as vectors in space.
type Shown = ([f64; 14], [[f64; 10]; LAYERS]);

/// What must not get lost, means over the planet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Books {
    /// Dry air and all water, in air, ground, ice and sea, kg/m2. That of the
    /// sea counts from the start.
    pub air: f64,
    pub water: f64,
    /// Water in the air alone, kg/m2.
    pub vapour: f64,
    /// All heat, height and movement, J/m2. It changes by the light that the
    /// planet keeps less the heat it sends out.
    pub heat: f64,
    /// Those two over the last step, W/m2.
    pub kept: f64,
    pub sent: f64,
    /// Air 2 m above ground and sea, K.
    pub temperature: f64,
}

impl Weather {
    /// The longest step that sun, clouds and ground take at once, s, and the one
    /// at which the clouds were fitted.
    pub const LONGEST: f64 = 1800.;

    /// Still air over a planet with `n` cells along each face of a cube, on
    /// the first day of its calendar. `land` says what lies at a latitude and a
    /// longitude in degrees. Lows appear after about two weeks, and the
    /// first winter is too cold. `None` where the planet has no air.
    pub fn new(
        planet: &Planet,
        climate: Climate,
        n: usize,
        land: impl Fn(f64, f64) -> Site,
    ) -> Option<Self> {
        let facts = Facts::new(planet, climate)?;
        let grid = Grid::new(n, facts.radius);
        let sites = climate::sites(&grid, facts.radius, land);
        let levels = Levels::new(&facts, BASES);
        let [warm, colder] = facts.climate.start;
        let mean = warm - colder / 3.5;
        let column = |(c, site): (usize, &Site)| {
            // At rest and the same everywhere, colder upwards to 0.75 of the
            // ground, and moved a little so that no two longitudes agree.
            let ps = facts.pressure * (-site.height * facts.gravity / (facts.gas * mean)).exp();
            let bump = (c as f64 * 0.754_877_666_246_692_7).fract() - 0.5;
            let exner = (ps / P0).powf(facts.kappa());
            let t = |k: usize| mean * levels.mid[k].powf(0.19).max(0.75) + bump;
            Air {
                ps,
                theta: from_fn(|k| t(k) / (exner * levels.exner[k])),
                wind: [[0.; LAYERS]; 3],
                vapour: [0.; LAYERS],
            }
        };
        let air = Airs::new(sites.iter().enumerate().map(column));
        let ground = |(cell, site): (&Cell, &Site)| {
            let t = if site.sea {
                facts.climate.sea_at(cell.lat, 0.).max(SEA_FREEZE)
            } else {
                // The power fits the means of the Earth.
                warm - colder * cell.lat.sin().abs().powf(2.5) - 0.0065 * site.height
            };
            Ground {
                skin: t,
                deep: t,
                soil: if facts.climate.water { 75. } else { 0. },
                snow: 0.,
                ice: 0.,
            }
        };
        let ground = Grounds::new(grid.cells.iter().zip(&sites).map(ground));
        let sky = ground.skin.iter().map(|&near| Sky {
            near,
            ..Sky::default()
        });
        let widest = grid.edges.iter().fold(0f64, |w, e| w.max(e.gap));
        let sound = (facts.gas * mean / (1. - facts.kappa())).sqrt();
        let mut weather = Self {
            sky: Skies::new(sky),
            shown: Vec::new(),
            flow: Flow::new(&grid),
            relief: sites.iter().map(|s| s.height * facts.gravity).collect(),
            // Found by trial, 34,000 s / n on Earth.
            longest: 1.36 / 1.18 * widest / sound,
            time: 0.,
            sea: 0.,
            facts,
            grid,
            levels,
            sites,
            air,
            ground,
        };
        weather.show();
        Some(weather)
    }

    /// The Earth with its land and heights, in cells of 420 km.
    pub fn earth() -> Self {
        Self::new(&Planet::earth(), Climate::earth(), 24, climate::earth()).expect("Earth has air")
    }

    /// Puts another time on the calendar, to start in another season.
    pub fn starting(self, time: f64) -> Self {
        Self { time, ..self }
    }

    /// Seconds since the start of the calendar of `Orbit`.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Moves the weather on by `dt` seconds, in as few parts as it holds. What
    /// falls and shines is then the mean over all of them.
    pub fn step(&mut self, dt: f64) {
        let rounds = (dt / Self::LONGEST).ceil();
        for round in 0..rounds as u32 {
            self.round(dt / rounds, f64::from(round));
        }
        self.show();
    }

    fn round(&mut self, dt: f64, round: f64) {
        let before = self.air_energy();
        let parts = (dt / self.longest).ceil();
        for _ in 0..parts as u32 {
            self.flow.step(
                &self.facts,
                &self.grid,
                &self.levels,
                &self.relief,
                &mut self.air,
                dt / parts,
            );
        }
        // The movement loses a little heat, which goes back to the air evenly.
        let weight = self.facts.heat * self.grid.mean(|c| self.air.ps[c]) / self.facts.gravity;
        let warmed = (before - self.air_energy()) / weight;
        self.mix_sea(dt);
        let orbit = &self.facts.orbit;
        let noon = self.time + dt / 2.;
        let (beam, s, c) = orbit.light(orbit.season(noon));
        let (facts, levels, sites, cells) =
            (&self.facts, &self.levels, &self.sites, &self.grid.cells);
        (self.air.cells(), self.ground.cells(), self.sky.cells())
            .into_par_iter()
            .enumerate()
            .with_min_len(CHUNK)
            .for_each(|(i, (air_at, ground_at, sky_at))| {
                let Cell { lat, lon, .. } = cells[i];
                let hour = std::f64::consts::TAU * orbit.hour(lon.to_degrees(), noon);
                let light = [beam, lat.sin() * s - lat.cos() * c * hour.cos()];
                let (mut air, mut ground) = (Air::read(&air_at), Ground::read(&ground_at));
                let pace = [dt, warmed];
                let mut sky =
                    column::act(facts, levels, &sites[i], light, pace, &mut air, &mut ground);
                sky.follow(&Sky::read(&sky_at), round);
                air.write(air_at);
                ground.write(ground_at);
                sky.write(sky_at);
            });
        self.sea += self.grid.mean(|c| self.sky.to_sea[c]);
        self.time += dt;
    }

    /// Eddies spread the heat of the sea, and currents carry it from where the sea
    /// is too warm for its place to where it is too cold.
    fn mix_sea(&mut self, dt: f64) {
        let Self {
            facts,
            sites,
            grid,
            ground,
            ..
        } = self;
        let climate = &facts.climate;
        let year = self.time / facts.orbit.year;
        let short = |c: usize| climate.sea_at(grid.cells[c].lat, year) - ground.deep[c];
        let of_sea = |c: usize| f64::from(sites[c].sea);
        let mean = grid.mean(|c| of_sea(c) * short(c)) / grid.mean(of_sea).max(1e-9);
        let brought = |c: usize| of_sea(c) * climate.currents * (short(c) - mean) * dt;
        let mut heat: Vec<f64> = (0..sites.len()).map(brought).collect();
        for e in &grid.edges {
            let [a, b] = e.cells;
            if sites[a].sea && sites[b].sea {
                let capacity: f64 = Ground::capacity(facts, &sites[a]).iter().sum();
                let steepness = (ground.deep[a] - ground.deep[b]) / e.gap;
                let moved = climate.sea_mixing * capacity * steepness * e.length * dt;
                heat[a] -= moved / grid.cells[a].area;
                heat[b] += moved / grid.cells[b].area;
            }
        }
        for (c, (site, heat)) in sites.iter().zip(heat).enumerate() {
            if !site.sea {
                continue;
            }
            let [skin, deep] = Ground::capacity(facts, site);
            if ground.at(c).open_sea(site) {
                ground.deep[c] += heat / (skin + deep);
                ground.skin[c] = ground.deep[c];
            } else {
                ground.deep[c] += heat / deep;
            }
        }
    }

    /// The weather at a latitude and a longitude in degrees. It changes
    /// smoothly from place to place.
    pub fn over(&self, latitude: f64, longitude: f64) -> Aloft {
        let place = at(latitude.to_radians(), longitude.to_radians());
        let (mut whole, mut parts) = ([0.; 14], [[0.; 10]; LAYERS]);
        for (c, share) in self.grid.around(place) {
            let (one, layers) = &self.shown[c];
            let add = |to: &mut [f64], from: &[f64]| {
                to.iter_mut()
                    .zip(from)
                    .for_each(|(to, from)| *to += share * from);
            };
            add(&mut whole, one);
            parts
                .iter_mut()
                .zip(layers)
                .for_each(|(to, from)| add(to, from));
        }
        let east = grid::east(longitude.to_radians());
        let north = cross(place, east);
        let flat = |wind: V3| [dot(wind, east), dot(wind, north)];
        let layers = parts.map(
            |[
                base,
                height,
                pressure,
                temperature,
                humidity,
                x,
                y,
                z,
                cover,
                water,
            ]| Layer {
                base,
                height,
                pressure,
                temperature,
                humidity,
                wind: flat([x, y, z]),
                cover,
                water: if cover > 0. { water / cover } else { 0. },
            },
        );
        let [
            ground,
            pressure,
            sea_level,
            temperature,
            humidity,
            x,
            y,
            z,
            falls,
            snow,
            sunlight,
            glow,
            kept,
            sent,
        ] = whole;
        Aloft {
            ground,
            pressure,
            sea_level,
            temperature,
            humidity,
            wind: flat([x, y, z]),
            rain: falls - snow,
            snow,
            cover: 1. - layers.iter().map(|l| 1. - l.cover).product::<f64>(),
            sunlight,
            glow,
            kept,
            sent,
            layers,
        }
    }

    fn show(&mut self) {
        let mut shown = std::mem::take(&mut self.shown);
        let cells = (0..self.sites.len()).into_par_iter().with_min_len(CHUNK);
        cells.map(|c| self.shows(c)).collect_into_vec(&mut shown);
        self.shown = shown;
    }

    fn shows(&self, c: usize) -> Shown {
        const LAPSE: f64 = 0.0065;
        let (air, sky, facts) = (self.air.at(c), self.sky.at(c), &self.facts);
        let exner = (air.ps / P0).powf(facts.kappa());
        let phi = self.levels.heights(facts.heat, exner, &air.theta);
        let ground = self.sites[c].height;
        let layers = from_fn(|i| {
            let k = LAYERS - 1 - i;
            let warmth = air.theta[k] * exner;
            let below = facts.heat * warmth * (self.levels.base_exner[k] - self.levels.exner[k]);
            let [x, y, z] = air.wind.map(|w| w[k]);
            [
                ground + (phi[k] - below) / facts.gravity,
                ground + phi[k] / facts.gravity,
                self.levels.mid[k] * air.ps,
                warmth * self.levels.exner[k],
                air.vapour[k],
                x,
                y,
                z,
                sky.cover[k],
                sky.cover[k] * sky.water[k],
            ]
        });
        let [_, height, _, t, _, x, y, z, ..]: [f64; 10] = layers[0];
        // Air that would fill the place of the ground.
        let bottom = t + LAPSE * (height - ground);
        let sea_level =
            air.ps * (1. + LAPSE * ground / bottom).powf(facts.gravity / (facts.gas * LAPSE));
        let [x, y, z] = [x, y, z].map(|w| w * sky.share);
        let whole = [
            ground,
            air.ps,
            sea_level,
            sky.near,
            sky.humid,
            x,
            y,
            z,
            sky.falls,
            sky.snow,
            sky.sunlight,
            sky.glow,
            sky.kept,
            sky.sent,
        ];
        (whole, layers)
    }

    /// Heat, height and movement of the air, J/m2 on average.
    fn air_energy(&self) -> f64 {
        let one = |c: usize| {
            let air = self.air.at(c);
            let exner = (air.ps / P0).powf(self.facts.kappa());
            let layer = |k: usize| {
                let speed2 = air.wind.iter().map(|w| w[k] * w[k]).sum::<f64>();
                let heat = self.facts.heat * air.theta[k] * exner * self.levels.exner[k];
                self.levels.thick[k] * (heat + speed2 / 2.)
            };
            air.ps / self.facts.gravity * (self.relief[c] + (0..LAYERS).map(layer).sum::<f64>())
        };
        // Added up in order, because the last digits depend on it.
        let parts: Vec<f64> = (0..self.sites.len())
            .into_par_iter()
            .with_min_len(CHUNK)
            .map(one)
            .collect();
        self.grid.mean(|c| parts[c])
    }

    pub fn books(&self) -> Books {
        let mean = |f: &dyn Fn(usize) -> f64| self.grid.mean(f);
        let vapour = mean(&|c| {
            let air = self.air.at(c);
            let share: f64 = (0..LAYERS)
                .map(|k| air.vapour[k] * self.levels.thick[k])
                .sum();
            share * air.ps / self.facts.gravity
        });
        let stored = mean(&|c| {
            let g = self.ground.at(c);
            g.soil + g.snow + g.ice
        });
        let below = mean(&|c| self.ground.at(c).energy(&self.facts, &self.sites[c]));
        Books {
            air: mean(&|c| self.air.ps[c]) / self.facts.gravity,
            water: vapour + stored + self.sea,
            vapour,
            heat: self.air_energy() + VAPORISE * vapour + below,
            kept: mean(&|c| self.sky.kept[c]),
            sent: mean(&|c| self.sky.sent[c]),
            temperature: mean(&|c| self.sky.near[c]),
        }
    }

    /// Every number that has to outlive a save.
    pub fn state(&mut self) -> Vec<f64> {
        self.numbers().map(|x| *x).collect()
    }

    /// Goes on from the [`Self::state`] of a planet with the same cells. Changes
    /// nothing and returns false where their count differs.
    pub fn go_on(&mut self, state: &[f64]) -> bool {
        let fits = self.numbers().count() == state.len();
        if fits {
            self.numbers().zip(state).for_each(|(to, from)| *to = *from);
            self.show();
        }
        fits
    }

    fn numbers(&mut self) -> impl Iterator<Item = &mut f64> {
        [&mut self.time, &mut self.sea]
            .into_iter()
            .chain(self.air.numbers())
            .chain(self.ground.numbers())
            .chain(self.sky.numbers())
    }
}

/// It has to be made for the same planet and count of cells before it loads. A
/// tape of another count changes nothing.
impl Keep for Weather {
    fn keep(&mut self, tape: &mut Tape) {
        let mut all = self.state();
        all.keep(tape);
        if tape.plays() {
            self.go_on(&all);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Weather {
        Weather::new(&Planet::earth(), Climate::earth(), 8, earth()).unwrap()
    }

    fn after(steps: usize, threads: usize) -> Vec<f64> {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
        pool.build().unwrap().install(|| {
            let mut w = small();
            (0..steps).for_each(|_| w.step(1800.));
            w.state()
        })
    }

    #[test]
    fn threads_change_nothing() {
        assert_eq!(after(100, 1), after(100, 5));
    }

    /// A step longer than the laws hold is the same as the steps it is split into,
    /// and says what fell and shone in all of them.
    #[test]
    fn a_long_step_splits_itself() {
        let [mut one, mut two] = [small(), small()];
        (0..20).for_each(|_| one.step(3. * Weather::LONGEST));
        let mut last = [0.; 3];
        for step in 0..60 {
            two.step(Weather::LONGEST);
            last[step % 3] = two.books().sent;
        }
        assert_eq!(one.air.theta, two.air.theta);
        assert_eq!(one.ground.skin, two.ground.skin);
        let mean = last.iter().sum::<f64>() / 3.;
        assert!((one.books().sent - mean).abs() < 1e-9);
    }

    #[test]
    fn a_save_goes_on_as_if_never_stopped() {
        let mut one = small();
        (0..50).for_each(|_| one.step(1800.));
        let mut two = small();
        assert!(two.go_on(&one.state()));
        assert_eq!(one.over(12., 34.), two.over(12., 34.));
        for w in [&mut one, &mut two] {
            (0..50).for_each(|_| w.step(1800.));
        }
        assert_eq!(one.state(), two.state());
        assert!(!two.go_on(&[0.; 7]));
    }

    #[test]
    fn a_place_reads_as_a_column_of_air() {
        let mut w = small();
        (0..48 * 10).for_each(|_| w.step(1800.));
        for i in 0..500 {
            let (lat, lon) = (f64::from(i) * 0.36 - 90., f64::from(i) * 137.5);
            let sky = w.over(lat, lon);
            assert!((95e3..108e3).contains(&sky.sea_level), "{}", sky.sea_level);
            assert!((0. ..=1.).contains(&sky.cover) && sky.rain >= 0. && sky.snow >= 0.);
            assert!((180. ..330.).contains(&sky.temperature) && sky.humidity > 0.);
            let mut below = (sky.ground, sky.pressure);
            for l in &sky.layers {
                assert!(l.base <= l.height && below.0 <= l.height && l.pressure < below.1);
                below = (l.height, l.pressure);
            }
            // The same place by another name, and the pole from every side.
            let again = w.over(lat, lon - 360.);
            assert!((again.temperature - sky.temperature).abs() < 1e-9);
            let pole = [0., lon].map(|lon| w.over(90., lon).pressure);
            assert!((pole[0] - pole[1]).abs() < 1e-6);
        }
    }

    /// Nothing jumps between two places 1 km apart, wherever cells and faces meet.
    #[test]
    fn a_walk_meets_no_jump() {
        let mut w = small();
        (0..48 * 3).for_each(|_| w.step(1800.));
        let walk = |i: i32| w.over(f64::from(i) * 0.004, 30. + f64::from(i) * 0.009);
        let mut before = walk(-20_000);
        for i in -19_999..20_000 {
            let now = walk(i);
            assert!((now.sea_level - before.sea_level).abs() < 15.);
            assert!((now.temperature - before.temperature).abs() < 0.2);
            let turn = [0, 1].map(|k| now.layers[3].wind[k] - before.layers[3].wind[k]);
            assert!(turn[0].hypot(turn[1]) < 0.5, "{turn:?} at {i}");
            before = now;
        }
    }
}
