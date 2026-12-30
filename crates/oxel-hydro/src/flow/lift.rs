//! Pressure from vertical motion, and where waves break.
//!
//! Water in columns runs as if every wave were long, so all waves have the same
//! speed and each one steepens until it breaks. Real water also has to be lifted
//! and let down. Under a crest that takes weight off the bed, under a trough it
//! adds some, and the shorter the wave the more. [`run`] solves for this pressure
//! as Serre 1953 and Green and Naghdi 1976 wrote it down, with the better speeds
//! of Bonneton et al. 2011. The equation holds for one moment and needs no memory,
//! so what a chunk keeps of it is only a good first guess.
//!
//! Where a front rises too fast the wave breaks. There the pressure goes, and
//! what is left of the law turns the front into a jump that loses energy as a
//! bore does (Tissier et al. 2012). Where to begin and to end follows from how
//! fast the level rises over the speed of the wave (Kennedy et al. 2000).
use super::kernel::{
    CELLS, FACES, Faces, Field, G, ROOM, SIDE, WIDE, cut, error, exp, high, low, pick,
};
use oxel_systems::{Span, Time};

/// Improves the speed of waves to within 2 % up to three radians of depth.
const ALPHA: f64 = 1.159;
/// Water thinner than this has no waves of its own, m.
const THIN: f64 = 1e-3;
/// A front breaks when it rises faster than this share of the wave's speed. It
/// goes on, or takes the cell ahead along, above the second.
const BREAKS: [f64; 2] = [0.55, 0.2];
/// How long water stays white behind a front, in roots of depth over gravity.
const WHITE: f64 = 8.;
/// Most rounds of talk between neighbours in one step.
const MOST: f64 = 8.;
/// Pressures below this height of water are nobody's, m.
const FAINT: f64 = 2e-6;

/// What a chunk keeps for its waves.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Swell {
    /// Pressure from vertical motion, summed over the depth, over the density, m³/s².
    #[serde(with = "crate::flow::snapshot::array")]
    pub lift: [f32; CELLS],
    /// How white the water is. At 1 it breaks right now. White water has less of
    /// this pressure, down to none.
    #[serde(with = "crate::flow::snapshot::array")]
    pub white: [f32; CELLS],
    /// The pressure before that.
    #[serde(with = "crate::flow::snapshot::array")]
    pub before: [f32; CELLS],
    /// Depth when it last looked, m.
    #[serde(with = "crate::flow::snapshot::array")]
    pub was: [f64; CELLS],
    /// When that was, and how long before it looked for the time before.
    pub at: Time,
    pub span: Time,
}
impl Swell {
    pub fn new(depth: &[f64; CELLS], at: Time) -> Self {
        Self {
            lift: [0.; CELLS],
            white: [0.; CELLS],
            before: [0.; CELLS],
            was: *depth,
            at,
            span: Time(0),
        }
    }
    /// New water has no past.
    pub fn clear(&mut self, i: usize, depth: f64) {
        (self.lift[i], self.before[i], self.white[i], self.was[i]) = (0., 0., 0., depth);
    }
    /// The pressure of cell `i` at a time, guessed from the last two. `trust` is
    /// the share of the way that the guess goes.
    #[inline(always)]
    pub fn guess(&self, at: Time, trust: f32) -> impl Fn(usize) -> f32 + '_ {
        let more = Span {
            from: self.at,
            to: Time(self.at.0 + self.span.0),
        }
        .share(at) as f32;
        let more = if self.span > Time(0) {
            trust * more
        } else {
            0.
        };
        move |i| self.lift[i] + more * (self.lift[i] - self.before[i])
    }
}
/// How often neighbours tell each other what they found, and which share of the
/// way ahead they may guess. What each gets wrong comes back from the other one,
/// less by how far the pressure reaches over a cell, and a guess may not make it
/// grow.
pub fn talks(depth: &[f64; CELLS], cell: f64) -> (u32, f32) {
    let deepest = depth.iter().fold(0_f64, |a, b| a.max(*b));
    let reach = (ALPHA / 3.).sqrt() * deepest.max(THIN) / cell;
    let rounds = (1.2 * reach).ceil().clamp(1., MOST);
    (
        rounds as u32,
        (0.45 * ((rounds / reach).min(5.).exp() - 1.)).min(1.) as f32,
    )
}
/// A chunk at work on the pressure of its waves.
pub struct Waves {
    pub field: Field,
    /// Pressure and white water with two rings of neighbours.
    pub lift: [f32; ROOM],
    pub white: [f32; ROOM],
    /// What the pressure takes between each cell and the next, m/s².
    pub pull: [[f32; ROOM]; 2],
    sides: [Between; 2],
    law: Law,
    /// Whether anything drives it at all, and in how many rounds.
    pub rounds: u32,
    /// What the chunk keeps from this step.
    pub new: Swell,
}
impl Default for Waves {
    fn default() -> Self {
        Self {
            field: Field::default(),
            lift: [0.; ROOM],
            white: [0.; ROOM],
            pull: [[0.; ROOM]; 2],
            sides: [none(), none()],
            law: Law {
                own: [[1.; SIDE]; SIDE],
                side: [[[0.; SIDE]; SIDE]; 2],
                next: [[0.; ROOM]; 2],
                drive: [[0.; SIDE]; SIDE],
            },
            rounds: 0,
            new: Swell::new(&[0.; CELLS], Time(0)),
        }
    }
}

