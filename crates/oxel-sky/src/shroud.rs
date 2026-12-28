//! The clouds of a whole planet, as an eye in an orbit sees them. [`Weather`] knows how
//! much of each of its cells is under clouds, and those are 420 km wide. How the clouds
//! lie in them comes from its wind: it carries moister and drier air along, stretches it
//! to bands and winds it up around lows, down to 40 km.
//!
//! That is a tracer that follows the wind in half hours (Staniforth and Côté 1991), gets
//! new differences all the time and forgets old ones in a day or two, as in the
//! experiments of Pierrehumbert and Yang (1993).
use crate::weather::grid::{V3, at, east};
use crate::weather::{Layer, Weather};
use rayon::prelude::*;
use std::array::from_fn;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::spawn;

/// Places around the planet, and half as many from pole to pole.
const WIDE: usize = 1024;
/// So many places of the map have one of the weather at large.
const COARSE: usize = 8;
/// The tracer forgets where it was within so many seconds.
const FORGETS: f64 = 1.5 * 86_400.;
/// Another pattern of what is moist by itself after about so many seconds.
const CHANGES: f64 = 2. * 86_400.;
/// Air of the Earth that rises cools by so much, K/m.
const COOLS: f64 = 0.0098;
/// Optical depth of a kg/m2 of drops 10 micrometres in radius (Stephens 1978).
const DEPTH: f64 = 150.;
/// Optical depth of a kg/m2 of ice crystals with a 30 micrometre effective radius.
const ICE_DEPTH: f64 = 50.;

/// How much cold upper air holds ice, and its optical depth inside the cloud.
fn cirrus(layers: &[Layer]) -> [f64; 2] {
    let (mut clear, mut depth) = (1., 0.);
    for layer in layers.iter().rev() {
        if layer.height < 5000. || layer.temperature > 235.15 {
            continue;
        }
        let share = clear * layer.cover;
        depth += layer.cover * ICE_DEPTH * layer.water;
        clear -= share;
    }
    let cover = 1. - clear;
    [cover, (depth / cover.max(1e-6)).min(1.)]
}

/// What the weather says about a place, by which all in between is drawn.
#[derive(Clone, Copy, Default)]
struct Large {
    /// Wind that takes the clouds along, m/s, in the axes of the planet.
    wind: [f32; 3],
    /// Relative sea-level pressure deficit in units of 1.5 percent.
    lift: f32,
    /// Air so many deviations moister than usual makes a cloud.
    edge: f32,
    /// Optical depth of one, its top over the sea in m, and how much of it is heaped, 0 to 1.
    depth: f32,
    top: f32,
    heaped: f32,
    ice: [f32; 2],
}

/// The tracer, by rows from the south pole and from 180 degrees west.
#[derive(Clone)]
pub struct Shroud {
    wide: usize,
    /// In deviations from usual.
    moist: Vec<f32>,
    next: Vec<f32>,
    large: Vec<Large>,
    radius: f64,
    time: f64,
}

/// One moment of it, to look at: by how many deviations a place is over what makes a
/// cloud, the optical depth of the cloud, how high it reaches, and how heaped it is. See
/// [`Shown::DEVIATIONS`] and what follows.
#[derive(Clone, PartialEq)]
pub struct Shown {
    pub wide: usize,
    pub places: Vec<[u8; 4]>,
    /// Ice cloud edge in deviations, vertical optical depth, then the
    /// east and north wind carrying the tracer, -40 to 40 m/s.
    pub ice: Vec<[u8; 4]>,
}
impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "clouds of {} places around", self.wide)
    }
}

impl Shown {
    /// What 255 stands for. Deviations go from minus that on, and the depth is stored as
    /// `DEEPEST^share`.
    pub const DEVIATIONS: f32 = 3.;
    pub const DEEPEST: f32 = 200.;
    pub const HIGHEST: f32 = 16_000.;
}

