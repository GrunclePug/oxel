//! The far sea: a fixed set of waves, each bent over the ground once. What
//! remains per place is one complex number per wave, its height and delay,
//! and a few numbers of the sea state that all waves share. The surface at any
//! place and time follows from them without a step in between.
use crate::sea::airy::{self, Wave};
use crate::sea::surf::G;
use num_complex::Complex64 as C;
use rayon::prelude::*;
use std::collections::HashMap;
use std::f64::consts::PI;

/// A stretch of sea. x runs towards the shore, z along it.
pub struct Window {
    pub n: [usize; 2],
    pub cell: [f64; 2],
    /// Depth at rest, m. Land is zero or less.
    pub depth: Vec<f64>,
    pub waves: Vec<Bent>,
    /// What the state of the sea makes of each place.
    pub state: Vec<State>,
}
/// A wave over this ground, for a height of one in deep water.
pub struct Bent {
    pub wave: Wave,
    /// Waves per metre along the shore, which straight contours keep.
    across: f64,
    /// Waves per metre towards the shore and their sum up to each row.
    along: Vec<f64>,
    sum: Vec<f64>,
    gain: Vec<[f32; 2]>,
    /// Number and its product with Cg, by root of depth.
    law: Table,
}
#[derive(Clone, Copy, Default, Debug)]
pub struct State {
    /// Share of the height that breaking has left.
    pub left: f64,
    /// Rms of the level, m.
    pub size: f64,
    /// Mean level that the waves pile up, m.
    pub lift: f64,
    /// How much earlier high waves arrive, s.
    pub early: f64,
    /// Second wave bound to the first: strength over the root of energy, and turn.
    pub bound: [f64; 2],
    /// Long wave bound to the groups, over their energy, 1/m, and the speed
    /// of the groups, m/s.
    pub long: [f64; 2],
    /// Energy lost by breaking over density, m3/s3.
    pub lost: f64,
}

/// Number of a wave over depth, read from a list. Newton for each cell
/// would cost more than the bending.
struct Table {
    step: f64,
    list: Vec<[f64; 2]>,
}
const THIN: f64 = 0.05;
impl Table {
    fn new(omega: f64, deepest: f64) -> Self {
        let step = deepest.sqrt() / 1023.;
        let list = (0..1025)
            .map(|i| {
                let h = (i as f64 * step).powi(2).max(THIN);
                let k = airy::number(omega, h);
                [k, airy::group(omega, k, h)]
            })
            .collect();
        Self { step, list }
    }
    /// Number and speed of the energy.
    fn at(&self, h: f64) -> [f64; 2] {
        let s = (h.max(THIN).sqrt() / self.step).min(1023.);
        let i = s as usize;
        let part = s - i as f64;
        let [a, b] = [self.list[i], self.list[i + 1]];
        [a[0] + part * (b[0] - a[0]), a[1] + part * (b[1] - a[1])]
    }
}

