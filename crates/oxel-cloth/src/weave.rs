//! One cloth and the forces inside it. Each thread is solved as a whole and
//! exactly, eight threads at once, so that cloth hardly stretches whatever its
//! mesh. Shear and bending are soft and need no more than one look a step.
use crate::sheet::{Fabric, Sheet};
use crate::wide::{N, Trio, Way, Wide, each, flip};
use glam::{DVec2, DVec3, Vec3A};

/// All threads of one direction. Row `k` holds the `k`th point, link or bend of
/// each thread, one thread beside the other.
#[derive(Clone, Debug, Default)]
pub struct Threads {
    /// Points along a thread, and threads, the latter a multiple of 8.
    pub rows: usize,
    pub wide: usize,
    /// From each point to the next when the tick began.
    pub was: Trio,
    /// m, N/m, N, N. All 0 where a link is missing.
    pub rest: Vec<f32>,
    pub stiff: Vec<f32>,
    buckle: Vec<f32>,
    crush: Vec<f32>,
    /// Pull of each link in the last step, N.
    pub pull: Vec<f32>,
    /// Weights of the first and the last of three points in the angle between
    /// two links, N m of moment per radian, the part of it that is friction
    /// between yarns, and the moment at which that slips.
    first: Vec<f32>,
    last: Vec<f32>,
    bend: Vec<f32>,
    dry: Vec<f32>,
    cap: Vec<f32>,
    /// The angle in the last step, the friction that the yarns hold since the
    /// tick began, and the normal of the cloth along which they hold it.
    angle: Trio,
    held: Vec<f32>,
    /// The moment of each bend in the last step, N, how much of it is a good guess
    /// of the next one, and how far bends moved each point. Bends that are soft for
    /// their step do without, and `limp` tells which, 1/s².
    moment: Trio,
    moment_before: Trio,
    unlike: [Vec<f32>; 2],
    bent: Trio,
    limp: f32,
    recalls: bool,
    pub normal: Trio,
    pub crimp: f32,
    loss: [f32; 2],
    /// 1/kg. What is held counts as this light: enough for f32.
    least: f32,
    /// How far links moved each point in the last step. While links are
    /// solved, where points would be without them.
    pushed: Trio,
    before: Trio,
    noise: [Vec<f32>; 2],
    // What a step works with.
    way: Trio,
    to: Trio,
    side: Vec<f32>,
    along: Vec<f32>,
    long: Vec<f32>,
    firm: Vec<f32>,
    lossy: Vec<f32>,
    old: Vec<f32>,
    step: Trio,
    give: [Vec<f32>; 6],
    apart_gone: Trio,
    apart: Trio,
    light: Vec<f32>,
    /// The first tie of each point, then the second of those that have one, and so on.
    ties: Vec<Ties>,
}

/// One tie a point at most.
#[derive(Clone, Debug)]
struct Ties {
    /// Where points are tied to, as far from where they were when the tick began,
    /// how long the cords are, m, and how firm, N/m, and which eight points have
    /// one that is.
    tied: Trio,
    cord: Vec<f32>,
    firmly: Vec<f32>,
    some: Vec<bool>,
    /// Friction where they are tied to the side of a body, N, against ways from
    /// here, and the pull of all of it in the last step, N.
    rub: Vec<f32>,
    rests: Trio,
    yank: Trio,
}
impl Ties {
    fn new(n: usize) -> Self {
        Self {
            tied: Trio::new(n),
            cord: vec![0.; n],
            firmly: vec![0.; n],
            some: vec![false; n / N],
            rub: vec![0.; n],
            rests: Trio::new(n),
            yank: Trio::new(n),
        }
    }
    /// Ties the point at `at`, or unties it with no firmness.
    fn tie(&mut self, at: usize, t: &Tie, firm: f32, rub: f32) {
        self.tied.set(at, t.to);
        self.rests.set(at, t.from);
        self.yank.set(at, Vec3A::ZERO);
        (self.cord[at], self.firmly[at], self.rub[at]) = (t.cord, firm, rub);
        self.some[at / N] |= firm > 0.;
    }
    /// How they pull at eight points that are at `go`.
    #[inline(always)]
    fn hang<W: Wide>(&self, at: usize, go: Way<W>) -> Hang<W> {
        let zero = W::all(0.);
        let off = go - Way::read(&self.tied, at);
        let len = off.dot(off).root().max(W::all(1e-9));
        let way = off * (W::all(1.) / len);
        let over = (len - W::read(&self.cord, at)).max(zero);
        let firm = W::read(&self.firmly, at);
        let side = firm * over / len;
        let along = zero.below(over, firm - side, zero);
        let slip = go - Way::read(&self.rests, at);
        let slip = slip - way * way.dot(slip);
        let far = slip.dot(slip).root().max(W::all(1e-9));
        let rub = W::read(&self.rub, at) / far.max(W::all(STICKS));
        let slide = W::all(STICKS).below(far, rub * W::all(-SLIDES), zero);
        Hang {
            side: side + rub,
            along: along - rub,
            way,
            slide,
            slips: slip * (W::all(1.) / far),
            force: (way * (firm * over) + slip * rub) * W::all(-1.),
        }
    }
    /// What they store and what they rub off, J.
    #[inline(always)]
    fn hung<W: Wide>(&self, at: usize, go: Way<W>) -> W {
        let (zero, half) = (W::all(0.), W::all(0.5));
        let off = go - Way::read(&self.tied, at);
        let len = off.dot(off).root().max(W::all(1e-9));
        let way = off * (W::all(1.) / len);
        let over = (len - W::read(&self.cord, at)).max(zero);
        let slip = go - Way::read(&self.rests, at);
        let slip = slip - way * way.dot(slip);
        let far = slip.dot(slip).root();
        let sticks = W::all(STICKS);
        let far = far.below(sticks, far * far * half / sticks, far - sticks * half);
        W::read(&self.firmly, at) * over * over * half + W::read(&self.rub, at) * far
    }
}

/// A point that is held by a cord, or by a hook, which is a cord of no length.
#[derive(Clone, Copy, Debug)]
pub struct Tie {
    pub at: usize,
    /// How far from where the point was when the tick began the other end is.
    pub to: Vec3A,
    pub cord: f32,
    /// N/m.
    pub firm: f32,
    /// Coulomb friction across it, N, against ways from this place.
    pub rub: f32,
    pub from: Vec3A,
    /// N with which it pulled at the point in the last step.
    pub pull: Vec3A,
}
/// How far something slides before friction holds with all it has, m.
const STICKS: f32 = 1e-5;
/// By which part what slides is taken to slide on as it does, and not to be held by a
/// spring. With all of it a round of Newton's method overshoots, with none it creeps.
const SLIDES: f32 = 0.7;
/// What a tie does to eight points: how hard it holds them in all ways and how much
/// harder along one, N/m, that way, and its force, N.
struct Hang<W> {
    side: W,
    along: W,
    way: Way<W>,
    /// How much less friction holds along the way in which it slides already, N/m.
    slide: W,
    slips: Way<W>,
    force: Way<W>,
}
impl<W: Wide> Hang<W> {
    #[inline(always)]
    fn hold(&self, held: Hold<W>) -> Hold<W> {
        let held = held.plus(self.side, self.along, self.way);
        held.plus(W::all(0.), self.slide, self.slips)
    }
    /// What is left of the force after a step.
    #[inline(always)]
    fn after(&self, step: Way<W>) -> Way<W> {
        let left = self.force - step * self.side - self.way * (self.along * self.way.dot(step));
        left - self.slips * (self.slide * self.slips.dot(step))
    }
}