/// Between each cell and the next one along an axis.
struct Between {
    /// What the pressures of both cells do to the water between them.
    first: [f32; ROOM],
    second: [f32; ROOM],
    /// One over the depths of both.
    thin: [f32; ROOM],
    /// Over the depth between them, with the better speeds.
    ease: [f32; ROOM],
    /// Slope of the level times gravity.
    fall: [f32; ROOM],
}
fn none() -> Between {
    Between {
        first: [0.; ROOM],
        second: [0.; ROOM],
        thin: [0.; ROOM],
        ease: [0.; ROOM],
        fall: [0.; ROOM],
    }
}

/// First own cell of a row.
const fn own(row: usize) -> usize {
    (row + 2) * WIDE + 2
}
#[inline(always)]
fn on(yes: bool, a: f32) -> f32 {
    if yes { a } else { 0. }
}

/// Where fronts break now, and what is left of the white water behind them.
#[inline(always)]
fn fronts(f: &Field, white: &mut [f32; ROOM], old: &Swell, since: f64, new: &mut Swell) {
    let mut broke = [0_f64; ROOM];
    for (b, w) in broke.iter_mut().zip(&*white) {
        *b = if *w >= 1. { 1. } else { 0. };
    }
    // Nearly all water is calm. There only a front that starts by itself counts.
    let mut any = 0_f32;
    white
        .iter()
        .for_each(|w| any = if *w > any { *w } else { any });
    if any == 0. {
        let mut most = f64::NEG_INFINITY;
        for (row, was) in old.was.as_chunks::<SIDE>().0.iter().enumerate() {
            for (h, was) in f.depth[own(row)..own(row) + SIDE].iter().zip(was) {
                let over =
                    (h - was) * (h - was).abs() - BREAKS[0] * BREAKS[0] * G * h * since * since;
                most = high(
                    most,
                    pick((*h > THIN) & (since > 0.), over, f64::NEG_INFINITY),
                );
            }
        }
        if most <= 0. {
            new.white = [0.; CELLS];
            return;
        }
    }
    let per = pick(since > 0., 1. / high(since, 1e-9), 0.);
    for row in 0..SIDE {
        let o = own(row);
        for i in 0..SIDE {
            let (k, c) = (o + i, row * SIDE + i);
            let h = f.depth[k];
            let speed = (G * h).sqrt();
            let rise = (h - old.was[c]) * per;
            // A front goes on into the cells that it runs at, within 60 degrees
            // of its way, and never along its own crest.
            let comes = |j: usize, axis: usize, sign: f64| {
                let (u, v) = (sign * f.speed[axis][j], f.speed[1 - axis][j]);
                (broke[j] > 0.) & (u > 0.) & (3. * u * u > v * v)
            };
            let taken = (broke[k] > 0.)
                | comes(k - 1, 0, 1.)
                | comes(k + 1, 0, -1.)
                | comes(k - WIDE, 1, 1.)
                | comes(k + WIDE, 1, -1.);
            let wet = h > THIN;
            let breaks = wet & ((rise > BREAKS[0] * speed) | ((rise > BREAKS[1] * speed) & taken));
            let left = f64::from(old.white[c]);
            let left = left * exp(-low(since * G / (WHITE * high(speed, 1e-3)), 600.));
            let left = pick(wet & (left > 1e-3), left, 0.);
            new.white[c] = pick(breaks, 1., low(left, 0.9999)) as f32;
        }
    }
    for row in 0..SIDE {
        white[own(row)..own(row) + SIDE].copy_from_slice(&new.white[row * SIDE..(row + 1) * SIDE]);
    }
}