impl Window {
    pub fn new(
        n: [usize; 2],
        cell: [f64; 2],
        waves: &[Wave],
        bed: impl Fn(f64, f64) -> f64,
    ) -> Self {
        let count = n[0] * n[1];
        let depth: Vec<f64> = (0..count)
            .map(|i| -bed((i % n[0]) as f64 * cell[0], (i / n[0]) as f64 * cell[1]))
            .collect();
        let deepest = depth.iter().copied().fold(1., f64::max);
        let waves = waves
            .iter()
            .map(|&wave| {
                let law = Table::new(wave.omega, deepest);
                Bent {
                    wave,
                    across: 0.,
                    along: vec![0.; n[0]],
                    sum: vec![0.; n[0]],
                    gain: vec![[0.; 2]; count],
                    law,
                }
            })
            .collect();
        let mut chart = Self {
            n,
            cell,
            depth,
            waves,
            state: vec![State::default(); count],
        };
        chart.bend();
        chart.rise(0.);
        chart
    }
    /// Carries every wave over the ground. Cost: once per coast and tide.
    pub fn bend(&mut self) {
        let (n, cell, depth) = (self.n, self.cell, &self.depth);
        self.waves
            .par_iter_mut()
            .for_each(|w| w.bend(n, cell, depth));
    }
    /// Lets the waves break together, with their height of now.
    pub fn rise(&mut self, tide: f64) {
        let [nx, nz] = self.n;
        let count: f64 = self.waves.len() as f64;
        let deep: f64 = self.waves.iter().map(|w| w.wave.height.powi(2) / 8.).sum();
        let mean = self.waves.iter().map(|w| w.wave.omega).sum::<f64>() / count;
        let steep = 8f64.sqrt() * deep.sqrt() * mean * mean / G / (2. * PI);
        // Battjes and Stive 1985.
        let gamma = 0.5 + 0.4 * (33. * steep).tanh();
        let (depth, waves, step) = (&self.depth, &self.waves, self.cell[0]);
        self.state
            .par_chunks_mut(nx)
            .enumerate()
            .take(nz)
            .for_each(|(z, state)| {
                // Energy the waves would have here, its flow, and what is left.
                let (mut left, mut flow, mut lift, mut early, mut push, mut long) =
                    (1f64, 0f64, 0f64, 0f64, 0f64, 0f64);
                for (x, out) in state.iter_mut().enumerate().take(nx) {
                    let i = x + z * nx;
                    let h = (depth[i] + tide + lift).max(THIN);
                    let (mut all, mut carried, mut number, mut push_all) = (0., 0., 0., 0.);
                    for w in waves {
                        let [re, im] = w.gain[i].map(f64::from);
                        let e = (re * re + im * im) * w.wave.height.powi(2) / 8.;
                        let [k, cg] = w.law.at(depth[i] + tide);
                        let c = (1. - (w.across / k).powi(2)).max(0.);
                        let share = cg * k / w.wave.omega;
                        all += e;
                        number += e * k;
                        carried += e * cg * c.sqrt();
                        push_all += e * (share * (1. + c) - 0.5);
                    }
                    if all <= 0. || depth[i] + tide <= 0. {
                        *out = State {
                            lift,
                            early,
                            ..State::default()
                        };
                        (left, flow) = (if all <= 0. { 1. } else { 0. }, 0.);
                        continue;
                    }
                    let k = number / all;
                    let mut lost = 0.;
                    if x > 0 && flow > 0. {
                        // Two halves of the step, for the loss grows quickly.
                        for _ in 0..4 {
                            let e = left * all;
                            let rms = (8. * e).sqrt().max(1e-9);
                            let most = 0.88 / k * (gamma * k * h / 0.88).tanh();
                            let r = most / rms;
                            // Janssen and Battjes 2007.
                            let part = 1.
                                + 4. / (3. * PI.sqrt()) * (r.powi(3) + 1.5 * r) * (-r * r).exp()
                                - erf(r);
                            let loss = 3. * PI.sqrt() / 16. * mean / (2. * PI) * G * rms.powi(3)
                                / h
                                * part;
                            lost += 0.25 * loss;
                            left *= (-0.25 * step * loss / (G * carried * left).max(1e-12)).exp();
                        }
                    }
                    flow = carried;
                    let e = left * all;
                    let now = left * push_all;
                    if x > 0 {
                        lift -= (now - push) / h;
                    }
                    push = now;
                    let size = e.sqrt();
                    let c = mean / k;
                    let high = 2f64.sqrt() * size;
                    // Hedges 1976: high waves run as if over deeper water.
                    if x > 0 {
                        let fast = mean / airy::number(mean, h + high);
                        early += step * (1. / c - 1. / fast).max(0.);
                    }
                    *out = State {
                        left: left.sqrt(),
                        size,
                        lift,
                        early,
                        bound: bound(size, k, h),
                        long: {
                            // Longuet-Higgins and Stewart 1962 for a level bed. On a
                            // slope it lags by the stretch over which a free long
                            // wave would leave the groups, here of four waves.
                            let cg = carried / all;
                            let free = (G * h).sqrt();
                            let full =
                                -G * (2. * cg / c - 0.5) / (G * h - cg * cg).max(0.02 * G * h);
                            let share =
                                1. - (-0.25 * mean * step * (1. / cg - 1. / free).max(0.)).exp();
                            long = if x == 0 {
                                full
                            } else {
                                long + share * (full - long)
                            };
                            [long, cg]
                        },
                        lost,
                    };
                }
            });
    }
    fn place(&self, x: f64, z: f64) -> ([usize; 4], [f64; 4]) {
        let [nx, nz] = self.n;
        let (p, q) = (
            (x / self.cell[0]).clamp(0., nx as f64 - 1.001),
            (z / self.cell[1]).clamp(0., (nz as f64 - 1.001).max(0.)),
        );
        let (i, j) = (p as usize, q as usize);
        let (a, b) = (p - i as f64, q - j as f64);
        let up = if nz > 1 { nx } else { 0 };
        let o = i + j * nx;
        (
            [o, o + 1, o + up, o + up + 1],
            [(1. - a) * (1. - b), a * (1. - b), (1. - a) * b, a * b],
        )
    }
    pub fn state(&self, x: f64, z: f64) -> State {
        let (at, part) = self.place(x, z);
        let mix = |f: &dyn Fn(&State) -> f64| {
            at.iter()
                .zip(part)
                .map(|(&i, p)| p * f(&self.state[i]))
                .sum::<f64>()
        };
        State {
            left: mix(&|s| s.left),
            size: mix(&|s| s.size),
            lift: mix(&|s| s.lift),
            early: mix(&|s| s.early),
            bound: [mix(&|s| s.bound[0]), mix(&|s| s.bound[1])],
            long: [mix(&|s| s.long[0]), mix(&|s| s.long[1])],
            lost: mix(&|s| s.lost),
        }
    }
    /// Everything that a place needs to know its water at any time.
    pub fn spot(&self, x: f64, z: f64, tide: f64) -> Spot {
        let (at, part) = self.place(x, z);
        let state = self.state(x, z);
        let depth: f64 = at
            .iter()
            .zip(part)
            .map(|(&i, p)| p * self.depth[i])
            .sum::<f64>()
            + tide;
        let row = at[0] % self.n[0];
        let over = (x / self.cell[0]).clamp(0., self.n[0] as f64 - 1.) - row as f64;
        let h = (depth + state.lift).max(THIN);
        let parts = self
            .waves
            .iter()
            .map(|w| {
                let a = at.map(|i| {
                    let [re, im] = w.gain[i];
                    C::new(re.into(), im.into())
                });
                let z0 = a[0] * part[0] + a[1] * part[1] + a[2] * part[2] + a[3] * part[3];
                let b = part[2] + part[3];
                let f = part[1] + part[3];
                let dx = ((a[1] - a[0]) * (1. - b) + (a[3] - a[2]) * b) / self.cell[0];
                let dz = ((a[2] - a[0]) * (1. - f) + (a[3] - a[1]) * f) / self.cell[1];
                let phase = w.sum[row] + over * (w.sum[(row + 1).min(self.n[0] - 1)] - w.sum[row]);
                let p =
                    w.along[row] + over * (w.along[(row + 1).min(self.n[0] - 1)] - w.along[row]);
                let turn = C::cis(phase + w.across * z + w.wave.phase - w.wave.omega * state.early)
                    * 0.5
                    * w.wave.height
                    * state.left;
                let k = w.law.at(depth)[0];
                let i = C::new(0., 1.);
                let u = -i * w.wave.omega / (k * k * h);
                Part {
                    omega: w.wave.omega,
                    level: z0 * turn,
                    flow: [
                        u * (dx + i * p * z0) * turn,
                        u * (dz + i * w.across * z0) * turn,
                    ],
                }
            })
            .collect();
        Spot {
            parts,
            state,
            depth: h,
        }
    }
}
impl Bent {
    /// Marches the wave towards the shore, row after row. The root that a
    /// one-way wave needs is replaced by a fraction (Claerbout 1976), which
    /// holds to about 60 degrees from the wave's own way.
    fn bend(&mut self, n: [usize; 2], cell: [f64; 2], depth: &[f64]) {
        let [nx, nz] = n;
        let omega = self.wave.omega;
        let deep = omega * omega / G;
        self.across = deep * self.wave.way.sin();
        let l = self.across;
        let head = self.wave.way.cos();
        if head < 0.25 {
            // It runs along the shore or away from it, so it has not come far
            // where it is shallow. It keeps its deep form and fades there.
            for x in 0..nx {
                (self.along[x], self.sum[x]) = (deep * head, deep * head * x as f64 * cell[0]);
                for i in (0..nz).map(|z| x + z * nx) {
                    self.gain[i] = [(deep * depth[i].max(0.)).tanh().powi(2) as f32, 0.];
                }
            }
            return;
        }
        let start = 0.5 * omega / deep * head;
        let mut field = vec![C::new(start.sqrt(), 0.); nz];
        let mut k = vec![[0f64; 2]; nz];
        let mut old: Vec<[f64; 2]> = vec![[0.; 2]; nz];
        let (mut up, mut right) = (vec![C::new(0., 0.); nz], vec![C::new(0., 0.); nz]);
        let mut total = 0.;
        for x in 0..nx {
            let mut mean = [0f64; 2];
            for z in 0..nz {
                let h = depth[x + z * nx];
                k[z] = self.law.at(h);
                if h > THIN {
                    mean = [mean[0] + k[z][0], mean[1] + 1.];
                }
            }
            let mean = if mean[1] > 0. {
                mean[0] / mean[1]
            } else {
                k[0][0]
            };
            // Waves pass land as if it were not there, then vanish on it.
            for z in 0..nz {
                if depth[x + z * nx] <= THIN {
                    k[z][0] = mean;
                }
            }
            let p = (mean * mean - l * l).max(0.01 * mean * mean).sqrt();
            self.along[x] = p;
            if x > 0 {
                let dx = cell[0];
                let before = self.along[x - 1];
                total += 0.5 * dx * (p + before);
                let mid = 0.5 * (p + before);
                let i = C::new(0., 1.);
                // (1 + (1/4 - s) X) new = (1 + (1/4 + s) X) old. A little more
                // weight on the new side lets waves die that cannot travel.
                let s = i * mid * dx * 0.25;
                let (new, was) = (C::new(0.25, 0.) - s * 1.04, C::new(0.25, 0.) + s * 0.96);
                let per = 1. / (mid * mid);
                let (side, turn) = (per / (cell[1] * cell[1]), i * l * per / cell[1]);
                let (low, high) = (-turn + side, turn + side);
                let mut last = C::new(0., 0.);
                let mut chain = C::new(0., 0.);
                for z in 0..nz {
                    let m = 0.5 * (k[z][0] + old[z][0]);
                    let mut middle = C::new((m * m - l * l - mid * mid) * per - 2. * side, 0.);
                    // The sides go on as they are.
                    let (mut a, mut b) = (low, high);
                    if z == 0 {
                        middle += a;
                        a = C::new(0., 0.)
                    }
                    if z + 1 == nz {
                        middle += b;
                        b = C::new(0., 0.)
                    }
                    let f = field[z]
                        + was
                            * (a * field[z.max(1) - 1]
                                + middle * field[z]
                                + b * field[(z + 1).min(nz - 1)]);
                    let pivot = (1. + new * middle - new * a * chain).inv();
                    chain = new * b * pivot;
                    last = (f - new * a * last) * pivot;
                    (up[z], right[z]) = (chain, last);
                }
                for z in (0..nz).rev() {
                    if z + 1 < nz {
                        last = right[z] - up[z] * last;
                    }
                    field[z] = last;
                }
                for z in 0..nz {
                    if depth[x + z * nx] <= THIN {
                        field[z] = C::new(0., 0.);
                    }
                }
            }
            self.sum[x] = total;
            for z in 0..nz {
                let [k, cg] = k[z];
                let to = (cg * (1. - (l / k).powi(2)).max(0.01).sqrt()).sqrt();
                let a = field[z] / to;
                self.gain[x + z * nx] = [a.re as f32, a.im as f32];
            }
            std::mem::swap(&mut k, &mut old);
        }
    }
}

