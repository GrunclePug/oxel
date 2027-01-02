//! The coarse globe, made once from a seed: plates, crust, uplift, sea floor,
//! climate, and the rivers of the whole planet solved together.
use crate::terrain::law::{self, Ground};
use crate::terrain::noise::{self, fbm, hash, ramp, unit, warp};
use crate::terrain::sphere::*;
use crate::terrain::store::{Progress, Step};
use oxel_ground::sky::{Orbit, climate::Balance, planet::EARTH};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Mutex;
use std::sync::atomic::{
    AtomicU8, AtomicU32,
    Ordering::{AcqRel, Relaxed},
};

/// Causes at one place, smooth enough to interpolate between cells.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Cause {
    /// Surface that would stand here without any erosion since, in metres.
    pub top: f32,
    /// Rock uplift in mm per year. Negative where the crust sinks.
    pub lift: f32,
    /// Distance from the edge of the continent in km, negative at sea.
    pub inland: f32,
    /// Distance across the nearest young or old mountain belt in km.
    pub across: f32,
    /// How much folds and faults shape the land, 0 to 1.
    pub fold: f32,
    /// Flat-lying beds of hard and soft rock, 0 to 1.
    pub beds: f32,
    /// Rain in m per year, and mean air temperature at sea level in °C.
    pub rain: f32,
    pub warm: f32,
    /// Half the annual range of air temperature, K.
    pub swing: f32,
}
pub const CAUSES: usize = 9;
impl Cause {
    pub fn array(self) -> [f32; CAUSES] {
        [
            self.top,
            self.lift,
            self.inland,
            self.across,
            self.fold,
            self.beds,
            self.rain,
            self.warm,
            self.swing,
        ]
    }
    pub fn from(a: [f32; CAUSES]) -> Self {
        let [top, lift, inland, across, fold, beds, rain, warm, swing] = a;
        Self {
            top,
            lift,
            inland,
            across,
            fold,
            beds,
            rain,
            warm,
            swing,
        }
    }
}

/// Percent of the work that are done when the climate and the rivers begin, and
/// when the rivers end. Measured.
const CLIMATE: u32 = 13;
const RIVERS: [u32; 2] = [16, 95];
/// First level at which rivers are led to the sea.
const FIRST: u8 = 7;
/// Rounds for the rivers of a level, and what one of them costs in cells. The
/// steps that wait for each other cost as much as these cells do.
fn rounds(level: u8) -> usize {
    if level == FIRST { 40 } else { 12 }
}
fn work(level: u8) -> usize {
    rounds(level) * (count(level) + 400_000)
}

/// A globe in the making. [`crate::terrain::store::Globe`] is what stays of it.
pub struct Draft {
    pub seed: u64,
    pub level: u8,
    pub sphere: Sphere,
    pub cause: Vec<Cause>,
    pub flow: Vec<Flow>,
    /// Slow noises of the ground in each cell.
    pub noise: Vec<[f32; law::SLOW - CAUSES]>,
}

/// One node of the drainage network.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flow {
    /// Height of the river bed, or of the ground where nothing flows.
    pub z: f32,
    /// Catchment in m², runoff in m³ per year, rock carried in m³ per year.
    pub area: f32,
    pub water: f32,
    pub load: f32,
    /// Level of the sea or lake at the end of its way, or of ground water
    /// under a dry basin.
    pub pool: f32,
    /// Height to which mud and sand have filled the drowned valley, if any.
    pub brim: f32,
    /// Where it drains: one of `DIRS`, or one of the constants below.
    pub to: u8,
}
impl Default for Flow {
    fn default() -> Self {
        Self {
            z: 0.,
            area: 0.,
            water: 0.,
            load: 0.,
            pool: 0.,
            brim: f32::MIN,
            to: 0,
        }
    }
}
/// A closed basin ends here.
pub const SINK: u8 = 8;
/// Deep sea floor, outside the network.
pub const DEEP: u8 = 9;

/// Area in m² at which a lake loses to the air what its rivers bring.
pub fn lake(f: &Flow, c: &Cause) -> f64 {
    let warm = c.warm as f64 - 0.0065 * f.z as f64;
    let dry = (0.075 * (warm + 3.)).clamp(0.2, 2.6) - c.rain as f64;
    f.water as f64 / dry.max(0.1)
}

struct Plate {
    seed: V3,
    weight: f64,
    /// Rotation in radians per Myr.
    spin: V3,
}

pub fn count(level: u8) -> usize {
    6usize << (2 * level)
}
pub fn index(id: Id) -> usize {
    ((id.face as usize) << (2 * id.level)) + ((id.j as usize) << id.level) + id.i as usize
}
pub fn id_of(level: u8, k: usize) -> Id {
    let m = (1usize << level) - 1;
    Id {
        level,
        face: (k >> (2 * level)) as u8,
        i: (k & m) as i32,
        j: ((k >> level) & m) as i32,
    }
}

fn direction(h: u64) -> V3 {
    let z = 2. * unit(h) - 1.;
    let a = std::f64::consts::TAU * unit(hash(h, 1));
    let r = (1. - z * z).sqrt();
    [r * a.cos(), r * a.sin(), z]
}

/// Points far from each other: the best of some tries for each new one.
fn spread(seed: u64, n: usize) -> Vec<V3> {
    let mut v: Vec<V3> = Vec::new();
    for k in 0..n {
        let best = (0..12)
            .map(|t| direction(hash(seed, (k * 64 + t) as u64)))
            .max_by(|&a, &b| {
                let near = |p: V3| v.iter().map(|&q| arc(p, q)).fold(f64::MAX, f64::min);
                near(a).total_cmp(&near(b))
            })
            .expect("there are twelve tries");
        v.push(best);
    }
    v
}

struct Tectonics {
    seed: u64,
    plates: Vec<Plate>,
    old: Vec<V3>,
    cores: Vec<(V3, V3, f64)>,
    hot: Vec<V3>,
    shore: f64,
}

/// What happens where two plates meet, stored at the cells along the border.
#[derive(Clone, Copy)]
struct Border {
    at: V3,
    /// Closing speed in cm per year, negative where they part.
    closing: f64,
    over: u8,
    /// Crust of the upper and of the lower plate at the border.
    land: [bool; 2],
    pole: V3,
}

impl Tectonics {
    fn new(seed: u64) -> Self {
        let mut plates = Vec::new();
        for (k, at) in spread(hash(seed, 1), 22).into_iter().enumerate() {
            let h = hash(seed, 100 + k as u64);
            // Seven large plates, then a tail of small ones (Bird 2003).
            let weight = if k < 7 {
                0.42 - 0.03 * k as f64
            } else {
                0.16 * unit(h) - 0.06
            };
            plates.push(Plate {
                seed: at,
                weight,
                spin: [0.; 3],
            });
        }
        // Continents: long blobs of old crust.
        let cores = spread(hash(seed, 7), 9)
            .into_iter()
            .enumerate()
            .map(|(k, p)| {
                let h = hash(seed, 200 + k as u64);
                let size = [0.75, 0.68, 0.55, 0.5, 0.42, 0.36, 0.3, 0.2, 0.16][k];
                (p, unit_tangent(p, direction(h)), size)
            })
            .collect();
        Self {
            seed,
            plates,
            old: spread(hash(seed, 8), 34),
            cores,
            hot: spread(hash(seed, 9), 14),
            shore: 0.,
        }
    }

