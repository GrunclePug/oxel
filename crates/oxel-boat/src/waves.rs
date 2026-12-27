//! The waves of one boat: a square of water that moves along with it, with the
//! true speed of every wave length and depth. The hull presses on it and reads
//! its level back. The slope of that is the wave resistance, and the surface is
//! the wake. Waves add up, so other boats and the shore read the sum.
//!
//! In a world the square is a window on the water of all. Whatever runs out of it
//! goes on in the [`Waves`] of the place, and whatever comes in from there is felt like its own.
use crate::body::{Body, Sea, Water};
use crate::foil::{G, RHO};
use crate::hull::Hull;
use glam::{DVec2, DVec3};
use oxel_ground::swell::{CELLS, Gift, Waves};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::f64::consts::PI;
use std::sync::Arc;

/// Longest step over the root of a cell's length over g.
/// At twice this, a loaded boat kept heaving by centimetres after a push.
const PACE: f64 = 0.1;
/// Friction in a [`Patch::period`] over the cube of the angle that a wave turns
/// by in it.
const RUB: f64 = 0.1;
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Patch {
    pub n: usize,
    pub cell: f64,
    /// Downward acceleration for both the loads and the waves they make, m/s².
    gravity: f64,
    /// Lowest cell of the window. Cells keep their place in memory (a torus).
    corner: [i64; 2],
    /// Surface height with the hollow under a resting hull filled up, and
    /// potential times wave number over speed.
    height: Vec<f32>,
    potential: Vec<f32>,
    /// Waves of that filling, as the water feels it.
    filled: Vec<Complex32>,
    /// Height that the pressure of the hull would press down at rest, and the
    /// part of it that comes from floating alone.
    next: [Vec<f32>; 2],
    /// Depth of a box that floats as deep as the hull.
    pub sunk: f64,
    /// Surface and floating part as the whole depth of the hull feels them,
    /// now and one step before.
    felt: [Vec<Complex32>; 2],
    /// Where the hull was when it pressed and at the end of the last step, now
    /// and one step before.
    was: [DVec3; 4],
    sum: DVec3,
    /// The way that it pointed then, along X and Z, and where it points now.
    ways: [DVec2; 4],
    way: DVec2,
    points: DVec2,
    /// Steps of the hull since then, over those it takes in all.
    since: f64,
    share: f64,
    /// The same as a number, and as time in s.
    count: usize,
    time: f64,
    /// What the hull read across itself after the last step: surface and
    /// floating part, now and one step before.
    lines: Vec<[f64; 4]>,
    /// Phase speed over g for each wave, and what a step turns it by.
    turn: Vec<[f32; 3]>,
    /// Share of a load at the depth of the hull that a wave feels, and the
    /// depth it holds for.
    reach: Vec<f32>,
    known: Vec<f32>,
    reached: f64,
    /// What is left after a step in the cells nearest to the edge.
    fade: Vec<f32>,
    /// The waves go on outside, so the window only moves when it shares them.
    shared: bool,
    planned: (f64, f64, f64),
    #[serde(skip)]
    work: [Vec<Complex32>; 2],
    #[serde(skip)]
    scratch: Vec<Complex32>,
    #[serde(skip, default = "crate::state::plans")]
    fft: [Arc<dyn Fft<f32>>; 2],
}

impl Patch {
    pub(crate) fn fits(&self) -> bool {
        let n = self.n;
        (8..=1024).contains(&n)
            && n.is_power_of_two()
            && self.cell.is_finite()
            && self.cell > 0.
            && [
                self.height.len(),
                self.potential.len(),
                self.filled.len(),
                self.next[0].len(),
                self.next[1].len(),
                self.felt[0].len(),
                self.felt[1].len(),
                self.turn.len(),
                self.reach.len(),
            ]
            .into_iter()
            .all(|len| len == n * n)
    }

    pub(crate) fn replan(&mut self) {
        // FFT workspace sizes depend on the machine that reads the save.
        let mut planner = FftPlanner::new();
        self.fft = [
            planner.plan_fft_forward(self.n),
            planner.plan_fft_inverse(self.n),
        ];
        self.work = std::array::from_fn(|_| vec![Complex32::default(); self.n * self.n]);
        self.scratch.resize(
            self.fft[0]
                .get_inplace_scratch_len()
                .max(self.fft[1].get_inplace_scratch_len()),
            Complex32::default(),
        );
    }