/// What is smaller than a place of the map, in deviations.
const FINER: f32 = 0.45;
impl Shown {
    /// Share of the sky that is covered around a direction from the middle of the planet, in
    /// the axes of the weather: its north pole is y, and longitude 90 is -z.
    pub fn cover(&self, up: V3) -> f64 {
        let [x, y] = place(up, self.wide);
        let (i, j) = (x.floor(), y.floor());
        let read = |i: f32, j: f32| {
            let at = index(self.wide, i as i32, j as i32);
            (f32::from(self.places[at][0]) / 255. * 2. - 1.) * Self::DEVIATIONS
        };
        let row = |j: f32| read(i, j) + (read(i + 1., j) - read(i, j)) * (x - i);
        let over = row(j) + (row(j + 1.) - row(j)) * (y - j);
        crate::pattern::below((over / FINER).into())
    }
}

/// The moments before and after a time of the planet, s.
type Ends = [(f64, Arc<Shown>); 2];

/// The clouds of a planet as its clock goes on. They are worked out on a thread of their own,
/// so nobody ever waits.
pub struct Shrouded {
    ask: Sender<f64>,
    made: Receiver<Ends>,
    asked: bool,
    ends: Option<Ends>,
}
impl Shrouded {
    /// `weather` as it was some time before `clock`, on a planet with such a radius, m.
    pub fn new(mut weather: Weather, radius: f64, clock: f64) -> Self {
        let (ask, wishes) = channel::<f64>();
        let (out, made) = channel();
        spawn(move || {
            let few = rayon::ThreadPoolBuilder::new().num_threads(FEW).build();
            few.expect("some threads").install(|| {
                while weather.time() < clock - Weather::LONGEST {
                    weather.step(Weather::LONGEST);
                }
                let mut shroud = Shroud::new(&weather, radius);
                let mut last = (weather.time(), Arc::new(shroud.shown()));
                for clock in std::iter::once(clock).chain(wishes) {
                    let ends = loop {
                        weather.step(Weather::LONGEST);
                        shroud.follow(&weather);
                        let next = (weather.time(), Arc::new(shroud.shown()));
                        let before = std::mem::replace(&mut last, next.clone());
                        if next.0 > clock {
                            break [before, next];
                        }
                    };
                    if out.send(ends).is_err() {
                        return;
                    }
                }
            });
        });
        Self {
            ask,
            made,
            asked: true,
            ends: None,
        }
    }
    /// The moments before and after a time of the planet, and how far it is from one to the
    /// other. There are none for the first seconds, and a clock that is faster than the thread
    /// sees the last one meanwhile, unless it should `wait`.
    pub fn at(&mut self, clock: f64, wait: bool) -> Option<([Arc<Shown>; 2], f64)> {
        let late = |ends: &Option<Ends>| ends.as_ref().is_none_or(|ends| clock > ends[1].0);
        if !self.asked && late(&self.ends) {
            // The thread only ends with this.
            self.asked = self.ask.send(clock).is_ok();
        }
        let made = if wait && self.asked {
            self.made.recv().ok()
        } else {
            self.made.try_recv().ok()
        };
        if made.is_some() {
            (self.ends, self.asked) = (made, false);
        }
        let [(from, a), (to, b)] = self.ends.as_ref()?;
        let share = ((clock - from) / (to - from)).clamp(0., 1.);
        Some(([a.clone(), b.clone()], share))
    }
}
/// A game goes on beside them.
const FEW: usize = 3;

impl Shroud {
    /// The clouds of the weather as it is, after two days of its wind.
    pub fn new(weather: &Weather, radius: f64) -> Self {
        let mut some = Self::blank(WIDE / 2, radius, weather.time() - 2. * 86_400.);
        some.reads(weather);
        some.moist = some.source(some.time);
        while some.time < weather.time() - 1. {
            some.goes(Weather::LONGEST);
        }
        some.finer(WIDE)
    }
    fn blank(wide: usize, radius: f64, time: f64) -> Self {
        Self {
            wide,
            moist: vec![0.; wide * wide / 2],
            next: vec![0.; wide * wide / 2],
            large: Vec::new(),
            radius,
            time,
        }
    }
    fn finer(&self, wide: usize) -> Self {
        let mut some = Self::blank(wide, self.radius, self.time);
        some.large = self.large.clone();
        let half = wide / 2;
        some.moist = (0..wide * half)
            .into_par_iter()
            .map(|i| {
                let [x, y] = [i % wide, i / wide].map(|k| (k as f32 + 0.5) / wide as f32);
                self.tracer([x * self.wide as f32 - 0.5, y * self.wide as f32 - 0.5])
            })
            .collect();
        some
    }
    /// The weather has gone on to its time, and the clouds follow it.
    pub fn follow(&mut self, weather: &Weather) {
        self.reads(weather);
        let ahead = weather.time() - self.time;
        let rounds = (ahead / Weather::LONGEST).ceil().max(0.);
        for _ in 0..rounds as usize {
            self.goes(ahead / rounds);
        }
    }

