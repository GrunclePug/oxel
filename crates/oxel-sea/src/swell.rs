//! Waves that run on over the water of a world after whoever made them has gone.
//!
//! They lie in squares that never move, and only where there are some. Every step
//! takes each wave length on by its own exact speed, so a step may be as long as one
//! likes and no wave gets lower for it. To do that a square is cut out of the whole
//! with a window, moved in Fourier's space and added up again: all windows add up to
//! one, so nothing is lost or counted twice, and waves cross each other and go on.
//!
//! Two layers share the waves. The wide cells carry those of five metres and more,
//! which hold most of what a boat leaves, the fine cells what is left. Whoever gives
//! waves to the world gives them once, and they are split here.
//!
//! All of it moves on at beats of a fifteenth of a second. Somebody who follows a
//! piece of the same water by himself, such as a boat, holds a window more. At every
//! beat he [`Waves::take`]s his share of the waves in it and gives what he has outside
//! of it, so the sum of both is the water, whoever carries it.
//!
//! The height counts over the water that lies there otherwise. These waves are low:
//! they do not break or run up a shore, which is up to the cells of the ground.
pub mod transfer;
pub use oxel_systems::ground::{Gift, Pair, Wave, Waves};
use oxel_systems::{CELL, GRAVITY as G, Location};
use rayon::prelude::*;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::sync::Arc;

/// Cells of the world along two fine ones, which is how the two lattices meet.
const PAIR: i128 = 5;
/// Width of the cells of each layer, m, and of a fine cell among those of the world.
pub const CELLS: [f64; 2] = [CELL * PAIR as f64 / 2., CELL * PAIR as f64 * 2.];
/// Fine cells along a wide one.
const COARSER: i64 = 4;
/// Cells from one square to the next, and along the piece that is cut out around it.
pub const HOP: usize = 48;
const CUT: usize = 64;
const EDGE: usize = (CUT - HOP) / 2;
pub const AREA: usize = HOP * HOP;
/// Weights along a row of wide cells for what they get: all of a wave of eight cells
/// and nothing of one of two. Their sum over a wave that turns by t from cell to cell
/// is 1 - sin(t/2)^6.
const SIFT: [f32; 7] = [
    0.015625, -0.09375, 0.234375, 0.6875, 0.234375, -0.09375, 0.015625,
];
/// Cells of a gift's rim that stay empty in what somebody [`Waves::take`]s.
pub const RIM: usize = 2 * COARSER as usize;
/// Seconds from beat to beat. It ends with the tick in which it is over, and before what
/// happens in that one, so that the waves of all of it are known. The windows cost
/// nothing of a wave's height at 5 to 60 steps a second, and the picture goes from
/// one beat to the next in between.
const BEAT: f64 = 1. / 15.;
/// Water that is flatter than this in a whole piece rests: height in m, and its
/// change from cell to cell over their width.
const RESTS: [f32; 2] = [1e-3, 2e-3];
/// Less than this in m, and in m²/s, does not make a square.
const NOTHING: f32 = 1e-6;
/// Depth in which a wave of the squares has lost what it had, and where it begins to,
/// m. Nothing comes back from a shore yet.
const SHORE: [f64; 2] = [0.1, 0.6];

type Key = (u32, i128, i128);

/// One square of a layer.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Square {
    /// The water at the last beat and at the next one, if nobody gives anything.
    now: Arc<Vec<Pair>>,
    next: Arc<Vec<Pair>>,
    /// What came since the last beat.
    given: Option<Arc<Vec<Pair>>>,
    /// Changes with whatever is in it.
    stamp: u64,
    /// The water at the beat before the last one, and the stamp until the last one.
    before: Arc<Vec<Pair>>,
    was: u64,
    /// Mean depth where there is water, and depths across it if it has a shore.
    depth: f64,
    shore: Option<Arc<[[f32; NODES]; NODES]>>,
    /// Beats until somebody has to look at them again.
    sounded: u32,
}
/// Places along a square at which its depth is known, from edge to edge.
const NODES: usize = 9;
/// Beats for which the depth of a square holds, about two seconds, and where nothing of
/// it comes near a shore, about ten.
const SOUNDED: [u32; 2] = [32, 160];

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Layer {
    squares: BTreeMap<Key, Square>,
    /// What a time does to each wave, by log depth, the exact step and log gravity, so that a
    /// cold cache after a restart gives the same wave.
    #[serde(skip)]
    laws: BTreeMap<(i32, u64, i32), Arc<Law>>,
}

/// What a time does to each wave of a piece. The heights h and the potentials v lie in
/// one complex field h + iv, and a wave of it becomes
/// keeps·z - i(turns·z + swaps·z'), where z' is the conjugate of the one that runs the
/// other way.
struct Law {
    keeps: Vec<f32>,
    turns: Vec<f32>,
    swaps: Vec<f32>,
}

/// A square to draw: the corner of its first cell, and [`AREA`] cells along x first.
#[derive(Clone, Debug)]
pub struct Shown {
    pub corner: Location,
    /// 0 for fine cells and 1 for wide ones, see [`CELLS`].
    pub layer: usize,
    stamp: u64,
    was: u64,
    before: Arc<Vec<Pair>>,
    now: Arc<Vec<Pair>>,
    next: Arc<Vec<Pair>>,
    given: Option<Arc<Vec<Pair>>>,
}
impl Shown {
    /// Changes with whatever is in it, see [`Picture::on`] for `past`.
    pub fn stamp(&self, past: bool) -> u64 {
        if past { self.was } else { self.stamp }
    }
    /// Height at the last beat and at the next, m, or at the last two for a moment
    /// before the last one.
    pub fn heights(&self, cell: usize, past: bool) -> [f32; 2] {
        if past {
            return [self.before[cell][0], self.now[cell][0]];
        }
        let more = self.given.as_ref().map_or(0., |g| g[cell][0]);
        [self.now[cell][0] + more, self.next[cell][0] + more]
    }
}