/// Cells between four points: corner, next along warp, across, next along weft.
#[derive(Clone, Debug, Default)]
struct Cells {
    /// Both diagonals and the twist when the tick began.
    across: [Trio; 2],
    twisted: Trio,
    scale: Vec<f32>,
    rest: Vec<f32>,
    stiff: Vec<f32>,
    twist: Vec<f32>,
    /// Lean and twist in the last step.
    lean: Vec<f32>,
    turned: Trio,
    force: Vec<f32>,
    screw: Trio,
    /// How far these moved each point in the last step.
    pushed: Trio,
    fresh: Trio,
    // Moves of the four corners of one row, what is new and all.
    moves: [Trio; 4],
    wholes: [Trio; 4],
}

/// A piece of cloth on its own grid. Points lie in rows along the warp, `wide`
/// of them, of which the last few are not there.
#[derive(Clone, Debug)]
pub struct Weave {
    pub fabric: Fabric,
    pub sheet: Sheet,
    pub rows: usize,
    pub wide: usize,
    /// How far each point has gone since the tick began, and when the last step
    /// ended, m, and its speed, m/s.
    pub go: Trio,
    pub gone: Trio,
    pub speed: Trio,
    /// How far the cloth itself moved each point in the last step.
    pub pushed: Trio,
    /// 1/kg. 0 for what a hand or a body holds and for what is not there.
    pub light: Vec<f32>,
    pub warp: Threads,
    pub weft: Threads,
    cells: Cells,
    /// What holds points that the cloth moves.
    pub ties: Vec<Tie>,
    /// How many ties before each of these hold the same point, and how many hold each
    /// point so far. The latter is 0 but while ties are told.
    turns: Vec<usize>,
    count: Vec<usize>,
    /// Which part of a tie the warp has.
    share: Vec<f32>,
    pub normal: Trio,
    /// Room to add up normals.
    sums: Vec<Vec3A>,
    /// Square metres of cloth that a point stands for.
    pub area: Vec<f32>,
}
/// How short a link is at least, and how small a cell to count as none, by the mean one.
const SHORTEST: f64 = 0.01;
/// How short a link is beside which nothing bends.
const NO_BEND: f64 = 0.2;
/// What a point weighs at least, by the heaviest one. Slivers at the edge of a cut weigh
/// next to nothing, and all others would count as held beside them.
const LEAST: f64 = 1e-3;
/// Mean distance of two points, m.
fn across_cell(sheet: &Sheet, f: &Fabric) -> f64 {
    (sheet.mass.iter().sum::<f64>() / f.weight / sheet.count().max(1) as f64).sqrt()
}
/// Rounds that threads get at most when they whip.
const TURNS: usize = 8;
pub fn pad(n: usize) -> usize {
    n.div_ceil(N) * N
}

/// Force of a link, its slope, both in N and N/m. A thread is soft until its
/// waves are pulled out. It pushes back only until a piece as long as this link
/// buckles, which the mesh cannot show. From there on it gives way like cloth in
/// shear.
#[inline(always)]
fn law<W: Wide>(more: W, rest: W, stiff: W, crimp: f32, buckle: W, crush: W) -> (W, W) {
    let zero = W::all(0.);
    // Pulled.
    let waves = rest * W::all(crimp);
    let full = stiff * (more - waves * W::all(0.5));
    let slope = stiff * more / waves.max(W::all(1e-12));
    let soft = slope * more * W::all(0.5);
    let least = crush / rest;
    let (pull, along) = (
        waves.below(more, full, soft),
        waves.below(more, stiff, slope.max(least)),
    );
    // Pushed.
    let s = zero - more / rest;
    let give = (s * W::all(20.)).min(W::all(1.));
    let left = W::all(1.) - give;
    let cube = s * s * W::all(3.);
    let push = zero - buckle * give * (W::all(2.) - give) - crush * s * (W::all(1.) + cube);
    let into = (buckle * W::all(40.) * left + crush * (W::all(1.) + cube * W::all(3.))) / rest;
    (more.below(zero, push, pull), more.below(zero, into, along))
}

/// What a link stores by that law, J.
#[inline(always)]
fn stored<W: Wide>(more: W, rest: W, stiff: W, crimp: f32, buckle: W, crush: W) -> W {
    let zero = W::all(0.);
    let half = W::all(0.5);
    let waves = rest * W::all(crimp);
    let sixth = W::all(1. / 6.);
    let full = stiff * (half * more * (more - waves) + waves * waves * sixth);
    let soft = stiff * more * more * more * sixth / waves.max(W::all(1e-12));
    let s = zero - more / rest;
    let give = (s * W::all(20.)).min(W::all(1.));
    let into = give * give * (W::all(1.) - give * W::all(1. / 3.)) * W::all(0.05);
    let past = (s - W::all(0.05)).max(zero);
    let push = rest * (buckle * (into + past) + crush * s * s * (half + s * s * W::all(0.75)));
    more.below(zero, push, waves.below(more, full, soft))
}
#[inline(always)]
fn most<W: Wide>(x: W) -> f32 {
    x.array().into_iter().fold(0., f32::max)
}

/// How hard a point is held, N/m: xx, yy, zz, xy, yz, zx. Or how far it gives.
#[derive(Clone, Copy)]
struct Hold<W>([W; 6]);
impl<W: Wide> Hold<W> {
    #[inline(always)]
    fn all(x: W) -> Self {
        let zero = W::all(0.);
        Self([x, x, x, zero, zero, zero])
    }
    #[inline(always)]
    fn read(from: &[Vec<f32>; 6], at: usize) -> Self {
        let [a, b, c, d, e, f] = from;
        Self([
            W::read(a, at),
            W::read(b, at),
            W::read(c, at),
            W::read(d, at),
            W::read(e, at),
            W::read(f, at),
        ])
    }
    #[inline(always)]
    fn write(self, to: &mut [Vec<f32>; 6], at: usize) {
        for (from, to) in self.0.into_iter().zip(to) {
            from.write(to, at);
        }
    }
    #[inline(always)]
    fn on(self, v: Way<W>) -> Way<W> {
        let [a, b, c, d, e, f] = self.0;
        Way(
            a * v.0 + d * v.1 + f * v.2,
            d * v.0 + b * v.1 + e * v.2,
            f * v.0 + e * v.1 + c * v.2,
        )
    }
    /// `x` more in all ways and `y` more along `w`.
    #[inline(always)]
    fn plus(self, x: W, y: W, w: Way<W>) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let m = w * y;
        Self([
            a + x + m.0 * w.0,
            b + x + m.1 * w.1,
            c + x + m.2 * w.2,
            d + m.0 * w.1,
            e + m.1 * w.2,
            f + m.2 * w.0,
        ])
    }
    #[inline(always)]
    fn times(self, x: W) -> Self {
        let [a, b, c, d, e, f] = self.0;
        Self([a * x, b * x, c * x, d * x, e * x, f * x])
    }
    #[inline(always)]
    fn inverse(self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let (x, y, z) = (b * c - e * e, e * f - d * c, d * e - b * f);
        let over = W::all(1.) / (a * x + d * y + f * z);
        Self([
            x * over,
            (a * c - f * f) * over,
            (a * b - d * d) * over,
            y * over,
            (d * f - a * e) * over,
            z * over,
        ])
    }
}