    fn reads(&mut self, weather: &Weather) {
        let wide = WIDE / COARSE;
        let one = |i: usize| {
            let lat = ((i / wide) as f64 + 0.5) / wide as f64 * TAU - PI / 2.;
            let lon = ((i % wide) as f64 + 0.5) / wide as f64 * TAU - PI;
            let aloft = weather.over(lat.to_degrees(), lon.to_degrees());
            // From above: what lies on top hides what is below it.
            let (mut clear, mut water, mut top) = (1., 0., 0.);
            for layer in aloft.layers.iter().rev() {
                let shows = clear * layer.cover;
                water += layer.cover * layer.water;
                top += shows * layer.height;
                clear *= 1. - layer.cover;
            }
            let cover = (1. - clear).clamp(1e-3, 1. - 1e-3);
            let [low, high] = [1, 2].map(|k| aloft.layers[k].wind);
            let [u, v] = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
            let (e, n) = (east(lon), north(lat, lon));
            let [ice, ice_depth] = cirrus(&aloft.layers);
            Large {
                wind: from_fn(|k| (u * e[k] + v * n[k]) as f32),
                lift: aloft.sea_level as f32,
                edge: crate::pattern::quantile(1. - cover) as f32,
                depth: (DEPTH * water / cover) as f32,
                top: (top / (1. - clear).max(1e-9)) as f32,
                heaped: crate::passing::showers(&aloft, COOLS).1 as f32,
                ice: [
                    crate::pattern::quantile(1. - ice.clamp(0.001, 0.999)) as f32,
                    ice_depth as f32,
                ],
            }
        };
        self.large.clear();
        self.large
            .par_extend((0..wide * wide / 2).into_par_iter().map(one));

        // The pressure of the planet itself cancels. Use the sea-level
        // value so that a range of mountains does not make a permanent low.
        let (mut pressure, mut area) = (0., 0.);
        for (j, row) in self.large.chunks(wide).enumerate() {
            let weight = ((j as f64 + 0.5) * TAU / wide as f64).sin();
            pressure += weight * row.iter().map(|v| f64::from(v.lift)).sum::<f64>();
            area += weight * wide as f64;
        }
        let mean = (pressure / area) as f32;
        for cell in &mut self.large {
            cell.lift = ((mean - cell.lift) / (0.015 * mean)).clamp(-2., 2.);
        }
    }

    fn goes(&mut self, dt: f64) {
        let (wide, this) = (self.wide, &*self);
        let source = this.source(this.time + dt);
        let keeps = (-dt / FORGETS).exp() as f32;
        let mut next = std::mem::take(&mut self.next);
        let this = &*self;
        next.par_chunks_mut(wide).enumerate().for_each(|(j, row)| {
            let lat = this.lat(j);
            for (i, to) in row.iter_mut().enumerate() {
                let lon = this.lon(i);
                let up = at(lat, lon);
                let wind = this.large([i, j]).wind;
                // Where this air was before.
                let from: V3 = from_fn(|k| up[k] - f64::from(wind[k]) * dt / this.radius);
                let was = this.tracer(place(from, wide));
                *to = was * keeps + source[j * wide + i] * (1. - keeps);
            }
        });
        // Air that mixes gets more and more alike. How different it is stays.
        let mut sums = [0f64; 3];
        for (j, row) in next.chunks(wide).enumerate() {
            let area = this.lat(j).cos();
            let [a, b] = row.iter().fold([0f64; 2], |[a, b], v| {
                [a + f64::from(*v), b + f64::from(*v).powi(2)]
            });
            sums = [
                sums[0] + area * a,
                sums[1] + area * b,
                sums[2] + area * wide as f64,
            ];
        }
        let mean = sums[0] / sums[2];
        let swing = (sums[1] / sums[2] - mean * mean).max(1e-9).sqrt();
        next.par_iter_mut()
            .for_each(|v| *v = (*v - mean as f32) / swing as f32);
        self.next = std::mem::replace(&mut self.moist, next);
        self.time += dt;
    }

