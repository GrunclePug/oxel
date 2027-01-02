//! A moving window on the weather in coordinates that travel with the wind.
//! The same column is shared by all levels of a convective cloud. Disturbances
//! inside it have their own height and resolution (see [`super::bricks`]).
use crate::outlook::Clouds;
use rayon::prelude::*;

/// 409.6 km across, beyond even the farthest view of the low clouds.
pub const TILES: usize = 64;
pub const SIDE: usize = 4;
pub const STRIDE: usize = SIDE + 1;
const NODES: usize = TILES * SIDE + 1;
const STEP: f64 = super::bricks::WIDTH * 2.;
pub const WIDTH: f64 = STEP * SIDE as f64;
pub type Tile = [i64; 2];
pub type Patch = [f32; STRIDE * STRIDE];

#[derive(Default)]
struct Entry {
    key: Option<Tile>,
    wet: Option<Box<Patch>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Weather {
    phase: i64,
    cover: i32,
    planet: bool,
    largest: usize,
    wind: [i8; 2],
}

/// Only visible tiles need weather. The window uses Euclidean remainders,
/// including across zero. A clear tile has no column allocation.
pub struct Fields {
    tiles: Vec<Entry>,
    centre: Option<Tile>,
    weather: Option<Weather>,
    seed: [f64; 2],
    nodes: Vec<f32>,
}

fn index([i, j]: Tile) -> usize {
    i.rem_euclid(TILES as i64) as usize + TILES * j.rem_euclid(TILES as i64) as usize
}
fn tile(at: [f64; 2]) -> Tile {
    at.map(|v| (v / WIDTH).floor() as i64)
}

impl Fields {
    pub fn new(seed: u32) -> Self {
        Self {
            tiles: (0..TILES * TILES).map(|_| Entry::default()).collect(),
            centre: None,
            weather: None,
            nodes: vec![0.; NODES * NODES],
            seed: [seed & 65535, seed >> 16].map(|s| f64::from(s) * 7919.),
        }
    }

    /// A new chart or a replacement of the planetary weather.
    pub fn invalidate(&mut self) {
        self.weather = None;
    }