impl Threads {
    fn new(sheet: &Sheet, f: &Fabric, way: usize, rows: usize, wide: usize, light: &[f32]) -> Self {
        let n = pad(rows) * wide;
        let zeros = || vec![0.; n];
        let mut t = Self {
            rows,
            wide,
            crimp: f.crimp as f32,
            loss: f.loss.map(|l| l as f32),
            least: 1e-4 * light.iter().fold(0f32, |a, l| a.max(*l)),
            // A missing link has a length, or it would be divided by 0.
            rest: vec![1.; n],
            light: light.to_vec(),
            was: Trio::new(n),
            stiff: zeros(),
            buckle: zeros(),
            crush: zeros(),
            pull: zeros(),
            first: zeros(),
            last: zeros(),
            bend: zeros(),
            dry: zeros(),
            cap: zeros(),
            angle: Trio::new(n),
            moment: Trio::new(n),
            moment_before: Trio::new(n),
            unlike: [zeros(), zeros()],
            bent: Trio::new(n),
            limp: 0.,
            recalls: false,
            pushed: Trio::new(n),
            before: Trio::new(n),
            noise: [zeros(), zeros()],
            held: zeros(),
            normal: Trio::new(n),
            way: Trio::new(n),
            to: Trio::new(n),
            side: zeros(),
            along: zeros(),
            long: zeros(),
            firm: zeros(),
            lossy: zeros(),
            old: zeros(),
            step: Trio::new(n),
            give: std::array::from_fn(|_| zeros()),
            apart_gone: Trio::new(n),
            apart: Trio::new(n),
            ties: vec![Ties::new(n)],
        };
        // Along a thread and across it, whichever way it runs.
        let grid = |k: isize, lane: isize| if way == 0 { (k, lane) } else { (lane, k) };
        let there = |k: isize, lane: isize| {
            let (i, j) = grid(k, lane);
            sheet.there(i, j)
        };
        let flat = |k: usize, lane: usize| {
            let (i, j) = grid(k as isize, lane as isize);
            sheet.flat[sheet.index(i as usize, j as usize)]
                .expect("asked only where a point is there")
        };
        // Half of each cell beside a link that has all of its corners.
        let width = |k: usize, lane: usize| {
            let (k, lane) = (k as isize, lane as isize);
            let side = |o: isize| {
                let cell = there(k, lane + o) && there(k + 1, lane + o);
                let to = |o: isize| flat(k as usize, (lane + o) as usize);
                if cell {
                    0.5 * to(o).distance(to(0))
                } else {
                    0.
                }
            };
            side(-1) + side(1)
        };
        let count = sheet.size[1 - way];
        let cell = across_cell(sheet, f);
        for k in 0..rows - 1 {
            for lane in 0..count {
                if !(there(k as isize, lane as isize) && there(k as isize + 1, lane as isize)) {
                    continue;
                }
                let at = k * wide + lane;
                // A cut may move two neighbours onto the same place of its edge. A link of
                // no length has no stiffness that a number can hold, but without any the
                // one further out would fall off.
                let rest = flat(k, lane).distance(flat(k + 1, lane));
                let rest = rest.max(SHORTEST * cell);
                let wide = width(k, lane).max(0.25 * rest);
                t.rest[at] = rest as f32;
                t.stiff[at] = (f.stretch[way] * wide / rest) as f32;
                let bows = rest.max(NO_BEND * cell).powi(2);
                t.buckle[at] =
                    (4. * std::f64::consts::PI.powi(2) * f.bend[way] * wide / bows) as f32;
                t.crush[at] = (f.shear * wide) as f32;
                if k == 0 || t.stiff[at - t.wide] == 0. {
                    continue;
                }
                // The bend at the point before this link is told by its first.
                let (l, r) = (t.rest[at - t.wide] as f64, rest);
                // Beside a link much shorter than others an angle says nothing of how the
                // cloth is bent, and no step would be short enough for it.
                if l.min(r) < NO_BEND * cell {
                    continue;
                }
                let both = 0.5 * (width(k - 1, lane) + width(k, lane)).max(0.25 * (l + r));
                let stiff = 2. * f.bend[way] * both / (l + r);
                let at = at - t.wide;
                (t.first[at], t.last[at]) = ((1. / l) as f32, (1. / r) as f32);
                // Weights are per length, so the angle has the unit 1.
                t.bend[at] = (stiff * (1. - f.dry[0])) as f32;
                t.dry[at] = (stiff * f.dry[0]) as f32;
                // Yarns slip at a curvature, not at an angle.
                t.cap[at] = (stiff * f.dry[0] * f.dry[1] * 0.5 * (l + r)) as f32;
                let mass = 1. / light[at + t.wide] as f64;
                t.limp = t
                    .limp
                    .max((stiff * (1. / l + 1. / r).powi(2) / mass) as f32);
            }
        }
        t
    }
    /// How hard the links of a thread together pulled at a point in the last step, N.
    fn pulls(&self, at: usize) -> f32 {
        let link = |at: usize| self.way.get(at) * self.pull[at];
        let next = if at / self.wide + 1 < self.rows {
            link(at)
        } else {
            Vec3A::ZERO
        };
        let last = if at >= self.wide {
            link(at - self.wide)
        } else {
            Vec3A::ZERO
        };
        (next - last).length()
    }
    /// Pulls all threads to their rest at the end of a step of `h` seconds, each
    /// against its own inertia: one system of equations a thread, with one
    /// place a point. A thread that is taut holds its points sideways as well,
    /// and because the equations know that, no step is too long for them. They
    /// are solved again for threads whose links turned much meanwhile.
    #[inline(always)]
    fn stretch<W: Wide>(&mut self, go: &mut Trio, gone: &Trio, h: f32) {
        without::<W>(go, &mut self.pushed);
        for lane in (0..self.wide).step_by(N) {
            let mut last = W::all(0.);
            for turn in 0..TURNS {
                let worst = self.solve::<W>(go, gone, h, lane, turn);
                if most(worst) < 2e-3 {
                    break;
                }
                if turn == 0 {
                    // Never worse than to stay where the step began: so no step
                    // makes energy.
                    let new = self.energy::<W>(go, h, lane);
                    last = self.energy::<W>(gone, h, lane);
                    for at in (lane..self.rows * self.wide).step_by(self.wide) {
                        let (to, back) = (Way::<W>::read(go, at), Way::read(gone, at));
                        to.below(new, last, back).write(go, at);
                    }
                    last = last.min(new);
                    continue;
                }
                // The way is right and may be too long.
                let enough = last * W::all(1.0001) + W::all(1e-9);
                for cut in 0.. {
                    let now = self.energy::<W>(go, h, lane);
                    let back =
                        now.below(enough, W::all(0.), W::all(if cut < 5 { 0.5 } else { 1. }));
                    if cut == 6 || most(back) == 0. {
                        last = now;
                        break;
                    }
                    for at in (lane..self.rows * self.wide).step_by(self.wide) {
                        let cut = Way::<W>::read(&self.step, at) * back;
                        (Way::read(go, at) - cut).write(go, at);
                        (Way::read(&self.step, at) - cut).write(&mut self.step, at);
                    }
                }
            }
        }
        without::<W>(go, &mut self.pushed);
    }
    /// What the links of eight threads store and the way of their points from
    /// where inertia takes them, both in J.
    #[inline(always)]
    fn energy<W: Wide>(&self, go: &Trio, h: f32, lane: usize) -> W {
        let half = W::all(0.5);
        let mut sum = W::all(0.);
        let mut a = Way::<W>::zero();
        for k in 0..self.rows {
            let at = k * self.wide + lane;
            let b = Way::<W>::read(go, at);
            let off = b - Way::read(&self.pushed, at);
            let light = W::read(&self.light, at).max(W::all(self.least)) * W::all(h * h);
            sum += off.dot(off) * half / light;
            for t in self.ties.iter().filter(|t| t.some[at / N]) {
                sum += t.hung(at, b);
            }
            if k > 0 {
                let at = at - self.wide;
                let d = Way::read(&self.was, at) + b - a;
                let len = d.dot(d).root();
                let rest = W::read(&self.rest, at);
                let stiff = W::read(&self.firm, at);
                let (buckle, crush) = (W::read(&self.buckle, at), W::read(&self.crush, at));
                sum += stored(len - rest, rest, stiff, self.crimp, buckle, crush);
                let quick = len - W::read(&self.old, at);
                sum += W::read(&self.lossy, at) * quick * quick * half;
            }
            a = b;
        }
        sum
    }
    /// One round of Newton's method for eight threads. Returns by which part of
    /// their length links are longer than their equations say.
    #[inline(always)]
    fn solve<W: Wide>(
        &mut self,
        go: &mut Trio,
        gone: &Trio,
        h: f32,
        lane: usize,
        turn: usize,
    ) -> W {
        let (zero, one) = (W::all(0.), W::all(1.));
        let (over, beat) = (W::all(self.loss[0] / h), W::all(h * h));
        let least = W::all(self.least * h * h);
        let (wide, rows) = (self.wide, self.rows);
        let mut a = Way::<W>::read(go, lane);
        let mut was_a = Way::<W>::read(gone, lane);
        let mut heavy = one / (W::read(&self.light, lane) * beat).max(least);
        let mut held = Hold::all(heavy);
        let mut load = (Way::read(&self.pushed, lane) - a) * heavy;
        for t in self.ties.iter().filter(|t| t.some[lane / N]) {
            let t = t.hang(lane, a);
            held = t.hold(held);
            load = load + t.force;
        }
        for k in 0..rows - 1 {
            let at = k * wide + lane;
            let b = Way::<W>::read(go, at + wide);
            let was_b = Way::<W>::read(gone, at + wide);
            let next = one / (W::read(&self.light, at + wide) * beat).max(least);
            let was = Way::read(&self.was, at);
            let (d, old) = (was + b - a, was + was_b - was_a);
            let len = d.dot(d).root().max(W::all(1e-9));
            let way = d * (one / len);
            let rest = W::read(&self.rest, at);
            let (buckle, crush) = (W::read(&self.buckle, at), W::read(&self.crush, at));
            if turn == 0 {
                // Stiffer than this shows nowhere and is lost in f32.
                let stiff = W::read(&self.stiff, at).min(heavy.min(next) * W::all(2e4));
                let old = old.dot(old).root();
                // Damping only where threads pulled before.
                let waves = (rest * W::all(self.crimp)).max(W::all(1e-9));
                let taut = ((old - rest) / waves).max(zero).min(one);
                stiff.write(&mut self.firm, at);
                old.write(&mut self.old, at);
                (stiff * taut * over).write(&mut self.lossy, at);
            }
            let (stiff, lossy) = (W::read(&self.firm, at), W::read(&self.lossy, at));
            let (pull, slope) = law(len - rest, rest, stiff, self.crimp, buckle, crush);
            let pull = pull + lossy * (len - W::read(&self.old, at));
            // How it holds sideways depends on the pull that is left when this is
            // solved. That of the last step is the best guess of it.
            let taut = if turn == 0 {
                W::read(&self.pull, at)
            } else {
                pull
            };
            let side = (taut.max(zero) / len).min(heavy.min(next) * W::all(2e4));
            let along = slope + lossy - side;
            // How far this point gives, first to a link that only holds it
            // sideways, then with all of it. Written so that nothing large is
            // taken from something as large, which f32 does not forgive.
            let free = held.plus(side, zero, way).inverse();
            let u = free.on(way);
            let share = one / (one + along * way.dot(u));
            let firm = along * share;
            let give = free.plus(zero, -firm, u);
            let to = give.on(load) + u * (share * pull);
            // What the next one feels of this one through the link.
            held = free
                .times(-(side * side))
                .plus(side + next, firm, way - u * side);
            load = to * side + way * (along * way.dot(to) - pull);
            load = load + (Way::read(&self.pushed, at + wide) - b) * next;
            for t in self.ties.iter().filter(|t| t.some[(at + wide) / N]) {
                let t = t.hang(at + wide, b);
                held = t.hold(held);
                load = load + t.force;
            }
            give.write(&mut self.give, at);
            to.write(&mut self.to, at);
            way.write(&mut self.way, at);
            side.write(&mut self.side, at);
            along.write(&mut self.along, at);
            pull.write(&mut self.pull, at);
            len.write(&mut self.long, at);
            (a, was_a, heavy) = (b, was_b, next);
        }
        // What is held weighs a lot in here and not everything, but it stays.
        let free = |light: &[f32], at: usize| zero.below(W::read(light, at), one, zero);
        let last = (rows - 1) * wide + lane;
        let mut step = held.inverse().on(load) * free(&self.light, last);
        step.write(&mut self.step, last);
        let mut worst = self.yanks(last, a, step, h);
        (a + step).write(go, last);
        for k in (0..rows - 1).rev() {
            let at = k * wide + lane;
            let way = Way::<W>::read(&self.way, at);
            let (side, along) = (W::read(&self.side, at), W::read(&self.along, at));
            let taken = step * side + way * (along * way.dot(step));
            let here = Way::read(&self.to, at) + Hold::read(&self.give, at).on(taken);
            let here = here * free(&self.light, at);
            let was = Way::read(go, at);
            worst = worst.max(self.yanks(at, was, here, h));
            (was + here).write(go, at);
            here.write(&mut self.step, at);
            let apart = step - here;
            let more = way.dot(apart);
            let pull = W::read(&self.pull, at) + (along + side) * more;
            pull.write(&mut self.pull, at);
            let (len, rest) = (W::read(&self.long, at), W::read(&self.rest, at));
            let off = (apart.dot(apart) - more * more) / (len + len);
            worst = worst.max(rest.below(len + more + off, off / rest, zero));
            step = here;
        }
        worst
    }
    /// How far bends would move each point if they went on as they were.
    #[inline(always)]
    fn recall<W: Wide>(&mut self, h: f32) {
        trust::<W>(&mut self.moment, &mut self.moment_before, &mut self.unlike);
        self.bent.fill(0.);
        let (hh, wide) = (W::all(h * h), self.wide);
        for at in (0..wide * (self.rows - 2)).step_by(N) {
            let (first, last) = (W::read(&self.first, at), W::read(&self.last, at));
            let force = Way::<W>::read(&self.moment, at) * hh;
            for (i, by) in [W::all(0.) - first, first + last, W::all(0.) - last]
                .into_iter()
                .enumerate()
            {
                let at = at + i * wide;
                let more = force * (by * W::read(&self.light, at));
                (Way::read(&self.bent, at) + more).write(&mut self.bent, at);
            }
        }
    }
    /// Notes how ties pull at eight points that make this step from `was`, as the
    /// equations have it, and tells how far off that puts them, by the length of a
    /// link.
    #[inline(always)]
    fn yanks<W: Wide>(&mut self, at: usize, was: Way<W>, step: Way<W>, h: f32) -> W {
        let mut off = Way::<W>::zero();
        let mut some = false;
        for t in self.ties.iter_mut().filter(|t| t.some[at / N]) {
            let force = t.hang(at, was).after(step);
            force.write(&mut t.yank, at);
            off = off + t.hang(at, was + step).force - force;
            some = true;
        }
        if !some {
            return W::all(0.);
        }
        let long = W::read(&self.rest, at).min(W::read(&self.rest, at.saturating_sub(self.wide)));
        off.dot(off).root() * W::read(&self.light, at) * W::all(h * h) / long
    }
    /// Bending, point after point along each thread.
    #[inline(always)]
    fn bow<W: Wide>(&mut self, go: &mut Trio, h: f32) {
        let hh = W::all(h * h);
        let one = W::all(1.);
        let over = W::all(self.loss[1] / h);
        let wide = self.wide;
        if self.rows < 3 {
            return;
        }
        let stiff = self.recalls;
        for lane in (0..wide).step_by(N) {
            let mut a = Way::<W>::read(go, lane);
            let mut b = Way::<W>::read(go, lane + wide);
            let mut link = Way::<W>::read(&self.was, lane);
            for k in 0..self.rows - 2 {
                let at = k * wide + lane;
                let c = Way::<W>::read(go, at + 2 * wide);
                let next = Way::<W>::read(&self.was, at + wide);
                let (first, last) = (W::read(&self.first, at), W::read(&self.last, at));
                let normal = Way::<W>::read(&self.normal, at + wide);
                let moved = (a - b) * first + (c - b) * last;
                let angle = next * last - link * first + moved;
                let bend = W::read(&self.bend, at);
                let dry = W::read(&self.dry, at);
                let lossy = bend * over;
                let cap = W::read(&self.cap, at);
                let held = (W::read(&self.held, at) + dry * normal.dot(moved))
                    .min(cap)
                    .max(-cap);
                let was = Way::read(&self.angle, at);
                let last_force = Way::read(&self.moment, at);
                let force = angle * bend + (angle - was) * lossy + normal * held - last_force;
                let both = first + last;
                let lights = each!(3, i => W::read(&self.light, at + i * wide));
                let answer =
                    lights[0] * first * first + lights[1] * both * both + lights[2] * last * last;
                let hard = hh * (bend + lossy + dry);
                let force = force * (one / (one + hard * answer));
                if stiff {
                    (last_force + force).write(&mut self.moment, at);
                }
                let force = force * hh;
                a = a - force * (lights[0] * first);
                b = b + force * (lights[1] * both);
                let c = c - force * (lights[2] * last);
                a.write(go, at);
                let moved = (a - b) * first + (c - b) * last;
                (next * last - link * first + moved).write(&mut self.angle, at);
                (a, b, link) = (b, c, next);
            }
            a.write(go, (self.rows - 2) * wide + lane);
            b.write(go, (self.rows - 1) * wide + lane);
        }
    }
    /// By which part of their length links of eight threads at most are longer than
    /// what they pull with makes them. Only those count whose pull moves a point far
    /// in a step of `h` seconds.
    #[inline(always)]
    fn over<W: Wide>(&self, go: &Trio, h: f32) -> W {
        let zero = W::all(0.);
        let mut most = zero;
        for at in (0..self.wide * (self.rows - 1)).step_by(N) {
            let (a, b) = (Way::<W>::read(go, at), Way::read(go, at + self.wide));
            let d = Way::read(&self.was, at) + b - a;
            let (rest, stiff) = (W::read(&self.rest, at), W::read(&self.firm, at));
            let pull = W::read(&self.pull, at).max(zero);
            let long = rest * W::all(1. + self.crimp) + pull / stiff.max(W::all(1e-9));
            let over = (d.dot(d).root() - long) / rest;
            let moves = pull * W::read(&self.light, at) * W::all(h * h);
            most = most.max((rest * W::all(0.3)).below(moves, over, zero));
        }
        most
    }
    /// The friction between yarns that they hold on to when a tick ends.
    #[inline(always)]
    fn hold<W: Wide>(&mut self, go: &Trio) {
        for at in (0..self.wide * self.rows.saturating_sub(2)).step_by(N) {
            let wide = self.wide;
            let [a, b, c] = each!(3, i => Way::<W>::read(go, at + i * wide));
            let moved = (a - b) * W::read(&self.first, at) + (c - b) * W::read(&self.last, at);
            let cap = W::read(&self.cap, at);
            let normal = Way::read(&self.normal, at + wide);
            let held = W::read(&self.held, at) + W::read(&self.dry, at) * normal.dot(moved);
            held.min(cap).max(-cap).write(&mut self.held, at);
        }
    }
}