/// All waves of a moment.
#[derive(Clone, Debug, Default)]
pub struct Picture {
    pub squares: Vec<Shown>,
    /// See [`Swell::between`].
    pub between: [f64; 2],
}
impl Picture {
    /// Whether `lag` seconds ago was before the last beat, and how far that moment is on
    /// its way from one beat to the next. A tick can begin before a beat and end after it.
    pub fn on(&self, lag: f64) -> (bool, f64) {
        way((self.between[0] - lag) / self.between[1].max(1e-6))
    }
    /// Metres by which the waves lift the water at a place, `lag` seconds ago, and the
    /// most that each layer moves it up or down between its two beats.
    pub fn lifts(&self, at: Location, lag: f64) -> [f64; 2] {
        let (past, on) = self.on(lag);
        let fine = cell(at).map(|(i, _)| i);
        let of = |s: &Shown| -> [f64; 2] {
            let wide = if s.layer == 0 { 1 } else { i128::from(COARSER) };
            let from =
                cell(s.corner.translated([0.5 * CELLS[0], 0., 0.5 * CELLS[0]])).map(|(i, _)| i);
            let [x, z] = [0, 1].map(|k| (fine[k] - from[k]).div_euclid(wide));
            let inside = |v: i128| (0..HOP as i128).contains(&v);
            if s.corner.chart != at.chart || !inside(x) || !inside(z) {
                return [0.; 2];
            }
            let [a, b] = s
                .heights(z as usize * HOP + x as usize, past)
                .map(f64::from);
            [a + (b - a) * on, a.abs().max(b.abs())]
        };
        self.squares
            .iter()
            .map(of)
            .fold([0.; 2], |sum, s| [sum[0] + s[0], sum[1] + s[1]])
    }
    /// Takes over what `swell` shows, without a copy of any wave.
    pub fn take(&mut self, swell: &Swell) {
        self.squares.clear();
        self.squares.extend(swell.shown());
        self.between = swell.between();
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Swell {
    layers: [Layer; 2],
    /// Seconds since the last beat, less than none before it, and from there to the next
    /// one, or 0 while the water stands at a beat and nobody has moved it on yet.
    time: f64,
    span: f64,
    /// Length of the last tick, s.
    tick: f64,
    stamp: u64,
    #[serde(skip)]
    plans: Option<Plans>,
}
#[derive(Clone)]
struct Plans([Arc<dyn Fft<f32>>; 2]);

/// The depth of the water at a place in m, below zero on dry land.
pub type Depth<'a> = dyn Fn(Location) -> f64 + Sync + 'a;

/// Place of a fine cell's corner, and the fine cell of a place with the share of its
/// width that lies before it.
pub fn corner(chart: u32, cell: [i128; 2]) -> Location {
    let half = |v: i128| (v.div_euclid(2) * PAIR, v.rem_euclid(2) as f64 * CELLS[0]);
    let [(x, a), (z, b)] = cell.map(half);
    Location {
        chart,
        cell: [x, z],
        local: [0.; 3],
    }
    .translated([a, 0., b])
}
pub fn cell(at: Location) -> [(i128, f64); 2] {
    [0, 1].map(|k| {
        let within =
            (at.cell[k].rem_euclid(PAIR) as f64 + at.local[2 * k] / CELL) * 2. / PAIR as f64;
        (
            at.cell[k].div_euclid(PAIR) * 2 + within.floor() as i128,
            within - within.floor(),
        )
    })
}

impl Swell {
    /// Release the working storage as well. A drawing may still have
    /// the last picture, so never reuse one of its stamps.
    pub fn release(&mut self) {
        *self = Self {
            stamp: self.stamp,
            ..Self::default()
        };
    }
    pub fn is_empty(&self) -> bool {
        self.layers.iter().all(|l| l.squares.is_empty())
    }
    /// Squares of each layer that hold waves.
    pub fn len(&self) -> [usize; 2] {
        [0, 1].map(|l| self.layers[l].squares.len())
    }
    pub fn clear(&mut self) {
        *self = Self {
            stamp: self.stamp,
            plans: self.plans.take(),
            ..Self::default()
        };
    }
    pub fn shown(&self) -> impl Iterator<Item = Shown> + '_ {
        self.layers.iter().enumerate().flat_map(|(layer, l)| {
            l.squares.iter().map(move |(&(chart, x, z), s)| {
                let fine = [x, z]
                    .map(|v| v * HOP as i128 * if layer == 0 { 1 } else { i128::from(COARSER) });
                Shown {
                    corner: corner(chart, fine),
                    layer,
                    stamp: s.stamp,
                    was: s.was,
                    before: s.before.clone(),
                    now: s.now.clone(),
                    next: s.next.clone(),
                    given: s.given.clone(),
                }
            })
        })
    }
    /// Seconds since the last beat, and from there to the next one.
    pub fn between(&self) -> [f64; 2] {
        [self.time, if self.span > 0. { self.span } else { BEAT }]
    }
    /// As [`Picture::on`], for the end of the last tick.
    fn share(&self) -> (bool, f64) {
        way(if self.span > 0. {
            self.time / self.span
        } else {
            (self.time / BEAT).min(0.)
        })
    }
    /// Waves of a place now.
    pub fn at(&self, at: Location) -> Wave {
        let mut wave = Wave::default();
        let (past, on) = self.share();
        let on = on as f32;
        for (l, layer) in self.layers.iter().enumerate() {
            if layer.squares.is_empty() {
                continue;
            }
            let [(x, a), (z, b)] = cell(at).map(|(i, s)| {
                // From the middle of one cell to that of the next.
                let wide = if l == 0 { 1. } else { COARSER as f64 };
                let (tile, within) = (
                    i.div_euclid(wide as i128),
                    i.rem_euclid(wide as i128) as f64,
                );
                let v = (within + s) / wide - 0.5;
                (tile + v.floor() as i128 - 1, cubic(v - v.floor()))
            });
            let mut last: Option<(Key, Option<&Square>)> = None;
            for k in 0..4 {
                // Height, potential, and how fast the first one rises, and how the first
                // two change along x.
                let mut row = [0f64; 5];
                for i in 0..4 {
                    let (key, c) = split(at.chart, [x + i as i128, z + k as i128]);
                    let square = match last {
                        Some((of, square)) if of == key => square,
                        _ => layer.squares.get(&key),
                    };
                    last = Some((key, square));
                    let Some(s) = square else { continue };
                    let more = s.given.as_ref().map_or([0.; 2], |g| g[c]);
                    // What came is in the water of the beat before already.
                    let whole = [0, 1].map(|n| s.now[c][n] + more[n]);
                    let ([now, next], more) = if past {
                        ([s.before[c], whole], [0.; 2])
                    } else {
                        ([s.now[c], s.next[c]], more)
                    };
                    let [h, v] =
                        [0, 1].map(|n| f64::from(now[n] + (next[n] - now[n]) * on + more[n]));
                    let rises = if self.span > 0. || past {
                        f64::from(next[0] - now[0]) / self.span.max(BEAT)
                    } else {
                        0.
                    };
                    for (sum, more) in row.iter_mut().zip([
                        a[0][i] * h,
                        a[0][i] * v,
                        a[0][i] * rises,
                        a[1][i] * h,
                        a[1][i] * v,
                    ]) {
                        *sum += more;
                    }
                }
                let per = 1. / CELLS[l];
                wave.height += b[0][k] * row[0];
                wave.slope[0] += b[0][k] * row[3] * per;
                wave.slope[1] += b[1][k] * row[0] * per;
                for (sum, more) in wave.velocity.iter_mut().zip([
                    b[0][k] * row[4] * per,
                    b[0][k] * row[2],
                    b[1][k] * row[1] * per,
                ]) {
                    *sum += more;
                }
            }
        }
        wave
    }
}
/// Of its fine cells.
impl Waves for Swell {
    /// The water stands at a beat once every fifteenth of a second or every tick, in the
    /// tick in which that beat comes, until the waves move on, and whenever there are none.
    fn open(&mut self) -> bool {
        if self.is_empty() {
            (self.time, self.span) = (0., 0.);
        }
        if self.span > 0. && self.time + self.tick > self.span + 1e-9 {
            self.time -= self.span;
            self.span = 0.;
            self.stamp += 1;
            for square in self.layers.iter_mut().flat_map(|l| l.squares.values_mut()) {
                (square.before, square.was) = (
                    std::mem::replace(&mut square.now, square.next.clone()),
                    square.stamp,
                );
                square.stamp = self.stamp;
                if let Some(given) = &square.given {
                    Arc::make_mut(&mut square.before)
                        .iter_mut()
                        .zip(&**given)
                        .for_each(|(c, g)| *c = [c[0] + g[0], c[1] + g[1]]);
                }
            }
        }
        self.span == 0.
    }
    /// The [`RIM`] outermost shares have to be none.
    fn take(&mut self, chart: u32, corner: [i128; 2], shares: &[f32]) -> Vec<Pair> {
        assert!(self.span == 0., "between two beats");
        let n = shares.len();
        assert!(
            shares
                .iter()
                .take(RIM)
                .chain(shares.iter().rev().take(RIM))
                .all(|s| *s == 0.)
        );
        let mut out = vec![[0f32; 2]; n * n];
        self.stamp += 1;
        for (l, layer) in self.layers.iter_mut().enumerate() {
            let wide = if l == 0 { 1 } else { i128::from(COARSER) };
            // The middle of a wide cell lies between two fine ones.
            let share = |k: usize, i: i128| -> f32 {
                let at = |i: i128| {
                    usize::try_from(i - corner[k])
                        .ok()
                        .and_then(|i| shares.get(i))
                        .copied()
                        .unwrap_or(0.)
                };
                if l == 0 {
                    at(i)
                } else {
                    0.5 * (at(i * wide + 1) + at(i * wide + 2))
                }
            };
            let first = corner.map(|c| c.div_euclid(wide) - 2);
            let count = (n as i128 / wide + 6) as usize;
            let mut block = vec![[0f32; 2]; count * count];
            let hop = HOP as i128;
            for tz in first[1].div_euclid(hop)..=(first[1] + count as i128 - 1).div_euclid(hop) {
                for tx in first[0].div_euclid(hop)..=(first[0] + count as i128 - 1).div_euclid(hop)
                {
                    let Some(square) = layer.squares.get_mut(&(chart, tx, tz)) else {
                        continue;
                    };
                    let columns: [f32; HOP] =
                        std::array::from_fn(|x| share(0, tx * hop + x as i128));
                    let rows: [f32; HOP] = std::array::from_fn(|z| share(1, tz * hop + z as i128));
                    if columns.iter().all(|s| *s == 0.) || rows.iter().all(|s| *s == 0.) {
                        continue;
                    }
                    square.stamp = self.stamp;
                    let now = Arc::make_mut(&mut square.now);
                    for (z, row) in rows.iter().enumerate().filter(|(_, s)| **s > 0.) {
                        for (x, column) in columns.iter().enumerate().filter(|(_, s)| **s > 0.) {
                            let c = &mut now[z * HOP + x];
                            let gone = c.map(|v| v * row * column);
                            *c = [c[0] - gone[0], c[1] - gone[1]];
                            let [i, k] = [
                                (tx * hop + x as i128 - first[0]) as usize,
                                (tz * hop + z as i128 - first[1]) as usize,
                            ];
                            block[k * count + i] = gone;
                        }
                    }
                }
            }
            if block.iter().all(|c| *c == [0.; 2]) {
                continue;
            }
            let more = if l == 0 {
                let from = |i: usize| (i / n + 2) * count + i % n + 2;
                (0..n * n).map(|i| block[from(i)]).collect()
            } else {
                spread(
                    &block,
                    [count; 2],
                    &spans(corner[0], n, first[0]),
                    &spans(corner[1], n, first[1]),
                )
            };
            out.iter_mut()
                .zip(more)
                .for_each(|(c, m)| *c = [c[0] + m[0], c[1] + m[1]]);
        }
        out
    }