/// Everything between two cells that lie `NEXT` apart.
#[inline(always)]
fn between<const NEXT: usize>(f: &Field, thin: &[f32; ROOM], cell: f64, out: &mut Between) {
    let per = 1. / cell;
    let near = per as f32;
    // Half of what a lattice gets wrong by itself. More would let waves of two
    // cells grow across both axes.
    let less = (0.375 * cell * cell) as f32;
    let (z, h) = (&f.bed, &f.depth);
    for i in 0..ROOM - NEXT {
        let (za, zb, ha, hb) = (z[i], z[i + NEXT], h[i], h[i + NEXT]);
        let up = zb - za;
        let rise = up + (hb - ha);
        let rise = pick(rise.abs() <= error([za, zb, ha, hb]), 0., rise);
        let open = (ha > THIN) & (hb > THIN) & (za + ha > zb) & (zb + hb > za);
        let (ta, tb) = (thin[i], thin[i + NEXT]);
        // Water that rises over a slope pushes on it with half as much again.
        let tilt = 0.75 * (high(low(up * per, 1.), -1.) as f32);
        let both = ta * tb / (ta + tb);
        let alpha = ALPHA as f32 - less * ta * tb;
        out.first[i] = on(open, tilt * ta - near);
        out.second[i] = on(open, tilt * tb + near);
        out.thin[i] = on(open, both);
        out.ease[i] = on(open, on(alpha > 0., alpha) * 2. * both);
        out.fall[i] = on(open, (G * rise) as f32 * near);
    }
    if NEXT == 1 {
        // The last cell of a row has no next one.
        for i in (WIDE - 1..ROOM - 1).step_by(WIDE) {
            (
                out.first[i],
                out.second[i],
                out.thin[i],
                out.ease[i],
                out.fall[i],
            ) = (0., 0., 0., 0., 0.);
        }
    }
}

type Grid = [[f32; SIDE]; SIDE];
/// The equation for the pressure of each own cell: what it weighs by itself, by
/// its neighbours along each axis, what each of them adds, and what drives it.
struct Law {
    own: Grid,
    side: [Grid; 2],
    next: [[f32; ROOM]; 2],
    drive: Grid,
}

#[inline(always)]
fn law(f: &Field, white: &[f32; ROOM], [x, z]: &[Between; 2], cell: f64, out: &mut Law) {
    // White water has no such pressure at all.
    let mut waves = [0_f32; ROOM];
    for i in 0..ROOM {
        waves[i] = on((f.depth[i] > THIN) & (white[i] < 0.99), 1.);
    }
    for (axis, (b, step)) in [(x, 1), (z, WIDE)].into_iter().enumerate() {
        for i in 0..ROOM - step {
            out.next[axis][i] = waves[i] * waves[i + step] * b.ease[i] * b.first[i] * b.second[i];
        }
    }
    let over = (0.5 / cell) as f32;
    for row in 0..SIDE {
        let o = own(row);
        // A row of cells, and the ones before and behind it along both axes.
        let five = |a| {
            [
                cut32(a, o),
                cut32(a, o - 1),
                cut32(a, o + 1),
                cut32(a, o - WIDE),
                cut32(a, o + WIDE),
            ]
        };
        let [w, west, east, north, south] = five(&waves);
        let flow = [&f.speed[0], &f.speed[1]].map(|v| {
            let at = |k: usize| -> &[f64; SIDE] { cut(v, k) };
            [at(o - 1), at(o + 1), at(o - WIDE), at(o + WIDE)]
        });
        let depth: &[f64; SIDE] = cut(&f.depth, o);
        let white = cut32(white, o);
        let sides = [(x, 1), (z, WIDE)].map(|(b, step)| {
            [
                cut32(&b.first, o),
                cut32(&b.ease, o),
                cut32(&b.fall, o),
                cut32(&b.second, o - step),
                cut32(&b.ease, o - step),
                cut32(&b.fall, o - step),
            ]
        });
        let (mut mine, mut drive) = ([0_f32; SIDE], [0_f32; SIDE]);
        let mut weigh = [[0_f32; SIDE]; 2];
        for i in 0..SIDE {
            let h = depth[i] as f32;
            let calm = 1. - white[i];
            let calm = if calm > 0.01 { calm } else { 0.01 };
            mine[i] = if w[i] > 0. {
                3. / (h * h * h * calm)
            } else {
                1.
            };
            let mut push = 0.;
            for (weigh, [first, ease, fall, second, back, before]) in weigh.iter_mut().zip(sides) {
                weigh[i] = w[i] * (ease[i] * first[i] * first[i] + back[i] * second[i] * second[i]);
                push += first[i] * fall[i] + second[i] * before[i];
            }
            // Water that is squeezed together: (div u)² + grad u : grad u.
            let [[ux, uz], [vx, vz]] = flow.map(|[a, b, c, d]| {
                [
                    west[i] * east[i] * ((b[i] - a[i]) as f32) * over,
                    north[i] * south[i] * ((d[i] - c[i]) as f32) * over,
                ]
            });
            let sum = ux + vz;
            drive[i] = w[i] * (sum * sum + ux * ux + vz * vz + 2. * uz * vx - push);
        }
        (out.own[row], out.drive[row]) = (mine, drive);
        (out.side[0][row], out.side[1][row]) = (weigh[0], weigh[1]);
    }
}
#[inline(always)]
fn cut32(a: &[f32; ROOM], at: usize) -> &[f32; SIDE] {
    a[at..at + SIDE].try_into().expect("so many")
}