    /// `n` has to be a power of two, at least 8.
    pub fn new(n: usize, cell: f64, centre: DVec3) -> Self {
        assert!(n.is_power_of_two() && n >= 8);
        let mut plan = FftPlanner::new();
        let fft = [plan.plan_fft_forward(n), plan.plan_fft_inverse(n)];
        let zero = vec![0f32; n * n];
        let empty = vec![Complex32::default(); n * n];
        let mut patch = Self {
            n,
            cell,
            gravity: G,
            corner: [0; 2],
            height: zero.clone(),
            potential: zero.clone(),
            filled: empty.clone(),
            next: [zero.clone(), zero],
            sunk: 0.,
            felt: [empty.clone(), empty.clone()],
            was: [centre; 4],
            sum: DVec3::ZERO,
            ways: [DVec2::X; 4],
            way: DVec2::ZERO,
            points: DVec2::X,
            since: 0.,
            share: 1.,
            count: 0,
            time: 0.,
            lines: vec![],
            turn: vec![[0.; 3]; n * n],
            reach: vec![1.; n * n],
            known: vec![],
            reached: 0.,
            fade: vec![],
            shared: false,
            planned: (0., 0., 0.),
            work: [empty.clone(), empty],
            scratch: vec![
                Complex32::default();
                fft[0]
                    .get_inplace_scratch_len()
                    .max(fft[1].get_inplace_scratch_len())
            ],
            fft,
        };
        patch.corner = patch.around(centre);
        patch
    }
    /// The water round a hull at rest, with 28 cells to its length.
    pub fn of(hull: &mut Hull, body: &Body, centre: DVec3, n: usize) -> Self {
        Self::under(hull, body, centre, n, hull.length() / 28.)
    }
    /// The same with cells of a given size.
    pub fn under(hull: &mut Hull, body: &Body, centre: DVec3, n: usize, cell: f64) -> Self {
        let mut patch = Self::new(n, cell, body.at);
        patch.gravity = body.gravity;
        patch.point([body.turn * DVec3::Z; 2]);
        (patch.ways, patch.way) = ([patch.points; 4], DVec2::ZERO);
        let mut still = *body;
        (still.velocity, still.spin) = (DVec3::ZERO, DVec3::ZERO);
        let wet = hull.step(&still, centre, &[0.; 6], &Sea::default(), 1e-3);
        patch.sunk = wet.sunk;
        for (at, half, load) in wet.loads {
            patch.press(at, half, load);
        }
        hull.forget();
        patch.settle();
        patch.read(hull.lines(body, centre));
        patch
    }
    /// Time between two steps: a tick times a power of two, short beside the
    /// waves of one cell.
    pub fn period(&self) -> f64 {
        (60. * PACE * (self.cell / self.gravity).sqrt())
            .log2()
            .floor()
            .exp2()
            / 60.
    }
    /// Change gravity between steps of the hull. Finish any partial step
    /// under the old gravity, since those pressures were divided by it.
    /// Returns true when the hull must read the new surface.
    pub fn set_gravity(&mut self, gravity: f64, centre: DVec3, depth: f64) -> bool {
        if gravity == self.gravity {
            return false;
        }
        let pending = !self.fresh();
        if pending {
            self.step(centre, depth);
        }
        self.gravity = gravity;
        pending
    }
    fn around(&self, p: DVec3) -> [i64; 2] {
        [p.x, p.z].map(|v| (v / self.cell).floor() as i64 - self.n as i64 / 2)
    }
    fn index(&self, x: i64, z: i64) -> usize {
        let last = self.n as i64 - 1;
        ((z & last) * (last + 1) + (x & last)) as usize
    }
    /// Places across a hull, from side to side.
    fn across(&self, centre: DVec3, half: DVec3) -> impl Iterator<Item = DVec3> + use<> {
        let count = ((2. * half.length() / self.cell).ceil() as usize).clamp(3, 16);
        (0..count).map(move |k| centre + half * (2. * (k as f64 + 0.5) / count as f64 - 1.))
    }
    /// Spreads a load along a line across the hull, in newtons: all of it, and
    /// the part from floating alone.
    pub fn press(&mut self, centre: DVec3, half: DVec3, load: [f64; 2]) {
        let count = self.across(centre, half).count() as f64;
        let each = load.map(|l| l / (count * RHO * self.gravity * self.cell * self.cell));
        for p in self.across(centre, half) {
            let (x, z) = (p.x / self.cell - 0.5, p.z / self.cell - 0.5);
            let (i, k) = (x.floor(), z.floor());
            let inside = |v: f64, axis: usize| {
                let from = v as i64 - self.corner[axis];
                from >= 0 && from + 1 < self.n as i64
            };
            if !inside(i, 0) || !inside(k, 1) {
                continue;
            }
            for (dz, wz) in [(0, 1. - (z - k)), (1, z - k)] {
                for (dx, wx) in [(0, 1. - (x - i)), (1, x - i)] {
                    let at = self.index(i as i64 + dx, k as i64 + dz);
                    self.next[0][at] += (each[0] * wx * wz) as f32;
                    self.next[1][at] += (each[1] * wx * wz) as f32;
                }
            }
        }
    }
    /// Takes the loads pressed so far as those of a hull that has long been
    /// at rest: the water has already given way.
    pub fn settle(&mut self) {
        self.feel();
        self.gather(1.);
        self.transform(1, 0);
        for a in 0..self.work[1].len() {
            let [_, b] = self.pair(a);
            if b < a {
                continue;
            }
            let [p, s] = split(self.work[1][a], self.work[1][b]);
            let f = self.reach[a];
            (self.filled[a], self.filled[b]) = (s * f, (s * f).conj());
            (self.work[0][a], self.work[0][b]) = join((s - p) * f, Complex32::default());
            (self.work[1][a], self.work[1][b]) = join(p * (-f * f), s * (f * f));
        }
        self.transform(0, 1);
        self.transform(1, 1);
        for i in 0..self.height.len() {
            (self.height[i], self.potential[i]) = (self.work[0][i].re, 0.);
        }
        self.felt = [self.work[1].clone(), self.work[1].clone()];
    }
    /// Reads the water under lines across the hull, each with its middle and
    /// half its width, when the hull stands where the last step left it. It
    /// reads with the weights that `press` writes with, so the hull loses just
    /// what its waves carry off.
    pub fn read(&mut self, lines: impl Iterator<Item = (DVec3, DVec3)>) {
        // Where each field was made, seen from the hull, which has gone on and turned since.
        // Else a hull in a turn would feel its own hollow beside itself.
        let (now, way) = (self.was[1], self.ways[1]);
        let then = [1, 0, 3, 2].map(|k| {
            let turned = DVec2::new(way.x, -way.y).rotate(self.ways[k]);
            (self.was[k], turned)
        });
        let read = lines
            .map(|(centre, half)| {
                let (mut sum, mut count) = ([0.; 4], 0.);
                for p in self.across(centre, half) {
                    for (k, sum) in sum.iter_mut().enumerate() {
                        let field = &self.felt[k / 2];
                        let part = |i: usize| if k % 2 == 0 { field[i].re } else { field[i].im };
                        let (was, turned) = then[k];
                        let off = turned.rotate(DVec2::new(p.x - now.x, p.z - now.z));
                        *sum += self.look(part, was.x + off.x, was.z + off.y);
                    }
                    count += 1.;
                }
                sum.map(|s| s / count)
            })
            .collect();
        self.lines = read;
    }
    /// Level that the hull made earlier at one of its lines, in the middle of
    /// its next step: the surface, and what floating presses down. The field
    /// moves along with the hull and goes on as it did. A load that came late
    /// would feed the waves.
    pub fn own(&self, line: usize) -> f64 {
        self.immersion(line, 1.)
    }
    fn immersion(&self, line: usize, filled: f64) -> f64 {
        let Some([height, still, h, s]) = self.lines.get(line) else {
            return 0.;
        };
        let on = self.since + 0.5 * self.share;
        height + on * (height - h) + filled * (still + (0.5 + on) * (still - s))
    }
    fn plan(&mut self, dt: f64, depth: f64) {
        if self.planned == (dt, depth, self.gravity) {
            return;
        }
        self.planned = (dt, depth, self.gravity);
        let n = self.n;
        let rim = 0.12 * n as f64;
        let rate = 18. * (self.gravity / (n as f64 * self.cell)).sqrt();
        self.fade = (0..rim as usize + 1)
            .map(|i| (-(1. - i as f64 / rim).max(0.).powi(2) * rate * dt).exp() as f32)
            .collect();
        let own = self.period();
        let one = |k: f64| {
            let speed = (self.gravity * k * (k * depth).tanh()).sqrt();
            // The hull reads on by a straight line, which misses the turn of
            // a wave by the cube of its angle. A little friction outweighs it,
            // the same in a second however long the steps are.
            let less = (-RUB * (speed * own).powi(3) * dt / own).exp();
            let angle = speed * dt;
            let (s, c) = angle.sin_cos();
            let (s, c) = (s * less, c * less);
            // height' = c height + s speed/g potential; potential' = ...
            let ratio = if k > 0. { speed / self.gravity } else { 0. };
            let back = if k > 0. { s / ratio } else { self.gravity * dt };
            [c as f32, (s * ratio) as f32, back as f32]
        };
        let mut known = vec![];
        let all = alike(&mut known, n, self.cell, one);
        self.turn.clear();
        self.turn.extend(all);
    }
    /// A wave stirs the water down to a depth of one over its number. Of a
    /// hull that reaches further down it feels only the upper part, which is
    /// also how Michell sums up a ship.
    fn feel(&mut self) {
        if (self.sunk - self.reached).abs() <= 1e-3 * self.reached {
            return;
        }
        self.reached = self.sunk;
        let sunk = self.sunk;
        let all = alike(&mut self.known, self.n, self.cell, |k| {
            let x = k * sunk;
            if x > 1e-6 {
                ((1. - (-x).exp()) / x) as f32
            } else {
                1.
            }
        });
        self.reach.clear();
        self.reach.extend(all);
    }
    /// Takes the mean of the loads pressed so far.
    fn gather(&mut self, share: f64) {
        let share = share as f32;
        for i in 0..self.work[1].len() {
            self.work[1][i] = Complex32::new(self.next[0][i] * share, self.next[1][i] * share);
            (self.next[0][i], self.next[1][i]) = (0., 0.);
        }
    }
    /// A wave and the one that runs the other way.
    fn pair(&self, a: usize) -> [usize; 2] {
        let n = self.n;
        [a, (n - a / n) % n * n + (n - a % n) % n]
    }
    /// Way 0 goes to waves, way 1 comes back. The waves lie with rows and
    /// columns swapped, which nothing here can tell.
    fn transform(&mut self, field: usize, way: usize) {
        let n = self.n;
        let work = &mut self.work[field];
        self.fft[way].process_with_scratch(work, &mut self.scratch);
        // Small blocks stay in the cache.
        const B: usize = 8;
        for i in (0..n).step_by(B) {
            for j in (0..=i).step_by(B) {
                for a in i..i + B {
                    for b in j..(j + B).min(a) {
                        work.swap(a * n + b, b * n + a);
                    }
                }
            }
        }
        self.fft[way].process_with_scratch(work, &mut self.scratch);
        if way == 1 {
            let scale = 1. / (n * n) as f32;
            work.iter_mut().for_each(|w| *w *= scale);
        }
    }
    /// Cells at each edge that stay empty when it shares its waves, for what moves
    /// before the next time, and those behind them that it shares with the world.
    const RIM: [usize; 2] = [oxel_ground::swell::RIM, 16];
    /// Divides all waves anew between this square and those of the world: here lies
    /// what is near the hull, out there what is far from it, and half of each in
    /// between. The sum stays the same, whatever the window does. `first` is the cell
    /// of the world that cell 0 here stands for. Only while `world` is open.
    pub fn share(&mut self, world: &mut dyn Waves, chart: u32, first: [i128; 2], centre: DVec3) {
        let [empty, ramp] = Self::RIM.map(|v| v as i64);
        let n = self.n as i64;
        let share = |i: i64| {
            let within = (i.min(n - 1 - i) - empty) as f64 + 0.5;
            (0.5 * PI * (within / ramp as f64).clamp(0., 1.))
                .sin()
                .powi(2) as f32
        };
        self.divide(world, chart, first, centre, (0..n).map(share).collect());
    }
    /// Leaves all waves to the world, for a hull that rests.
    pub fn leave(&mut self, world: &mut dyn Waves, chart: u32, first: [i128; 2], centre: DVec3) {
        self.divide(world, chart, first, centre, vec![0.; self.n]);
    }
    fn divide(
        &mut self,
        world: &mut dyn Waves,
        chart: u32,
        first: [i128; 2],
        centre: DVec3,
        shares: Vec<f32>,
    ) {
        assert!(
            (self.cell - CELLS[0]).abs() < 1e-12,
            "the cells of both have to be the same"
        );
        let old = self.corner;
        self.corner = self.around(centre);
        let place = |corner: [i64; 2]| [0, 1].map(|k| first[k] + i128::from(corner[k]));
        let came = world.take(chart, place(self.corner), &shares);
        let mut gone = vec![[0f32; 2]; came.len()];
        let share = |k: usize, i: i64| {
            usize::try_from(i - self.corner[k])
                .ok()
                .and_then(|i| shares.get(i))
                .copied()
                .unwrap_or(0.)
        };
        for (n, gone) in gone.iter_mut().enumerate() {
            let [i, k] = [old[0] + (n % self.n) as i64, old[1] + (n / self.n) as i64];
            let (at, keep) = (self.index(i, k), share(0, i) * share(1, k));
            let own = [self.height[at], self.potential[at]];
            *gone = own.map(|v| v * (1. - keep));
            (self.height[at], self.potential[at]) = (own[0] - gone[0], own[1] - gone[1]);
        }
        for (n, came) in came.iter().enumerate() {
            let at = self.index(
                self.corner[0] + (n % self.n) as i64,
                self.corner[1] + (n / self.n) as i64,
            );
            self.height[at] += came[0];
            self.potential[at] += came[1];
        }
        world.give(&Gift {
            chart,
            corner: place(old),
            size: [self.n; 2],
            cells: &gone,
        });
        self.shared = true;
    }
    /// The hull has pressed for `h` seconds and stands at `centre`. Moves the
    /// water on once that is due, whatever steps the hull takes, and says so.
    pub fn follow(&mut self, centre: DVec3, velocity: DVec3, h: f64, depth: f64) -> bool {
        self.sum += centre;
        self.since += self.share;
        self.count += 1;
        self.time += h;
        if self.time + 0.5 * h < self.period() {
            return false;
        }
        self.step(centre + velocity * h, depth);
        true
    }
    /// The way that the hull points at the start of a step and at its end, before `follow`.
    pub fn point(&mut self, ends: [DVec3; 2]) {
        let [start, end] = ends.map(|e| DVec2::new(e.x, e.z).normalize_or(self.points));
        self.way += start;
        self.points = end;
    }
    /// Whether the water has just moved on.
    pub fn fresh(&self) -> bool {
        self.count == 0
    }
    /// Moves the water on by the time since the last call, with the loads pressed
    /// on it meanwhile as their mean, and the window to `centre`, unless the world does
    /// that. Without a world the waves end at the edge.
    fn step(&mut self, centre: DVec3, depth: f64) {
        let (dt, share) = (self.time, 1. / self.count as f64);
        (self.time, self.count) = (0., 0);
        let n = self.n as i64;
        let corner = self.around(centre);
        self.plan(dt, depth);
        self.feel();
        // Whoever shared the waves comes back before the hull has got far.
        self.shared &= (0..2).all(|k| (corner[k] - self.corner[k]).abs() <= Self::RIM[1] as i64);
        if !self.shared {
            for z in 0..n {
                for x in 0..n {
                    let (i, k) = (x + corner[0], z + corner[1]);
                    let old = [i - self.corner[0], k - self.corner[1]];
                    let fresh = old.iter().any(|&o| o < 0 || o >= n);
                    let edge = x.min(z).min(n - 1 - x).min(n - 1 - z);
                    let keep = if fresh {
                        0.
                    } else {
                        self.fade.get(edge as usize).copied().unwrap_or(1.)
                    };
                    let at = self.index(i, k);
                    self.height[at] *= keep;
                    self.potential[at] *= keep;
                }
            }
            self.corner = corner;
        }
        let kick = 0.5 * (self.gravity * dt) as f32;
        self.was = [self.sum * share, centre, self.was[0], self.was[1]];
        let [mean, end, ..] = self.ways;
        self.ways = [self.way.normalize_or(self.points), self.points, mean, end];
        self.way = DVec2::ZERO;
        self.sum = DVec3::ZERO;
        (self.since, self.share) = (0., share);
        self.gather(share);
        for i in 0..self.height.len() {
            self.work[0][i] = Complex32::new(self.height[i], self.potential[i]);
        }
        self.transform(0, 0);
        self.transform(1, 0);
        for a in 0..self.height.len() {
            let [_, b] = self.pair(a);
            if b < a {
                continue;
            }
            let [d, v] = split(self.work[0][a], self.work[0][b]);
            let h = d - self.filled[a];
            let [p, s] = split(self.work[1][a], self.work[1][b]);
            let f = self.reach[a];
            let push = p * (kick * f);
            let v = v - push;
            let [cos, sin, back] = self.turn[a];
            let (h, v) = (h * cos + v * sin, v * cos - h * back - push);
            (self.filled[a], self.filled[b]) = (s * f, (s * f).conj());
            (self.work[0][a], self.work[0][b]) = join(h + s * f, v);
            (self.work[1][a], self.work[1][b]) = join(h * f, s * (f * f));
        }
        self.transform(0, 1);
        self.transform(1, 1);
        for i in 0..self.height.len() {
            (self.height[i], self.potential[i]) = (self.work[0][i].re, self.work[0][i].im);
        }
        self.felt.swap(0, 1);
        self.felt[0].copy_from_slice(&self.work[1]);
    }
    /// Middle of the lowest cell of the window, and for every cell, along X
    /// first, the height of the surface.
    pub fn picture(&self) -> (DVec2, Vec<f32>) {
        let n = self.n as i64;
        let cells = (0..n * n).map(|i| {
            let at = self.index(self.corner[0] + i % n, self.corner[1] + i / n);
            self.height[at]
        });
        (
            DVec2::new(self.corner[0] as f64 + 0.5, self.corner[1] as f64 + 0.5) * self.cell,
            cells.collect(),
        )
    }
    /// The same water seen from another origin, further on by `by`: whole
    /// windows, so that every cell keeps its place in memory. Between two steps.
    pub fn rebase(&mut self, by: DVec3) {
        let window = self.n as f64 * self.cell;
        for (corner, by) in self.corner.iter_mut().zip([by.x, by.z]) {
            let windows = by / window;
            assert!(
                windows == windows.round(),
                "{by} m is no multiple of {window} m"
            );
            *corner -= windows as i64 * self.n as i64;
        }
        self.shift(-by);
    }
    /// The hull counts from another point of its own, further on by `by`.
    pub(crate) fn shift(&mut self, by: DVec3) {
        self.was = self.was.map(|p| p + by);
        self.sum += by * self.count as f64;
    }
    /// Largest height of the surface over still water, m.
    pub fn roughest(&self) -> f64 {
        f64::from(self.height.iter().fold(0f32, |m, h| m.max(h.abs())))
    }
    fn look(&self, field: impl Fn(usize) -> f32, x: f64, z: f64) -> f64 {
        let (x, z) = (x / self.cell - 0.5, z / self.cell - 0.5);
        let (i, k) = (x.floor(), z.floor());
        let (i0, k0) = (i as i64 - self.corner[0], k as i64 - self.corner[1]);
        if i0 < 0 || k0 < 0 || i0 + 1 >= self.n as i64 || k0 + 1 >= self.n as i64 {
            return 0.;
        }
        let ([a, b], [x, z]) = ([i as i64, k as i64], [x - i, z - k]);
        let at = |a, b| f64::from(field(self.index(a, b)));
        (at(a, b) * (1. - x) + at(a + 1, b) * x) * (1. - z)
            + (at(a, b + 1) * (1. - x) + at(a + 1, b + 1) * x) * z
    }
    /// Level of the water beside and behind the hull, for whatever else floats
    /// there and for the eye. Under the hull it is filled up.
    pub fn surface(&self, x: f64, z: f64) -> f64 {
        self.look(|i| self.height[i], x, z)
    }
}