impl Cells {
    fn new(sheet: &Sheet, f: &Fabric, rows: usize, wide: usize) -> Self {
        let n = rows * wide + N;
        let mut c = Self {
            across: [Trio::new(n), Trio::new(n)],
            twisted: Trio::new(n),
            scale: vec![0.; n],
            rest: vec![0.; n],
            stiff: vec![0.; n],
            twist: vec![0.; n],
            lean: vec![0.; n],
            turned: Trio::new(n),
            force: vec![0.; n],
            screw: Trio::new(n),
            pushed: Trio::new(n),
            fresh: Trio::new(n),
            moves: std::array::from_fn(|_| Trio::new(wide + 2 * N)),
            wholes: std::array::from_fn(|_| Trio::new(wide + 2 * N)),
        };
        let cell = across_cell(sheet, f);
        let twist = (f.bias - 0.5) * 0.5 * (f.bend[0] + f.bend[1]);
        for j in 0..sheet.size[1] - 1 {
            for i in 0..sheet.size[0] - 1 {
                let [Some(p), Some(q), Some(r), Some(s)] = sheet.corners(i, j) else {
                    continue;
                };
                let [p, q, r, s] =
                    [p, q, r, s].map(|k| sheet.flat[k].expect("the cell has all of its corners"));
                let area = 0.5 * (r - p).perp_dot(s - q).abs();
                // Nothing is between corners that a cut moved onto one line.
                if area < SHORTEST * cell * cell {
                    continue;
                }
                let scale = 1. / (4. * area);
                let at = j * wide + i;
                c.scale[at] = scale as f32;
                c.rest[at] = ((r.distance_squared(p) - s.distance_squared(q)) * scale) as f32;
                c.stiff[at] = (f.shear * area) as f32;
                c.twist[at] = (4. * twist.max(0.) / area) as f32;
            }
        }
        c
    }
    /// Shear and twist of `rows` rows of cells, one after the other. Two neighbours in a
    /// row share two points and move at once, so each counts on twice the give.
    #[inline(always)]
    fn shear<W: Wide>(
        &mut self,
        go: &mut Trio,
        light: &[f32],
        loss: f32,
        h: f32,
        [rows, wide]: [usize; 2],
        down: bool,
    ) {
        let hh = W::all(h * h);
        let over = W::all(loss / h);
        let (one, two) = (W::all(1.), W::all(2.));
        for j in 0..rows {
            let row = if down { rows - 1 - j } else { j } * wide;
            for i in (0..wide).step_by(N) {
                let at = row + i;
                let corners = [at, at + 1, at + wide + 1, at + wide];
                let [a, b, c, d] = each!(4, k => Way::<W>::read(go, corners[k]));
                let [la, lb, lc, ld] = each!(4, k => W::read(light, corners[k]));
                let scale = W::read(&self.scale, at);
                let p = Way::read(&self.across[0], at) + c - a;
                let q = Way::read(&self.across[1], at) + d - b;
                let lean = (p.dot(p) - q.dot(q)) * scale - W::read(&self.rest, at);
                let (gp, gq) = (p * (two * scale), q * (two * scale));
                let stiff = W::read(&self.stiff, at);
                let lossy = stiff * over;
                let was = W::read(&self.force, at);
                let force = stiff * lean + lossy * (lean - W::read(&self.lean, at)) - was;
                let give = (la + lc) * gp.dot(gp) + (lb + ld) * gq.dot(gq);
                let force = force / (one + hh * (stiff + lossy) * two * give);
                let whole = was + force;
                whole.write(&mut self.force, at);
                let (force, whole) = (force * hh, whole * hh);
                (lean - force * give).write(&mut self.lean, at);
                // Twist is a way and not a number, and pulls on all four alike.
                let twist = W::read(&self.twist, at);
                let lossy = twist * over;
                let turned = Way::read(&self.twisted, at) + a - b + c - d;
                let was = Way::read(&self.turned, at);
                let give = la + lb + lc + ld;
                let left = one / (one + hh * (twist + lossy) * two * give);
                let last = Way::read(&self.screw, at);
                let screw = (turned * twist + (turned - was) * lossy - last) * left;
                let full = last + screw;
                full.write(&mut self.screw, at);
                let (screw, full) = (screw * hh, full * hh);
                (turned - screw * give).write(&mut self.turned, at);
                for (moves, force, screw) in [
                    (&mut self.moves, force, screw),
                    (&mut self.wholes, whole, full),
                ] {
                    let [ma, mb, mc, md] = moves;
                    ((gp * force - screw) * la).write(ma, i + N);
                    ((gq * -force + screw) * lb).write(mb, i + N);
                    ((gp * -force - screw) * lc).write(mc, i + N);
                    ((gq * force + screw) * ld).write(md, i + N);
                }
            }
            for (moves, to) in [(&self.moves, &mut *go), (&self.wholes, &mut self.fresh)] {
                let [ma, mb, mc, md] = moves;
                for i in (0..wide).step_by(N) {
                    let near = Way::<W>::read(to, row + i)
                        + Way::read(ma, i + N)
                        + Way::read(mb, i + N - 1);
                    near.write(to, row + i);
                    let at = row + wide + i;
                    let far =
                        Way::<W>::read(to, at) + Way::read(md, i + N) + Way::read(mc, i + N - 1);
                    far.write(to, at);
                }
            }
        }
        anew::<W>(go, &mut self.pushed, &mut self.fresh);
    }
}