/// One wave at one place.
#[derive(Clone, Copy)]
struct Part {
    omega: f64,
    level: C,
    flow: [C; 2],
}
pub struct Spot {
    parts: Vec<Part>,
    pub state: State,
    pub depth: f64,
}
impl Spot {
    /// Level over the sea at rest and mean velocity over the depth.
    pub fn at(&self, time: f64) -> [f64; 3] {
        self.when(&self.turns(time))
    }
    /// How far each wave has turned by now, the same for all places.
    pub fn turns(&self, time: f64) -> Vec<C> {
        self.parts.iter().map(|p| C::cis(-p.omega * time)).collect()
    }
    pub fn when(&self, turns: &[C]) -> [f64; 3] {
        let none = C::new(0., 0.);
        let (mut z, mut flow) = (none, [none; 2]);
        for (p, t) in self.parts.iter().zip(turns) {
            z += p.level * t;
            flow = [flow[0] + p.flow[0] * t, flow[1] + p.flow[1] * t];
        }
        shape(z, flow, &self.state, self.depth)
    }
    /// The waves of the wind alone, as one number: size and phase.
    pub fn sum(&self, turns: &[C]) -> [f64; 2] {
        let z: C = self.parts.iter().zip(turns).map(|(p, t)| p.level * t).sum();
        [z.re, z.im]
    }
    /// The same numbers for a place that is asked at every step.
    pub fn pack(&self) -> Packed {
        let mut waves = vec![[[0f32; 8]; 6]; self.parts.len().div_ceil(8)];
        for (i, p) in self.parts.iter().enumerate() {
            let all = [
                p.level.re,
                p.level.im,
                p.flow[0].re,
                p.flow[0].im,
                p.flow[1].re,
                p.flow[1].im,
            ];
            for (to, v) in waves[i / 8].iter_mut().zip(all) {
                to[i % 8] = v as f32;
            }
        }
        Packed {
            waves,
            state: self.state,
            depth: self.depth,
        }
    }
}
/// A place whose waves lie eight by eight, in half the digits.
pub struct Packed {
    waves: Vec<[[f32; 8]; 6]>,
    state: State,
    depth: f64,
}
/// Places that are asked at every step, such as the rim of water in cells.
#[derive(Default)]
pub struct Places {
    list: Vec<Packed>,
    /// Where they are, in hundredths of a metre.
    at: Vec<[i64; 2]>,
    omega: Vec<f64>,
}
impl Places {
    pub fn new(window: &Window, tide: f64, places: impl IntoIterator<Item = [f64; 2]>) -> Self {
        let omega = window.waves.iter().map(|w| w.wave.omega).collect();
        let mut new = Self {
            omega,
            ..Self::default()
        };
        new.follow(window, tide, places);
        new
    }
    /// Go to other places of the same sea. Whatever is known already stays.
    pub fn follow(
        &mut self,
        window: &Window,
        tide: f64,
        places: impl IntoIterator<Item = [f64; 2]>,
    ) {
        let mut known: HashMap<_, _> = self.at.drain(..).zip(self.list.drain(..)).collect();
        for p in places {
            let at = p.map(|v| (v * 100.).round() as i64);
            self.list.push(
                known
                    .remove(&at)
                    .unwrap_or_else(|| window.spot(p[0], p[1], tide).pack()),
            );
            self.at.push(at);
        }
    }
    /// Level and mean velocity of each at a moment.
    pub fn at(&self, time: f64) -> impl Fn(usize) -> [f64; 3] + '_ {
        let turns: Vec<_> = self.omega.iter().map(|w| C::cis(-w * time)).collect();
        let turns = pack(&turns);
        move |i| self.list[i].when(&turns)
    }
}
/// The turns of all waves, packed the same way.
fn pack(turns: &[C]) -> Vec<[[f32; 8]; 2]> {
    let mut out = vec![[[0f32; 8]; 2]; turns.len().div_ceil(8)];
    for (i, t) in turns.iter().enumerate() {
        (out[i / 8][0][i % 8], out[i / 8][1][i % 8]) = (t.re as f32, t.im as f32);
    }
    out
}
impl Packed {
    pub fn when(&self, turns: &[[[f32; 8]; 2]]) -> [f64; 3] {
        let mut sum = [[0f32; 8]; 6];
        for ([zr, zi, ur, ui, vr, vi], [c, s]) in self.waves.iter().zip(turns) {
            let [a, b, d, e, f, g] = &mut sum;
            for j in 0..8 {
                a[j] += zr[j] * c[j] - zi[j] * s[j];
                b[j] += zr[j] * s[j] + zi[j] * c[j];
                d[j] += ur[j] * c[j] - ui[j] * s[j];
                e[j] += ur[j] * s[j] + ui[j] * c[j];
                f[j] += vr[j] * c[j] - vi[j] * s[j];
                g[j] += vr[j] * s[j] + vi[j] * c[j];
            }
        }
        let [a, b, d, e, f, g] = sum.map(|s| f64::from(s.iter().sum::<f32>()));
        shape(
            C::new(a, b),
            [C::new(d, e), C::new(f, g)],
            &self.state,
            self.depth,
        )
    }
}
/// From the sum of all waves to level and velocity.
fn shape(z: C, flow: [C; 2], state: &State, depth: f64) -> [f64; 3] {
    // The second wave runs with the first. What flows is their sum, so
    // the water that crests carry comes back below without a term for it.
    let State {
        size,
        lift,
        bound: [strength, turn],
        long: [long, group],
        ..
    } = *state;
    let second = C::cis(turn) * z * (strength / size.max(1e-9));
    // High groups press the mean level down.
    let deep = long * (0.5 * z.norm_sqr() - size * size);
    let level = (z + second * z).re + deep;
    let less = depth / (depth + level).max(0.2 * depth);
    let size = (flow[0] * z.conj())
        .re
        .hypot((flow[1] * z.conj()).re)
        .max(1e-12);
    let [u, v] = flow
        .map(|f| ((f + second * f).re + deep * group / depth * (f * z.conj()).re / size) * less);
    [level + lift, u, v]
}