/// Something for each wave of a square that hangs on its number alone. Eight waves have
/// the same, so it is asked an eighth as often.
/// `known` is room for one of each kind.
fn alike<T: Copy>(
    known: &mut Vec<T>,
    n: usize,
    cell: f64,
    of: impl Fn(f64) -> T,
) -> impl Iterator<Item = T> {
    let place = |a: usize, b: usize| b * (b + 1) / 2 + a;
    let all = (0..=n / 2).flat_map(|b| (0..=b).map(move |a| (a as f64).hypot(b as f64)));
    known.clear();
    known.extend(all.map(|k| of(k * 2. * PI / (n as f64 * cell))));
    let known = &*known;
    (0..n * n).map(move |i| {
        let [a, b] = [i % n, i / n].map(|k| k.min(n - k));
        known[place(a.min(b), a.max(b))]
    })
}

/// Two real fields share one transform: apart and together again, for a wave
/// and the one that runs the other way.
fn split(a: Complex32, b: Complex32) -> [Complex32; 2] {
    let b = b.conj();
    [(a + b) * 0.5, (a - b) * Complex32::new(0., -0.5)]
}
fn join(p: Complex32, q: Complex32) -> (Complex32, Complex32) {
    let i = Complex32::new(0., 1.);
    (p + i * q, p.conj() + i * q.conj())
}