    pub fn shown(&self) -> Shown {
        let wide = self.wide;
        let byte = |share: f32| (share.clamp(0., 1.) * 255.).round() as u8;
        let (places, ice) = (0..wide * wide / 2)
            .into_par_iter()
            .map(|i| {
                let large = self.large([i % wide, i / wide]);
                // Across a front lifted moist air and sinking dry air
                // are neighbours. Resolve their contrast inside the
                // broad mean of a weather cell, about 400 km across.
                let (x, y) = ((i % wide) as i32, (i / wide) as i32);
                let d = (wide / 200).max(1) as i32;
                let mean = [(d, 0), (-d, 0), (0, d), (0, -d)]
                    .map(|(u, v)| self.moist[index(wide, x + u, y + v)])
                    .iter()
                    .sum::<f32>()
                    * 0.25;
                let local = self.moist[i] - mean;
                let moist = self.moist[i] + 1.2 * local;
                let [edge, depth] = large.ice;
                let (lat, lon) = (self.lat(i / wide), self.lon(i % wide));
                let wind = |axis: V3| {
                    let speed = (0..3).map(|k| large.wind[k] * axis[k] as f32).sum::<f32>();
                    byte(0.5 + speed / 80.)
                };
                let pack = |over| byte(0.5 + 0.5 * over / Shown::DEVIATIONS);
                (
                    [
                        pack(moist - large.edge),
                        byte(large.depth.max(1.).ln() / Shown::DEEPEST.ln()),
                        byte(large.top / Shown::HIGHEST),
                        byte(large.heaped),
                    ],
                    // The same moving fronts supply the moisture of the high clouds.
                    [
                        pack(0.65 * moist - edge),
                        byte(depth),
                        wind(east(lon)),
                        wind(north(lat, lon)),
                    ],
                )
            })
            .unzip();
        Shown { wide, places, ice }
    }

