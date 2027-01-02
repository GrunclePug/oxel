//! What a planet is covered with, and one chart of it as the ground of a world.
use crate::{Chart, Planet};
use glam::DVec3;
use oxel_ground::{Column, Geology, Location};
use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// The ground of a whole planet: a function from a normal to a column of soil.
/// The near ground, the far picture and the height below a ship all ask it, so
/// nothing jumps when a place comes closer. Heights count from the ellipsoid.
///
/// `oxel_space::terrain` makes such planets. [`Rough`] is a plain one to start with.
pub trait Relief: Send + Sync {
    fn column(&self, up: DVec3) -> Column;
    /// Only the height of solid ground or snow. `detail` in metres says which
    /// waves nobody will see, and a relief may leave them out.
    fn height(&self, up: DVec3, _detail: f64) -> f64 {
        self.column(up).height
    }
    /// The level of the sea, where there is one.
    fn sea(&self) -> Option<f64> {
        None
    }
    /// Its shortest waves, m, if a column stands for its neighbours too. The
    /// ground is then worked out five times in each such wave, and smooth
    /// between. 0 where every cell of [`oxel_ground::CELL`] has to be asked for.
    fn finest(&self) -> f64 {
        0.
    }
    /// No ground is higher, m.
    fn highest(&self) -> f64;
    /// Colour of the ground from far away, linear.
    fn colour(&self, up: DVec3) -> [f32; 3];
    /// Air temperature at the ground in °C.
    fn temperature(&self, _up: DVec3) -> f64 {
        12.
    }
}

impl<R: Relief + ?Sized> Relief for Arc<R> {
    fn column(&self, up: DVec3) -> Column {
        (**self).column(up)
    }
    fn height(&self, up: DVec3, detail: f64) -> f64 {
        (**self).height(up, detail)
    }
    fn sea(&self) -> Option<f64> {
        (**self).sea()
    }
    fn finest(&self) -> f64 {
        (**self).finest()
    }
    fn highest(&self) -> f64 {
        (**self).highest()
    }
    fn colour(&self, up: DVec3) -> [f32; 3] {
        (**self).colour(up)
    }
    fn temperature(&self, up: DVec3) -> f64 {
        (**self).temperature(up)
    }
}

/// One chart of a planet as endless ground for a [`Domain`](oxel_ground::Domain).
/// It covers the whole lattice, also where a neighbour owns the ground: 5 km
/// beyond its border a metre is wrong by less than 0.2 mm.
pub struct ChartGround {
    pub relief: Arc<dyn Relief>,
    pub chart: Chart,
    pub start: Location,
    /// Cells from one column that the relief works out to the next.
    step: i128,
    /// Which ground this is among all, for [`NODES`].
    id: u64,
}

/// Columns that a thread worked out last. A fast ship asks for thousands of
/// cells in a tick, and 64 of them share a node.
type Node = Option<(u64, [i128; 2], Column)>;
const KEPT: usize = 2048;
thread_local!(static NODES: RefCell<Vec<Node>> = RefCell::new(vec![None; KEPT]));