/// The sea with the waves of the boat itself.
pub struct Among<'a> {
    pub sea: &'a dyn Water,
    pub patch: Option<&'a Patch>,
}
impl Water for Among<'_> {
    fn level(&self, x: f64, z: f64) -> f64 {
        self.sea.level(x, z)
    }
    fn immersion(&self, line: usize, filled: f64) -> f64 {
        self.patch.map_or(0., |p| p.immersion(line, filled))
    }
    fn own(&self, line: usize) -> f64 {
        self.patch.map_or(0., |p| p.own(line))
    }
    fn velocity(&self, at: DVec3) -> DVec3 {
        self.sea.velocity(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::swell::Swell;

    #[test]
    fn a_change_of_gravity_preserves_the_impulse_of_a_pending_load() {
        let mut v = crate::designs::first(false);
        let mut p = Patch::new(32, 0.5, v.body.at);
        let dt = 1. / 240.;
        let load = 500.;
        p.press(v.body.at, DVec3::ZERO, [load, 0.]);
        assert!(!p.follow(v.body.at, DVec3::ZERO, dt, v.depth));
        v.patch = Some(p);
        v.body.gravity = 1.62;
        v.step(&Sea::default(), dt);
        let p = v.patch.expect("the wake");
        // The zero mode integrates pressure without dispersion. Only the
        // earlier load has reached the water at this point.
        let impulse =
            -p.potential.iter().copied().map(f64::from).sum::<f64>() * RHO * p.cell.powi(2);
        assert!((impulse - load * dt).abs() < 1e-5, "{impulse} N s");
    }

    #[test]
    fn a_wake_already_planned_for_earth_slows_on_the_moon() {
        let (dt, depth) = (1. / 15., 4.);
        let [earth, moon] = [G, 1.62].map(|gravity| {
            let mut p = Patch::new(16, 0.5, DVec3::ZERO);
            p.plan(dt, depth);
            p.gravity = gravity;
            // One standing wave in a periodic square, without the absorbing rim.
            p.shared = true;
            for (i, h) in p.height.iter_mut().enumerate() {
                *h = (2. * PI * (i % p.n) as f64 / p.n as f64).cos() as f32;
            }
            for step in 0..60 {
                let before = p.height[0];
                p.follow(DVec3::ZERO, DVec3::ZERO, dt, depth);
                if p.height[0] <= 0. {
                    let part = before / (before - p.height[0]);
                    return (f64::from(step) + f64::from(part)) * dt;
                }
            }
            panic!("no crossing in {gravity} m/s²");
        });
        assert!(
            (earth / moon - (1.62 / G).sqrt()).abs() < 0.002,
            "{earth}, {moon}"
        );
    }

    /// A blow on a disc of so many metres of radius.
    fn strike(patch: &mut Patch, radius: f64) {
        for k in -16..=16 {
            let z = f64::from(k) / 16.;
            let half = radius * (1. - z * z).max(0.01).sqrt();
            patch.press(
                DVec3::new(0., 0., radius * z),
                DVec3::X * half,
                [1e3 * half, 0.],
            );
        }
    }
    /// Lets the square go on for `time` with its middle at `centre` and a blow on a
    /// disc of radius `blow` all the while.
    fn pass(patch: &mut Patch, centre: DVec3, time: f64, h: f64, blow: f64) {
        for _ in 0..(time / h).round() as usize {
            if blow > 0. {
                strike(patch, blow);
            }
            patch.follow(centre, DVec3::ZERO, h, 4.);
        }
    }
    /// A square that goes off with its hull leaves waves behind, and comes back to
    /// them. With the world outside it holds the same water as one that is large
    /// enough for all, in the square, on its rim and far from it.
    #[test]
    fn the_square_and_the_world_hold_the_water_of_one() {
        for h in [1f64 / 15., 1. / 60., 1. / 240.] {
            let (mut patch, mut world) = (Patch::new(128, CELLS[0], DVec3::ZERO), Swell::default());
            let mut whole = Patch::new(512, CELLS[0], DVec3::ZERO);
            let ticks = (9. / h).round() as usize;
            for k in 0..ticks {
                let time = k as f64 * h;
                // Off at 11 m/s, back again, and a blow for the first second.
                let x = 11. * (time - 1.).max(0.).min(9. - time);
                if world.open() {
                    patch.share(&mut world, 0, [0; 2], DVec3::X * x);
                }
                for p in [&mut patch, &mut whole] {
                    if time < 1. {
                        strike(p, 3.);
                    }
                }
                patch.follow(DVec3::X * x, DVec3::ZERO, h, 4.);
                whole.follow(DVec3::ZERO, DVec3::ZERO, h, 4.);
                world.follow(h, &|_| 4.);
            }
            for (place, from, to) in [
                ("in the square", -10., 10.),
                ("on its rim", 10., 24.),
                ("far from it", 24., 45.),
            ] {
                let (mut off, mut all) = (0., 0.);
                for i in 0..60 {
                    for k in 0..60 {
                        let x = from + (to - from) * f64::from(i) / 60.;
                        let z = 0.5 * (f64::from(k) - 30.);
                        let at = oxel_ground::Location::ZERO.translated([x, 0., z]);
                        let real = whole.surface(x, z);
                        off += (patch.surface(x, z) + world.at(at).height - real).powi(2);
                        all += real * real;
                    }
                }
                println!(
                    "{:3.0} steps a second, {place}: misses {:.3} of waves of {:.4} m",
                    1. / h,
                    (off / all).sqrt(),
                    all.sqrt() / 60.
                );
                assert!(all.sqrt() / 60. > 1e-3, "no waves left to compare");
                assert!((off / all).sqrt() < 0.12, "{place}");
            }
        }
    }
    /// Waves run on as before when the game changes its rate in mid drive, and
    /// rub off as fast at any.
    #[test]
    fn every_rate_makes_the_same_waves() {
        let run = |rates: &[f64]| {
            let mut patch = Patch::new(128, 0.3515625, DVec3::ZERO);
            for (k, rate) in rates.iter().enumerate() {
                pass(
                    &mut patch,
                    DVec3::ZERO,
                    2.,
                    1. / rate,
                    if k == 0 { 2. } else { 0. },
                );
            }
            patch
        };
        let real = run(&[60.; 3]);
        for rates in [
            [15.; 3],
            [30.; 3],
            [240.; 3],
            [240., 144., 30.],
            [120., 30., 120.],
        ] {
            let other = run(&rates);
            let (mut off, mut all) = (0., 0.);
            for i in 0..60 {
                for k in 0..60 {
                    let [x, z] = [i, k].map(|v| 0.35 * f64::from(v) - 10.5);
                    let there = real.surface(x, z);
                    off += (other.surface(x, z) - there).powi(2);
                    all += there * there;
                }
            }
            println!("{rates:?}: {:.3}", (off / all).sqrt());
            assert!(
                off < 0.02 * all,
                "{rates:?} steps a second: misses {:.2} of the waves",
                (off / all).sqrt()
            );
        }
    }
}