    fn lat(&self, j: usize) -> f64 {
        (j as f64 + 0.5) / self.wide as f64 * TAU - PI / 2.
    }
    fn lon(&self, i: usize) -> f64 {
        (i as f64 + 0.5) / self.wide as f64 * TAU - PI
    }
    /// Between the places by the cubic of Catmull and Rom, and never beyond the nearest four.
    fn tracer(&self, [x, y]: [f32; 2]) -> f32 {
        let [i, j] = [x, y].map(|v| v.floor() as i32);
        let weights = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            [
                -0.5 * t3 + t2 - 0.5 * t,
                1.5 * t3 - 2.5 * t2 + 1.,
                -1.5 * t3 + 2. * t2 + 0.5 * t,
                0.5 * t3 - 0.5 * t2,
            ]
        };
        let (a, b) = (weights(x - i as f32), weights(y - j as f32));
        let (mut sum, mut least, mut most) = (0., f32::MAX, f32::MIN);
        for (n, b) in b.iter().enumerate() {
            for (m, a) in a.iter().enumerate() {
                let v = self.moist[index(self.wide, i + m as i32 - 1, j + n as i32 - 1)];
                sum += a * b * v;
                if (1..3).contains(&n) && (1..3).contains(&m) {
                    (least, most) = (least.min(v), most.max(v));
                }
            }
        }
        sum.clamp(least, most)
    }
    fn large(&self, [i, j]: [usize; 2]) -> Large {
        let wide = WIDE / COARSE;
        let to = wide as f32 / self.wide as f32;
        let [x, y] = [i, j].map(|k| (k as f32 + 0.5) * to - 0.5);
        let (i, j) = (x.floor(), y.floor());
        let (s, t) = (x - i, y - j);
        let get = |i: f32, j: f32| {
            let j = (j.max(0.) as usize).min(wide / 2 - 1);
            self.large[j * wide + (i as i32).rem_euclid(wide as i32) as usize]
        };
        let mix = |a: Large, b: Large, s: f32| {
            let mix = |a: f32, b: f32| a + (b - a) * s;
            Large {
                wind: from_fn(|k| mix(a.wind[k], b.wind[k])),
                lift: mix(a.lift, b.lift),
                edge: mix(a.edge, b.edge),
                depth: mix(a.depth, b.depth),
                top: mix(a.top, b.top),
                heaped: mix(a.heaped, b.heaped),
                ice: from_fn(|k| mix(a.ice[k], b.ice[k])),
            }
        };
        let [low, high] = [j, j + 1.].map(|j| mix(get(i, j), get(i + 1., j), s));
        mix(low, high, t)
    }
    /// Where air gets moister or drier than its surroundings at a time.
    fn source(&self, time: f64) -> Vec<f32> {
        let wide = self.wide;
        let far = time / CHANGES;
        let one = |i: usize| {
            let up = at(self.lat(i / wide), self.lon(i % wide));
            // Start the tracer on the fronts of the forecast. Low pressure
            // favours ascent, but dry air still has to reach saturation.
            // Wind then stretches the contrast across the front into bands.
            let air = self.large([i % wide, i / wide]);
            let wet = 0.23 * air.lift - 0.22 * air.edge.clamp(-2., 2.);
            let (mut sum, mut per, mut high) = (wet, 14., 1.);
            for octave in 0..5 {
                // Each one goes its own way through the noise.
                let way = [0.9, 0.31, -0.44].map(|k| k * far * (1. + f64::from(octave)));
                sum += high * noise(from_fn(|k| (up[k] * per + way[k]) as f32));
                per *= 2.03;
                high *= 0.65;
            }
            sum
        };
        (0..wide * wide / 2).into_par_iter().map(one).collect()
    }
}

/// Column and row of a direction, whole numbers in the middle of a place.
fn place([x, y, z]: V3, wide: usize) -> [f32; 2] {
    let lat = y.atan2(x.hypot(z));
    let lon = (-z).atan2(x);
    [lon + PI, lat + PI / 2.].map(|a| (a / TAU * wide as f64 - 0.5) as f32)
}
/// The index of a place that may lie beyond an edge or a pole.
fn index(wide: usize, i: i32, j: i32) -> usize {
    let (wide, high) = (wide as i32, wide as i32 / 2);
    let (i, j) = match j {
        j if j < 0 => (i + high, -1 - j),
        j if j >= high => (i + high, 2 * high - 1 - j),
        j => (i, j),
    };
    (j * wide + i.rem_euclid(wide)) as usize
}
fn north(lat: f64, lon: f64) -> V3 {
    [-lat.sin() * lon.cos(), lat.cos(), lat.sin() * lon.sin()]
}

