//! The star, its planets and their moons on paths that nobody integrates while
//! the game runs. The paths are worked out ahead of time, all bodies pulling on
//! all others, and stored as curves of 4 days that take 60 ns to read. Any date
//! costs the same, so no planet drifts however fast time runs.
use crate::{AirColumn, Globe, Planet, Shape, Turning, ode::*};
use glam::DVec3;
use oxel_systems::Time;
use std::sync::OnceLock;

/// Most planets that one sky holds, so that a state has a fixed size.
pub const MANY: usize = 10;
const STATE: usize = 6 * MANY;
type State = [f64; STATE];

/// Units of [`Time`] in a second and in a day.
pub(crate) const SECOND: i64 = Time::SECOND;
pub(crate) const DAY: i64 = 86400 * SECOND;
/// Terms of a curve and its length, as JPL stores the Moon.
const TERMS: usize = 13;
const RECORD: i64 = 4 * DAY;
/// Records that are made in one go, in about 10 ms.
const BATCH: i64 = 32;
/// Batches that a sky can hold, 359 years.
const BATCHES: usize = 1024;
/// Error of a position in one step of the integration, m. The Moon needs it.
const EXACT: f64 = 1e-3;

struct Batch {
    /// By record, then by planet.
    curves: Vec<[DVec3; TERMS]>,
    end: Ode<STATE>,
}

/// Where a planet starts, in the axes of the sky and from any one origin.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    /// What it goes around. A parent comes before its children.
    pub parent: Option<usize>,
    pub position: DVec3,
    pub velocity: DVec3,
}

pub struct Sky {
    planets: Vec<Planet>,
    parents: Vec<Option<usize>>,
    /// From each planet to each other one: whose curves to add or subtract.
    routes: Vec<Vec<(usize, f64)>>,
    first: Ode<STATE>,
    batches: Box<[OnceLock<Batch>]>,
}

fn vec(y: &[f64], i: usize) -> DVec3 {
    DVec3::from_slice(&y[i..])
}
/// Where planet `i` stands in a state, and `V` further on how fast it goes.
const V: usize = 3 * MANY;