/// Solve along X and then along Z, each line exactly, for what is still missing.
#[inline(always)]
fn round(law: &Law, lift: &mut [f32; ROOM]) {
    let mut rest = [[0_f32; SIDE]; SIDE];
    let [next_x, next_z] = &law.next;
    for row in 0..SIDE {
        let o = own(row);
        for i in 0..SIDE {
            let k = o + i;
            rest[row][i] = law.drive[row][i]
                - (law.own[row][i] + law.side[0][row][i] + law.side[1][row][i]) * lift[k]
                - next_x[k] * lift[k + 1]
                - next_x[k - 1] * lift[k - 1]
                - next_z[k] * lift[k + WIDE]
                - next_z[k - WIDE] * lift[k - WIDE];
        }
    }
    // Lines along X, all rows side by side.
    let turn = |a: &Grid| -> Grid { std::array::from_fn(|x| std::array::from_fn(|row| a[row][x])) };
    let (mine, side) = (turn(&law.own), turn(&law.side[0]));
    let mut open = turn(&rest);
    let mut chain = [[0_f32; SIDE]; SIDE];
    for x in 0..SIDE {
        let (before, gone) = if x > 0 {
            (chain[x - 1], open[x - 1])
        } else {
            ([0.; SIDE], [0.; SIDE])
        };
        for row in 0..SIDE {
            let link = if x > 0 { next_x[own(row) + x - 1] } else { 0. };
            let pivot = 1. / (mine[x][row] + side[x][row] - link * before[row]);
            chain[x][row] = if x + 1 < SIDE {
                next_x[own(row) + x] * pivot
            } else {
                0.
            };
            open[x][row] = (open[x][row] - link * gone[row]) * pivot;
        }
    }
    for x in (0..SIDE - 1).rev() {
        let done = open[x + 1];
        for row in 0..SIDE {
            open[x][row] -= chain[x][row] * done[row];
        }
    }
    // Lines along Z start from that.
    let mut open = turn(&open);
    for row in 0..SIDE {
        let (before, gone) = if row > 0 {
            (chain[row - 1], open[row - 1])
        } else {
            ([0.; SIDE], [0.; SIDE])
        };
        for i in 0..SIDE {
            let link = if row > 0 {
                next_z[own(row - 1) + i]
            } else {
                0.
            };
            let mine = law.own[row][i];
            let pivot = 1. / (mine + law.side[1][row][i] - link * before[i]);
            chain[row][i] = if row + 1 < SIDE {
                next_z[own(row) + i] * pivot
            } else {
                0.
            };
            open[row][i] = (open[row][i] * mine - link * gone[i]) * pivot;
        }
    }
    for row in (0..SIDE - 1).rev() {
        let done = open[row + 1];
        for i in 0..SIDE {
            open[row][i] -= chain[row][i] * done[i];
        }
    }
    for row in 0..SIDE {
        for (p, more) in lift[own(row)..own(row) + SIDE].iter_mut().zip(&open[row]) {
            *p += more;
        }
    }
}