impl ChartGround {
    /// # Panics
    /// If the planet has no ground.
    pub fn new(planet: &Planet, chart: Chart, start: Location) -> Self {
        let relief = planet
            .relief
            .clone()
            .unwrap_or_else(|| panic!("{} has no ground", planet.name));
        Self::of(relief, chart, start)
    }
    /// The same from a relief without a planet around it.
    pub fn of(relief: Arc<dyn Relief>, chart: Chart, start: Location) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let most = relief.finest() / 5. / oxel_ground::CELL;
        let step = [8, 4, 2]
            .into_iter()
            .find(|s| f64::from(*s) <= most)
            .unwrap_or(1)
            .into();
        Self {
            relief,
            chart,
            start: start.on(0),
            step,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
    fn node(&self, nodes: &mut [Node], at: [i128; 2]) -> Column {
        let slot = (at[0].rem_euclid(32) * 64 + at[1].rem_euclid(64)) as usize;
        match &nodes[slot] {
            Some((id, place, column)) if (*id, *place) == (self.id, at) => *column,
            _ => {
                let column = self
                    .relief
                    .column(self.chart.cell(at.map(|c| c * self.step)));
                nodes[slot] = Some((self.id, at, column));
                column
            }
        }
    }
}

impl Geology for ChartGround {
    fn column(&self, cell: [i128; 2]) -> Column {
        if self.step == 1 {
            return self.relief.column(self.chart.cell(cell));
        }
        let first = cell.map(|c| c.div_euclid(self.step));
        let [x, z] = cell.map(|c| c.rem_euclid(self.step) as f64 / self.step as f64);
        NODES.with_borrow_mut(|nodes| {
            // A cubic through four nodes each way, so that slopes have no steps.
            let cubic = |t: f64| {
                [
                    t * (-0.5 + t * (1. - 0.5 * t)),
                    1. + t * t * (1.5 * t - 2.5),
                    t * (0.5 + t * (2. - 1.5 * t)),
                    t * t * (0.5 * t - 0.5),
                ]
            };
            let (wx, wz) = (cubic(x), cubic(z));
            let mut height = 0.;
            let mut inner = [Column::default(); 4];
            for i in 0..4 {
                for k in 0..4 {
                    let c = self.node(nodes, [first[0] + i as i128 - 1, first[1] + k as i128 - 1]);
                    height += wx[i] * wz[k] * c.height;
                    if (1..3).contains(&i) && (1..3).contains(&k) {
                        inner[(i - 1) * 2 + k - 1] = c;
                    }
                }
            }
            // What lies on it goes straight from node to node and stays positive.
            let share = [(1. - x) * (1. - z), (1. - x) * z, x * (1. - z), x * z];
            let mix = |f: &dyn Fn(&Column) -> f64| {
                inner.iter().zip(share).map(|(c, s)| s * f(c)).sum::<f64>()
            };
            let near = &inner[usize::from(x >= 0.5) * 2 + usize::from(z >= 0.5)];
            let level = |c: &Column| c.water_level.unwrap_or(0.);
            Column {
                height,
                soil: std::array::from_fn(|i| mix(&|c| c.soil[i])),
                compaction: mix(&|c| c.compaction),
                firmness: mix(&|c| c.firmness),
                moisture: mix(&|c| c.moisture),
                water_level: if inner.iter().all(|c| c.water_level.is_some()) {
                    Some(mix(&level))
                } else {
                    near.water_level
                },
                snow_depth: mix(&|c| c.snow_depth),
                snow_density: mix(&|c| c.snow_density),
                snow_bond: mix(&|c| c.snow_bond),
                snow_grain_mm: mix(&|c| c.snow_grain_mm),
                snow_water: mix(&|c| c.snow_water),
                asphalt: mix(&|c| c.asphalt),
                turf: std::array::from_fn(|i| mix(&|c| c.turf[i])),
                crowns: mix(&|c| c.crowns),
                strand: mix(&|c| c.strand),
                hardness: mix(&|c| c.hardness),
                joints: mix(&|c| c.joints),
                steepest: inner.iter().map(|c| c.steepest).fold(0., f64::max),
            }
        })
    }
    fn temperature(&self) -> f64 {
        self.relief
            .temperature(self.chart.up(self.start.on(self.chart.id)))
    }
    fn spawn(&self) -> Location {
        self.start
    }
    fn fetch(&self) -> f64 {
        200_000.
    }
}

/// Procedural hills and craters, as a lightweight alternative to `oxel_space::terrain`.
#[derive(Clone, Copy, Debug)]
pub struct Rough {
    pub radius: f64,
    /// Height of the largest waves, m, and how much of it a wave of half the
    /// length keeps.
    pub tall: f64,
    pub keep: f64,
    /// Longest wave, m.
    pub long: f64,
    /// Craters per octave and area, 0 for none.
    pub craters: f64,
    pub sea: Option<f64>,
    /// Gravel, sand, dirt and mud on the rock, m.
    pub soil: [f64; 4],
    pub colour: [f32; 3],
}

impl Rough {
    /// Plains, hills and seas.
    pub fn earth() -> Self {
        Self {
            radius: 6378137.,
            tall: 2200.,
            keep: 0.46,
            long: 2.4e6,
            craters: 0.,
            sea: Some(0.),
            soil: [0.05, 0.15, 0.5, 0.],
            colour: [0.09, 0.13, 0.05],
        }
    }
    /// Craters in fine sand.
    pub fn moon() -> Self {
        Self {
            radius: 1737.4e3,
            tall: 900.,
            keep: 0.42,
            long: 9e5,
            craters: 1.,
            sea: None,
            soil: [0.02, 0.9, 0., 0.],
            colour: [0.12, 0.115, 0.105],
        }
    }
    pub fn mars() -> Self {
        Self {
            radius: 3396190.,
            tall: 1800.,
            keep: 0.44,
            long: 1.6e6,
            craters: 0.6,
            sea: None,
            soil: [0.1, 0.6, 0., 0.],
            colour: [0.33, 0.13, 0.05],
        }
    }
    fn relief(&self, up: DVec3, detail: f64) -> f64 {
        let at = up * self.radius;
        let (mut long, mut tall, mut h, mut k) = (self.long, self.tall, 0., 0_u32);
        // Shorter waves than a truck belong to the soil and not to the land.
        while long > detail.max(6.) {
            h += tall * noise(at / long, k);
            if self.craters > 0. && long < 3e5 {
                h += self.crater(at, long, k);
            }
            long *= 0.5;
            tall *= self.keep;
            // Even hills are not cliffs.
            tall = tall.min(long * 0.05);
            k += 1;
        }
        h
    }
    /// Bowls with a rim, at most one in each cell of a grid three times as wide.
    fn crater(&self, at: DVec3, wide: f64, k: u32) -> f64 {
        let cell = 3. * wide;
        let g = (at / cell - 0.5).floor();
        let mut h = 0.;
        for n in 0..8 {
            let near = g + DVec3::new(f64::from(n & 1), f64::from(n >> 1 & 1), f64::from(n >> 2));
            let [x, y, z, chance] = hash(near, k + 977);
            let middle = (near + DVec3::new(x, y, z)) * cell;
            let far = middle.length();
            // Only what lies close to the ground counts, so that no crater
            // reaches a point that does not look into its cell.
            if chance > self.craters || (far - at.length()).abs() > 0.13 * cell {
                continue;
            }
            let across = wide * (0.6 + 0.4 * z);
            let d = middle.distance(at * (far / at.length())) / (0.5 * across);
            // Pike 1977: a fifth of the width, and less where it is above 15 km.
            let deep = (0.2 * across).min(1044. * (across / 1e3).powf(0.301));
            // Most are old and worn.
            h += deep * (0.2 + 0.8 * chance / self.craters * x) * bowl(d);
        }
        h
    }
}
/// A crater of radius 1 and depth 1, with a rim of a fifth of it.
fn bowl(d: f64) -> f64 {
    if d < 1. {
        let s = d * d;
        -0.8 + s * (1.6 - 0.6 * s)
    } else {
        // Falls to nothing at 2.2 with an even slope.
        let s = ((2.2 - d) / 1.2).clamp(0., 1.);
        0.2 * s * s * s
    }
}
/// Four even numbers from 0 to 1 for a corner of a grid.
fn hash(g: DVec3, k: u32) -> [f64; 4] {
    let mut z = 0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(u64::from(k) + 1);
    for v in [g.x, g.y, g.z] {
        z = (z ^ (v as i64 as u64)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z ^= z >> 29;
    }
    z = z.wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 32;
    [0, 16, 32, 48].map(|s| (z >> s & 0xffff) as f64 / 65535.)
}
/// Smooth noise from -1 to 1 with waves of about one cell (Perlin's, with
/// slopes from the hash).
fn noise(p: DVec3, k: u32) -> f64 {
    let g = p.floor();
    let f = p - g;
    let u = f * f * f * (f * (f * 6. - 15.) + 10.);
    let mut sum = 0.;
    for n in 0..8 {
        let c = DVec3::new(f64::from(n & 1), f64::from(n >> 1 & 1), f64::from(n >> 2));
        let r = hash(g + c, k);
        let slope = DVec3::new(r[0], r[1], r[2]) * 2. - 1.;
        let w = c * u + (1. - c) * (1. - u);
        sum += w.x * w.y * w.z * slope.dot(f - c);
    }
    1.4 * sum
}

impl Relief for Rough {
    fn column(&self, up: DVec3) -> Column {
        let height = self.relief(up, 0.);
        let wet = self.sea.is_some_and(|s| height < s + 0.5);
        Column {
            height,
            soil: self.soil,
            moisture: if self.sea.is_none() {
                0.
            } else if wet {
                0.9
            } else {
                0.2
            },
            water_level: self.sea,
            ..Column::default()
        }
    }
    fn height(&self, up: DVec3, detail: f64) -> f64 {
        self.relief(up, detail)
    }
    fn sea(&self) -> Option<f64> {
        self.sea
    }
    fn finest(&self) -> f64 {
        6.
    }
    fn highest(&self) -> f64 {
        // Waves and rims together, never all at once.
        2. * self.tall + if self.craters > 0. { 2e3 } else { 0. }
    }
    fn colour(&self, up: DVec3) -> [f32; 3] {
        let h = self.relief(up, 2e3);
        if self.sea.is_some_and(|s| h < s) {
            return [0.01, 0.03, 0.07];
        }
        // Lighter where it is high, and never quite even.
        let light =
            0.8 + 0.5 * (h / self.tall).clamp(-0.6, 1.) + 0.2 * noise(up * self.radius / 4e4, 31);
        self.colour.map(|c| c * light as f32)
    }
}