    /// The wide cells take what they can hold, and the fine ones the rest. Between two
    /// beats they count as if they had come halfway.
    fn give(&mut self, gift: &Gift<'_>) {
        let [nx, nz] = gift.size;
        assert_eq!(gift.cells.len(), nx * nz);
        if gift.cells.iter().all(|c| *c == [0.; 2]) {
            return;
        }
        // Wide cells around all of it, with room for what they sift, and for their picture
        // in the fine ones.
        let wide = i128::from(COARSER);
        const SOFT: usize = SIFT.len() / 2;
        const MARGIN: i128 = 2 + SOFT as i128 + 4;
        let first = gift.corner.map(|c| c.div_euclid(wide) - MARGIN);
        let size = [0, 1].map(|k| {
            ((gift.corner[k] + gift.size[k] as i128 - 1).div_euclid(wide) + MARGIN + 1 - first[k])
                as usize
        });
        let mut coarse = gather(
            gift.cells,
            &spans(gift.corner[0], nx, first[0]),
            &spans(gift.corner[1], nz, first[1]),
            size,
        );
        // Waves of two or three wide cells would come out as others that are not there.
        for on in [1, size[0]] {
            let from = coarse.clone();
            for (i, to) in coarse.iter_mut().enumerate() {
                let (at, count) = if on == 1 {
                    (i % size[0], size[0])
                } else {
                    (i / size[0], size[1])
                };
                *to = [0.; 2];
                for (n, share) in SIFT
                    .iter()
                    .enumerate()
                    .filter(|(n, _)| (SOFT..count + SOFT).contains(&(at + n)))
                {
                    let c = from[i + n * on - SOFT * on];
                    *to = [to[0] + share * c[0], to[1] + share * c[1]];
                }
            }
        }
        // The picture of the wide cells reaches beyond the gift.
        let from = first.map(|f| (f + 2) * wide);
        let [mx, mz] = size.map(|s| (s - 4) * COARSER as usize);
        let mut fine = spread(
            &coarse,
            size,
            &spans(from[0], mx, first[0]),
            &spans(from[1], mz, first[1]),
        );
        fine.iter_mut().for_each(|c| *c = c.map(|v| -v));
        let into = [0, 1].map(|k| (gift.corner[k] - from[k]) as usize);
        for (n, c) in gift.cells.iter().enumerate() {
            let to = &mut fine[(into[1] + n / nx) * mx + into[0] + n % nx];
            *to = [to[0] + c[0], to[1] + c[1]];
        }
        self.stamp += 1;
        let open = self.span == 0.;
        self.layers[1].add(gift.chart, first, size, &coarse, self.stamp, open);
        self.layers[0].add(gift.chart, from, [mx, mz], &fine, self.stamp, open);
    }
}
impl Swell {
    /// Lets `dt` seconds pass under Earth's gravity.
    pub fn follow(&mut self, dt: f64, depth: &Depth<'_>) {
        self.follow_in(dt, depth, &|_| G);
    }
    /// Apply the local downward acceleration in m/s² at each spectral window.
    pub fn follow_in(&mut self, dt: f64, depth: &Depth<'_>, gravity: &dyn Fn(Location) -> f64) {
        if self.is_empty() {
            (self.time, self.span) = (0., 0.);
            return;
        }
        let g = gravity.max(1e-3);
        self.tick = dt;
        if self.open() {
            // Always the same, or its waves would need laws of their own each time.
            // Only ticks that are longer than that take all of it at once.
            self.span = BEAT.max(dt);
            self.stamp += 1;
            let plans = self.plans.get_or_insert_with(|| {
                let mut plan = FftPlanner::new();
                Plans([plan.plan_fft_forward(CUT), plan.plan_fft_inverse(CUT)])
            });
            for (l, layer) in self.layers.iter_mut().enumerate() {
                layer.step(l, self.span, plans, depth, self.stamp, gravity);
            }
        }
        self.time += dt;
    }
}

/// A place on the way from beat to beat, below 0 on the way to the last one.
fn way(share: f64) -> (bool, f64) {
    if share < -1e-9 {
        (true, (share + 1.).max(0.))
    } else {
        (false, share.clamp(0., 1.))
    }
}

/// Weights of four cells in a row for a place at `s` of the way from the second to the
/// third, and how they change from there: the cubic of Keys (1981), which keeps a wave
/// of six cells and more as high as it is.
fn cubic(s: f64) -> [[f64; 4]; 2] {
    let t = 1. - s;
    // For the inner two of them and the outer two.
    let near = |s: f64| [1. + s * s * (1.5 * s - 2.5), s * (4.5 * s - 5.)];
    let far = |s: f64| [-0.5 * s * (1. - s).powi(2), -0.5 * (1. - s) * (1. - 3. * s)];
    let (a, b, c, d) = (far(s), near(s), near(t), far(t));
    [[a[0], b[0], c[0], d[0]], [a[1], b[1], -c[1], -d[1]]]
}
/// For each of `count` fine cells from `from` on along an axis: the lowest of four wide
/// cells, counted from `first`, and their weights.
fn spans(from: i128, count: usize, first: i128) -> Vec<(usize, [f32; 4])> {
    let place = |i: usize| {
        let v =
            ((from - first * i128::from(COARSER)) as f64 + i as f64 + 0.5) / COARSER as f64 - 0.5;
        (
            v.floor() as usize - 1,
            cubic(v - v.floor())[0].map(|w| w as f32),
        )
    };
    (0..count).map(place).collect()
}
/// Fine cells from wide ones, along x first.
fn spread(
    wide: &[Pair],
    size: [usize; 2],
    xs: &[(usize, [f32; 4])],
    zs: &[(usize, [f32; 4])],
) -> Vec<Pair> {
    let mix = |weights: &[f32; 4], of: &dyn Fn(usize) -> Pair| -> Pair {
        (0..4).fold([0.; 2], |sum, k| {
            let c = of(k);
            [sum[0] + weights[k] * c[0], sum[1] + weights[k] * c[1]]
        })
    };
    let mut rows: Vec<Pair> = Vec::with_capacity(size[1] * xs.len());
    for row in wide.chunks_exact(size[0]) {
        rows.extend(xs.iter().map(|(i, w)| mix(w, &|k| row[i + k])));
    }
    let mut fine = Vec::with_capacity(zs.len() * xs.len());
    for (j, w) in zs {
        fine.extend((0..xs.len()).map(|x| mix(w, &|k| rows[(j + k) * xs.len() + x])));
    }
    fine
}
/// The other way around: what each wide cell gets of the fine ones.
fn gather(
    fine: &[Pair],
    xs: &[(usize, [f32; 4])],
    zs: &[(usize, [f32; 4])],
    size: [usize; 2],
) -> Vec<Pair> {
    let share = 1. / COARSER as f32;
    let mut out = vec![[0f32; 2]; size[0] * size[1]];
    let mut wide = vec![[0f32; 2]; size[0]];
    for (row, (j, down)) in fine.chunks_exact(xs.len()).zip(zs) {
        wide.fill([0.; 2]);
        for (c, (i, across)) in row.iter().zip(xs).filter(|(c, _)| **c != [0.; 2]) {
            for (to, w) in wide[*i..].iter_mut().zip(across) {
                *to = [to[0] + share * w * c[0], to[1] + share * w * c[1]];
            }
        }
        for (k, w) in down.iter().enumerate() {
            for (to, c) in out[(j + k) * size[0]..].iter_mut().zip(&wide) {
                *to = [to[0] + share * w * c[0], to[1] + share * w * c[1]];
            }
        }
    }
    out
}
fn split(chart: u32, cell: [i128; 2]) -> (Key, usize) {
    let hop = HOP as i128;
    let [x, z] = cell.map(|c| c.rem_euclid(hop) as usize);
    (
        (chart, cell[0].div_euclid(hop), cell[1].div_euclid(hop)),
        z * HOP + x,
    )
}
/// A square and those around it, row by row.
fn near((chart, x, z): Key) -> [Key; 9] {
    std::array::from_fn(|k| (chart, x + (k % 3) as i128 - 1, z + (k / 3) as i128 - 1))
}
/// Which cells of a neighbour, `k` of three along an axis, lie in a piece, and where
/// they begin in it.
fn part(k: usize) -> (std::ops::Range<usize>, usize) {
    match k {
        0 => (HOP - EDGE..HOP, 0),
        1 => (0..HOP, EDGE),
        _ => (0..EDGE, EDGE + HOP),
    }
}
/// Which ninths of a square do not rest, as [`shared`] counts them.
fn lively(cells: &[Pair], rests: [f32; 2], cell: f32) -> u16 {
    let steep = rests[1] * cell;
    let mut parts = 0;
    for z in 0..HOP {
        for (k, xs) in [0..EDGE, EDGE..HOP - EDGE, HOP - EDGE..HOP]
            .into_iter()
            .enumerate()
        {
            let part = 1 << (3 * (usize::from(z >= EDGE) + usize::from(z >= HOP - EDGE)) + k);
            let moves = |x: usize| {
                let i = z * HOP + x;
                let [h, v] = cells[i];
                let next = |on: bool, i: usize| on && (cells[i][0] - h).abs() > steep;
                h.abs() > rests[0]
                    || v.abs() > 3. * rests[0]
                    || next(x + 1 < HOP, i + 1)
                    || next(z + 1 < HOP, i + HOP)
            };
            if parts & part == 0 && xs.into_iter().any(moves) {
                parts |= part;
            }
        }
    }
    parts
}
/// The ninths of the `n`th neighbour that lie in the piece around a square.
fn shared(n: usize) -> u16 {
    let along = |k: usize| -> u16 { [0b100, 0b111, 0b001][k] };
    (0..3)
        .filter(|z| along(n / 3) >> z & 1 != 0)
        .map(|z| along(n % 3) << (3 * z))
        .sum()
}
/// Weight of a cell along a piece: two neighbours add up to one where they overlap.
fn window(i: usize) -> f32 {
    let i = i.min(CUT - 1 - i) as f64 + 0.5;
    let ramp = 2. * EDGE as f64;
    if i >= ramp {
        1.
    } else {
        (0.5 * PI * i / ramp).sin().powi(2) as f32
    }
}

impl Layer {
    fn blank(stamp: u64) -> Square {
        let empty = Arc::new(vec![[0.; 2]; AREA]);
        Square {
            now: empty.clone(),
            next: empty.clone(),
            given: None,
            stamp,
            before: empty,
            was: u64::MAX - stamp,
            depth: 0.,
            shore: None,
            sounded: 0,
        }
    }
    fn add(
        &mut self,
        chart: u32,
        first: [i128; 2],
        size: [usize; 2],
        cells: &[Pair],
        stamp: u64,
        open: bool,
    ) {
        let hop = HOP as i128;
        let last = [0, 1].map(|k| (first[k] + size[k] as i128 - 1).div_euclid(hop));
        for z in first[1].div_euclid(hop)..=last[1] {
            for x in first[0].div_euclid(hop)..=last[0] {
                // The part of the block in this square.
                let from = [x, z].map(|v| v * hop);
                let range = |k: usize| {
                    (
                        first[k].max(from[k]),
                        (first[k] + size[k] as i128).min(from[k] + hop),
                    )
                };
                let ((x0, x1), (z0, z1)) = (range(0), range(1));
                let row = |z: i128| {
                    &cells[(z - first[1]) as usize * size[0]..]
                        [(x0 - first[0]) as usize..(x1 - first[0]) as usize]
                };
                if (z0..z1).all(|z| row(z).iter().all(|c| c.iter().all(|v| v.abs() < NOTHING))) {
                    continue;
                }
                let square = self
                    .squares
                    .entry((chart, x, z))
                    .or_insert_with(|| Self::blank(stamp));
                let into = if open {
                    &mut square.now
                } else {
                    square
                        .given
                        .get_or_insert_with(|| Arc::new(vec![[0.; 2]; AREA]))
                };
                let given = Arc::make_mut(into);
                for z in z0..z1 {
                    let to = &mut given[(z - from[1]) as usize * HOP + (x0 - from[0]) as usize..];
                    for (to, c) in to.iter_mut().zip(row(z)) {
                        *to = [to[0] + c[0], to[1] + c[1]];
                    }
                }
                square.stamp = stamp;
            }
        }
    }
    /// What `dt` seconds do to each wave over this depth.
    fn law(&mut self, l: usize, depth: f64, dt: f64, gravity: f64) -> Arc<Law> {
        // Steps of a tenth.
        let key = (depth.clamp(0.05, 200.).ln() * 10.).round() as i32;
        let depth = (f64::from(key) * 0.1).exp();
        // One octave in 1024 steps limits relative phase-speed error
        // to ln(2)/4096 while neighbouring windows share a law.
        const BINS: u32 = 1024;
        let bins = f64::from(BINS);
        let down = if gravity.is_finite() { gravity } else { 0. };
        // Same lower limit [m/s²] as Field::down.
        let pull = (down.max(1e-3).log2() * bins).round() as i32;
        let gravity = (f64::from(pull) / bins).exp2();
        let time = dt.to_bits();
        // Ticks of many lengths would fill the memory.
        if self.laws.len() > 256 {
            self.laws.clear();
        }
        let make = || {
            let side = |k: usize| k.min(CUT - k) as f64 * 2. * PI / (CUT as f64 * CELLS[l]);
            let one = |i: usize| {
                let k = side(i % CUT).hypot(side(i / CUT));
                let omega = (gravity * k * (k * depth).tanh()).sqrt();
                let (s, c) = (omega * dt).sin_cos();
                // What the height gets of the potential, and the other way around.
                let [up, down] = if k > 0. {
                    [s * omega / gravity, s * gravity / omega]
                } else {
                    [0., gravity * dt]
                };
                // A transform there and back makes everything this much greater.
                [c, 0.5 * (down + up), 0.5 * (down - up)].map(|v| (v / (CUT * CUT) as f64) as f32)
            };
            let all: Vec<[f32; 3]> = (0..CUT * CUT).map(one).collect();
            let [keeps, turns, swaps] = [0, 1, 2].map(|k| all.iter().map(|one| one[k]).collect());
            Arc::new(Law {
                keeps,
                turns,
                swaps,
            })
        };
        self.laws
            .entry((key, time, pull))
            .or_insert_with(make)
            .clone()
    }
    /// Moves on what `field` gives for each square and its neighbours, and adds it up.
    /// Squares whose whole piece rests give nothing.
    #[expect(
        clippy::too_many_arguments,
        reason = "private helper over layer state and field lookup"
    )]
    fn moved<'a>(
        &mut self,
        l: usize,
        plans: &Plans,
        dt: f64,
        gravity: f64,
        rests: [f32; 2],
        waking: &[Key],
        field: impl Fn(&Key) -> Option<&'a Vec<Pair>> + Sync,
        depths: &BTreeMap<Key, f64>,
        gravity: &dyn Fn(Location) -> f64,
    ) -> BTreeMap<Key, Vec<Pair>> {
        let cell = CELLS[l] as f32;
        // Before the window, or the faint edge of a wave drains away through it.
        let parts: Vec<u16> = waking
            .par_iter()
            .map(|key| field(key).map_or(0, |cells| lively(cells, rests, cell)))
            .collect();
        let parts: BTreeMap<&Key, u16> = waking.iter().zip(parts).collect();
        let stirs = |key: &&Key| {
            near(**key)
                .iter()
                .enumerate()
                .any(|(n, k)| parts.get(k).is_some_and(|p| p & shared(n) != 0))
        };
        let waking: Vec<Key> = waking.iter().filter(stirs).copied().collect();
        let deep = |key: &Key| {
            depths
                .get(key)
                .copied()
                .or_else(|| near(*key).iter().find_map(|k| depths.get(k).copied()))
        };
        let laws: Vec<_> = waking
            .iter()
            .map(|key| {
                let &(chart, x, z) = key;
                let wide = if l == 0 { 1 } else { i128::from(COARSER) };
                let at = corner(
                    chart,
                    [x, z].map(|v| (v * HOP as i128 + HOP as i128 / 2) * wide),
                );
                self.law(l, deep(key).unwrap_or(SHORE[0]), dt, gravity(at))
            })
            .collect();
        let weights: [f32; CUT] = std::array::from_fn(window);
        let pieces: Vec<Vec<Complex32>> = waking
            .par_iter()
            .zip(&laws)
            .map_init(Vec::new, |scratch, (key, law)| {
                let mut piece = vec![Complex32::default(); CUT * CUT];
                for (n, key) in near(*key).iter().enumerate() {
                    let Some(cells) = field(key) else { continue };
                    let ((xs, x0), (zs, z0)) = (part(n % 3), part(n / 3));
                    for (row, z) in zs.enumerate() {
                        let to = &mut piece[(z0 + row) * CUT + x0..];
                        to.iter_mut()
                            .zip(&cells[z * HOP..][xs.clone()])
                            .for_each(|(to, c)| *to = Complex32::new(c[0], c[1]));
                    }
                }
                for (i, c) in piece.iter_mut().enumerate() {
                    *c *= weights[i % CUT] * weights[i / CUT];
                }
                turn(&mut piece, plans, law, scratch);
                piece
            })
            .collect();
        // Every square gets the parts of all pieces that reach it.
        let of: BTreeMap<Key, &Vec<Complex32>> = waking.iter().copied().zip(&pieces).collect();
        let to: BTreeSet<Key> = of.keys().flat_map(|k| near(*k)).collect();
        let to: Vec<Key> = to.into_iter().collect();
        let sums: Vec<Vec<Pair>> = to
            .par_iter()
            .map(|key| {
                let mut sum = vec![[0f32; 2]; AREA];
                for (n, from) in near(*key).iter().enumerate() {
                    let Some(piece) = of.get(from) else { continue };
                    // Seen from the neighbour, this square lies on the other side.
                    let there = |k: usize| part(2 - k);
                    let ((xs, x0), (zs, z0)) = (there(n % 3), there(n / 3));
                    for (row, z) in zs.enumerate() {
                        let from = &piece[(z0 + row) * CUT + x0..];
                        for (to, c) in sum[z * HOP..][xs.clone()].iter_mut().zip(from) {
                            *to = [to[0] + c.re, to[1] + c.im];
                        }
                    }
                }
                sum
            })
            .collect();
        to.into_iter().zip(sums).collect()
    }
    /// Adds what came since the last beat, and looks `span` seconds ahead.
    fn step(
        &mut self,
        l: usize,
        span: f64,
        plans: &Plans,
        depth: &Depth<'_>,
        stamp: u64,
        gravity: &dyn Fn(Location) -> f64,
    ) {
        let given: BTreeMap<Key, Arc<Vec<Pair>>> = self
            .squares
            .iter_mut()
            .filter_map(|(k, s)| Some((*k, s.given.take()?)))
            .collect();
        let around: BTreeSet<Key> = given.keys().flat_map(|k| near(*k)).collect();
        let around: Vec<Key> = around.into_iter().collect();
        for key in &around {
            self.squares
                .entry(*key)
                .or_insert_with(|| Self::blank(stamp));
        }
        self.sound(l, span, depth);
        let depths: BTreeMap<Key, f64> = self.squares.iter().map(|(k, s)| (*k, s.depth)).collect();
        if !given.is_empty() {
            // It came half a beat ago on average, and on top of waves, so it may be
            // lower than they.
            let came = self.moved(
                l,
                plans,
                0.5 * BEAT,
                gravity,
                [0.; 2],
                &around,
                |k| given.get(k).map(|g| &**g),
                &depths,
                gravity,
            );
            for (key, came) in came {
                let square = self
                    .squares
                    .entry(key)
                    .or_insert_with(|| Self::blank(stamp));
                Arc::make_mut(&mut square.now)
                    .iter_mut()
                    .zip(came)
                    .for_each(|(c, g)| *c = [c[0] + g[0], c[1] + g[1]]);
            }
        }
        let fields: BTreeMap<Key, Arc<Vec<Pair>>> = self
            .squares
            .iter()
            .map(|(k, s)| (*k, s.now.clone()))
            .collect();
        // A neighbour's window holds the other half of whatever comes near an edge, so it
        // has to be there before the wave is, or a slow one drains away at the edge.
        let waking: BTreeSet<Key> = fields.keys().flat_map(|k| near(*k)).collect();
        let waking: Vec<Key> = waking.into_iter().collect();
        let mut next = self.moved(
            l,
            plans,
            span,
            gravity,
            RESTS,
            &waking,
            |k| fields.get(k).map(|f| &**f),
            &depths,
            gravity,
        );
        self.squares.retain(|key, square| {
            square.next = next
                .remove(key)
                .map_or_else(|| Arc::new(vec![[0.; 2]; AREA]), Arc::new);
            square.stamp = stamp;
            let still = |cells: &[Pair]| cells.iter().all(|c| *c == [0.; 2]);
            !(still(&square.next) && still(&square.now))
        });
        // Squares that a wave only enters now.
        for (key, cells) in next {
            if cells.iter().any(|c| c[0].abs() > 0.2 * RESTS[0]) {
                self.squares.insert(
                    key,
                    Square {
                        next: Arc::new(cells),
                        ..Self::blank(stamp)
                    },
                );
            }
        }
    }
    /// Looks how deep the water is under every square, and takes the waves off that
    /// have come to a shore.
    fn sound(&mut self, l: usize, span: f64, depth: &Depth<'_>) {
        let wide = if l == 0 { 1 } else { i128::from(COARSER) };
        let step = HOP as i128 * wide / (NODES as i128 - 1);
        self.squares
            .par_iter_mut()
            .for_each(|((chart, x, z), square)| {
                if square.sounded == 0 {
                    let from = [*x, *z].map(|v| v * HOP as i128 * wide);
                    let nodes: [[f32; NODES]; NODES] = std::array::from_fn(|z| {
                        std::array::from_fn(|x| {
                            depth(corner(
                                *chart,
                                [from[0] + x as i128 * step, from[1] + z as i128 * step],
                            )) as f32
                        })
                    });
                    let wet = nodes
                        .as_flattened()
                        .iter()
                        .map(|d| f64::from(*d))
                        .filter(|d| *d > SHORE[0]);
                    let (sum, count) = wet.fold((0., 0.), |(s, n), d| (s + d, n + 1.));
                    square.depth = if count > 0. { sum / count } else { SHORE[0] };
                    square.shore = nodes
                        .as_flattened()
                        .iter()
                        .any(|d| f64::from(*d) < SHORE[1])
                        .then(|| Arc::new(nodes));
                    let deep = nodes
                        .as_flattened()
                        .iter()
                        .all(|d| f64::from(*d) > 2. * SHORE[1]);
                    // Not all of them at the same beat.
                    let beats = SOUNDED[usize::from(deep)];
                    square.sounded = beats + (x + 3 * z).rem_euclid(8) as u32 * beats / 32;
                }
                square.sounded -= 1;
                let Some(nodes) = &square.shore else { return };
                let now = Arc::make_mut(&mut square.now);
                for (i, c) in now.iter_mut().enumerate() {
                    let [px, pz] = [i % HOP, i / HOP]
                        .map(|v| (v as f32 + 0.5) * (NODES - 1) as f32 / HOP as f32);
                    let (a, b) = (px as usize, pz as usize);
                    let (s, t) = (px - a as f32, pz - b as f32);
                    let at = |a: usize, b: usize| nodes[b][a];
                    let here = (at(a, b) * (1. - s) + at(a + 1, b) * s) * (1. - t)
                        + (at(a, b + 1) * (1. - s) + at(a + 1, b + 1) * s) * t;
                    // Gone within a second at the shore, and slower before it.
                    let share =
                        ((SHORE[1] - f64::from(here)) / (SHORE[1] - SHORE[0])).clamp(0., 1.);
                    if share > 0. {
                        let keep = (-3. * share * share * span).exp() as f32;
                        *c = c.map(|v| v * keep);
                    }
                }
            });
    }
}