    /// The planet sampler takes east and north distances from the chart origin.
    /// One weather snapshot for all borders, including when a tile comes back.
    pub fn follow(
        &mut self,
        eye: [f64; 2],
        clouds: &Clouds,
        planet: Option<&(dyn Fn([f64; 2]) -> f64 + Sync)>,
        mut upload: impl FnMut(Tile, Option<&Patch>),
    ) {
        let centre = tile(eye);
        let age = clouds.pattern.age();
        // Stronger winds advect faster but do not stretch the rolls any
        // farther. The key and the samples must use the same direction.
        let [u, v] = clouds.order().drift;
        let speed = u.hypot(v).max(4.);
        let weather = Weather {
            phase: (age / 300.).floor() as i64,
            cover: if clouds.cover > 0. {
                (clouds.cover * 20.).round().max(1.) as i32
            } else {
                0
            },
            planet: planet.is_some(),
            largest: clouds.pattern.largest(),
            wind: [u, v].map(|s| (8. * s / speed).round() as i8),
        };
        let fresh = self.weather != Some(weather);
        if !fresh && self.centre == Some(centre) {
            return;
        }
        let wind = weather.wind.map(|v| f64::from(v) * 0.5);
        self.weather = Some(weather);
        self.centre = Some(centre);
        // Hold the phase fixed within the weather interval. The origin
        // continues to drift every frame in Clouds::within.
        let mut snapshot = clouds.clone().ago(age.rem_euclid(300.));
        let origin = snapshot.within(oxel_systems::Location::default());
        snapshot.cover = f64::from(weather.cover) / 20.;
        let sample = |at: [f64; 2]| {
            if snapshot.cover <= 0. {
                return 0.;
            }
            let offset = [0, 1].map(|k| at[k] - origin[k]);
            let there = planet.map(|read| read(offset));
            let p = [0, 1].map(|k| at[k] + self.seed[k]);
            // Keep the long waves in the same place as the rain. Only
            // the variation inside a weather system uses the local seed.
            // A local override belongs to its chart, not to the observer.
            // Out beyond the chart a front is the same one from any height.
            let radius = offset[0].hypot(offset[1]);
            let far = if there.is_some() {
                if weather.largest == 0 {
                    205e3 + radius
                } else {
                    // Keep the requested fraction throughout the local
                    // chart. Across the next 75 km the forecast wins.
                    135e3 + (radius - 45e3).max(0.) * (115. / 75.)
                }
            } else {
                45e3
            };
            let much = snapshot.at_large(at, far, there);
            if much < 0.06 {
                return 0.;
            }
            let local = snapshot.pattern.rolls(p, wind);
            // Dry downdrafts open gaps between neighbouring streets.
            // In overcast weather they cannot break the whole layer.
            // Close to the chart origin the convection already resolves
            // individual streets. Farther out, leave room between banks
            // even where the planetary layer fills in a whole sheet.
            let resolved = if weather.largest > 0 {
                ((radius - 5e3) / 20e3).clamp(0., 1.)
            } else {
                1.
            };
            // Rolls several streets across collect the smaller ones
            // into banks. Keep the origin of both in the moving air.
            let bank = snapshot.pattern.rolls(p.map(|v| v * 0.28), wind);
            let rising = local + 0.85 * resolved * bank;
            let swing = (1. - snapshot.cover) * (0.42 + 1.38 * resolved);
            (much * (1. + swing * rising.tanh())).clamp(0., 2.) as f32
        };
        let low = centre.map(|v| v - TILES as i64 / 2);
        // A full rebuild shares every edge and corner. When the eye
        // crosses one border, sample just the incoming strip as before.
        if fresh {
            self.nodes
                .par_chunks_mut(NODES)
                .enumerate()
                .for_each(|(y, row)| {
                    for (x, v) in row.iter_mut().enumerate() {
                        let at = [x, y];
                        *v = sample(
                            [0, 1].map(|k| (low[k] * SIDE as i64 + at[k] as i64) as f64 * STEP),
                        );
                    }
                });
        }
        for j in 0..TILES as i64 {
            for i in 0..TILES as i64 {
                let key = [low[0] + i, low[1] + j];
                let entry = &mut self.tiles[index(key)];
                if !fresh && entry.key == Some(key) {
                    continue;
                }
                let patch = std::array::from_fn(|n| {
                    let offset = [n % STRIDE, n / STRIDE];
                    if fresh {
                        self.nodes[(j as usize * SIDE + offset[1]) * NODES
                            + i as usize * SIDE
                            + offset[0]]
                    } else {
                        sample(
                            [0, 1].map(|k| (key[k] * SIDE as i64 + offset[k] as i64) as f64 * STEP),
                        )
                    }
                });
                entry.key = Some(key);
                if patch.iter().any(|v| *v > 0.) {
                    if entry.wet.as_deref() == Some(&patch) {
                        continue;
                    }
                    if let Some(v) = entry.wet.as_deref_mut() {
                        *v = patch;
                    } else {
                        entry.wet = Some(Box::new(patch));
                    }
                } else if entry.wet.take().is_none() {
                    continue;
                }
                upload(key, entry.wet.as_deref());
            }
        }
    }

    /// The same bilinear sample as the atlas, for light on the ground.
    pub fn at(&self, at: [f64; 2]) -> f64 {
        let key = tile(at);
        let entry = &self.tiles[index(key)];
        if entry.key != Some(key) {
            return 0.;
        }
        let Some(patch) = entry.wet.as_deref() else {
            return 0.;
        };
        let p = at.map(|v| v.rem_euclid(WIDTH) / STEP);
        let [x, y] = p.map(|v| (v as usize).min(SIDE - 1));
        let [s, t] = [p[0] - x as f64, p[1] - y as f64];
        let row = |j: usize| {
            let i = x + STRIDE * j;
            f64::from(patch[i]) * (1. - s) + f64::from(patch[i + 1]) * s
        };
        row(y) * (1. - t) + row(y + 1) * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_planet_sample_is_independent_of_the_observer() {
        let mut sky = Clouds::default();
        sky.cover = 0.5;
        let planet = |[x, _]: [f64; 2]| (x / 20000. + 0.5).clamp(0., 1.);
        let mut a = Fields::new(42);
        let mut b = Fields::new(42);
        a.follow([-40e3, 0.], &sky, Some(&planet), |_, _| {});
        b.follow([40e3, 0.], &sky, Some(&planet), |_, _| {});
        for i in -3..=3 {
            let p = [f64::from(i) * WIDTH, 0.];
            assert_eq!(a.at(p), b.at(p));
        }
    }
}