/// How much of its last push is a good guess of the next one. A part that forgets
/// lets go of its load at each step and has to find it again, one that keeps all
/// swings up against the others. Threads can tell from how much a push changes.
/// Tried on a canvas that falls and snaps taut, held by two corners: 0.6 for shear
/// leaves least strain at 1/120 to 1/480 s, 0.8 shakes and 0.9 breaks. Bending is
/// so soft that it needs no memory.
const SHEAR_KEPT: f32 = 0.6;
#[inline(always)]
pub fn scale(t: &mut Trio, by: f32) {
    for v in [&mut t.x, &mut t.y, &mut t.z] {
        v.iter_mut().for_each(|v| *v *= by);
    }
}
#[inline(always)]
fn trust<W: Wide>(pushed: &mut Trio, before: &mut Trio, noise: &mut [Vec<f32>; 2]) {
    let (zero, one) = (W::all(0.), W::all(1.));
    for at in (0..pushed.len() / N * N).step_by(N) {
        let (new, old) = (Way::<W>::read(pushed, at), Way::read(before, at));
        new.write(before, at);
        let off = new - old;
        let size = new.dot(new) + old.dot(old) + W::all(1e-18);
        let slow = W::all(0.8);
        let a = off.dot(off) + W::read(&noise[0], at) * slow;
        let size = size + W::read(&noise[1], at) * slow;
        a.write(&mut noise[0], at);
        size.write(&mut noise[1], at);
        let keep = (one - (a / size).root() * W::all(1.5)).max(zero);
        (new * keep).write(pushed, at);
    }
}