/// Moves one piece on by the law of its depth.
fn turn(piece: &mut [Complex32], plans: &Plans, law: &Law, scratch: &mut Vec<Complex32>) {
    let need = plans.0[0]
        .get_inplace_scratch_len()
        .max(plans.0[1].get_inplace_scratch_len())
        .max(CUT * CUT);
    if scratch.len() < need {
        scratch.resize(need, Complex32::default());
    }
    // Rows and columns stay swapped in between, which is all the same to the law.
    let both = |piece: &mut [Complex32], scratch: &mut [Complex32], way: usize| {
        plans.0[way].process_with_scratch(piece, scratch);
        flip(piece);
        plans.0[way].process_with_scratch(piece, scratch);
    };
    both(piece, scratch, 0);
    let back = &mut scratch[..CUT * CUT];
    for (row, from) in back
        .as_chunks_mut::<CUT>()
        .0
        .iter_mut()
        .zip((0..CUT).map(|z| (CUT - z) % CUT * CUT))
    {
        let from = &piece[from..][..CUT];
        row[0] = from[0].conj();
        row[1..]
            .iter_mut()
            .zip(from[1..].iter().rev())
            .for_each(|(to, c)| *to = c.conj());
    }
    let Law {
        keeps,
        turns,
        swaps,
    } = law;
    for ((((z, back), keeps), turns), swaps) in piece
        .iter_mut()
        .zip(&*back)
        .zip(keeps)
        .zip(turns)
        .zip(swaps)
    {
        let (x, y) = (
            turns * z.re + swaps * back.re,
            turns * z.im + swaps * back.im,
        );
        *z = Complex32::new(keeps * z.re + y, keeps * z.im - x);
    }
    both(piece, scratch, 1);
}
/// Swaps rows and columns, in blocks that stay in the cache.
fn flip(piece: &mut [Complex32]) {
    const B: usize = 8;
    for i in (0..CUT).step_by(B) {
        for j in (0..=i).step_by(B) {
            for a in i..i + B {
                for b in j..(j + B).min(a) {
                    piece.swap(a * CUT + b, b * CUT + a);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEEP: f64 = 4.;
    fn lake(_: Location) -> f64 {
        DEEP
    }
    /// Lengths without any order that fall across the beats in every way.
    fn uneven(k: usize, [least, most]: [f64; 2]) -> f64 {
        least + (most - least) * (k * 7919 % 997) as f64 / 997.
    }
    /// What frames show at one place goes on evenly, whatever the ticks are.
    #[test]
    fn the_picture_goes_evenly_from_beat_to_beat_in_uneven_ticks() {
        const FRAMES: f64 = 144.;
        let packet = Packet {
            long: 6.,
            wide: 12.,
            height: 0.3,
        };
        for range in [
            [1. / 60.; 2],
            [1. / 60., 1.004 / 60.],
            [0.014, 0.02],
            [0.004, 0.033],
        ] {
            let (mut swell, mut shown) = (Swell::default(), Picture::default());
            packet.give(&mut swell, [0., 0.]);
            let at = Location::default().translated([1., 0., 0.5]);
            let (mut time, mut rows) = (0., Vec::new());
            for k in 0.. {
                let dt = uneven(k, range);
                swell.follow(dt, &lake);
                time += dt;
                shown.take(&swell);
                while (rows.len() as f64 + 0.37) / FRAMES <= time {
                    rows.push(shown.lifts(at, time - (rows.len() as f64 + 0.37) / FRAMES)[0]);
                }
                if time > 3. {
                    break;
                }
            }
            let steps: Vec<f64> = rows.windows(2).map(|w| w[1] - w[0]).collect();
            let mean = |of: &mut dyn Iterator<Item = f64>, n: usize| {
                (of.map(|v| v * v).sum::<f64>() / n as f64).sqrt()
            };
            let usual = mean(&mut steps.iter().copied(), steps.len());
            let off = mean(
                &mut steps.windows(3).map(|w| w[1] - 0.5 * (w[0] + w[2])),
                steps.len(),
            );
            assert!(
                off < 0.08 * usual,
                "{off} m of {usual} m a frame at ticks of {range:?} s"
            );
        }
    }

    /// Waves of a length under a round hill of heights, on their way along x.
    struct Packet {
        long: f64,
        wide: f64,
        height: f64,
    }
    impl Packet {
        fn speeds(&self) -> [f64; 3] {
            let k = 2. * PI / self.long;
            let omega = (G * k * (k * DEEP).tanh()).sqrt();
            [k, omega, crate::airy::group(omega, k, DEEP)]
        }
        /// Height and potential at a place in m.
        fn at(&self, x: f64, z: f64) -> [f64; 2] {
            let [k, omega, _] = self.speeds();
            let hill = self.height * (-(x * x + z * z) / (2. * self.wide * self.wide)).exp();
            [hill * (k * x).cos(), hill * (k * x).sin() * G / omega]
        }
        fn give(&self, swell: &mut Swell, middle: [f64; 2]) {
            self.give_in(swell, middle, 1.);
        }
        fn give_in(&self, swell: &mut Swell, middle: [f64; 2], scale: f64) {
            let n = (8. * self.wide / CELLS[0]).ceil() as usize;
            let corner = middle.map(|m| (m / CELLS[0]).round() as i128 - n as i128 / 2);
            let cells: Vec<Pair> = (0..n * n)
                .map(|i| {
                    let [x, z] = [i % n, i / n].map(|v| v as f64 + 0.5);
                    let place = |v: f64, k: usize| (corner[k] as f64 + v) * CELLS[0] - middle[k];
                    let [h, v] = self.at(place(x, 0), place(z, 1));
                    [h as f32, (scale * v) as f32]
                })
                .collect();
            swell.give(&Gift {
                chart: 0,
                corner,
                size: [n, n],
                cells: &cells,
            });
        }
    }
    fn go(swell: &mut Swell, time: f64, rate: f64) {
        for _ in 0..(time * rate).round() as usize {
            swell.follow(1. / rate, &lake);
        }
    }
    /// Sum of the squared heights, and where its middle lies along x.
    fn look(swell: &Swell) -> [f64; 2] {
        let corners: Vec<[f64; 2]> = swell
            .shown()
            .map(|s| s.corner.relative_to(Location::default()))
            .map(|c| [c[0], c[2]])
            .collect();
        let low = [0, 1].map(|k| corners.iter().map(|c| c[k]).fold(f64::MAX, f64::min));
        let high = [0, 1]
            .map(|k| corners.iter().map(|c| c[k]).fold(f64::MIN, f64::max) + CELLS[1] * HOP as f64);
        let count = [0, 1].map(|k| ((high[k] - low[k]) / CELLS[0]).round() as i128);
        let from = low.map(|v| (v / CELLS[0]).round() as i128);
        let mut sums = [0.; 2];
        for z in 0..count[1] {
            for x in 0..count[0] {
                let middle = corner(0, [from[0] + x, from[1] + z]).translated([
                    0.5 * CELLS[0],
                    0.,
                    0.5 * CELLS[0],
                ]);
                let e = swell.at(middle).height.powi(2);
                sums = [
                    sums[0] + e,
                    sums[1] + e * middle.relative_to(Location::default())[0],
                ];
            }
        }
        [sums[0], sums[1] / sums[0]]
    }

    #[test]
    fn a_place_and_its_cell_agree() {
        for fine in [[0, 0], [7, -3], [-101, 48]] {
            let at = corner(0, fine).translated([0.1, 0., 0.1]);
            let [(x, a), (z, b)] = cell(at);
            assert_eq!([x, z], fine);
            assert!((a * CELLS[0] - 0.1).abs() < 1e-9 && (b * CELLS[0] - 0.1).abs() < 1e-9);
        }
    }
    #[test]
    fn what_is_given_is_there() {
        for long in [2., 6., 15.] {
            let packet = Packet {
                long,
                wide: 1.5 * long,
                height: 0.2,
            };
            let mut swell = Swell::default();
            packet.give(&mut swell, [3., -5.]);
            for x in [-0.4, 0., 0.3, 1.] {
                let [there, _] = packet.at(x * long, 0.);
                let here = swell
                    .at(Location::default().translated([3. + x * long, 0., -5.]))
                    .height;
                assert!(
                    (here - there).abs() < 0.12 * packet.height,
                    "{long} m long at {x}: {here:.3}, not {there:.3}"
                );
            }
        }
    }
    /// Over a minute and many squares, at any rate, with the speed of their group.
    #[test]
    fn waves_run_on_as_high_as_they_were() {
        for long in [1.4, 2.8, 5.6, 11.] {
            let packet = Packet {
                long,
                wide: 2. * long,
                height: 0.1,
            };
            let [_, _, group] = packet.speeds();
            for rate in [15., 60., 240.] {
                let mut swell = Swell::default();
                packet.give(&mut swell, [2., 1.]);
                go(&mut swell, 2., rate);
                let [before, start] = look(&swell);
                go(&mut swell, 40., rate);
                let [after, end] = look(&swell);
                let (kept, pace) = ((after / before).sqrt(), (end - start) / 40. / group);
                println!(
                    "{long:5} m at {rate:3}/s: height {kept:.3}, speed {pace:.3}, squares {:?}",
                    swell.len()
                );
                assert!(
                    (kept - 1.).abs() < 0.05 && (pace - 1.).abs() < 0.03,
                    "{long} m: height {kept:.3}, speed {pace:.3} of what is right"
                );
            }
        }
    }
    /// Two trains go through each other: their sum in the middle, and each as before
    /// behind it.
    #[test]
    fn crossing_waves_add_up_and_part_again() {
        let packet = Packet {
            long: 3.,
            wide: 6.,
            height: 0.1,
        };
        let run = |both: [bool; 2]| {
            let mut swell = Swell::default();
            for (on, from) in both.into_iter().zip([-20., 0.]) {
                if on {
                    packet.give(&mut swell, [from, 0.]);
                }
            }
            go(&mut swell, 6., 60.);
            swell
        };
        let [both, one, other] = [[true; 2], [true, false], [false, true]].map(run);
        for i in 0..200 {
            let at = Location::default().translated([0.3 * f64::from(i) - 20., 0., 0.7]);
            let [sum, a, b] = [&both, &one, &other].map(|s| s.at(at).height);
            assert!(
                (sum - a - b).abs() < 1.5e-3,
                "{sum:.4} is not {a:.4} and {b:.4}"
            );
        }
    }
    /// Five minutes over a bed of ridges and holes, where neighbouring squares hold other
    /// depths: no wave grows, and the water stays as high as it was on the whole.
    #[test]
    fn an_uneven_bed_neither_lifts_the_water_nor_feeds_the_waves() {
        let bed = |at: Location| {
            let [x, _, z] = at.relative_to(Location::default());
            2.4 + 1.6 * (x / 7.).sin() * (z / 11.).cos()
        };
        for (long, parts) in [(2.8, 10), (11., 10), (60., 4)] {
            let mut swell = Swell::default();
            Packet {
                long,
                wide: 12.,
                height: 0.1,
            }
            .give(&mut swell, [2., 1.]);
            let mut before = 0.;
            for part in 0..=parts {
                // Sum of the squares, and mean height over all squares with waves.
                let (mut most, mut sum, mut mean, mut areas) = (0f32, 0., 0., [0f64; 2]);
                for s in swell.shown() {
                    let cell = CELLS[s.layer].powi(2);
                    for h in (0..AREA).map(|i| s.heights(i, false)[0]) {
                        (most, sum, mean) = (
                            most.max(h.abs()),
                            sum + f64::from(h).powi(2) * cell,
                            mean + f64::from(h) * cell,
                        );
                    }
                    areas[s.layer] += AREA as f64 * cell;
                }
                let area = areas[0].max(areas[1]);
                println!(
                    "{long} m after {:3} s: at most {most:.4} m, sum {sum:.3}, level {:.2} mm, {:?}",
                    30 * part,
                    1e3 * mean / f64::max(area, 1.),
                    swell.len()
                );
                if part == 0 {
                    before = sum;
                }
                assert!(
                    sum < 1.1 * before,
                    "{long} m: the waves grow from {before:.3} to {sum:.3}"
                );
                assert!(
                    part == 0 || mean.abs() < 5e-4 * f64::max(area, 1.),
                    "{long} m: the level moves by {mean:.2} m3 on {area:.0} m2"
                );
                for _ in 0..30 * 15 {
                    swell.follow(1. / 15., &bed);
                }
            }
        }
    }
    #[test]
    fn local_gravity_sets_the_period_even_at_cached_depth() {
        let mut layer = Layer::default();
        let full = layer.law(0, 4., 1. / 15., G);
        let weak = layer.law(0, 4., 1. / 15., G / 4.);
        let half_time = layer.law(0, 4., 1. / 30., G);
        assert_ne!(weak.keeps, full.keeps);
        assert_eq!(weak.keeps, half_time.keeps);
        assert!(Arc::ptr_eq(&full, &layer.law(0, 4., 1. / 15., G + 1e-8)));
        for down in [0., f64::NAN] {
            let law = layer.law(0, 4., 1. / 15., down);
            assert!(law.turns.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn quarter_gravity_moves_a_packet_half_as_fast() {
        let packet = Packet {
            long: 3.,
            wide: 3.,
            height: 0.1,
        };
        let run = |scale: f64| {
            let mut swell = Swell::default();
            packet.give_in(&mut swell, [0., 0.], scale);
            for _ in 0..8 {
                swell.follow_in(BEAT / scale, &lake, &|_| G * scale * scale);
            }
            look(&swell)
        };
        let [energy, centre] = run(1.);
        let [weak, halfway] = run(0.5);
        assert!(centre > 0.);
        assert!((energy - weak).abs() < 1e-4 * energy);
        assert!((centre - halfway).abs() < 1e-4);
    }

    #[test]
    fn still_water_costs_nothing() {
        let mut swell = Swell::default();
        Packet {
            long: 2.,
            wide: 2.,
            height: 0.0002,
        }
        .give(&mut swell, [0., 0.]);
        go(&mut swell, 2., 60.);
        assert!(swell.is_empty(), "{:?} squares", swell.len());
    }
    #[test]
    #[ignore = "a measurement"]
    fn cost_of_a_turn() {
        let mut plan = FftPlanner::new();
        let plans = Plans([plan.plan_fft_forward(CUT), plan.plan_fft_inverse(CUT)]);
        let law = Layer::default().law(0, 4., 1. / 15., G);
        let mut piece: Vec<Complex32> = (0..CUT * CUT)
            .map(|i| Complex32::new((i as f32).sin(), 0.))
            .collect();
        let mut scratch = vec![];
        let time = |what: &str, f: &mut dyn FnMut()| {
            let mut best = f64::MAX;
            for _ in 0..200 {
                let from = std::time::Instant::now();
                f();
                best = best.min(from.elapsed().as_secs_f64());
            }
            println!("{what}: {:.1} us", best * 1e6);
        };
        time("turn", &mut || turn(&mut piece, &plans, &law, &mut scratch));
        time("flip", &mut || flip(&mut piece));
        time("rows", &mut || {
            plans.0[0].process_with_scratch(&mut piece, &mut scratch)
        });
        time("new", &mut || {
            drop(std::hint::black_box(vec![Complex32::default(); CUT * CUT]))
        });
    }
    #[test]
    #[ignore = "a measurement"]
    fn cost() {
        let mut swell = Swell::default();
        for k in 0..12 {
            Packet {
                long: 3.,
                wide: 6.,
                height: 0.1,
            }
            .give(&mut swell, [0., 20. * f64::from(k)]);
            Packet {
                long: 9.,
                wide: 12.,
                height: 0.1,
            }
            .give(&mut swell, [0., 20. * f64::from(k)]);
        }
        go(&mut swell, 1., 60.);
        // Time of all threads, in hundredths of a second.
        let spent = || {
            let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
            stat.split(' ')
                .skip(13)
                .take(2)
                .filter_map(|v| v.parse::<f64>().ok())
                .sum::<f64>()
        };
        let (from, before) = (std::time::Instant::now(), spent());
        go(&mut swell, 8., 60.);
        let count: usize = swell.len().iter().sum();
        println!(
            "{:?} squares, {:.2} ms a tick",
            swell.len(),
            from.elapsed().as_secs_f64() * 1e3 / 480.
        );
        println!(
            "{:.1} us of all threads for a square and a beat",
            (spent() - before) * 1e4 / 120. / count as f64
        );
    }

    /// Lower gravity slows far-field swell dispersion by `sqrt(g / g_earth)`.
    #[test]
    fn lower_gravity_slows_swell_by_sqrt_g() {
        let travel = |g: f64| {
            let mut swell = Swell::default();
            let depth = 10.;
            let long = 6.;
            let wide = 8.;
            let k = 2. * PI / long;
            let omega = (g * k * (k * depth).tanh()).sqrt();
            let n = 64;
            let mut cells = vec![[0f32; 2]; n * n];
            for j in 0..n {
                for i in 0..n {
                    let x = (i as f64 - 0.5 * n as f64) * CELLS[0];
                    let z = (j as f64 - 0.5 * n as f64) * CELLS[0];
                    let hill = 0.1 * (-(x * x + z * z) / (wide * wide)).exp();
                    cells[j * n + i] = [
                        (hill * (k * x).cos()) as f32,
                        (hill * (k * x).sin() * g / omega) as f32,
                    ];
                }
            }
            swell.give(&Gift {
                chart: 0,
                corner: [-(n as i128 / 2), -(n as i128 / 2)],
                size: [n, n],
                cells: &cells,
            });
            for _ in 0..120 {
                swell.follow_in(1. / 15., &|_| depth, &|_| g);
            }
            // Energy centroid along +X after 8 s.
            let (mut num, mut den) = (0., 0.);
            for idx in -60..=160 {
                let x = 0.25 * f64::from(idx);
                let h = swell.at(Location::new(x, 0., 0.)).height;
                num += x * h * h;
                den += h * h;
            }
            num / den.max(1e-12)
        };
        let earth = travel(G);
        let moon = travel(1.62);
        let ratio = moon / earth.max(1e-6);
        let expected = (1.62 / G).sqrt();
        assert!(
            (ratio - expected).abs() < 0.04,
            "earth={earth:.2} m moon={moon:.2} m ratio={ratio:.3} expected={expected:.3}"
        );
    }
}