    /// Plates turn as they are pulled: away from ridges in the open sea,
    /// towards trenches at its rim. Of many random sets of motions, take the
    /// one whose borders come closest to that.
    fn set_moving(&mut self) {
        let s = Sphere::new([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
        const L: u8 = 5;
        let n = count(L);
        let plate: Vec<u8> = (0..n)
            .into_par_iter()
            .map(|k| self.plate(s.centre(id_of(L, k))))
            .collect();
        let crust: Vec<f64> = (0..n)
            .into_par_iter()
            .map(|k| self.crust(s.centre(id_of(L, k))) - self.shore)
            .collect();
        let borders: Vec<(V3, V3, usize, usize, f64)> = (0..n)
            .filter_map(|k| {
                let id = id_of(L, k);
                let m = (0..4)
                    .step_by(2)
                    .filter_map(|d| s.neighbour(id, d))
                    .find(|&m| plate[index(m)] != plate[k])?;
                let p = s.centre(id);
                let (a, b) = (plate[k] as usize, plate[index(m)] as usize);
                let across = crate::terrain::sphere::unit(add(
                    unit_tangent(p, self.plates[b].seed),
                    unit_tangent(p, self.plates[a].seed),
                    -1.,
                ));
                Some((p, across, a, b, crust[k]))
            })
            .collect();
        let (seed, plates) = (self.seed, self.plates.len());
        let spins = move |t: u64| -> Vec<V3> {
            (0..plates)
                .map(|k| {
                    let h = hash(hash(seed ^ 0x5b, t), k as u64);
                    // 2 to 10 cm per year at the plate's own equator.
                    scale(
                        direction(h),
                        (2. + 8. * unit(hash(h, 2)).powi(2)) * 1e4 / RADIUS,
                    )
                })
                .collect()
        };
        let score = |t: u64| -> f64 {
            let w = spins(t);
            borders
                .iter()
                .map(|&(p, across, a, b, crust)| {
                    let closing = dot(scale(cross(add(w[a], w[b], -1.), p), RADIUS * 1e-4), across);
                    let c = (closing / 6.).clamp(-1., 1.);
                    // Ridges in the open sea, trenches near the continents,
                    // few rifts on land.
                    if crust < -0.2 {
                        -1.2 * c
                    } else if crust < 0.08 {
                        1.4 * c
                    } else {
                        -0.7 * c.max(0.) + 0.5 * c.min(0.)
                    }
                })
                .sum()
        };
        let best = (0..6000u64)
            .into_par_iter()
            .map(|t| (score(t), t))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("there are 6000 tries")
            .1;
        for (p, w) in self.plates.iter_mut().zip(spins(best)) {
            p.spin = w;
        }
    }

    fn plate(&self, p: V3) -> u8 {
        let q = warp(hash(self.seed, 11), p, 2.4e6, 6, 4.2e5);
        self.plates
            .iter()
            .enumerate()
            .map(|(k, s)| (arc(q, s.seed) / RADIUS - s.weight, k))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .expect("a planet has plates")
            .1 as u8
    }

    /// Positive on continental crust, about 1 deep inside.
    fn crust(&self, p: V3) -> f64 {
        let mut c: f64 = -1.;
        for &(at, long, size) in &self.cores {
            let d = arc(p, at) / RADIUS;
            let t = unit_tangent(at, p);
            let stretch = 1. + 0.45 * dot(t, long).powi(2) * 2. - 0.45;
            c = c.max(1. - d / (size * stretch));
        }
        c.max(-1.) + 0.6 * fbm(hash(self.seed, 12), p, 3.1e6, 9, 0.56)
    }

    /// Distance in km to the nearest border in the mosaic of old plates, and a
    /// strength in 0..1 that differs from border to border.
    fn suture(&self, p: V3) -> (f64, f64) {
        let q = warp(hash(self.seed, 13), p, 1.6e6, 5, 2.2e5);
        let mut near = [(f64::MAX, 0); 2];
        for (k, &s) in self.old.iter().enumerate() {
            let d = arc(q, s);
            if d < near[0].0 {
                near = [(d, k), near[0]];
            } else if d < near[1].0 {
                near[1] = (d, k);
            }
        }
        let (a, b) = (self.old[near[0].1], self.old[near[1].1]);
        let g = add(unit_tangent(q, a), unit_tangent(q, b), -1.);
        let km = (near[1].0 - near[0].0) / dot(g, g).sqrt().max(0.3) * 1e-3;
        let (lo, hi) = (near[0].1.min(near[1].1), near[0].1.max(near[1].1));
        // The side matters: old belts are not mirror images.
        let side = if near[0].1 == lo { 1. } else { -1. };
        (km * side, unit(hash(self.seed ^ 77, (lo * 64 + hi) as u64)))
    }
}

/// Direction from `p` towards `q` along the surface.
fn unit_tangent(p: V3, q: V3) -> V3 {
    let t = add(q, p, -dot(p, q));
    let l = dot(t, t).sqrt();
    if l > 1e-12 { scale(t, 1. / l) } else { [0.; 3] }
}

/// For every cell the nearest of some marked cells, within `keep`, and the
/// distance in km. Paths follow the grid, distances are straight.
pub fn nearest(
    s: &Sphere,
    level: u8,
    sources: &[(usize, V3)],
    keep: impl Fn(usize, usize) -> bool,
) -> Vec<(f32, u32)> {
    let mut best = vec![(f32::MAX, u32::MAX); count(level)];
    let centre: Vec<V3> = (0..best.len())
        .into_par_iter()
        .map(|k| s.centre(id_of(level, k)))
        .collect();
    let mut heap = BinaryHeap::new();
    for (n, &(k, _)) in sources.iter().enumerate() {
        best[k] = (0., n as u32);
        heap.push((Reverse(0u32), k as u32));
    }
    while let Some((Reverse(d), k)) = heap.pop() {
        let (known, source) = best[k as usize];
        if d > known.to_bits() {
            continue;
        }
        let id = id_of(level, k as usize);
        for e in 0..8 {
            let Some(m) = s.neighbour(id, e) else {
                continue;
            };
            let j = index(m);
            let least = f64::from(best[j].0);
            if known >= best[j].0 || !keep(k as usize, j) {
                continue;
            }
            // The straight way through the planet is shorter than the arc, and
            // found without a function of angles. Most cells end here.
            let from = sources[source as usize].1;
            let c = add(centre[j], from, -1.);
            if dot(c, c) * (RADIUS * 1e-3).powi(2) > least * least * (1. + 1e-5) {
                continue;
            }
            let far = (arc(centre[j], from) * 1e-3) as f32;
            let far = far.max(known);
            if far < best[j].0 {
                best[j] = (far, source);
                heap.push((Reverse(far.to_bits()), j as u32));
            }
        }
    }
    best
}

/// Smooth values between cells: quadratic B-splines, nine cells at a time.
pub fn blend<const N: usize>(
    s: &Sphere,
    level: u8,
    p: (u8, f64, f64),
    get: impl Fn(usize) -> [f32; N],
) -> [f32; N] {
    let (face, x, y) = p;
    let top = (1 << level) - 1;
    let (i, j) = (
        (x.floor() as i32).clamp(0, top),
        (y.floor() as i32).clamp(0, top),
    );
    let w = |t: f64| [0.5 * (1. - t) * (1. - t), 0.5 + t * (1. - t), 0.5 * t * t];
    let (wx, wy) = (w(x - i as f64), w(y - j as f64));
    let mut sum = [0.; N];
    let mut total = 0.;
    for (b, v) in wy.iter().enumerate() {
        for (a, u) in wx.iter().enumerate() {
            let at = Id {
                level,
                face,
                i: i + a as i32 - 1,
                j: j + b as i32 - 1,
            };
            let k = if (0..=top).contains(&at.i) && (0..=top).contains(&at.j) {
                at
            } else {
                match s.resolve(at) {
                    Some((m, _)) => m,
                    None => continue,
                }
            };
            let q = get(index(k));
            let w = (u * v) as f32;
            total += w;
            for n in 0..N {
                sum[n] += w * q[n];
            }
        }
    }
    sum.map(|v| v / total)
}

/// The same for one value, and how much it rises for each cell along both axes.
pub fn slant(s: &Sphere, level: u8, p: (u8, f64, f64), get: impl Fn(usize) -> f32) -> [f32; 3] {
    let (face, x, y) = p;
    let top = (1 << level) - 1;
    let [i, j] = [x, y].map(|v| (v.floor() as i32).clamp(0, top));
    let (x, y) = (x - f64::from(i), y - f64::from(j));
    let own = Id { level, face, i, j };
    let zero = get(index(own));
    // Behind a corner of the cube is nothing. It counts like the middle there.
    let near: [[f64; 3]; 3] = std::array::from_fn(|b| {
        std::array::from_fn(|a| {
            let at = Id {
                i: i + a as i32 - 1,
                j: j + b as i32 - 1,
                ..own
            };
            s.resolve(at)
                .map_or(0., |(m, _)| f64::from(get(index(m)) - zero))
        })
    });
    let w = |t: f64| [0.5 * (1. - t) * (1. - t), 0.5 + t * (1. - t), 0.5 * t * t];
    let d = |t: f64| [t - 1., 1. - 2. * t, t];
    let sum = |u: [f64; 3], v: [f64; 3]| {
        near.iter()
            .zip(v)
            .map(|(row, v)| v * row.iter().zip(u).map(|(z, u)| z * u).sum::<f64>())
            .sum::<f64>()
    };
    [
        zero + sum(w(x), w(y)) as f32,
        sum(d(x), w(y)) as f32,
        sum(w(x), d(y)) as f32,
    ]
}

/// Land without erosion above this height can hold basins that drain nowhere.
/// Fitted to the share of land that drains to no sea, `globe/closed_basin_share`.
const HIGH: f32 = 2800.;

/// Depth of sea floor `age` Myr after it left the ridge (GDH1, 1992).
fn depth(age: f64) -> f64 {
    if age < 20. {
        2600. + 365. * age.sqrt()
    } else {
        5651. - 2473. * (-0.0278 * age).exp()
    }
}

/// Median profile of real margins against distance from the shelf edge in km,
/// measured from ETOPO 2022.
fn wedge(km: f64) -> f64 {
    const P: [[f64; 2]; 9] = [
        [-40., -102.],
        [0., -180.],
        [10., -700.],
        [20., -1551.],
        [40., -2187.],
        [60., -2556.],
        [100., -2888.],
        [200., -3359.],
        [400., -3709.],
    ];
    line(&P, km)
}
fn line(p: &[[f64; 2]], x: f64) -> f64 {
    if x <= p[0][0] {
        return p[0][1];
    }
    for w in p.windows(2) {
        if x < w[1][0] {
            return w[0][1] + (w[1][1] - w[0][1]) * (x - w[0][0]) / (w[1][0] - w[0][0]);
        }
    }
    p[p.len() - 1][1] - 9. * (x - p[p.len() - 1][0])
}
fn hump(x: f64, at: f64, wide: f64) -> f64 {
    let t = (x - at) / wide;
    1. / (1. + t * t * (1. + t * t))
}
fn shelf(x: f64, from: f64, to: f64, soft: f64) -> f64 {
    ramp(from - soft, from + soft, x) * (1. - ramp(to - soft, to + soft, x))
}

impl Draft {
    pub fn new(seed: u64, level: u8) -> Self {
        Self::tell(seed, level, &Progress::new())
    }
    /// The same for somebody who shows how far it is.
    pub fn tell(seed: u64, level: u8, progress: &Progress) -> Self {
        Self::under(seed, level, progress, EARTH, Balance::default())
    }
    /// Build in a different orbit, without reusing the Earth's disk cache.
    pub fn under(seed: u64, level: u8, progress: &Progress, orbit: Orbit, air: Balance) -> Self {
        // On a thread of the pool. From outside, each of thousands of small steps
        // would have to be handed over and waited for.
        rayon::scope(|_| Self::make(seed, level, progress, orbit, air))
    }
    fn make(seed: u64, level: u8, progress: &Progress, orbit: Orbit, air: Balance) -> Self {
        progress.set(Step::Plates, 0.);
        let mut t = Tectonics::new(seed);
        let plain = Sphere::new([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
        // Share of the planet inside the shelf edge: land and shelf of Earth.
        let probe: Vec<f64> = (0..count(6))
            .into_par_iter()
            .map(|k| t.crust(plain.centre(id_of(6, k))))
            .collect();
        let mut sorted = probe.clone();
        sorted.sort_by(f64::total_cmp);
        let share = |s: f64| sorted[(sorted.len() as f64 * (1. - s)) as usize];
        t.shore = share(0.35);
        t.set_moving();
        t.shore = share(0.338);
        let sphere = Self::turned(&t);
        let cause = t.causes(&sphere, level);
        let mut g = Self {
            seed,
            level,
            sphere,
            cause,
            flow: Vec::new(),
            noise: Vec::new(),
        };
        progress.set(Step::Climate, CLIMATE as f32);
        crate::terrain::climate::rain(&mut g, &crate::terrain::climate::Belts::new(orbit, air));
        g.solve(progress);
        g
    }

    /// Turn the cube so that its eight corners, the only places where the
    /// grid is not regular, lie in the open sea.
    fn turned(t: &Tectonics) -> Sphere {
        let axes = |k: u64| {
            let z = direction(hash(t.seed ^ 0xc0, k));
            let x = unit_tangent(z, direction(hash(t.seed ^ 0xc1, k)));
            [x, cross(z, x), z]
        };
        let best = (0..4000u64)
            .into_par_iter()
            .map(|k| {
                let [x, y, z] = axes(k);
                let worst = (0..8)
                    .map(|c| {
                        let s = |b: u32| if c >> b & 1 == 0 { 1. } else { -1. };
                        let p = add(add(scale(x, s(0)), y, s(1)), z, s(2));
                        t.crust(crate::terrain::sphere::unit(p))
                    })
                    .fold(f64::MIN, f64::max);
                (worst, k)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .expect("there are 4000 turns")
            .1;
        Sphere::new(axes(best))
    }

    pub fn sample(&self, p: (u8, f64, f64)) -> Cause {
        Cause::from(blend(&self.sphere, self.level, p, |k| {
            self.cause[k].array()
        }))
    }
}

impl Tectonics {
    fn causes(&self, s: &Sphere, level: u8) -> Vec<Cause> {
        // Distances to borders need no finer grid than 20 km.
        let rough = level.min(9);
        let n = count(rough);
        let plates: Vec<u8> = (0..n)
            .into_par_iter()
            .map(|k| self.plate(s.centre(id_of(rough, k))))
            .collect();
        let crust: Vec<bool> = (0..n)
            .into_par_iter()
            .map(|k| self.crust(s.centre(id_of(rough, k))) > self.shore)
            .collect();
        let borders: Vec<(usize, Border)> = (0..n)
            .into_par_iter()
            .filter_map(|k| {
                let id = id_of(rough, k);
                let m = (0..8)
                    .step_by(2)
                    .filter_map(|d| s.neighbour(id, d))
                    .find(|&m| plates[index(m)] != plates[k])?;
                Some((
                    k,
                    self.border(s.centre(id), plates[k], plates[index(m)], &crust, s, rough),
                ))
            })
            .collect();
        let pick = |f: &dyn Fn(&Border) -> bool| -> (Vec<(usize, V3)>, Vec<Border>) {
            let v: Vec<_> = borders.iter().filter(|b| f(&b.1)).collect();
            (
                v.iter().map(|b| (b.0, b.1.at)).collect(),
                v.iter().map(|b| b.1).collect(),
            )
        };
        let (at_closing, closing) = pick(&|b| b.closing > 1.);
        let (at_parting, parting) = pick(&|b| b.closing < -0.6);
        let (at_other, _) = pick(&|b| b.closing <= 1.);
        let coast: Vec<(usize, V3)> = (0..n)
            .into_par_iter()
            .filter_map(|k| {
                let id = id_of(rough, k);
                (0..8)
                    .step_by(2)
                    .filter_map(|d| s.neighbour(id, d))
                    .any(|m| crust[index(m)] != crust[k])
                    .then(|| (k, s.centre(id)))
            })
            .collect();
        // Each of them runs on one thread, so all at once.
        let to = |at: &[(usize, V3)]| nearest(s, rough, at, |_, _| true);
        let ((near_closing, near_parting), (near_other, near_coast)) = rayon::join(
            || {
                rayon::join(
                    || to(&at_closing),
                    || nearest(s, rough, &at_parting, |a, b| plates[a] == plates[b]),
                )
            },
            || rayon::join(|| to(&at_other), || to(&coast)),
        );
        // Attributes of the nearest border jump where two borders are equally
        // near. A few steps of averaging hide the line.
        let mut raw: Vec<[f32; CAUSES]> = (0..n)
            .into_par_iter()
            .map(|k| {
                let p = s.centre(id_of(rough, k));
                let km = near_coast[k].0 as f64 * if crust[k] { 1. } else { -1. };
                let c = near_closing[k];
                let r = near_parting[k];
                self.cause(
                    p,
                    km,
                    plates[k],
                    near_other[k].0 as f64,
                    (c.1 != u32::MAX).then(|| (c.0 as f64, closing[c.1 as usize])),
                    (r.1 != u32::MAX).then(|| (r.0 as f64, parting[r.1 as usize])),
                )
                .array()
            })
            .collect();
        for _ in 0..2 {
            raw = (0..n)
                .into_par_iter()
                .map(|k| {
                    let mut a = raw[k].map(|v| 2. * v);
                    let mut w = 2.;
                    for d in 0..8 {
                        if let Some(m) = s.neighbour(id_of(rough, k), d) {
                            let q = raw[index(m)];
                            for i in 0..CAUSES {
                                a[i] += 0.5 * q[i];
                            }
                            w += 0.5;
                        }
                    }
                    a.map(|v| v / w)
                })
                .collect();
        }
        (0..count(level))
            .into_par_iter()
            .map(|k| {
                // Bend the whole picture, or belts would end in straight lines
                // where three plates meet.
                let p = warp(
                    hash(self.seed, 14),
                    s.centre(id_of(level, k)),
                    9e5,
                    5,
                    1.1e5,
                );
                Cause::from(blend(s, rough, s.locate(p, rough), |k| raw[k]))
            })
            .collect()
    }

    fn border(&self, at: V3, a: u8, b: u8, crust: &[bool], s: &Sphere, level: u8) -> Border {
        let (pa, pb) = (&self.plates[a as usize], &self.plates[b as usize]);
        let across = crate::terrain::sphere::unit(add(
            unit_tangent(at, pb.seed),
            unit_tangent(at, pa.seed),
            -1.,
        ));
        let speed = |spin: V3| scale(cross(spin, at), RADIUS * 1e-4); // cm per year
        let v = add(speed(pa.spin), speed(pb.spin), -1.);
        let closing = dot(v, across);
        // Which side is continental a little away from the border?
        let land = |sign: f64| {
            crust[index(s.cell(
                crate::terrain::sphere::unit(add(at, across, sign * 0.018)),
                level,
            ))]
        };
        let (la, lb) = (land(-1.), land(1.));
        let first = if la != lb {
            la
        } else {
            (a < b) ^ (hash(self.seed, (a.min(b) as u64) << 8 | a.max(b) as u64) & 1 == 0)
        };
        let (over, land) = if first { (a, [la, lb]) } else { (b, [lb, la]) };
        Border {
            at,
            closing,
            over,
            land,
            pole: crate::terrain::sphere::unit(add(pa.spin, pb.spin, -1.)),
        }
    }

    fn cause(
        &self,
        p: V3,
        coast: f64,
        plate: u8,
        other: f64,
        closing: Option<(f64, Border)>,
        parting: Option<(f64, Border)>,
    ) -> Cause {
        let n = |salt: u64, wave: f64, oct: u32| fbm(hash(self.seed, salt), p, wave, oct, 0.5);
        let mut c = Cause::default();
        let far = 9999.;
        // Active margins have narrow shelves (31 against 88 km, Harris 2014).
        let active = closing.map_or(0., |(d, b)| {
            if b.land != [true, true] {
                1. - ramp(150., 420., d)
            } else {
                0.
            }
        });
        let width = (13. * (10. * n(20, 1.4e6, 4)).exp()).clamp(5., 600.) * (1. - 0.7 * active);
        c.inland = coast as f32;

        // Sea floor.
        let mut age = 75. + 90. * n(32, 5e6, 2);
        if let Some((d, b)) = parting {
            // Transform faults are circles about the pole of the two plates.
            let lat = dot(p, b.pole).clamp(-1., 1.).asin() * RADIUS * 1e-3 + 60. * n(21, 9e5, 3);
            let step = 260.;
            let shift =
                (unit(hash(self.seed ^ 31, (lat / step).floor() as i64 as u64)) - 0.5) * 260.;
            let side = if plate == b.over { 1. } else { -1. };
            let half = (-b.closing * 5.).max(8.) * 1.35; // km per Myr on each side
            age = ((d + side * shift).abs() / half).min(170.);
        }
        // Old floor lies under more mud.
        let floor = -depth(age)
            + (5. * age).min(500.)
            + 400.
            + 1300. * n(22, 3e6, 6)
            + 4800. * ramp(0.65, 1.2, n(36, 2.4e6, 3));
        // Rises of rubble reach out far in front of some coasts.
        let rise = 1. + 0.3 * n(33, 9e5, 3) * ramp(40., 200., -coast);
        // The slope is wide along quiet margins and narrow above a trench.
        let coast = coast / if coast < 0. { 1. - 0.2 * active } else { 1. };
        let mut sea = floor.max((wedge(-coast) * rise).max(-9000.));
        if coast > -350. {
            // Join the wedge and the floor without a kink.
            let (a, b) = (floor, wedge(-coast) * rise);
            sea = 0.5 * (a + b + ((a - b).powi(2) + 200. * 200.).sqrt());
        }

        // Continents: a coastal ramp, then swells, old belts and young ones.
        let mut belt = self.suture(p);
        belt.0 += 80. * n(38, 4.5e5, 5);
        let swell =
            230. + 950. * n(23, 2.6e6, 3) + 160. * n(24, 7e5, 3) + 650. * ramp(700., 2000., coast);
        let high = 4600. * ramp(-0.1, 1.1, n(25, 3.6e6, 2));
        let mut top = 0.5 * (swell + 130. + ((swell - 130.).powi(2) + 1e4).sqrt()) + high;
        // Old land wears down at 0.3 to 8 m per Myr.
        let mut lift = 0.002 * (1.5 * n(26, 1.5e6, 3)).exp() + 1.2e-5 * high;
        let mut fold = 0.;
        let mut across = belt.0;
        let old = ramp(0.35, 0.95, belt.1) * (0.75 + 0.5 * n(27, 6e5, 3)).clamp(0.2, 1.3);
        let shape = shelf(belt.0, -70., 170., 60.);
        top += 2100. * old * shape;
        lift += 0.075 * old * shape;
        fold = f64::max(fold, old * shelf(belt.0, -190., 200., 60.));
        // Country that is pulled apart breaks into ranges and basins.
        let broken = ramp(0.25, 0.7, n(45, 2.2e6, 3)) * ramp(100., 400., coast);
        top += 600. * broken;
        lift += 0.08 * broken;
        fold = f64::max(fold, 0.9 * broken);
        // Beds lie flat on old platforms, away from belts.
        let beds = ramp(-0.1, 0.5, n(28, 1.7e6, 3)) * (1. - fold);

        if let Some((d, b)) = closing.filter(|c| c.0 < 1600.) {
            let side = if plate == b.over { d } else { -d };
            // Neither the front nor the highlands behind it are straight.
            let side = side
                + 170. * n(34, 5e5, 4) * ramp(120., 450., side)
                + 75. * n(37, 4.5e5, 5) * ramp(-200., 40., side);
            let speed = (b.closing / 5.).clamp(0.25, 1.6);
            // Belts die out towards the end of their border.
            let ends = ramp(0., 420., other + 160. * n(35, 6e5, 3));
            let along = (0.9 + 0.45 * n(29, 1.2e6, 3)).clamp(0.35, 1.5) * (0.12 + 0.88 * ends);
            let young = |x: f64| x * along;
            match b.land {
                [true, true] => {
                    let deep = 420. + 600. * speed * along;
                    top += 1.2
                        * (4500. * hump(side, 85., 70.)
                            + 5000.
                                * young(1.).min(1.15)
                                * shelf(side, 25., deep, 70.)
                                * (1. - ramp(deep * 0.6, deep * 1.25, side) * 0.5));
                    lift += 2.2 * speed * young(1.) * hump(side, 75., 60.)
                        + 0.15 * shelf(side, 100., deep, 80.);
                    // The lower plate bends down in front and fills with rubble.
                    lift -= 0.1 * hump(side, -110., 90.) * (1. - ramp(0., 40., side));
                    top += 700. * hump(side, -20., 60.);
                    fold = fold.max(shelf(side, -70., deep, 60.));
                    if side.abs() < 900. {
                        across = side;
                    }
                }
                [true, false] => {
                    let deep = 240. + 500. * speed * along;
                    top += 1.2
                        * (3000. * hump(side, 165., 70.)
                            + 4100. * young(1.) * shelf(side, 110., 110. + deep, 55.));
                    lift += 0.95 * speed * young(1.) * hump(side, 165., 75.)
                        + 0.13 * shelf(side, 110., 110. + deep, 60.);
                    top += 500. * hump(side, 70., 45.);
                    lift += 0.25 * speed * hump(side, 70., 45.);
                    lift -= 0.05 * hump(side, 220. + deep, 90.);
                    fold = fold.max(shelf(side, 30., 170. + deep, 50.));
                    if side.abs() < 900. {
                        across = side;
                    }
                }
                _ => {}
            }
            // Trench on the lower plate, and an arc of volcanoes behind it.
            if !b.land[1] {
                let deepen = 3300. * speed.sqrt() * along;
                let trench = if side <= 0. {
                    hump(side, 0., 34.)
                } else {
                    hump(side, 0., 60.)
                };
                sea -= deepen * trench * (1. - 0.6 * ramp(-90., 0., coast));
                sea += 320. * hump(side, -150., 60.);
                if !b.land[0] {
                    let ridge = hump(side, 175., 48.);
                    let q = warp(self.seed ^ 5, p, 3e5, 3, 3e4);
                    let cone = noise::at(hash(self.seed, 40), q, 1.35e5).max(0.)
                        + 0.35 * noise::at(hash(self.seed, 41), q, 6e4);
                    sea += ridge * (2300. + 5200. * along * cone.max(-0.2));
                    lift += 0.5 * ridge;
                }
            }
        }
        // Continents that are torn apart: raised shoulders, a sunken floor.
        if let Some((d, b)) =
            parting.filter(|r| r.1.land == [true, true] && r.0 < 500. && coast > 0.)
        {
            let pull = (-b.closing / 3.).clamp(0.3, 1.2);
            top += pull * (1500. * hump(d, 70., 50.) - 400. * hump(d, 0., 25.));
            lift += pull * (0.12 * hump(d, 70., 45.) - 0.12 * hump(d, 0., 25.));
        }
        // Volcanoes over hot spots leave a chain as the plate moves on.
        for (k, &spot) in self.hot.iter().enumerate() {
            let spin = self.plates[plate as usize].spin;
            let v = cross(spin, spot);
            let rate = dot(v, v).sqrt() * RADIUS * 1e-3; // km per Myr
            let d = arc(p, spot) * 1e-3;
            if d > 60. * rate + 400. {
                continue;
            }
            let along = dot(unit_tangent(spot, p), crate::terrain::sphere::unit(v)) * d;
            let aside = (d * d - along * along).max(0.).sqrt();
            let old = (along / rate.max(8.)).max(0.);
            if along < -350. || old > 60. {
                continue;
            }
            let swell = 900.
                * (-(aside / 330.).powi(2) - (along.min(0.) / 330.).powi(2)).exp()
                * (-old / 35.).exp();
            let step = 125. + 60. * unit(hash(self.seed ^ 55, k as u64));
            let mut cone = 0f64;
            for m in [-1., 0., 1.] {
                let g = (along / step).round() + m;
                if g < 0. {
                    continue;
                }
                let h = hash(self.seed ^ 56, (k as u64) << 32 | g as u64);
                let off = 60. * (unit(h) - 0.5);
                let r = ((along - g * step).powi(2) + (aside - off).powi(2)).sqrt();
                cone =
                    cone.max((1. - r / 105.).max(0.).powf(1.5) * (0.65 + 0.6 * unit(hash(h, 2))));
            }
            if coast < 0. {
                sea += swell + 8200. * cone * (-old / 45.).exp();
            } else {
                top += 0.7 * swell + 2600. * cone * (-old / 20.).exp();
            }
        }
        // From the shelf edge at -130 m up to dry land.
        let ramped = if coast < width {
            -130. + 130. * (coast.max(0.) / width).powf(0.72)
        } else {
            let x = coast - width;
            let slope = (0.75 + 0.8 * n(30, 5e5, 3)).max(0.3) * (1. + 14. * active);
            x * slope * (1. + x / 110.)
        };
        let ramped = ramped + 9. * n(31, 2.5e5, 4) * ramp(0., 40., coast);
        // The lower of the two, rounded where they meet.
        let k = 60. + 0.1 * top.max(0.);
        let land = 0.5 * (ramped + top - ((ramped - top).powi(2) + k * k).sqrt())
            + 0.5 * k * ramp(200., 900., coast - width);
        c.top = if coast > 0. {
            land
        } else {
            sea.min(if coast > -60. { f64::MAX } else { 6000. })
        } as f32;
        if coast <= 0. && c.top > -130. {
            c.lift = lift as f32;
        } else {
            c.lift = (lift * ramp(width * 0.5, width + 60., coast)
                + if coast < width { 0. } else { 0.0004 }) as f32;
        }
        c.across = across.clamp(-far, far) as f32;
        c.fold = (fold * ramp(width, width + 60., coast)).clamp(0., 1.) as f32;
        c.beds = beds as f32;
        c
    }
}

impl Draft {
    /// Rivers of the whole planet, from 78 km down to the final pitch. Every
    /// round takes slopes from the catchments of the last one, climbs from the
    /// deep sea along the cheapest way, and counts catchments again.
    fn solve(&mut self, progress: &Progress) {
        let mut flow: Vec<Flow> = Vec::new();
        for level in FIRST..=self.level {
            let up = self.level - level;
            let (ground, noise): (Vec<Ground>, Vec<_>) = (0..count(level))
                .into_par_iter()
                .map(|k| {
                    let id = id_of(level, k);
                    let p = self.sphere.centre(id);
                    let mid = |v: i32| (v as f64 + 0.5) * (1 << up) as f64;
                    let c = if up == 0 {
                        self.cause[k]
                    } else {
                        self.sample((id.face, mid(id.i), mid(id.j)))
                    };
                    let noise = if law::plain(&c) {
                        Default::default()
                    } else {
                        law::noises(self.seed, p, 0.)
                    };
                    let slow = law::with(&c, &noise);
                    (law::ground(self.seed, p, &slow, 0., pitch(level)), noise)
                })
                .unzip();
            if up == 0 {
                self.noise = noise;
            }
            let area: Vec<f32> = if flow.is_empty() {
                vec![0.; ground.len()]
            } else {
                (0..ground.len())
                    .into_par_iter()
                    .map(|k| {
                        let id = id_of(level, k);
                        flow[index(Id {
                            level: level - 1,
                            i: id.i / 2,
                            j: id.j / 2,
                            ..id
                        })]
                        .area
                    })
                    .collect()
            };
            let (before, all) = [FIRST..level, FIRST..self.level + 1]
                .map(|l| l.map(work).sum::<usize>() as f32)
                .into();
            flow = self.settle(level, &ground, flow, area, &|part| {
                let done = (before + part * work(level) as f32) / all;
                let [from, to] = RIVERS.map(|v| v as f32);
                progress.set(Step::Rivers, from + done * (to - from));
            });
        }
        self.flow = flow;
    }

    /// Sea level for rivers that reach the sea. A lake in a closed basin
    /// grows until it loses to the air what its rivers bring.
    fn pools(&self, net: &Net, flow: &mut [Flow]) {
        let sinks: Vec<u32> = (0..flow.len() as u32)
            .into_par_iter()
            .filter(|&k| flow[k as usize].to == SINK)
            .collect();
        let pool: Vec<AtomicU32> = (0..flow.len())
            .into_par_iter()
            .map(|_| AtomicU32::new(0))
            .collect();
        for &k in &sinks {
            let k = k as usize;
            let (f, lake) = (flow[k], lake(&flow[k], &self.cause[k]));
            // Its floor rises some metres per km from the middle.
            let deep = if f.water / f.area < 0.004 {
                -1.5
            } else {
                law::floor_rise((lake / std::f64::consts::PI).sqrt())
            };
            set(&pool[k], f.z + deep as f32);
        }
        net.walk(&sinks, &|k, m, _, _: &mut Vec<()>| {
            set(&pool[k], get(&pool[m]));
            true
        });
        flow.par_iter_mut()
            .zip(&pool)
            .for_each(|(f, pool)| f.pool = get(pool));
    }

    fn settle(
        &self,
        level: u8,
        ground: &[Ground],
        above: Vec<Flow>,
        mut area: Vec<f32>,
        tell: &dyn Fn(f32),
    ) -> Vec<Flow> {
        let h = pitch(level);
        let mut net = Net::new(self, level, ground);
        net.begin(&above, &area);
        drop(above);
        let mut load = vec![0f32; ground.len()];
        for round in 0..rounds(level) {
            tell(round as f32 / rounds(level) as f32);
            net.slope
                .par_iter_mut()
                .zip(ground)
                .zip(area.par_iter().zip(&load))
                .for_each(|((s, g), (area, load))| *s = g.slope(area.max((h * h) as f32), *load));
            net.settle();
            net.gather();
            area.par_iter_mut()
                .zip(&mut load)
                .zip(&net.sum)
                .for_each(|((area, load), sum)| {
                    let [own, _, rock] = [0, 1, 2].map(|i| get(&sum[i]));
                    // Half the step in the logarithm keeps two rivers from
                    // stealing the same land in turns.
                    *area = if *area > 0. {
                        (*area * own.max(1.)).sqrt()
                    } else {
                        own
                    };
                    *load = if own > 0. { rock / own * 1e3 } else { 0. };
                });
        }
        let mut flow = net.flow();
        if level == self.level {
            self.pools(&net, &mut flow);
        }
        flow
    }

    /// Dry land that lies lower than all around keeps its rivers. So do the
    /// blocks that rise least in high dry country: no river has cut its way in
    /// from outside yet, as in Tibet and the Altiplano.
    fn sinks(&self, level: u8, ground: &[Ground]) -> Vec<bool> {
        let s = &self.sphere;
        let reach = (3 * (1i32 << level.saturating_sub(8))) >> (level == 7) as i32;
        (0..ground.len())
            .into_par_iter()
            .map(|k| {
                let g = &ground[k];
                if g.top < 40. || g.runoff > 0.27 {
                    return false;
                }
                let id = id_of(level, k);
                let high = |g: &Ground| g.top > HIGH;
                let key = |k: usize| {
                    if high(g) {
                        (ground[k].lift, k)
                    } else {
                        (ground[k].top, k)
                    }
                };
                let reach = if high(g) { (reach + 1) / 2 } else { reach };
                for j in -reach..=reach {
                    for i in -reach..=reach {
                        if let Some((m, _)) = s.resolve(Id {
                            i: id.i + i,
                            j: id.j + j,
                            ..id
                        }) {
                            let m = index(m);
                            if high(g) && !high(&ground[m]) || key(m) < key(k) {
                                return false;
                            }
                        }
                    }
                }
                true
            })
            .collect()
    }
}

fn get(v: &AtomicU32) -> f32 {
    f32::from_bits(v.load(Relaxed))
}
fn set(v: &AtomicU32, to: f32) {
    v.store(to.to_bits(), Relaxed);
}
/// Not reached yet.
const VOID: u8 = 255;
/// Catchments of more cells than this are worth a task of their own.
const BRANCH: u32 = 1024;

/// All cells of a level with the way that water takes over them. A cell lies as
/// high as the lowest of its ways out leads it, and each way out leads up from
/// a neighbour. So there is one solution, whoever finds it in whatever order.
///
/// It is found from any rivers that lead down to a sea or a basin: heights
/// along them, then a better way out for each cell that has one, and heights
/// again (policy iteration, Howard 1960).
struct Net<'a> {
    sphere: &'a Sphere,
    level: u8,
    ground: &'a [Ground],
    /// Lengths of the ways to the eight neighbours, m.
    far: Vec<[f32; 8]>,
    /// Height of a cell where a river may end, `f32::MAX` elsewhere.
    end: Vec<f32>,
    /// Deep sea floor among deep sea floor. No river comes from there unless a
    /// canyon has cut into it.
    calm: Vec<bool>,
    /// Cells whose height the solution has to find.
    open: Vec<u32>,
    slope: Vec<law::Slope>,
    z: Vec<AtomicU32>,
    to: Vec<AtomicU8>,
    /// The neighbours that drain to a cell, a bit for each direction.
    from: Vec<AtomicU8>,
    /// Neighbours that have not said yet what they bring.
    wait: Vec<AtomicU8>,
    /// Catchment, water and rock, as in [`Flow`].
    sum: Vec<[AtomicU32; 3]>,
    mark: Vec<AtomicU32>,
    tick: u32,
    /// Area of a square of the grid, and tangents for [`Metric`].
    square: f64,
    line: Metric,
}

impl<'a> Net<'a> {
    fn new(d: &'a Draft, level: u8, ground: &'a [Ground]) -> Self {
        let n = ground.len();
        let s = &d.sphere;
        let h = pitch(level);
        let sinks = d.sinks(level, ground);
        let mut net = Self {
            sphere: s,
            level,
            ground,
            far: Vec::new(),
            end: Vec::new(),
            calm: Vec::new(),
            open: Vec::new(),
            slope: vec![law::Slope::default(); n],
            z: Vec::new(),
            to: (0..n)
                .into_par_iter()
                .map(|_| AtomicU8::new(VOID))
                .collect(),
            from: (0..n).into_par_iter().map(|_| AtomicU8::new(0)).collect(),
            wait: (0..n).into_par_iter().map(|_| AtomicU8::new(0)).collect(),
            sum: (0..n).into_par_iter().map(|_| Default::default()).collect(),
            mark: (0..n).into_par_iter().map(|_| AtomicU32::new(0)).collect(),
            tick: 0,
            square: h * h,
            line: Metric::new(level, 0, 1 << level),
        };
        let centre: Vec<V3> = (0..n)
            .into_par_iter()
            .map(|k| s.centre(id_of(level, k)))
            .collect();
        let salt: Vec<u64> = (0..n)
            .into_par_iter()
            .map(|k| hash(noise::of(d.seed ^ 3, id_of(level, k)), 0))
            .collect();
        net.far = (0..n)
            .into_par_iter()
            .map(|k| {
                std::array::from_fn(|d| {
                    net.near(k, d).map_or(0., |m| {
                        // Paths of equal length differ a little, or rivers
                        // would follow the grid.
                        let e = unit(salt[k] ^ salt[m]);
                        (arc(centre[k], centre[m]) * (0.8 + 0.4 * e)) as f32
                    })
                })
            })
            .collect();
        drop((centre, salt));
        net.end = ground
            .par_iter()
            .zip(sinks)
            .map(|(g, sink)| {
                // A sinking floor lies far below the land around it. High up it
                // is filled with what its rivers could not take away.
                if g.deep() {
                    g.top
                } else if sink {
                    g.floor()
                } else {
                    f32::MAX
                }
            })
            .collect();
        net.calm = (0..n)
            .into_par_iter()
            .map(|k| ground[k].deep() && net.around(k).all(|m| ground[m].deep()))
            .collect();
        net.open = (0..n)
            .into_par_iter()
            .filter(|&k| !net.calm[k] || !net.around(k).all(|m| net.calm[m]))
            .map(|k| k as u32)
            .collect();
        net.to.par_iter().enumerate().for_each(|(k, to)| {
            if net.end[k] < f32::MAX {
                to.store(if ground[k].deep() { DEEP } else { SINK }, Relaxed);
            }
        });
        net.z = net
            .end
            .par_iter()
            .map(|z| AtomicU32::new(z.to_bits()))
            .collect();
        net
    }

    fn near(&self, k: usize, d: usize) -> Option<usize> {
        let last = (1usize << self.level) - 1;
        let (i, j) = (k & last, k >> self.level & last);
        if (1..last).contains(&i) && (1..last).contains(&j) {
            let [x, y] = DIRS[d];
            return Some((k as isize + x as isize + ((y as isize) << self.level)) as usize);
        }
        self.sphere.neighbour(id_of(self.level, k), d).map(index)
    }

    fn around(&self, k: usize) -> impl Iterator<Item = usize> {
        (0..8).filter_map(move |d| self.near(k, d))
    }

    /// Whether rivers can come down to this cell as it lies now.
    fn takes(&self, k: usize, z: f32) -> bool {
        !self.calm[k] || z < self.end[k]
    }

    /// Height of a cell and where it drains to as its neighbours lie now.
    fn lowest(&self, k: usize) -> (f32, u8) {
        let end = self.end[k];
        let mut best = match end {
            f32::MAX => (end, VOID),
            _ if self.ground[k].deep() => (end, DEEP),
            _ => (end, SINK),
        };
        let mut from = k;
        for d in 0..8 {
            let Some(m) = self.near(k, d) else { continue };
            let z = get(&self.z[m]);
            // Every way leads up.
            if z > best.0 || !self.takes(m, z) {
                continue;
            }
            let up = self.ground[k].climb(z, self.slope[k], self.far[k][d]);
            // Of two ways to the same height the one that begins lower.
            if up < best.0 || up == best.0 && best.1 < 8 && self.order(m, from).is_lt() {
                (best, from) = ((up, d as u8), m);
            }
        }
        best
    }

    /// Rivers to begin with, those of the level above: each cell goes on in the
    /// direction of the cell that it is a quarter of.
    fn begin(&mut self, above: &[Flow], area: &[f32]) {
        if above.is_empty() {
            return;
        }
        self.to.par_iter().enumerate().for_each(|(k, to)| {
            let id = id_of(self.level, k);
            let up = Id {
                level: self.level - 1,
                i: id.i / 2,
                j: id.j / 2,
                ..id
            };
            let way = above[index(up)].to;
            if way >= 8 || to.load(Relaxed) != VOID {
                return;
            }
            let v = DIRS[way as usize];
            // First to that side or corner of the four, then across.
            let own = [id.i & 1, id.j & 1];
            let inside = [0, 1].map(|a| {
                let there = own[a] == i32::from(v[a] > 0);
                if there { 0 } else { v[a] }
            });
            let on = if inside == [0; 2] { v } else { inside };
            let d = DIRS.iter().position(|d| *d == on);
            to.store(d.expect("it has a direction") as u8, Relaxed);
        });
        self.from.par_iter().enumerate().for_each(|(k, from)| {
            let mask = (0..8).filter(|&d| {
                self.near(k, d).is_some_and(|m| {
                    let to = self.to[m].load(Relaxed);
                    to < 8 && self.near(m, to as usize) == Some(k)
                })
            });
            from.store(mask.fold(0, |all, d| all | 1 << d), Relaxed);
        });
        self.sum
            .par_iter()
            .zip(area)
            .for_each(|(sum, area)| set(&sum[0], *area));
    }

    /// Height of a cell that drains to its neighbour `m` in direction `d`.
    fn over(&self, k: usize, m: usize, d: usize) -> f32 {
        let below = get(&self.z[m]);
        if !self.takes(m, below) {
            return self.end[k];
        }
        let up = self.ground[k].climb(below, self.slope[k], self.far[k][d]);
        up.min(self.end[k])
    }

    /// Heights along the rivers as they run now, for all that drains to some cells.
    /// Returns the cells that lie otherwise than before, with the lower of both
    /// heights. Where nothing changes it goes no farther up, except through cells
    /// marked with `tick`, whose heights have just changed.
    fn climb(&self, from: &[u32], tick: u32) -> Vec<(u32, f32)> {
        self.walk(from, &|k, m, d, all| {
            let (z, old) = (self.over(k, m, d), get(&self.z[k]));
            set(&self.z[k], z);
            if z != old {
                all.push((k as u32, z.min(old)));
            }
            let marked = self.mark[k].swap(0, Relaxed) == tick;
            z != old || marked
        })
    }

    /// Finds the solution for the slopes of this round.
    fn settle(&mut self) {
        let ends = |k: usize| self.to[k].load(Relaxed) >= 8;
        let roots: Vec<u32> = (0..self.z.len())
            .into_par_iter()
            .filter(|&k| ends(k) && self.from[k].load(Relaxed) != 0 && !self.calm[k])
            .map(|k| k as u32)
            .collect();
        let cut: Vec<usize> = (0..self.z.len())
            .into_par_iter()
            .filter(|&k| self.calm[k] && !ends(k))
            .collect();
        let mut list = self.open.clone();
        for k in cut {
            list.push(k as u32);
            list.extend(self.around(k).map(|m| m as u32));
        }
        list.par_sort_unstable();
        list.dedup();
        self.walk(&roots, &|k, m, d, _: &mut Vec<()>| {
            set(&self.z[k], self.over(k, m, d));
            true
        });
        let mut tick = self.tick;
        while !list.is_empty() {
            let net = &*self;
            let news: Vec<(u32, f32, u8)> = list
                .par_iter()
                .with_min_len(256)
                .filter_map(|&k| {
                    let at = k as usize;
                    let (z, to) = net.lowest(at);
                    (z != get(&net.z[at]) || to != net.to[at].load(Relaxed)).then_some((k, z, to))
                })
                .collect();
            tick += 1;
            // All of them turn at once. No ring comes of that: each goes to a cell
            // that lies lower than itself.
            let mut moved: Vec<(u32, f32)> = news
                .par_iter()
                .with_min_len(256)
                .filter_map(|&(k, z, to)| {
                    let at = k as usize;
                    net.turn(at, to);
                    let old = get(&net.z[at]);
                    set(&net.z[at], z);
                    (z != old).then(|| {
                        net.mark[at].store(tick, Relaxed);
                        (k, z.min(old))
                    })
                })
                .collect();
            // What drains to them follows, first where nothing below has moved.
            let mut rest: Vec<u32> = moved.iter().map(|c| c.0).collect();
            while !rest.is_empty() {
                let first: Vec<u32> = rest
                    .par_iter()
                    .with_min_len(64)
                    .copied()
                    .filter(|&k| !net.follows(k as usize, tick))
                    .collect();
                for &k in &first {
                    net.mark[k as usize].store(0, Relaxed);
                }
                moved.append(&mut net.climb(&first, tick));
                rest.retain(|&k| net.mark[k as usize].load(Relaxed) == tick);
            }
            tick += 1;
            let mine = |m: usize| net.mark[m].swap(tick, Relaxed) != tick;
            list = moved
                .par_iter()
                .with_min_len(256)
                .flat_map_iter(|&(k, low)| {
                    let at = k as usize;
                    // It lies as low as its own end again, and leads nowhere else.
                    let back = get(&net.z[at]) == net.end[at] && net.next(at).is_some();
                    let around = net.around(at).filter(move |&m| get(&net.z[m]) > low);
                    around
                        .chain(back.then_some(at))
                        .filter(|&m| mine(m))
                        .map(|m| m as u32)
                        .collect::<Vec<_>>()
                })
                .collect();
        }
        self.tick = tick;
    }

    /// Whether a cell marked with this number lies on the way down from here.
    fn follows(&self, k: usize, tick: u32) -> bool {
        let mut at = k;
        while let Some(next) = self.next(at) {
            if self.mark[next].load(Relaxed) == tick {
                return true;
            }
            at = next;
        }
        false
    }

    /// Where a cell drains to.
    fn next(&self, k: usize) -> Option<usize> {
        let to = self.to[k].load(Relaxed);
        (to < 8).then(|| {
            self.near(k, to as usize)
                .expect("rivers do not end at corners")
        })
    }

    /// Gives a cell another way out.
    fn turn(&self, k: usize, to: u8) {
        let bit = |m: usize| {
            let d = (0..8).find(|&d| self.near(m, d) == Some(k));
            1u8 << d.expect("neighbours know each other")
        };
        if let Some(m) = self.next(k) {
            self.from[m].fetch_and(!bit(m), Relaxed);
        }
        self.to[k].store(to, Relaxed);
        if let Some(m) = self.next(k) {
            self.from[m].fetch_or(bit(m), Relaxed);
        }
    }

    /// Visits everything that drains to some cells, each after the one it
    /// drains to: the cell, where it drains to, in which direction, and a list for
    /// what there is to say. Goes on above a cell if the visit says so.
    fn walk<T: Send>(
        &self,
        roots: &[u32],
        visit: &(impl Fn(usize, usize, usize, &mut Vec<T>) -> bool + Sync),
    ) -> Vec<T> {
        let all = Mutex::default();
        rayon::scope(|s| {
            for part in roots.chunks(64) {
                let all = &all;
                s.spawn(move |s| self.branch(s, part.to_vec(), all, visit));
            }
        });
        all.into_inner().expect("no holder of the lock panicked")
    }
    fn branch<'s, T: Send>(
        &'s self,
        scope: &rayon::Scope<'s>,
        mut todo: Vec<u32>,
        all: &'s Mutex<Vec<T>>,
        visit: &'s (impl Fn(usize, usize, usize, &mut Vec<T>) -> bool + Sync),
    ) {
        let large = BRANCH as f32 * self.square as f32;
        let mut said = Vec::new();
        while let Some(m) = todo.pop() {
            let m = m as usize;
            for k in self.donors(m) {
                if !visit(k, m, self.to[k].load(Relaxed) as usize, &mut said) {
                    continue;
                }
                // One of them goes on here, or a long river would be a task a cell.
                if todo.is_empty() || get(&self.sum[k][0]) < large {
                    todo.push(k as u32);
                } else {
                    scope.spawn(move |s| self.branch(s, vec![k as u32], all, visit));
                }
            }
        }
        if !said.is_empty() {
            all.lock()
                .expect("no holder of the lock panicked")
                .append(&mut said);
        }
    }
    fn donors(&self, k: usize) -> impl Iterator<Item = usize> {
        let from = self.from[k].load(Relaxed);
        (0..8)
            .filter(move |d| from >> d & 1 == 1)
            .filter_map(move |d| self.near(k, d))
    }

    /// The order of two cells in which rivers come down to a third.
    fn order(&self, a: usize, b: usize) -> std::cmp::Ordering {
        let key = |k: usize| ((get(&self.z[k]) + 20_000.).to_bits(), Reverse(k));
        key(a).cmp(&key(b))
    }

    /// Adds up catchments, water and rock from the divides down.
    fn gather(&self) {
        (0..self.z.len()).into_par_iter().for_each(|k| {
            for s in &self.sum[k] {
                set(s, 0.);
            }
            let from = self.from[k].load(Relaxed).count_ones();
            self.wait[k].store(from as u8, Relaxed);
        });
        let last = (1usize << self.level) - 1;
        (0..self.z.len()).into_par_iter().for_each(|k| {
            let to = self.to[k].load(Relaxed);
            if self.from[k].load(Relaxed) != 0 || to == VOID || to >= 8 && self.calm[k] {
                return;
            }
            let mut at = k;
            loop {
                // From the highest down, because sums depend on their order.
                let mut from = [0; 8];
                let mut n = 0;
                for m in self.donors(at) {
                    from[n] = m;
                    n += 1;
                }
                from[..n].sort_unstable_by(|&a, &b| self.order(b, a));
                let mut sum = [0f32; 3];
                for &m in &from[..n] {
                    for (sum, own) in sum.iter_mut().zip(&self.sum[m]) {
                        *sum += get(own);
                    }
                }
                let g = &self.ground[at];
                let own =
                    (self.square * self.line.share(at & last, at >> self.level & last)) as f32;
                sum[0] += own;
                sum[1] += own * g.runoff;
                sum[2] = (sum[2] + own * g.lift * 1e-3).max(0.);
                for (s, v) in self.sum[at].iter().zip(sum) {
                    set(s, v);
                }
                let Some(next) = self.next(at) else { return };
                // Whoever comes last goes on.
                if self.wait[next].fetch_sub(1, AcqRel) != 1 {
                    return;
                }
                at = next;
            }
        });
    }

    fn flow(&self) -> Vec<Flow> {
        (0..self.z.len())
            .into_par_iter()
            .map(|k| {
                let [area, water, load] = [0, 1, 2].map(|i| get(&self.sum[k][i]));
                let to = self.to[k].load(Relaxed);
                Flow {
                    z: get(&self.z[k]),
                    area,
                    water,
                    load,
                    to: if to == VOID { 0 } else { to },
                    ..Flow::default()
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(threads: usize) -> Draft {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
        pool.build().unwrap().install(|| Draft::new(7, 8))
    }

    /// Some cells came twice in the order of heights, and with them all of their
    /// catchment.
    #[test]
    fn every_catchment_counts_once() {
        let g = draft(4);
        let own = |k: usize| pitch(g.level).powi(2) * Metric::area(g.level, id_of(g.level, k));
        let (mut land, mut ends) = (0., 0.);
        for (k, f) in g.flow.iter().enumerate().filter(|(_, f)| f.area > 0.) {
            land += own(k);
            if f.to >= 8 {
                ends += f64::from(f.area);
            }
        }
        assert!((ends / land - 1.).abs() < 1e-5, "{ends} of {land} m²");
    }

    #[test]
    fn a_planet_is_the_same_on_any_number_of_threads() {
        let [a, b] = [1, 7].map(draft);
        assert_eq!(a.sphere.axes(), b.sphere.axes());
        assert!(a.flow == b.flow);
        let causes = |g: &Draft| g.cause.iter().map(|c| c.array()).collect::<Vec<_>>();
        assert!(causes(&a) == causes(&b));
    }
}