/// The waves around one body at one moment, as plane waves. Good for some
/// tens of metres, over which height and direction hardly change.
pub struct Near {
    level: [Vec<f32>; 2],
    flow: [[Vec<f32>; 2]; 2],
    k: [Vec<f32>; 2],
    state: State,
    depth: f64,
}
impl Spot {
    pub fn near(&self, time: f64) -> Near {
        let list = |f: &dyn Fn(&Part) -> f64| -> Vec<f32> {
            self.parts.iter().map(|p| f(p) as f32).collect()
        };
        let t = |p: &Part| C::cis(-p.omega * time);
        // Flow over level times what turns the flow gives the wave number.
        let k = |a: usize| {
            list(&|p| {
                let size = p.flow[0].norm_sqr() + p.flow[1].norm_sqr();
                if size < 1e-24 {
                    0.
                } else {
                    p.omega / self.depth * (p.flow[a] * p.level.conj()).re / size
                }
            })
        };
        Near {
            level: [
                list(&|p| (p.level * t(p)).re),
                list(&|p| (p.level * t(p)).im),
            ],
            flow: [0, 1].map(|a| {
                [
                    list(&|p| (p.flow[a] * t(p)).re),
                    list(&|p| (p.flow[a] * t(p)).im),
                ]
            }),
            k: [k(0), k(1)],
            state: self.state,
            depth: self.depth,
        }
    }
}
const WIDE: usize = 64;
impl Near {
    /// Level and mean velocity at many places, in metres off the middle.
    pub fn at(&self, places: &[[f32; 2]]) -> Vec<[f32; 3]> {
        places
            .chunks(WIDE)
            .flat_map(|p| self.some(p).into_iter().take(p.len()))
            .collect()
    }
    fn some(&self, places: &[[f32; 2]]) -> [[f32; 3]; WIDE] {
        let (mut x, mut z) = ([0f32; WIDE], [0f32; WIDE]);
        for (i, p) in places.iter().enumerate() {
            (x[i], z[i]) = (p[0], p[1]);
        }
        let mut sum = [[[0f32; WIDE]; 2]; 3];
        for i in 0..self.k[0].len() {
            let (kx, kz) = (self.k[0][i], self.k[1][i]);
            let (mut sin, mut cos) = ([0f32; WIDE], [0f32; WIDE]);
            for j in 0..WIDE {
                (sin[j], cos[j]) = sin_cos(kx * x[j] + kz * z[j]);
            }
            for ([re, im], from) in sum
                .iter_mut()
                .zip([&self.level, &self.flow[0], &self.flow[1]])
            {
                let (p, q) = (from[0][i], from[1][i]);
                for j in 0..WIDE {
                    re[j] += p * cos[j] - q * sin[j];
                    im[j] += p * sin[j] + q * cos[j];
                }
            }
        }
        let State {
            size,
            lift,
            bound: [strength, turn],
            ..
        } = self.state;
        let (s, c) = (turn as f32).sin_cos();
        let more = strength as f32 / (size as f32).max(1e-6);
        let depth = self.depth as f32;
        std::array::from_fn(|i| {
            let [a, u, v] = sum.each_ref().map(|[re, im]| [re[i], im[i]]);
            let second = [more * (c * a[0] - s * a[1]), more * (c * a[1] + s * a[0])];
            let with = |f: [f32; 2]| f[0] + second[0] * f[0] - second[1] * f[1];
            let level = with(a);
            let less = depth / (depth + level).max(0.2 * depth);
            [level + lift as f32, with(u) * less, with(v) * less]
        })
    }
}
/// Sine and cosine to 1e-6 without a branch, so that they go four or eight
/// at a time.
fn sin_cos(phase: f32) -> (f32, f32) {
    // Quarter turns apart, then a short series.
    let turn = phase * std::f32::consts::FRAC_2_PI;
    let whole = turn + 12_582_912.;
    let r = (turn - (whole - 12_582_912.)) * std::f32::consts::FRAC_PI_2;
    let q = whole.to_bits();
    let r2 = r * r;
    let sin = r * (1. - r2 * (1. / 6. - r2 * (1. / 120. - r2 / 5040.)));
    let cos = 1. - r2 * (0.5 - r2 * (1. / 24. - r2 * (1. / 720. - r2 / 40320.)));
    let odd = (q & 1).wrapping_neg();
    let pick = |a: f32, b: f32| (a.to_bits() & !odd) | (b.to_bits() & odd);
    let flip = |v: u32, q: u32| f32::from_bits(v ^ ((q & 2) << 30));
    (
        flip(pick(sin, cos), q),
        flip(pick(cos, sin), q.wrapping_add(1)),
    )
}

/// Strength and turn of the second wave: Stokes in deep water, and what
/// Ruessink et al. 2012 measured on many beaches in shallow water.
pub fn bound(size: f64, k: f64, h: f64) -> [f64; 2] {
    let x = (k * h).min(20.);
    // For a sum of many waves its skewness is six times the strength.
    let ursell = 0.75 * 2. * size * k / x.powi(3);
    let most = 0.857 / (1. + ((-0.471 - ursell.max(1e-12).log10()) / 0.297).exp());
    let turn = 0.5 * PI * ((0.815 / ursell.max(1e-12).powf(0.672)).tanh() - 1.);
    [(most / 6.).max(0.5 * k * size), turn]
}
fn erf(x: f64) -> f64 {
    // Abramowitz and Stegun 7.1.26, to 1.5e-7.
    let t = 1. / (1. + 0.3275911 * x);
    1. - t
        * (0.254829592
            + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))))
        * (-x * x).exp()
}