/// Smooth noise between -1 and 1 with one hill or hole in each cube of width 1 (Perlin 2002).
fn noise(at: [f32; 3]) -> f32 {
    let cell = at.map(|v| v.floor() as i32);
    let within: [f32; 3] = from_fn(|k| at[k] - cell[k] as f32);
    let ease = within.map(|t| t * t * t * (t * (t * 6. - 15.) + 10.));
    let corner = |c: [i32; 3]| {
        let mut h = 0u32;
        for k in 0..3 {
            h = (h ^ (cell[k] + c[k]) as u32).wrapping_mul(0x9E37_79B1);
            h ^= h >> 15;
        }
        let d: [f32; 3] = from_fn(|k| within[k] - c[k] as f32);
        let (u, v) = match h % 12 {
            0..4 => (d[0], d[1]),
            4..8 => (d[0], d[2]),
            _ => (d[1], d[2]),
        };
        (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
    };
    let mix = |a: f32, b: f32, s: f32| a + (b - a) * s;
    let edge = |y: i32, z: i32| mix(corner([0, y, z]), corner([1, y, z]), ease[0]);
    let face = |z: i32| mix(edge(0, z), edge(1, z), ease[1]);
    mix(face(0), face(1), ease[2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::{Climate, earth};
    use crate::{Planet, passing};

    #[test]
    fn ice_comes_from_cold_water_high_up() {
        let cloud = Layer {
            temperature: 225.,
            height: 9000.,
            cover: 0.25,
            water: 0.01,
            ..Layer::default()
        };
        assert_eq!(cirrus(&[cloud]), [0.25, 0.5]);
        assert_eq!(cirrus(&[cloud, cloud]), [0.4375, 4. / 7.]);
        assert_eq!(
            cirrus(&[Layer {
                temperature: 250.,
                ..cloud
            }]),
            [0.; 2]
        );
        assert_eq!(
            cirrus(&[Layer {
                height: 1500.,
                ..cloud
            }]),
            [0.; 2]
        );
        assert_eq!(cirrus(&[Layer { water: 0., ..cloud }]), [0.25, 0.]);
    }

    #[test]
    fn low_pressure_feeds_the_front_and_wind_sets_its_streets() {
        let wide = WIDE / COARSE;
        let mut sky = Shroud::blank(wide, 6.371e6, 0.);
        sky.large = vec![Large::default(); wide * wide / 2];
        let i = wide * (wide / 4) + wide / 2;
        let dry = sky.source(0.);
        sky.large[i].lift = 1.;
        sky.large[i].wind = [0., 5., -12.];
        let wet = sky.source(0.);
        assert!(wet[i] > dry[i]);
        assert_eq!(wet[i + 1], dry[i + 1]);
        let [_, _, u, v] = sky.shown().ice[i];
        let unpack = |byte: u8| f64::from(byte) * 80. / 255. - 40.;
        assert!((unpack(u) - 12.).abs() < 0.2);
        assert!((unpack(v) - 5.).abs() < 0.2);
    }

    /// As much of the planet is under clouds as the weather says, and they lie in bands and
    /// around lows of some hundred kilometres, not in the cells of the weather.
    #[test]
    fn the_planet_has_the_clouds_of_its_weather() {
        let clock = 100. * 86_400.;
        let weather = passing::earth(clock).starting(clock);
        let shown = Shroud::new(&weather, 6.371e6).shown();
        let (mut says, mut has, mut all) = (0., 0., 0.);
        let mut apart = 0f64;
        for j in 0..90 {
            let lat = (f64::from(j) + 0.5) * 2. - 90.;
            for i in 0..90 {
                let lon = f64::from(i) * 4. - 180.;
                let area = lat.to_radians().cos();
                let up = at(lat.to_radians(), lon.to_radians());
                let layers = weather.over(lat, lon).layers;
                let clear = layers.iter().fold(1., |clear, l| clear * (1. - l.cover));
                let here = shown.cover(up);
                says += area * (1. - clear);
                has += area * here;
                all += area;
                let next = shown.cover(at(lat.to_radians(), (lon + 2.).to_radians()));
                apart = apart.max((here - next).abs());
            }
        }
        let [says, has] = [says, has].map(|v| v / all);
        assert!((says - has).abs() < 0.06, "{says} and {has}");
        assert!((0.4..0.8).contains(&has) && apart > 0.8);
    }
    #[test]
    fn its_clouds_go_on_without_a_wait() {
        let clock = 20. * 86_400.;
        let small = Weather::new(&Planet::earth(), Climate::earth(), 6, earth()).unwrap();
        let mut some = Shrouded::new(small.starting(clock - 7200.), 6.371e6, clock);
        let share = |some: &mut Shrouded, clock, wait| some.at(clock, wait).map(|s| s.1);
        assert!((0. ..=1.).contains(&share(&mut some, clock, true).unwrap()));
        let later = clock + 5.5 * Weather::LONGEST;
        assert_eq!(share(&mut some, later, false), Some(1.));
        assert!(share(&mut some, later, true).unwrap() < 1.);
    }
}