impl Waves {
    /// Write down what drives the pressure at the beginning of a step, and solve
    /// for it once. `old` is what the chunk kept, `since` seconds ago. A chunk
    /// whose own time is not over goes on with the last one.
    #[inline(always)]
    pub(super) fn begin(&mut self, old: &Swell, since: f64, due: bool, cell: f64) {
        let mut thin = [0_f32; ROOM];
        for (thin, h) in thin.iter_mut().zip(&self.field.depth) {
            *thin = 1. / (high(*h, THIN) as f32);
        }
        between::<1>(&self.field, &thin, cell, &mut self.sides[0]);
        between::<WIDE>(&self.field, &thin, cell, &mut self.sides[1]);
        if !due {
            self.rounds = 0;
            return;
        }
        let f = &self.field;
        fronts(f, &mut self.white, old, since, &mut self.new);
        law(f, &self.white, &self.sides, cell, &mut self.law);
        let law = &self.law;
        let mut most = 0_f32;
        for row in 0..SIDE {
            for i in 0..SIDE {
                let k = own(row) + i;
                let deep = (f.depth[k] as f32).max(THIN as f32);
                let head = law.drive[row][i].abs() / (law.own[row][i] * G as f32 * deep);
                most = if head > most { head } else { most };
                self.lift[k] = on(law.own[row][i] != 1., self.lift[k]);
            }
        }
        if most > FAINT as f32 {
            round(law, &mut self.lift);
        } else {
            // Nothing drives it, so nothing is left.
            self.rounds = 0;
            for row in 0..SIDE {
                self.lift[own(row)..own(row) + SIDE].fill(0.);
            }
        }
        self.new.before = old.lift;
        for row in 0..SIDE {
            self.new.was[row * SIDE..(row + 1) * SIDE]
                .copy_from_slice(&f.depth[own(row)..own(row) + SIDE]);
        }
        self.keep();
    }
    fn keep(&mut self) {
        for row in 0..SIDE {
            self.new.lift[row * SIDE..(row + 1) * SIDE]
                .copy_from_slice(&self.lift[own(row)..own(row) + SIDE]);
        }
    }
    /// Solve once more, now that the neighbours have told what they found.
    #[inline(always)]
    pub(super) fn again(&mut self) {
        round(&self.law, &mut self.lift);
        self.keep();
    }
    /// Let the pressure act for `dt` seconds on the speed of the water, and say
    /// in m/s² what it takes between each cell and the next.
    #[inline(always)]
    pub(super) fn act(&mut self, dt: f64) {
        let (f, lift) = (&mut self.field, &self.lift);
        // Water that does not cover the bumps under it has no smooth waves to keep.
        for i in 0..ROOM {
            let smooth = (self.white[i] < 1.) & (f.depth[i] >= f.bump[i]);
            f.held[i] = if smooth { 1. - self.white[i] } else { 0. };
        }
        // Both cells beside a face get the same from it.
        for (axis, (b, step)) in self.sides.iter().zip([1, WIDE]).enumerate() {
            let pull = &mut self.pull[axis];
            for i in 0..ROOM - step {
                pull[i] = (b.first[i] * lift[i] + b.second[i] * lift[i + step]) * b.thin[i];
            }
            let speed = &mut f.speed[axis];
            for i in 0..step {
                speed[i] -= dt * f64::from(pull[i]);
            }
            for i in step..ROOM {
                speed[i] -= dt * f64::from(pull[i] + pull[i - step]);
            }
            // Nobody told what lies behind the rim: as much as at its last face.
            for k in 0..WIDE {
                let (near, far) = if axis == 0 {
                    (k * WIDE, k * WIDE + WIDE - 1)
                } else {
                    (k, ROOM - WIDE + k)
                };
                speed[near] -= dt * f64::from(pull[near]);
                speed[far] -= dt * f64::from(pull[far - step]);
            }
        }
    }
}

/// Add it to what crosses the faces of the chunk.
#[inline(always)]
pub(super) fn add(f: &Field, pull: &[[f32; ROOM]; 2], cell: f64, faces: &mut [Faces; 2]) {
    for (axis, out) in faces.iter_mut().enumerate() {
        let (long, step) = if axis == 0 {
            (SIDE + 1, 1)
        } else {
            (SIDE, WIDE)
        };
        let [front, back] = &mut out.push;
        for (line, (front, back)) in front
            .chunks_exact_mut(long)
            .zip(back.chunks_exact_mut(long))
            .take(FACES / long)
            .enumerate()
        {
            let start = own(line) - step;
            for i in 0..long {
                let a = f64::from(pull[axis][start + i]) * cell;
                front[i] -= a * f.depth[start + i];
                back[i] -= a * f.depth[start + i + step];
            }
        }
    }
}