impl Sky {
    /// # Panics
    /// If there are more planets than [`MANY`], or a parent comes late.
    pub fn new(list: Vec<(Planet, Start)>) -> Self {
        assert_eq!(Time(SECOND).seconds(), 1., "the unit of time has changed");
        let n = list.len();
        assert!((1..=MANY).contains(&n), "a sky holds 1 to {MANY} planets");
        let mut y = [0.; STATE];
        let total: f64 = list.iter().map(|(p, _)| p.gm).sum();
        let mean =
            |f: fn(&Start) -> DVec3| list.iter().map(|(p, s)| f(s) * p.gm).sum::<DVec3>() / total;
        let (p, v) = (mean(|s| s.position), mean(|s| s.velocity));
        for (i, (_, s)) in list.iter().enumerate() {
            y[3 * i..3 * i + 3].copy_from_slice(&(s.position - p).to_array());
            y[V + 3 * i..V + 3 * i + 3].copy_from_slice(&(s.velocity - v).to_array());
        }
        let parents: Vec<_> = list.iter().map(|(_, s)| s.parent).collect();
        assert!(
            parents
                .iter()
                .enumerate()
                .all(|(i, p)| p.map_or(i == 0, |p| p < i)),
            "parents first, one star"
        );
        let up = |i: usize| std::iter::successors(Some(i), |&k| parents[k]).collect::<Vec<_>>();
        let routes = (0..n * n).map(|k| {
            let (from, to) = (up(k / n), up(k % n));
            let there = to.iter().filter(|i| !from.contains(i)).map(|&i| (i, 1.));
            let back = from.iter().filter(|i| !to.contains(i)).map(|&i| (i, -1.));
            there.chain(back).collect()
        });
        Self {
            routes: routes.collect(),
            parents,
            planets: list.into_iter().map(|(p, _)| p).collect(),
            first: Ode::new(0., y, 3600.),
            batches: (0..BATCHES).map(|_| OnceLock::new()).collect(),
        }
    }
    pub fn planets(&self) -> &[Planet] {
        &self.planets
    }
    pub fn planet(&self, i: usize) -> &Planet {
        &self.planets[i]
    }
    /// The planet with this name.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.planets.iter().position(|p| p.name == name)
    }
    pub fn parent(&self, i: usize) -> Option<usize> {
        self.parents[i]
    }
    /// The planet that a chart lies on.
    pub fn owner(&self, chart: u32) -> Option<usize> {
        Globe::index(chart).filter(|&i| i < self.planets.len())
    }

    fn attract(&self, y: &State) -> State {
        let n = self.planets.len();
        let mut out = [0.; STATE];
        out[..V].copy_from_slice(&y[V..]);
        let mut add = |i: usize, a: DVec3| {
            for (o, a) in out[V + 3 * i..].iter_mut().zip(a.to_array()) {
                *o += a;
            }
        };
        for i in 0..n {
            for j in 0..i {
                let d = vec(y, 3 * j) - vec(y, 3 * i);
                let k = d.length_squared().powf(-1.5);
                add(i, d * (self.planets[j].gm * k));
                add(j, d * (-self.planets[i].gm * k));
            }
            // The bulge of a planet turns the orbits of its moons.
            if let Some(j) = self.parents[i].filter(|&j| j > 0) {
                let (planet, d) = (&self.planets[j], vec(y, 3 * i) - vec(y, 3 * j));
                let bulge = planet.pull_with(d, planet.pole())
                    + d * (planet.gm * d.length_squared().powf(-1.5));
                add(i, bulge);
                add(j, bulge * (-self.planets[i].gm / planet.gm));
            }
        }
        out
    }
    /// All paths together, from the start. Only the batches below use it, and
    /// whoever wants to check them.
    pub fn integrate(&self, ode: &mut Ode<STATE>, end: f64) -> Vec<Segment<STATE>> {
        let scale = |_: &State| std::array::from_fn(|i| if i < V { EXACT } else { EXACT * 3e-6 });
        ode.record(&|_, y| self.attract(y), &scale, end)
    }
    pub fn beginning(&self) -> Ode<STATE> {
        self.first
    }
    /// Position of a planet from its parent in such a state.
    pub fn read_state(&self, y: &[f64], i: usize) -> DVec3 {
        vec(y, 3 * i) - self.parents[i].map_or(DVec3::ZERO, |p| vec(y, 3 * p))
    }

    fn batch(&self, k: usize) -> &Batch {
        // Straight on from the last one, so that who asks first decides nothing.
        let made = (0..=k)
            .rev()
            .find(|&i| self.batches[i].get().is_some())
            .map_or(0, |i| i + 1);
        for i in made..=k {
            self.batches[i].get_or_init(|| {
                let from = if i == 0 {
                    self.first
                } else {
                    self.batches[i - 1].get().expect("made before").end
                };
                self.make(from)
            });
        }
        self.batches[k].get().expect("just made")
    }
    fn make(&self, from: Ode<STATE>) -> Batch {
        let mut ode = Ode { t: 0., ..from };
        let length = Time(RECORD).seconds();
        let path = self.integrate(&mut ode, BATCH as f64 * length);
        let node = |k: usize| ((k as f64 + 0.5) / TERMS as f64 * std::f64::consts::PI).cos();
        let mut curves = Vec::with_capacity(BATCH as usize * self.planets.len());
        for r in 0..BATCH {
            let states: [State; TERMS] =
                std::array::from_fn(|k| read(&path, (r as f64 + 0.5 + 0.5 * node(k)) * length));
            for i in 0..self.planets.len() {
                curves.push(std::array::from_fn(|n| {
                    let wave = |k: usize| {
                        (n as f64 * (k as f64 + 0.5) / TERMS as f64 * std::f64::consts::PI).cos()
                    };
                    let sum: DVec3 = (0..TERMS)
                        .map(|k| self.read_state(&states[k], i) * wave(k))
                        .sum();
                    sum * if n == 0 { 1. } else { 2. } / TERMS as f64
                }));
            }
        }
        Batch { curves, end: ode }
    }
    /// The last moment that a sky knows. No clock of a [`crate::Flight`] goes further.
    pub fn end() -> Time {
        Time(RECORD * BATCH * BATCHES as i64 - 1)
    }
    /// So much of the paths is worked out in one go.
    pub(crate) fn batch_length() -> Time {
        Time(RECORD * BATCH)
    }
    fn curve(&self, i: usize, t: Time, rest: f64) -> (&[DVec3; TERMS], f64) {
        // Whole steps and seconds apart keep a millimetre at any date.
        let more = (rest * SECOND as f64).floor();
        let steps = t.0.saturating_add(more as i64);
        assert!(steps >= 0, "a sky knows nothing from before its start");
        // Who reads a little ahead of the clock may ask for more than there is. The
        // planets stand still then.
        let steps = steps.min(Self::end().0);
        let r = steps / RECORD;
        let x =
            ((steps % RECORD) as f64 + (rest * SECOND as f64 - more)) * (2. / RECORD as f64) - 1.;
        let batch = self.batch((r / BATCH) as usize);
        (
            &batch.curves[(r % BATCH) as usize * self.planets.len() + i],
            x,
        )
    }
    /// Position and velocity of a planet from its parent, `rest` seconds after `t`.
    pub fn path(&self, i: usize, t: Time, rest: f64) -> (DVec3, DVec3) {
        let (c, x) = self.curve(i, t, rest);
        let (mut b1, mut b2, mut d1, mut d2) = (DVec3::ZERO, DVec3::ZERO, DVec3::ZERO, DVec3::ZERO);
        for n in (1..TERMS).rev() {
            (d1, d2) = (2. * b1 + 2. * x * d1 - d2, d1);
            (b1, b2) = (c[n] + 2. * x * b1 - b2, b1);
        }
        (
            c[0] + x * b1 - b2,
            (b1 + x * d1 - d2) * (2. / Time(RECORD).seconds()),
        )
    }
    fn place(&self, i: usize, t: Time, rest: f64) -> DVec3 {
        let (c, x) = self.curve(i, t, rest);
        let (mut b1, mut b2) = (DVec3::ZERO, DVec3::ZERO);
        for n in (1..TERMS).rev() {
            (b1, b2) = (c[n] + 2. * x * b1 - b2, b1);
        }
        c[0] + x * b1 - b2
    }
    /// Position and velocity of planet `to` as seen from planet `from`.
    pub fn between(&self, from: usize, to: usize, t: Time, rest: f64) -> (DVec3, DVec3) {
        let route = &self.routes[from * self.planets.len() + to];
        route
            .iter()
            .fold((DVec3::ZERO, DVec3::ZERO), |sum, &(i, sign)| {
                let (p, v) = self.path(i, t, rest);
                (sum.0 + p * sign, sum.1 + v * sign)
            })
    }
    /// The pull of all planets at a point `p` from the centre of `about`, as
    /// something feels it that falls together with that centre. Axes of the sky.
    pub fn pull(&self, about: usize, p: DVec3, t: Time, rest: f64) -> DVec3 {
        let mut at = [DVec3::ZERO; MANY];
        for (i, at) in at.iter_mut().enumerate().take(self.planets.len()) {
            if self.parents[i].is_some() {
                *at = self.place(i, t, rest);
            }
        }
        let planet = &self.planets[about];
        let mut a = planet.pull_with(p, planet.pole());
        for (j, other) in self.planets.iter().enumerate().filter(|(j, _)| *j != about) {
            let route = &self.routes[about * self.planets.len() + j];
            let c: DVec3 = route.iter().map(|&(i, sign)| at[i] * sign).sum();
            let d = c - p;
            a += other.gm * (d * d.length().powi(-3) - c * c.length().powi(-3));
        }
        a
    }
    /// How far out a planet rules, after Laplace. It says which planet a ship
    /// counts its place from, and changes no force.
    pub fn sphere(&self, i: usize, t: Time, rest: f64) -> f64 {
        let Some(p) = self.parents[i] else {
            return f64::INFINITY;
        };
        self.path(i, t, rest).0.length() * (self.planets[i].gm / self.planets[p].gm).powf(0.4)
    }
    /// The planet from which to count a point that is counted from `about` now.
    /// One must leave a little further out than one came in.
    pub fn ruler(&self, about: usize, p: DVec3, t: Time, rest: f64) -> usize {
        if p.length() > 1.05 * self.sphere(about, t, rest) {
            return self.parents[about].expect("a star has no end");
        }
        (0..self.planets.len())
            .filter(|&i| self.parents[i] == Some(about))
            .find(|&i| p.distance(self.path(i, t, rest).0) < self.sphere(i, t, rest))
            .unwrap_or(about)
    }
    /// The direction to the star.
    pub fn sun(&self, about: usize, p: DVec3, t: Time) -> DVec3 {
        (self.between(about, 0, t, 0.).0 - p).normalize_or_zero()
    }

    /// The Sun with Venus, the Earth, the Moon, Mars, Jupiter and Saturn, as
    /// they stood on 1 January 2026 at 0 h (JPL Horizons, DE441). Axes are those
    /// of the ICRF, so Z is the north of the Earth.
    pub fn solar() -> Self {
        // m3/s2 from DE440.
        let body = |k: usize,
                    name,
                    radius: f64,
                    flat,
                    gm: f64,
                    j2,
                    turning: [f64; 4],
                    air: Option<AirColumn>| {
            // The IAU counts from noon of 1 January 2000.
            let [a, d, prime, rate] = turning;
            let turning = Turning::new(a, d, (prime + rate * 9496.5) % 360., rate);
            let globe = Globe::new(
                k,
                Shape {
                    radius: radius * 1e3,
                    flat,
                },
            );
            Planet {
                name,
                globe,
                gm: gm * 1e9,
                j2,
                turning,
                air: air.map(Into::into),
                relief: None,
            }
        };
        let planets = [
            body(
                0,
                "Sun",
                695700.,
                0.,
                132712440041.27942,
                0.,
                [286.13, 63.87, 84.176, 14.1844],
                None,
            ),
            body(
                1,
                "Venus",
                6051.8,
                0.,
                324858.592,
                4.458e-6,
                [272.76, 67.16, 160.2, -1.4813688],
                Some(AirColumn::venus()),
            ),
            body(
                2,
                "Earth",
                6378.137,
                1. / 298.257223563,
                398600.435507,
                1.0826298e-3,
                [0., 90., 190.147, 360.9856235],
                Some(AirColumn::earth()),
            ),
            body(
                3,
                "Moon",
                1737.4,
                0.,
                4902.800118,
                2.0323e-4,
                [269.9949, 66.5392, 38.3213, 13.17635815],
                None,
            ),
            body(
                4,
                "Mars",
                3396.19,
                0.00589,
                42828.375816,
                1.96045e-3,
                [317.68143, 52.8865, 176.63, 350.89198226],
                Some(AirColumn::mars()),
            ),
            body(
                5,
                "Jupiter",
                71492.,
                0.06487,
                126712764.1,
                1.4736e-2,
                [268.056595, 64.495303, 284.95, 870.536],
                None,
            ),
            body(
                6,
                "Saturn",
                60268.,
                0.09796,
                37940584.8418,
                1.6298e-2,
                [40.589, 83.537, 38.9, 810.7939024],
                None,
            ),
        ];
        // From the Earth, km and km/s.
        const STARTS: [([f64; 3], [f64; 3]); 7] = [
            (
                [
                    2.607213844816194e7,
                    -1.328317036500193e8,
                    -5.757989896221673e7,
                ],
                [2.978893116564825e1, 4.951144772343898, 2.146136369966732],
            ),
            (
                [
                    3.936798574444127e7,
                    -2.310007969404725e8,
                    -1.025943829148159e8,
                ],
                [6.431168751916444e1, 9.533960229714811, 2.024155910881806],
            ),
            ([0.; 3], [0.; 3]),
            (
                [
                    1.443257274919273e5,
                    2.895841575449329e5,
                    1.601589230016842e5,
                ],
                [
                    -1.004314137672221,
                    3.83914610117644e-1,
                    1.725348969484014e-1,
                ],
            ),
            (
                [
                    7.702213291042426e7,
                    -3.209758221461396e8,
                    -1.45251334885696e8,
                ],
                [5.423608355300399e1, 1.233655445400129e1, 4.874259224457745],
            ),
            (
                [
                    -2.273471078269884e8,
                    5.426370476708553e8,
                    2.381130398112136e8,
                ],
                [1.726943183245091e1, 1.495249561808693, 9.695889286778501e-1],
            ),
            (
                [
                    1.448350461899126e9,
                    -7.466903629861996e7,
                    -9.480194470190805e7,
                ],
                [2.89871202562058e1, 1.38451331565307e1, 5.854028633732074],
            ),
        ];
        let start = |k: usize| Start {
            parent: match k {
                0 => None,
                3 => Some(2),
                _ => Some(0),
            },
            position: DVec3::from_array(STARTS[k].0) * 1e3,
            velocity: DVec3::from_array(STARTS[k].1) * 1e3,
        };
        Self::new(
            planets
                .into_iter()
                .enumerate()
                .map(|(k, p)| (p, start(k)))
                .collect(),
        )
    }
    /// The same sky with ground on a planet.
    pub fn with_relief(mut self, name: &str, relief: impl crate::Relief + 'static) -> Self {
        let i = self
            .find(name)
            .unwrap_or_else(|| panic!("no planet is called {name}"));
        self.planets[i].relief = Some(std::sync::Arc::new(relief));
        self
    }
    /// The same sky with a map on a planet that has ground. The origin of the map
    /// comes to the place with the normal `up`, its x axis points `heading` radians
    /// from east towards the south, and it owns the ground within `radius` metres,
    /// see [`crate::Laid`]. Also returns the number of its chart: a place on
    /// the map is a [`oxel_systems::Location`] with that chart.
    pub fn with_map(
        mut self,
        name: &str,
        up: DVec3,
        heading: f64,
        radius: f64,
        map: std::sync::Arc<dyn oxel_ground::Geology>,
    ) -> (Self, u32) {
        let i = self
            .find(name)
            .unwrap_or_else(|| panic!("no planet is called {name}"));
        let id = self.lay(i, up, heading, radius);
        let planet = &mut self.planets[i];
        let around = planet
            .relief
            .clone()
            .unwrap_or_else(|| panic!("{name} has no ground"));
        planet.relief = Some(std::sync::Arc::new(crate::Laid::new(
            around,
            map,
            planet.globe.chart(id),
            radius,
        )));
        (self, id)
    }
    /// Lays an authored map on a planet, see [`Globe::lay`].
    pub fn lay(&mut self, planet: usize, up: DVec3, heading: f64, radius: f64) -> u32 {
        self.planets[planet].globe.lay(up, heading, radius)
    }
}
