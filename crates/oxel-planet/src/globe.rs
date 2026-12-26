//! The coarse globe, made once from a seed: plates, crust, uplift, sea floor,
//! climate, and the rivers of the whole planet solved together.
use crate::law::{self, Ground};
use crate::noise::{self, fbm, hash, ramp, unit, warp};
use crate::sphere::*;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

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
}
pub const CAUSES: usize = 8;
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
        ]
    }
    pub fn from(a: [f32; CAUSES]) -> Self {
        let [top, lift, inland, across, fold, beds, rain, warm] = a;
        Self {
            top,
            lift,
            inland,
            across,
            fold,
            beds,
            rain,
            warm,
        }
    }
}

/// A globe in the making. [`crate::store::Globe`] is what stays of it.
pub struct Draft {
    pub seed: u64,
    pub level: u8,
    pub sphere: Sphere,
    pub cause: Vec<Cause>,
    pub flow: Vec<Flow>,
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
                let across = crate::sphere::unit(add(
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
            if !keep(k as usize, j) {
                continue;
            }
            let far = (arc(s.centre(m), sources[source as usize].1) * 1e-3) as f32;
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
        };
        crate::climate::rain(&mut g);
        g.solve();
        g
    }

    /// Turn the cube so that its eight corners, the only places where the
    /// grid is not regular, lie in the open sea.
    fn turned(t: &Tectonics) -> Sphere {
        let mut best = (f64::MAX, None);
        for k in 0..4000u64 {
            let z = direction(hash(t.seed ^ 0xc0, k));
            let x = unit_tangent(z, direction(hash(t.seed ^ 0xc1, k)));
            let y = cross(z, x);
            let worst = (0..8)
                .map(|c| {
                    let s = |b: u32| if c >> b & 1 == 0 { 1. } else { -1. };
                    let p = add(add(scale(x, s(0)), y, s(1)), z, s(2));
                    t.crust(crate::sphere::unit(p))
                })
                .fold(f64::MIN, f64::max);
            if worst < best.0 {
                best = (worst, Some([x, y, z]));
            }
        }
        Sphere::new(best.1.expect("the first turn beats the start value"))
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
        let (at, closing) = pick(&|b| b.closing > 1.);
        let near_closing = nearest(s, rough, &at, |_, _| true);
        let (at, parting) = pick(&|b| b.closing < -0.6);
        let near_parting = nearest(s, rough, &at, |a, b| plates[a] == plates[b]);
        let (at, _) = pick(&|b| b.closing <= 1.);
        let near_other = nearest(s, rough, &at, |_, _| true);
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
        let near_coast = nearest(s, rough, &coast, |_, _| true);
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
        let across = crate::sphere::unit(add(
            unit_tangent(at, pb.seed),
            unit_tangent(at, pa.seed),
            -1.,
        ));
        let speed = |spin: V3| scale(cross(spin, at), RADIUS * 1e-4); // cm per year
        let v = add(speed(pa.spin), speed(pb.spin), -1.);
        let closing = dot(v, across);
        // Which side is continental a little away from the border?
        let land = |sign: f64| {
            crust[index(s.cell(crate::sphere::unit(add(at, across, sign * 0.018)), level))]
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
            pole: crate::sphere::unit(add(pa.spin, pb.spin, -1.)),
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
            let along = dot(unit_tangent(spot, p), crate::sphere::unit(v)) * d;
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
    fn solve(&mut self) {
        let mut flow: Vec<Flow> = Vec::new();
        for level in 7..=self.level {
            let up = self.level - level;
            let ground: Vec<Ground> = (0..count(level))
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
                    law::ground(
                        self.seed,
                        p,
                        &law::slow(self.seed, p, &c, 0.),
                        0.,
                        pitch(level),
                    )
                })
                .collect();
            let area: Vec<f32> = if flow.is_empty() {
                vec![0.; ground.len()]
            } else {
                (0..ground.len())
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
            flow = self.settle(level, &ground, area, if level == 7 { 40 } else { 12 });
        }
        self.flow = flow;
        self.pools();
    }

    /// Sea level for rivers that reach the sea. A lake in a closed basin
    /// grows until it loses to the air what its rivers bring.
    fn pools(&mut self) {
        let n = self.flow.len();
        let mut known = vec![false; n];
        let mut path = Vec::new();
        for k in 0..n {
            let mut at = k;
            while !known[at] && self.flow[at].to < 8 {
                path.push(at);
                let f = self.flow[at];
                at = index(
                    self.sphere
                        .neighbour(id_of(self.level, at), f.to as usize)
                        .expect("rivers do not end at corners"),
                );
            }
            if !known[at] {
                known[at] = true;
                if self.flow[at].to == SINK {
                    let (f, lake) = (self.flow[at], lake(&self.flow[at], &self.cause[at]));
                    // Its floor rises some metres per km from the middle.
                    let deep = if f.water / f.area < 0.004 {
                        -1.5
                    } else {
                        law::floor_rise((lake / std::f64::consts::PI).sqrt())
                    };
                    self.flow[at].pool = f.z + deep as f32;
                }
            }
            let pool = self.flow[at].pool;
            for p in path.drain(..) {
                known[p] = true;
                self.flow[p].pool = pool;
            }
        }
    }

    fn settle(&self, level: u8, ground: &[Ground], mut area: Vec<f32>, rounds: usize) -> Vec<Flow> {
        let s = &self.sphere;
        let n = ground.len();
        let h = pitch(level);
        let links: Vec<[(u32, f32); 8]> = (0..n)
            .into_par_iter()
            .map(|k| {
                let id = id_of(level, k);
                let p = s.centre(id);
                std::array::from_fn(|d| {
                    s.neighbour(id, d).map_or((u32::MAX, 0.), |m| {
                        // Paths of equal length differ a little, or rivers
                        // would follow the grid.
                        let e = unit(
                            hash(noise::of(self.seed ^ 3, id), 0)
                                ^ hash(noise::of(self.seed ^ 3, m), 0),
                        );
                        (
                            index(m) as u32,
                            (arc(p, s.centre(m)) * (0.8 + 0.4 * e)) as f32,
                        )
                    })
                })
            })
            .collect();
        let sinks = self.sinks(level, ground);
        let mut flow = vec![Flow::default(); n];
        let mut load = vec![0f32; n];
        for _ in 0..rounds {
            let slope: Vec<law::Slope> = (0..n)
                .into_par_iter()
                .map(|k| ground[k].slope(area[k].max((h * h) as f32), load[k]))
                .collect();
            let mut heap = BinaryHeap::with_capacity(n / 2);
            let key = |z: f32| Reverse((z + 20_000.).to_bits());
            for (k, f) in flow.iter_mut().enumerate() {
                let g = &ground[k];
                *f = Flow {
                    z: f32::MAX,
                    ..Flow::default()
                };
                if g.deep() || sinks[k] {
                    // A sinking floor lies far below the land around it. High
                    // up it is filled with what its rivers could not take away.
                    f.z = if g.deep() { g.top } else { g.floor() };
                    f.to = if g.deep() { DEEP } else { SINK };
                    let coast = !g.deep()
                        || links[k]
                            .iter()
                            .any(|l| l.0 != u32::MAX && !ground[l.0 as usize].deep());
                    if coast {
                        heap.push((key(f.z), k as u32));
                    }
                }
            }
            let mut order: Vec<u32> = Vec::with_capacity(n / 2);
            while let Some((z, k)) = heap.pop() {
                let from = flow[k as usize];
                if z != key(from.z) {
                    continue;
                }
                order.push(k);
                for (d, back) in links[k as usize].iter().enumerate() {
                    let j = back.0 as usize;
                    if back.0 == u32::MAX || flow[j].z <= from.z {
                        continue;
                    }
                    // `links` of the higher cell knows the way back.
                    let e = links[j]
                        .iter()
                        .position(|l| l.0 == k)
                        .unwrap_or((d + 4) & 7);
                    let z = ground[j].climb(from.z, slope[j], links[j][e].1);
                    if z < flow[j].z {
                        flow[j].z = z;
                        flow[j].to = e as u8;
                        heap.push((key(z), j as u32));
                    }
                }
            }
            for &k in order.iter().rev() {
                let g = &ground[k as usize];
                let own = (h * h * Metric::area(level, id_of(level, k as usize))) as f32;
                let f = &mut flow[k as usize];
                f.area += own;
                f.water += own * g.runoff;
                f.load = (f.load + own * g.lift * 1e-3).max(0.);
                if f.to < 8 {
                    let f = *f;
                    let r = &mut flow[links[k as usize][f.to as usize].0 as usize];
                    r.area += f.area;
                    r.water += f.water;
                    r.load += f.load;
                }
            }
            for (k, f) in flow.iter().enumerate() {
                // Half the step in the logarithm keeps two rivers from
                // stealing the same land in turns.
                area[k] = if area[k] > 0. {
                    (area[k] * f.area.max(1.)).sqrt()
                } else {
                    f.area
                };
                load[k] = if f.area > 0. {
                    f.load / f.area * 1e3
                } else {
                    0.
                };
            }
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