/// Puts pushes in their new ways in place of the old ones. `pushed` holds where
/// points are without them, `fresh` the pushes. Leaves the latter at 0.
#[inline(always)]
fn anew<W: Wide>(go: &mut Trio, pushed: &mut Trio, fresh: &mut Trio) {
    for at in (0..pushed.len() / N * N).step_by(N) {
        let new = Way::<W>::read(fresh, at);
        (Way::read(pushed, at) + new).write(go, at);
        new.write(pushed, at);
        Way::<W>::zero().write(fresh, at);
    }
}

/// From how far something pushed the points to where they would be without it,
/// and back again.
#[inline(always)]
pub fn without<W: Wide>(go: &Trio, pushed: &mut Trio) {
    for at in (0..pushed.len() / N * N).step_by(N) {
        (Way::<W>::read(go, at) - Way::read(pushed, at)).write(pushed, at);
    }
}

impl Weave {
    pub fn new(sheet: Sheet, fabric: Fabric) -> Self {
        let [nu, nv] = sheet.size;
        // The other way round rows are columns, so both have room to spare.
        let (wide, rows) = (pad(nu), pad(nv));
        let mut light = vec![0.; rows * wide + N];
        let mut area = vec![0.; rows * wide + N];
        let most = sheet.mass.iter().copied().fold(0., f64::max);
        for j in 0..nv {
            for i in 0..nu {
                let m = sheet.mass[j * nu + i];
                if m > 0. {
                    light[j * wide + i] = (1. / m.max(LEAST * most)) as f32;
                    area[j * wide + i] = (m / fabric.weight) as f32;
                }
            }
        }
        let mut turned = vec![0.; rows * wide];
        flip::<crate::wide::Plain>(&light, rows, wide, &mut turned);
        Self {
            warp: Threads::new(&sheet, &fabric, 0, nu, rows, &turned),
            weft: Threads::new(&sheet, &fabric, 1, nv, wide, &light),
            cells: Cells::new(&sheet, &fabric, rows, wide),
            ties: vec![],
            turns: vec![],
            count: vec![0; rows * wide],
            share: vec![0.5; rows * wide],
            go: Trio::new(rows * wide + N),
            gone: Trio::new(rows * wide + N),
            speed: Trio::new(rows * wide + N),
            pushed: Trio::new(rows * wide + N),
            normal: Trio::new(rows * wide + N),
            sums: vec![],
            fabric,
            sheet,
            rows,
            wide,
            light,
            area,
        }
    }
    /// Place of a point in the arrays.
    pub fn at(&self, i: usize, j: usize) -> usize {
        j * self.wide + i
    }
    pub fn len(&self) -> usize {
        self.rows * self.wide
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Let the links know that a point got heavier, lighter or held.
    pub fn weigh(&mut self, at: usize, light: f32) {
        self.light[at] = light;
        self.weft.light[at] = light;
        self.warp.light[(at % self.wide) * self.rows + at / self.wide] = light;
    }
    /// Take a part of a point out of the cloth, but never all of it: a hundredth stays,
    /// or what is left would be infinitely light. The answer is what it weighs, kg.
    pub fn tear(&mut self, at: usize, part: f32) -> f32 {
        if self.flat(at).is_none() {
            return 0.;
        }
        let part = part.clamp(0., 0.99);
        let own = &mut self.sheet.mass[at / self.wide * self.sheet.size[0] + at % self.wide];
        let mass = *own * f64::from(part);
        *own -= mass;
        self.weigh(at, self.light[at] / (1. - part));
        mass as f32
    }
    /// What holds points in this step in place of what held them before. Several may
    /// hold the same point, and each pulls as it does alone.
    pub fn tie(&mut self, ties: Vec<Tie>, h: f32) {
        let old = std::mem::replace(&mut self.ties, ties);
        let turned = |at: usize| (at % self.wide) * self.rows + at / self.wide;
        for (t, &turn) in old.iter().zip(&self.turns) {
            self.warp.ties[turn].tie(turned(t.at), t, 0., 0.);
            self.weft.ties[turn].tie(t.at, t, 0., 0.);
        }
        for t in [&mut self.warp, &mut self.weft] {
            t.ties.iter_mut().for_each(|t| t.some.fill(false));
        }
        self.turns.clear();
        for t in &self.ties {
            let turn = self.count[t.at];
            self.count[t.at] += 1;
            self.turns.push(turn);
            if turn == self.warp.ties.len() {
                for t in [&mut self.warp, &mut self.weft] {
                    t.ties.push(Ties::new(t.rest.len()));
                }
            }
            // What a hand holds needs no more.
            let light = self.light[t.at];
            if light == 0. {
                continue;
            }
            // Each tie is shared among warp and weft as they pull at it, for one that
            // does not pull could not tell when to hold against the other.
            let share = &mut self.share[t.at];
            if turn == 0 {
                let [a, b] = [self.warp.pulls(turned(t.at)), self.weft.pulls(t.at)];
                let least = 0.1 / light;
                let now = (a + least) / (a + b + 2. * least);
                *share += (now - *share) * 0.2;
            }
            let firm = t.firm.min(2e4 / (light * h * h));
            self.warp.ties[turn].tie(turned(t.at), t, firm * *share, t.rub * *share);
            let rest = 1. - *share;
            self.weft.ties[turn].tie(t.at, t, firm * rest, t.rub * rest);
        }
        self.ties.iter().for_each(|t| self.count[t.at] = 0);
    }
    /// Seconds up to which bends of this mesh are as stiff as they should be. Each
    /// is solved alone, and a longer step is over before its neighbours know.
    pub fn longest(&self) -> f32 {
        let limp = self.warp.limp.max(self.weft.limp);
        (0.5 / limp.max(1e-9)).sqrt()
    }
    /// The shape from which a tick starts, from places in f64.
    pub fn begin(&mut self, x: &[DVec3], first: bool) {
        let (wide, rows) = (self.wide, self.rows);
        let [nu, nv] = self.sheet.size;
        let to = |a: usize, b: usize| (x[b] - x[a]).as_vec3a();
        for j in 0..nv {
            for i in 0..nu {
                let at = j * wide + i;
                if i + 1 < nu {
                    let k = i * rows + j;
                    let d = if self.warp.stiff[k] > 0. {
                        to(at, at + 1)
                    } else {
                        Vec3A::ZERO
                    };
                    self.warp.was.set(k, d);
                }
                if j + 1 < nv {
                    let d = if self.weft.stiff[at] > 0. {
                        to(at, at + wide)
                    } else {
                        Vec3A::ZERO
                    };
                    self.weft.was.set(at, d);
                }
            }
        }
        let mut normal = std::mem::take(&mut self.sums);
        normal.clear();
        normal.resize(x.len(), Vec3A::ZERO);
        for j in 0..nv - 1 {
            for i in 0..nu - 1 {
                let at = j * wide + i;
                let c = [at, at + 1, at + wide + 1, at + wide];
                if self.cells.scale[at] > 0. {
                    let (p, q) = (to(c[0], c[2]), to(c[1], c[3]));
                    self.cells.across[0].set(at, p);
                    self.cells.across[1].set(at, q);
                    self.cells.twisted.set(at, to(c[1], c[0]) + to(c[3], c[2]));
                    let n = p.cross(q);
                    c.iter().for_each(|&k| normal[k] += n);
                } else {
                    // Half a cell at the edge of a pattern.
                    let there = self.sheet.corners(i, j).map(|c| c.is_some());
                    let mut gone = (0..4).filter(|&k| !there[k]);
                    if let (Some(gone), None) = (gone.next(), gone.next()) {
                        // The other three in order.
                        let k: [usize; 3] = each!(3, k => c[k + usize::from(k >= gone)]);
                        let n = to(k[0], k[1]).cross(to(k[0], k[2]));
                        k.iter().for_each(|&k| normal[k] += n);
                    }
                }
            }
        }
        for (at, n) in normal.iter().enumerate() {
            self.normal.set(at, n.normalize_or_zero());
        }
        self.sums = normal;
        if first {
            for t in [&mut self.warp, &mut self.weft] {
                for k in 0..t.rest.len().saturating_sub(2 * t.wide) {
                    let a = t.was.get(k + t.wide) * t.last[k] - t.was.get(k) * t.first[k];
                    t.angle.set(k, a);
                }
            }
            for k in 0..self.cells.scale.len() {
                let (p, q) = (self.cells.across[0].get(k), self.cells.across[1].get(k));
                let scale = self.cells.scale[k];
                self.cells.lean[k] =
                    (p.length_squared() - q.length_squared()) * scale - self.cells.rest[k];
            }
            self.cells.turned = self.cells.twisted.clone();
        }
    }
    #[inline(always)]
    pub fn turn_normals<W: Wide>(&mut self) {
        self.weft.normal.clone_from(&self.normal);
        let (rows, wide) = (self.rows, self.wide);
        let to = &mut self.warp.normal;
        for (a, b) in [
            (&self.normal.x, &mut to.x),
            (&self.normal.y, &mut to.y),
            (&self.normal.z, &mut to.z),
        ] {
            b.resize(rows * wide, 0.);
            flip::<W>(a, rows, wide, b);
        }
    }
    /// The warp's own copy of the places, in which its threads are columns.
    #[inline(always)]
    fn to_warp<W: Wide>(from: &Trio, mut go: Trio, rows: usize, wide: usize) -> Trio {
        for (a, b) in [
            (&from.x, &mut go.x),
            (&from.y, &mut go.y),
            (&from.z, &mut go.z),
        ] {
            b.resize(rows * wide, 0.);
            flip::<W>(a, rows, wide, b);
        }
        go
    }
    /// All that the cloth does to itself in a step. Each part remembers how it
    /// pushed, and that is in place when the step begins. Then one part after the
    /// other looks at where all of them leave the points and pushes anew. So parts
    /// that hold each other's load find it held, and a cloth that hangs still is
    /// exactly where its forces balance, however long a step is.
    #[inline(always)]
    pub fn relax<W: Wide>(&mut self, h: f32, odd: bool) {
        let (rows, wide, loss) = (self.rows, self.wide, self.fabric.loss[0] as f32);
        without::<W>(&self.go, &mut self.cells.pushed);
        let cells = [self.sheet.size[1] - 1, wide];
        self.cells
            .shear::<W>(&mut self.go, &self.light, loss, h, cells, odd);
        let mut go = Self::to_warp::<W>(&self.go, std::mem::take(&mut self.warp.apart), rows, wide);
        let gone = std::mem::take(&mut self.warp.apart_gone);
        let gone = Self::to_warp::<W>(&self.gone, gone, rows, wide);
        self.warp.bow::<W>(&mut go, h);
        self.warp.stretch::<W>(&mut go, &gone, h);
        for (a, b) in [
            (&go.x, &mut self.go.x),
            (&go.y, &mut self.go.y),
            (&go.z, &mut self.go.z),
        ] {
            flip::<W>(a, wide, rows, b);
        }
        for (t, &turn) in self.ties.iter_mut().zip(&self.turns) {
            let at = (t.at % wide) * rows + t.at / wide;
            t.pull = self.warp.ties[turn].yank.get(at);
        }
        (self.warp.apart, self.warp.apart_gone) = (go, gone);
        self.weft.bow::<W>(&mut self.go, h);
        self.weft.stretch::<W>(&mut self.go, &self.gone, h);
        for (t, &turn) in self.ties.iter_mut().zip(&self.turns) {
            t.pull += self.weft.ties[turn].yank.get(t.at);
        }
    }
    /// How far all parts together pushed in the last step.
    #[inline(always)]
    pub fn gather<W: Wide>(&mut self, h: f32) {
        let (rows, wide) = (self.rows, self.wide);
        trust::<W>(
            &mut self.warp.pushed,
            &mut self.warp.before,
            &mut self.warp.noise,
        );
        trust::<W>(
            &mut self.weft.pushed,
            &mut self.weft.before,
            &mut self.weft.noise,
        );
        for t in [&mut self.warp, &mut self.weft] {
            // Without its last moment such a step would show too little of a bend.
            t.recalls |= t.rows > 2 && t.limp * h * h > 0.02;
            if t.recalls {
                t.recall::<W>(h);
            }
        }
        // Friction in the last step says nothing about the next one.
        let kept = SHEAR_KEPT * h / (h + self.fabric.loss[0] as f32);
        scale(&mut self.cells.pushed, kept);
        scale(&mut self.cells.screw, kept);
        self.cells.force.iter_mut().for_each(|f| *f *= kept);
        // `bent` stays 0 where bends do without it.
        let t = &mut self.warp;
        for at in (0..t.rows * t.wide).step_by(N) {
            let both = Way::<W>::read(&t.pushed, at) + Way::read(&t.bent, at);
            both.write(&mut t.apart, at);
        }
        for (a, b) in [
            (&self.warp.apart.x, &mut self.pushed.x),
            (&self.warp.apart.y, &mut self.pushed.y),
            (&self.warp.apart.z, &mut self.pushed.z),
        ] {
            flip::<W>(a, wide, rows, b);
        }
        for at in (0..self.weft.rows * wide).step_by(N) {
            let all = Way::<W>::read(&self.weft.pushed, at) + Way::read(&self.pushed, at);
            let all = all + Way::read(&self.weft.bent, at);
            let all = all + Way::read(&self.cells.pushed, at);
            all.write(&mut self.pushed, at);
        }
    }
    /// Ends a tick. By which part of their length links are longer at most than what
    /// they pull with makes them: how far steps of `h` seconds are too long.
    #[inline(always)]
    pub fn end<W: Wide>(&mut self, h: f32) -> f32 {
        let spare = std::mem::take(&mut self.warp.apart);
        let go = Self::to_warp::<W>(&self.go, spare, self.rows, self.wide);
        self.warp.hold::<W>(&go);
        let over = most(
            self.warp
                .over::<W>(&go, h)
                .max(self.weft.over::<W>(&self.go, h)),
        );
        self.warp.apart = go;
        self.weft.hold::<W>(&self.go);
        over
    }
    /// Steps get longer by this factor from now on.
    pub fn stretch_time(&mut self, by: f32) {
        for t in [&mut self.warp, &mut self.weft] {
            scale(&mut t.pushed, by * by);
            scale(&mut t.before, by * by);
        }
        scale(&mut self.cells.pushed, by * by);
    }
    /// Strain of every link that is there.
    pub fn strain<'a>(&'a self, x: &'a [DVec3]) -> impl Iterator<Item = f64> + 'a {
        let (rows, wide) = (self.rows, self.wide);
        let warp = (0..self.warp.rest.len()).filter(|&k| self.warp.stiff[k] > 0.);
        let warp = warp.map(move |k| (k % rows * wide + k / rows, 1, self.warp.rest[k]));
        let weft = (0..self.weft.rest.len()).filter(|&k| self.weft.stiff[k] > 0.);
        let weft = weft.map(move |k| (k, wide, self.weft.rest[k]));
        warp.chain(weft)
            .map(|(a, by, rest)| x[a].distance(x[a + by]) / rest as f64 - 1.)
    }
    /// Where a point lies in the flat cloth.
    pub fn flat(&self, at: usize) -> Option<DVec2> {
        let [nu, nv] = self.sheet.size;
        let (i, j) = (at % self.wide, at / self.wide);
        if i < nu && j < nv {
            self.sheet.flat[j * nu + i]
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wide::Plain;

    /// Threads pull their points together, and none of them pulls on nothing.
    #[test]
    fn a_thread_is_solved_as_one() {
        let f = Fabric::canvas();
        let mut w = Weave::new(Sheet::rectangle([2, 6], 0.1, &f), f);
        let x: Vec<DVec3> = (0..w.len())
            .map(|k| {
                let p = w.flat(k).unwrap_or_default();
                DVec3::new(p.x, 0.01 * (p.y * 9.).sin(), p.y * 1.004)
            })
            .collect();
        w.begin(&x, true);
        let (before, h) = (w.go.clone(), 1. / 240.);
        let mut go = std::mem::take(&mut w.go);
        w.weft.stretch::<Plain>(&mut go, &before, h as f32);
        let mut sum = DVec3::ZERO;
        let place = |j: usize| x[w.at(0, j)] + go.get(w.at(0, j)).as_dvec3();
        for j in 0..6 {
            let at = w.at(0, j);
            // Newtons on a point, from how it moved and from the links that hold it.
            let push = go.get(at).as_dvec3() / (w.light[at] as f64 * h * h);
            let pull =
                |j: usize| (place(j + 1) - place(j)).normalize() * w.weft.pull[w.at(0, j)] as f64;
            let links = if j < 5 { pull(j) } else { DVec3::ZERO }
                - if j > 0 { pull(j - 1) } else { DVec3::ZERO };
            assert!(
                push.distance(links) < 0.06 * push.length(),
                "{j}: {push} and {links}"
            );
            sum += push;
        }
        assert!(sum.length() < 1e-2, "{sum}");
        // It was too long and is not any more.
        let long: f64 = (0..5).map(|j| place(j).distance(place(j + 1))).sum();
        assert!(long < 0.5 * 1.005, "{long}");
    }
}
