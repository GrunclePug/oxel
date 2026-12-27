//! A moving window on the weather in coordinates that travel with the wind.
//! The same column is shared by all levels of a convective cloud. Disturbances
//! inside it have their own height and resolution (see [`super::bricks`]).
use crate::outlook::Clouds;

/// 409.6 km across, beyond even the farthest view of the low clouds.
pub const TILES: usize = 64;
pub const SIDE: usize = 2;
pub const STRIDE: usize = SIDE + 1;
const STEP: f64 = super::bricks::WIDTH * 4.;
pub const WIDTH: f64 = STEP * SIDE as f64;
pub type Tile = [i64; 2];
pub type Patch = [f32; STRIDE * STRIDE];

#[derive(Default)]
struct Entry {
    key: Option<Tile>,
    wet: Option<Box<Patch>>,
}

/// Only visible tiles need weather. The window uses Euclidean remainders,
/// including across zero. A clear tile has no column allocation.
pub struct Fields {
    tiles: Vec<Entry>,
    centre: Option<Tile>,
    weather: Option<(i64, i32, bool, usize)>,
    seed: [f64; 2],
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
        planet: Option<&dyn Fn([f64; 2]) -> f64>,
        mut upload: impl FnMut(Tile, Option<&Patch>),
    ) {
        let centre = tile(eye);
        let age = clouds.pattern.age();
        let weather = (
            (age / 300.).floor() as i64,
            if clouds.cover > 0. {
                (clouds.cover * 20.).round().max(1.) as i32
            } else {
                0
            },
            planet.is_some(),
            clouds.pattern.largest(),
        );
        let fresh = self.weather != Some(weather);
        if !fresh && self.centre == Some(centre) {
            return;
        }
        self.weather = Some(weather);
        self.centre = Some(centre);
        // Hold the phase fixed within the weather interval. The origin
        // continues to drift every frame in Clouds::within.
        let mut snapshot = clouds.clone().ago(age.rem_euclid(300.));
        let origin = snapshot.within(oxel_systems::Location::default());
        snapshot.cover = f64::from(weather.1) / 20.;
        let sample = |at: [f64; 2]| {
            if snapshot.cover <= 0. {
                return 0.;
            }
            let there = planet.map(|read| read([at[0] - origin[0], at[1] - origin[1]]));
            let p = [0, 1].map(|k| at[k] + self.seed[k]);
            // Keep the long waves in the same place as the rain. Only
            // the variation inside a weather system uses the local seed.
            let far = if there.is_some() { 135e3 } else { 45e3 };
            let much = snapshot.at_large(at, far, there);
            if much < 0.06 {
                return 0.;
            }
            let local = crate::pattern::below(snapshot.pattern.favours(p, 0.5, 0.));
            let swing = (1. - snapshot.cover) * 0.85;
            (much * (1. + swing * (local - 0.5))).clamp(0., 2.) as f32
        };
        let low = centre.map(|v| v - TILES as i64 / 2);
        for j in 0..TILES as i64 {
            for i in 0..TILES as i64 {
                let key = [low[0] + i, low[1] + j];
                let entry = &mut self.tiles[index(key)];
                if !fresh && entry.key == Some(key) {
                    continue;
                }
                let patch = std::array::from_fn(|n| {
                    let offset = [n % STRIDE, n / STRIDE];
                    sample([0, 1].map(|k| (key[k] * SIDE as i64 + offset[k] as i64) as f64 * STEP))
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
    fn clear_air_has_no_cells_and_does_no_uploads() {
        let mut fields = Fields::new(2);
        let mut sky = Clouds::default();
        fields.follow([0.; 2], &sky, None, |_, _| {
            panic!("a new texture is already clear")
        });
        assert!(fields.tiles.iter().all(|e| e.wet.is_none()));
        sky.cover = 0.6;
        let mut wet = 0;
        fields.follow([0.; 2], &sky, None, |_, p| wet += usize::from(p.is_some()));
        assert!(wet > 0);
        sky.cover = 0.;
        let mut cleared = 0;
        fields.follow([0.; 2], &sky, None, |_, p| {
            cleared += usize::from(p.is_none())
        });
        assert_eq!(wet, cleared);
    }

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

    #[test]
    fn tiles_meet_and_rebuild_without_a_trace_of_the_camera() {
        let mut sky = Clouds::default();
        sky.cover = 0.45;
        let mut fields = Fields::new(15);
        let load = |fields: &mut Fields, x| fields.follow([x, 0.], &sky, None, |_, _| {});
        load(&mut fields, 0.);
        fields.follow([3., 3.], &sky, None, |_, _| panic!("unchanged"));
        let probes = [-WIDTH, 0., WIDTH].map(|x| [x, -313.]);
        let before = probes.map(|p| fields.at(p));
        assert!(before.iter().any(|v| *v > 0.));
        for [x, y] in probes {
            assert!((fields.at([x - 1e-4, y]) - fields.at([x + 1e-4, y])).abs() < 1e-5);
        }
        load(&mut fields, -500e3);
        load(&mut fields, 0.);
        assert_eq!(before, probes.map(|p| fields.at(p)));
        let mut other = Fields::new(16);
        load(&mut other, 0.);
        assert_ne!(before, probes.map(|p| other.at(p)));
    }
}
