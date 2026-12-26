//! One cloth and the forces inside it. Each thread is solved as a whole and
//! exactly, eight threads at once, so that cloth hardly stretches whatever its
//! mesh. Shear and bending are soft and need no more than one look a step.
use crate::params::{Physics, Solver, TearParams, WetParams};
use crate::sheet::{Fabric, Sheet};
use crate::wet::Wet;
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
    /// Dry baseline bending stiffness, yarn friction and slip cap, restored as cloth dries.
    base_bend: Vec<f32>,
    base_dry: Vec<f32>,
    base_cap: Vec<f32>,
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
    pub buckle_strain: f32,
    pub crush_cubic: f32,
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
    free_u: Trio,
    link_firm: Vec<f32>,
    apart_gone: Trio,
    apart: Trio,
    light: Vec<f32>,
    /// The first tie of each point, then the second of those that have one, and so on.
    ties: Vec<Ties>,
    /// Whether the last point connects back to the first to form a closed ring.
    closed: bool,
    /// Scratch columns for cyclic Woodbury solve when `closed` is true.
    ring: [Trio; 3],
    /// Baseline link breaking load (N) from `Fabric::strength`, `INFINITY` if unbreakable.
    base_limit: Vec<f32>,
    /// Effective breaking load (N) after notch stress concentration.
    eff_limit: Vec<f32>,
    /// Sparse `(link_index, impulse_excess)` tracker for links currently past their limit.
    overstress: Vec<(usize, f32)>,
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
        let slides = Solver::default().tie_slides;
        let slide = W::all(STICKS).below(far, rub * W::all(-slides), zero);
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
    /// Closing seam cells `(nu - 1, j) -> (0, j)` when `sheet.wrap[0]` is true.
    seam: Option<SeamCells>,
}
#[derive(Clone, Debug, Default)]
struct SeamCells {
    nu: usize,
    across: [Vec<Vec3A>; 2],
    twisted: Vec<Vec3A>,
    scale: Vec<f32>,
    rest: Vec<f32>,
    stiff: Vec<f32>,
    twist: Vec<f32>,
    lean: Vec<f32>,
    turned: Vec<Vec3A>,
    force: Vec<f32>,
    screw: Vec<Vec3A>,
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
    /// Dry baseline inverse mass, 1/kg, preserved while wetness scales `light`.
    pub dry_light: Vec<f32>,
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
    /// Per-vertex broken-link bitmask (`nu * nv`): bit 0 = warp `(i,j)->(i+1,j)`,
    /// bit 1 = weft `(i,j)->(i,j+1)`.
    pub(crate) torn: Vec<u8>,
    /// Whether `fabric.strength` has any finite breaking load.
    pub(crate) can_tear: bool,
    /// Whether at least one link has torn.
    pub(crate) has_tears: bool,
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
#[expect(clippy::too_many_arguments, reason = "SIMD link law parameters")]
fn law<W: Wide>(
    more: W,
    rest: W,
    stiff: W,
    crimp: f32,
    buckle: W,
    crush: W,
    buckle_strain: f32,
    crush_cubic: f32,
) -> (W, W) {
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
    let inv_b = W::all(1. / buckle_strain.max(1e-4));
    let give = (s * inv_b).min(W::all(1.));
    let left = W::all(1.) - give;
    let cube = s * s * W::all(crush_cubic);
    let push = zero - buckle * give * (W::all(2.) - give) - crush * s * (W::all(1.) + cube);
    let into =
        (buckle * (W::all(2.) * inv_b) * left + crush * (W::all(1.) + cube * W::all(3.))) / rest;
    (more.below(zero, push, pull), more.below(zero, into, along))
}

/// What a link stores by that law, J.
#[inline(always)]
#[expect(clippy::too_many_arguments, reason = "SIMD link energy parameters")]
fn stored<W: Wide>(
    more: W,
    rest: W,
    stiff: W,
    crimp: f32,
    buckle: W,
    crush: W,
    buckle_strain: f32,
    crush_cubic: f32,
) -> W {
    let zero = W::all(0.);
    let half = W::all(0.5);
    let waves = rest * W::all(crimp);
    let sixth = W::all(1. / 6.);
    let full = stiff * (half * more * (more - waves) + waves * waves * sixth);
    let soft = stiff * more * more * more * sixth / waves.max(W::all(1e-12));
    let s = zero - more / rest;
    let b = buckle_strain.max(1e-4);
    let give = (s * W::all(1. / b)).min(W::all(1.));
    let into = give * give * (W::all(1.) - give * W::all(1. / 3.)) * W::all(b);
    let past = (s - W::all(b)).max(zero);
    let push = rest
        * (buckle * (into + past) + crush * s * s * (half + s * s * W::all(0.25 * crush_cubic)));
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
/// Solves `[c0 c1 c2] * x = b` per SIMD lane via Cramer's rule.
#[inline(always)]
fn solve_3x3<W: Wide>(c0: Way<W>, c1: Way<W>, c2: Way<W>, b: Way<W>) -> Way<W> {
    let r0 = c1.cross(c2);
    let r1 = c2.cross(c0);
    let r2 = c0.cross(c1);
    let det = c0.dot(r0);
    let over = W::all(1.) / det.max(W::all(1e-12));
    Way(b.dot(r0) * over, b.dot(r1) * over, b.dot(r2) * over)
}

impl Threads {
    fn new(sheet: &Sheet, f: &Fabric, way: usize, rows: usize, wide: usize, light: &[f32]) -> Self {
        let closed = sheet.wrap[way];
        let n = pad(rows) * wide;
        let zeros = || vec![0.; n];
        let ring = if closed {
            std::array::from_fn(|_| Trio::new(n))
        } else {
            std::array::from_fn(|_| Trio::default())
        };
        let defaults = Physics::default();
        let mut t = Self {
            rows,
            wide,
            crimp: f.crimp as f32,
            buckle_strain: defaults.buckle_strain,
            crush_cubic: defaults.crush_cubic,
            loss: f.loss.map(|l| l as f32),
            least: (1e-4 * light.iter().fold(0f32, |a, l| a.max(*l))).max(1e-12),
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
            base_bend: zeros(),
            base_dry: zeros(),
            base_cap: zeros(),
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
            free_u: Trio::new(n),
            link_firm: zeros(),
            apart_gone: Trio::new(n),
            apart: Trio::new(n),
            ties: vec![Ties::new(n)],
            closed,
            ring,
            base_limit: vec![f32::INFINITY; n],
            eff_limit: vec![f32::INFINITY; n],
            overstress: vec![],
        };
        // Along a thread and across it, whichever way it runs.
        let grid = |k: isize, lane: isize| if way == 0 { (k, lane) } else { (lane, k) };
        let there = |k: isize, lane: isize| {
            let (i, j) = grid(k, lane);
            sheet.there(i, j)
        };
        let flat = |k: isize, lane: isize| {
            let (i, j) = grid(k, lane);
            sheet
                .flat_at(i, j)
                .expect("asked only where a point is there")
        };
        // Half of each cell beside a link that has all of its corners.
        let width = |k: usize, lane: usize| {
            let (k, lane) = (k as isize, lane as isize);
            let side = |o: isize| {
                let cell = there(k, lane + o) && there(k + 1, lane + o);
                if cell {
                    0.5 * flat(k, lane + o).distance(flat(k, lane))
                } else {
                    0.
                }
            };
            side(-1) + side(1)
        };
        let count = sheet.size[1 - way];
        let cell = across_cell(sheet, f);
        let link_count = if closed { rows } else { rows - 1 };
        for k in 0..link_count {
            for lane in 0..count {
                if !(there(k as isize, lane as isize) && there(k as isize + 1, lane as isize)) {
                    continue;
                }
                let at = k * wide + lane;
                // A cut may move two neighbours onto the same place of its edge. A link of
                // no length has no stiffness that a number can hold, but without any the
                // one further out would fall off.
                let rest = if way == 1 && !sheet.weft_rest.is_empty() {
                    sheet.weft_rest[k * sheet.size[0] + lane]
                } else {
                    flat(k as isize, lane as isize).distance(flat(k as isize + 1, lane as isize))
                };
                let rest = rest.max(SHORTEST * cell);
                let wide_w = width(k, lane).max(0.25 * rest);
                t.rest[at] = rest as f32;
                t.stiff[at] = (f.stretch[way] * wide_w / rest) as f32;
                let bows = rest.max(NO_BEND * cell).powi(2);
                t.buckle[at] =
                    (4. * std::f64::consts::PI.powi(2) * f.bend[way] * wide_w / bows) as f32;
                t.crush[at] = (f.shear * wide_w) as f32;
                let s = f.strength[way];
                if s.is_finite() && s > 0. {
                    let lim = (s * wide_w) as f32;
                    t.base_limit[at] = lim;
                    t.eff_limit[at] = lim;
                }
            }
        }
        let bend_count = if closed && rows >= 3 {
            rows
        } else {
            rows.saturating_sub(2)
        };
        for k in 0..bend_count {
            let next_k = (k + 1) % rows;
            for lane in 0..count {
                let (at, next_at) = (k * wide + lane, next_k * wide + lane);
                if t.stiff[at] == 0. || t.stiff[next_at] == 0. {
                    continue;
                }
                let (l, r) = (t.rest[at] as f64, t.rest[next_at] as f64);
                // Beside a link much shorter than others an angle says nothing of how the
                // cloth is bent, and no step would be short enough for it.
                if l.min(r) < NO_BEND * cell {
                    continue;
                }
                let both = 0.5 * (width(k, lane) + width(next_k, lane)).max(0.25 * (l + r));
                let stiff = 2. * f.bend[way] * both / (l + r);
                (t.first[at], t.last[at]) = ((1. / l) as f32, (1. / r) as f32);
                // Weights are per length, so the angle has the unit 1.
                t.bend[at] = (stiff * (1. - f.dry[0])) as f32;
                t.dry[at] = (stiff * f.dry[0]) as f32;
                // Yarns slip at a curvature, not at an angle.
                t.cap[at] = (stiff * f.dry[0] * f.dry[1] * 0.5 * (l + r)) as f32;
                t.base_bend[at] = t.bend[at];
                t.base_dry[at] = t.dry[at];
                t.base_cap[at] = t.cap[at];
                let mass = 1. / light[next_at] as f64;
                t.limp = t
                    .limp
                    .max((stiff * (1. / l + 1. / r).powi(2) / mass) as f32);
            }
        }
        t
    }
    /// Severs one link at `(row, lane)` and all bending stencils crossing it, preserving
    /// `rest[at] > 0` so SIMD divisions in `law`/`over` never produce `NaN`.
    fn break_link(&mut self, row: usize, lane: usize) {
        let wide = self.wide;
        let at = row * wide + lane;
        if at >= self.stiff.len() {
            return;
        }
        let next_row = (row + 1) % self.rows;
        let next_at = next_row * wide + lane;
        self.stiff[at] = 0.;
        self.buckle[at] = 0.;
        self.crush[at] = 0.;
        self.firm[at] = 0.;
        self.lossy[at] = 0.;
        self.pull[at] = 0.;
        self.side[at] = 0.;
        self.along[at] = 0.;
        self.eff_limit[at] = f32::INFINITY;
        self.overstress.retain(|&(idx, _)| idx != at);
        for pt in [at, next_at] {
            self.pushed.set(pt, Vec3A::ZERO);
            self.before.set(pt, Vec3A::ZERO);
            self.noise[0][pt] = 0.;
            self.noise[1][pt] = 0.;
        }
        // Zero both bending stencils that use this link: `row` (links `row` & `row+1`)
        // and `prev_row` (links `row-1` & `row`).
        let mut clear_bend = |b_row: usize| {
            let bat = b_row * wide + lane;
            if bat < self.bend.len() {
                self.first[bat] = 0.;
                self.last[bat] = 0.;
                self.bend[bat] = 0.;
                self.dry[bat] = 0.;
                self.cap[bat] = 0.;
                self.base_bend[bat] = 0.;
                self.base_dry[bat] = 0.;
                self.base_cap[bat] = 0.;
                self.held[bat] = 0.;
                self.moment.set(bat, Vec3A::ZERO);
                self.moment_before.set(bat, Vec3A::ZERO);
                self.angle.set(bat, Vec3A::ZERO);
                self.unlike[0][bat] = 0.;
                self.unlike[1][bat] = 0.;
            }
        };
        if self.closed || row + 2 < self.rows {
            clear_bend(row);
        }
        if row > 0 {
            if self.closed || row - 1 + 2 < self.rows {
                clear_bend(row - 1);
            }
        } else if self.closed && self.rows >= 3 {
            clear_bend(self.rows - 1);
        }
        if self.closed && row + 1 == self.rows {
            let seam_start = (self.rows - 1) * wide;
            if self.stiff[seam_start..seam_start + wide]
                .iter()
                .all(|&s| s == 0.)
            {
                self.closed = false;
            }
        }
    }
    /// Applies notch stress concentration (ASTM D2261 tongue-vs-grab) to intact parallel
    /// neighbors of a broken link at `(row, lane)`.
    fn apply_notch(
        &mut self,
        row: usize,
        lane: usize,
        lane_count: usize,
        wrap_lane: bool,
        notch: f32,
    ) {
        let notch = notch.max(1.);
        let wide = self.wide;
        let neighbor = |l: usize, delta: isize| -> Option<usize> {
            let n = lane_count as isize;
            let idx = l as isize + delta;
            if wrap_lane {
                Some(idx.rem_euclid(n) as usize)
            } else if (0..n).contains(&idx) {
                Some(idx as usize)
            } else {
                None
            }
        };
        for delta in [-1isize, 1] {
            let Some(nb) = neighbor(lane, delta) else {
                continue;
            };
            let at = row * wide + nb;
            if self.stiff[at] <= 0. || !self.base_limit[at].is_finite() {
                continue;
            }
            let mut broken_sides = 0u32;
            for side in [-1isize, 1] {
                if let Some(adj) = neighbor(nb, side)
                    && self.stiff[row * wide + adj] <= 0.
                {
                    broken_sides += 1;
                }
            }
            let factor = match broken_sides {
                0 => 1.,
                1 => notch,
                _ => notch * (1. + 0.25),
            };
            self.eff_limit[at] = self.base_limit[at] / factor;
        }
    }
    /// Scans link tensions against `eff_limit * scale`; returns up to `max_breaks`
    /// `(row, lane)` links whose accumulated overstress exceeds `limit * window`.
    fn check_tears(
        &mut self,
        lane_count: usize,
        h: f32,
        window: f32,
        scale: f32,
        max_breaks: usize,
    ) -> Vec<(usize, usize)> {
        let scale = scale.max(1e-3);
        let window = window.max(h);
        let link_rows = if self.closed {
            self.rows
        } else {
            self.rows.saturating_sub(1)
        };
        let wide = self.wide;
        // Decay existing overstress entries first.
        for &mut (at, ref mut acc) in &mut self.overstress {
            let lim = self.eff_limit[at] * scale;
            let pull = self.pull[at];
            if self.stiff[at] <= 0. || !lim.is_finite() {
                *acc = 0.;
            } else if pull <= lim {
                *acc = (*acc - lim * h).max(0.);
            }
        }
        self.overstress.retain(|&(_, acc)| acc > 0.);
        let mut ready: Vec<(f32, usize, usize)> = vec![];
        for row in 0..link_rows {
            let base = row * wide;
            for lane in 0..lane_count {
                let at = base + lane;
                let lim = self.eff_limit[at] * scale;
                let pull = self.pull[at];
                if pull <= lim || self.stiff[at] <= 0. {
                    continue;
                }
                let add = (pull - lim) * h;
                let total =
                    if let Some((_, acc)) = self.overstress.iter_mut().find(|(i, _)| *i == at) {
                        *acc += add;
                        *acc
                    } else {
                        self.overstress.push((at, add));
                        add
                    };
                if total >= lim * window * 0.25 || pull > lim * (2. + 0.5) {
                    ready.push((pull / lim, row, lane));
                }
            }
        }
        if ready.is_empty() {
            return vec![];
        }
        ready.sort_by(|a, b| b.0.total_cmp(&a.0));
        ready.truncate(max_breaks);
        ready.into_iter().map(|(_, r, l)| (r, l)).collect()
    }
    /// How hard the links of a thread together pulled at a point in the last step, N.
    fn pulls(&self, at: usize) -> f32 {
        let link = |at: usize| self.way.get(at) * self.pull[at];
        let next = if self.closed || at / self.wide + 1 < self.rows {
            link(at)
        } else {
            Vec3A::ZERO
        };
        let last = if at >= self.wide {
            link(at - self.wide)
        } else if self.closed {
            link((self.rows - 1) * self.wide + at)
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
        let tol = Solver::default().thread_tol;
        for lane in (0..self.wide).step_by(N) {
            let mut last = W::all(0.);
            for turn in 0..TURNS {
                let worst = self.solve::<W>(go, gone, h, lane, turn);
                if most(worst) < tol {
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
                sum += stored(
                    len - rest,
                    rest,
                    stiff,
                    self.crimp,
                    buckle,
                    crush,
                    self.buckle_strain,
                    self.crush_cubic,
                );
                let quick = len - W::read(&self.old, at);
                sum += W::read(&self.lossy, at) * quick * quick * half;
            }
            a = b;
        }
        if self.closed {
            let at = (self.rows - 1) * self.wide + lane;
            let b = Way::<W>::read(go, lane);
            let d = Way::read(&self.was, at) + b - a;
            let len = d.dot(d).root();
            let rest = W::read(&self.rest, at);
            let stiff = W::read(&self.firm, at);
            let (buckle, crush) = (W::read(&self.buckle, at), W::read(&self.crush, at));
            sum += stored(
                len - rest,
                rest,
                stiff,
                self.crimp,
                buckle,
                crush,
                self.buckle_strain,
                self.crush_cubic,
            );
            let quick = len - W::read(&self.old, at);
            sum += W::read(&self.lossy, at) * quick * quick * half;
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
        let stiff_cap = W::all(Solver::default().stiff_cap);
        let mut a = Way::<W>::read(go, lane);
        let mut was_a = Way::<W>::read(gone, lane);
        let mut heavy = one / (W::read(&self.light, lane) * beat).max(least);
        let mut held = Hold::all(heavy);
        let mut load = (Way::read(&self.pushed, lane) - a) * heavy;
        let last = (rows - 1) * wide + lane;
        let mut seam = None;
        if self.closed {
            let a0 = a;
            let am = Way::<W>::read(go, last);
            let was_m = Way::<W>::read(gone, last);
            let heavy_m = one / (W::read(&self.light, last) * beat).max(least);
            let was = Way::read(&self.was, last);
            let (d, old) = (was + a0 - am, was + was_a - was_m);
            let len = d.dot(d).root().max(W::all(1e-9));
            let way = d * (one / len);
            let rest = W::read(&self.rest, last);
            let (buckle, crush) = (W::read(&self.buckle, last), W::read(&self.crush, last));
            if turn == 0 {
                let stiff = W::read(&self.stiff, last).min(heavy.min(heavy_m) * stiff_cap);
                let old = old.dot(old).root();
                let waves = (rest * W::all(self.crimp)).max(W::all(1e-9));
                let taut = ((old - rest) / waves).max(zero).min(one);
                stiff.write(&mut self.firm, last);
                old.write(&mut self.old, last);
                (stiff * taut * over).write(&mut self.lossy, last);
            }
            let (stiff, lossy) = (W::read(&self.firm, last), W::read(&self.lossy, last));
            let (pull, slope) = law(
                len - rest,
                rest,
                stiff,
                self.crimp,
                buckle,
                crush,
                self.buckle_strain,
                self.crush_cubic,
            );
            let pull = pull + lossy * (len - W::read(&self.old, last));
            let taut = if turn == 0 {
                W::read(&self.pull, last)
            } else {
                pull
            };
            let side = (taut.max(zero) / len).min(heavy.min(heavy_m) * stiff_cap);
            let along = slope + lossy - side;
            way.write(&mut self.way, last);
            side.write(&mut self.side, last);
            along.write(&mut self.along, last);
            pull.write(&mut self.pull, last);
            len.write(&mut self.long, last);
            load = load - way * pull;
            seam = Some((way, side, along, pull, len, rest));
        }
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
                let stiff = W::read(&self.stiff, at).min(heavy.min(next) * stiff_cap);
                let old = old.dot(old).root();
                // Damping only where threads pulled before.
                let waves = (rest * W::all(self.crimp)).max(W::all(1e-9));
                let taut = ((old - rest) / waves).max(zero).min(one);
                stiff.write(&mut self.firm, at);
                old.write(&mut self.old, at);
                (stiff * taut * over).write(&mut self.lossy, at);
            }
            let (stiff, lossy) = (W::read(&self.firm, at), W::read(&self.lossy, at));
            let (pull, slope) = law(
                len - rest,
                rest,
                stiff,
                self.crimp,
                buckle,
                crush,
                self.buckle_strain,
                self.crush_cubic,
            );
            let pull = pull + lossy * (len - W::read(&self.old, at));
            // How it holds sideways depends on the pull that is left when this is
            // solved. That of the last step is the best guess of it.
            let taut = if turn == 0 {
                W::read(&self.pull, at)
            } else {
                pull
            };
            let side = (taut.max(zero) / len).min(heavy.min(next) * stiff_cap);
            let along = slope + lossy - side;
            // How far this point gives, first to a link that only holds it
            // sideways, then with all of it. Written so that nothing large is
            // taken from something as large, which f32 does not forgive.
            let free = held.plus(side, zero, way).inverse();
            let u = free.on(way);
            let share = one / (one + along * way.dot(u));
            let firm = along * share;
            let f_load = free.on(load);
            let u_load = u.dot(load);
            let along_load = firm * u_load - share * pull;
            let to = f_load - u * along_load;
            let ws = way - u * side;
            // What the next one feels of this one through the link.
            held = free.times(-(side * side)).plus(side + next, firm, ws);
            load = f_load * side + ws * along_load;
            load = load + (Way::read(&self.pushed, at + wide) - b) * next;
            for t in self.ties.iter().filter(|t| t.some[(at + wide) / N]) {
                let t = t.hang(at + wide, b);
                held = t.hold(held);
                load = load + t.force;
            }
            free.write(&mut self.give, at);
            u.write(&mut self.free_u, at);
            firm.write(&mut self.link_firm, at);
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
        if let Some((way_c, _, _, pull_c, _, _)) = seam {
            load = load + way_c * pull_c;
        }
        let held_last_inv = held.inverse();
        let mut step = held_last_inv.on(load) * free(&self.light, last);
        step.write(&mut self.step, last);
        if let Some((way_c, side_c, along_c, pull_c, len_c, rest_c)) = seam {
            for k in (0..rows - 1).rev() {
                let at = k * wide + lane;
                let way = Way::<W>::read(&self.way, at);
                let u = Way::<W>::read(&self.free_u, at);
                let (side, firm) = (W::read(&self.side, at), W::read(&self.link_firm, at));
                let free_mat = Hold::read(&self.give, at);
                let g_ks = free_mat.on(step) * side + u * (firm * (way - u * side).dot(step));
                let here = (Way::read(&self.to, at) + g_ks) * free(&self.light, at);
                here.write(&mut self.step, at);
                step = here;
            }
            // Woodbury rank-3 update for the closing seam link (rows - 1 <-> 0),
            // using the exact cancellation-free K * G and G * K identities.
            let (free_0, free_m) = (free(&self.light, lane), free(&self.light, last));
            for d in 0..3 {
                let basis = match d {
                    0 => Way(one, zero, zero),
                    1 => Way(zero, one, zero),
                    _ => Way(zero, zero, one),
                };
                let mut rhs = basis * free_0;
                for k in 0..rows - 1 {
                    let at = k * wide + lane;
                    let way = Way::<W>::read(&self.way, at);
                    let u = Way::<W>::read(&self.free_u, at);
                    let (side, firm) = (W::read(&self.side, at), W::read(&self.link_firm, at));
                    let f_rhs = Hold::read(&self.give, at).on(rhs);
                    let u_rhs = u.dot(rhs);
                    let to_k = f_rhs - u * (firm * u_rhs);
                    to_k.write(&mut self.ring[d], at);
                    rhs = f_rhs * side + (way - u * side) * (firm * u_rhs);
                }
                let mut z = held_last_inv.on(rhs - basis * free_m) * free_m;
                z.write(&mut self.ring[d], last);
                for k in (0..rows - 1).rev() {
                    let at = k * wide + lane;
                    let way = Way::<W>::read(&self.way, at);
                    let u = Way::<W>::read(&self.free_u, at);
                    let (side, firm) = (W::read(&self.side, at), W::read(&self.link_firm, at));
                    let g_kz = Hold::read(&self.give, at).on(z) * side
                        + u * (firm * (way - u * side).dot(z));
                    let here = Way::read(&self.ring[d], at) + g_kz;
                    z = here * free(&self.light, at);
                    z.write(&mut self.ring[d], at);
                }
            }
            // Cancellation-free Sherman-Morrison solve of (I + M * K_c) * solved = felt,
            // where K_c = side_c * I + along_c * way_c * way_c^T. Inverting B = I + side_c * M
            // separately avoids subtracting O(along_c^2) cofactors in f32 Cramer's rule.
            let m_col = each!(3, d => {
                Way::<W>::read(&self.ring[d], lane) * free_0
                    - Way::<W>::read(&self.ring[d], last) * free_m
            });
            let apply_m = |v: Way<W>| m_col[0] * v.0 + m_col[1] * v.1 + m_col[2] * v.2;
            let b0 = Way(one, zero, zero) + m_col[0] * side_c;
            let b1 = Way(zero, one, zero) + m_col[1] * side_c;
            let b2 = Way(zero, zero, one) + m_col[2] * side_c;
            let felt = Way::<W>::read(&self.step, lane) * free_0
                - Way::<W>::read(&self.step, last) * free_m;
            let v = solve_3x3(b0, b1, b2, felt);
            let q = solve_3x3(b0, b1, b2, apply_m(way_c));
            let denom = one + along_c * way_c.dot(q);
            let alpha = along_c * way_c.dot(v) / denom.max(W::all(1e-12));
            let solved = v - q * alpha;
            let take = solved * side_c + way_c * alpha;
            let mut worst = zero;
            for k in 0..rows {
                let at = k * wide + lane;
                let delta = Way::<W>::read(&self.ring[0], at) * take.0
                    + Way::<W>::read(&self.ring[1], at) * take.1
                    + Way::<W>::read(&self.ring[2], at) * take.2;
                let here = (Way::<W>::read(&self.step, at) - delta) * free(&self.light, at);
                let was = Way::read(go, at);
                worst = worst.max(self.yanks(at, was, here, h));
                (was + here).write(go, at);
                here.write(&mut self.step, at);
            }
            for k in 0..rows - 1 {
                let at = k * wide + lane;
                let apart = Way::<W>::read(&self.step, at + wide) - Way::read(&self.step, at);
                let way = Way::<W>::read(&self.way, at);
                let more = way.dot(apart);
                let pull = W::read(&self.pull, at)
                    + (W::read(&self.along, at) + W::read(&self.side, at)) * more;
                pull.write(&mut self.pull, at);
                let (len, rest) = (W::read(&self.long, at), W::read(&self.rest, at));
                let off = (apart.dot(apart) - more * more) / (len + len);
                worst = worst.max(rest.below(len + more + off, off / rest, zero));
            }
            let apart_c = Way::<W>::read(&self.step, lane) - Way::read(&self.step, last);
            let more_c = way_c.dot(apart_c);
            (pull_c + (along_c + side_c) * more_c).write(&mut self.pull, last);
            let off_c = (apart_c.dot(apart_c) - more_c * more_c) / (len_c + len_c);
            worst = worst.max(rest_c.below(len_c + more_c + off_c, off_c / rest_c, zero));
            return worst;
        }
        let mut worst = self.yanks(last, a, step, h);
        (a + step).write(go, last);
        for k in (0..rows - 1).rev() {
            let at = k * wide + lane;
            let way = Way::<W>::read(&self.way, at);
            let u = Way::<W>::read(&self.free_u, at);
            let (side, along, firm) = (
                W::read(&self.side, at),
                W::read(&self.along, at),
                W::read(&self.link_firm, at),
            );
            let g_ks = Hold::read(&self.give, at).on(step) * side
                + u * (firm * (way - u * side).dot(step));
            let here = (Way::read(&self.to, at) + g_ks) * free(&self.light, at);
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
        let (hh, wide, rows) = (W::all(h * h), self.wide, self.rows);
        let bends = if self.closed && rows >= 3 {
            rows
        } else {
            rows.saturating_sub(2)
        };
        for k in 0..bends {
            let ks = [k, (k + 1) % rows, (k + 2) % rows];
            for lane in (0..wide).step_by(N) {
                let at = k * wide + lane;
                let (first, last) = (W::read(&self.first, at), W::read(&self.last, at));
                let force = Way::<W>::read(&self.moment, at) * hh;
                for (i, by) in [W::all(0.) - first, first + last, W::all(0.) - last]
                    .into_iter()
                    .enumerate()
                {
                    let dst = ks[i] * wide + lane;
                    let more = force * (by * W::read(&self.light, dst));
                    (Way::read(&self.bent, dst) + more).write(&mut self.bent, dst);
                }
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
            if self.closed {
                for (ka, kb, kc) in [(self.rows - 2, self.rows - 1, 0), (self.rows - 1, 0, 1)] {
                    let (ia, ib, ic) = (ka * wide + lane, kb * wide + lane, kc * wide + lane);
                    let (a, b, c) = (Way::<W>::read(go, ia), Way::read(go, ib), Way::read(go, ic));
                    let (link, next) = (Way::read(&self.was, ia), Way::read(&self.was, ib));
                    let (first, last) = (W::read(&self.first, ia), W::read(&self.last, ia));
                    let normal = Way::read(&self.normal, ib);
                    let moved = (a - b) * first + (c - b) * last;
                    let angle = next * last - link * first + moved;
                    let bend = W::read(&self.bend, ia);
                    let dry = W::read(&self.dry, ia);
                    let lossy = bend * over;
                    let cap = W::read(&self.cap, ia);
                    let held = (W::read(&self.held, ia) + dry * normal.dot(moved))
                        .min(cap)
                        .max(-cap);
                    let was = Way::read(&self.angle, ia);
                    let last_force = Way::read(&self.moment, ia);
                    let force = angle * bend + (angle - was) * lossy + normal * held - last_force;
                    let both = first + last;
                    let lights = [
                        W::read(&self.light, ia),
                        W::read(&self.light, ib),
                        W::read(&self.light, ic),
                    ];
                    let answer = lights[0] * first * first
                        + lights[1] * both * both
                        + lights[2] * last * last;
                    let hard = hh * (bend + lossy + dry);
                    let force = force * (one / (one + hard * answer));
                    if stiff {
                        (last_force + force).write(&mut self.moment, ia);
                    }
                    let force = force * hh;
                    let a = a - force * (lights[0] * first);
                    let b = b + force * (lights[1] * both);
                    let c = c - force * (lights[2] * last);
                    a.write(go, ia);
                    b.write(go, ib);
                    c.write(go, ic);
                    let moved = (a - b) * first + (c - b) * last;
                    (next * last - link * first + moved).write(&mut self.angle, ia);
                }
            }
        }
    }
    /// By which part of their length links of eight threads at most are longer than
    /// what they pull with makes them, evaluated at `h` (to decide splitting up) and at
    /// `2 * h` (to decide whether stepping down is safe). Only links whose pull moves a
    /// point far enough count.
    #[inline(always)]
    fn over<W: Wide>(&self, go: &Trio, h: f32) -> (W, W) {
        let zero = W::all(0.);
        let (mut now, mut coarse) = (zero, zero);
        let (hh, hh4) = (W::all(h * h), W::all(2. * 2. * h * h));
        for at in (0..self.wide * (self.rows - 1)).step_by(N) {
            let (a, b) = (Way::<W>::read(go, at), Way::read(go, at + self.wide));
            let d = Way::read(&self.was, at) + b - a;
            let (rest, stiff) = (W::read(&self.rest, at), W::read(&self.firm, at));
            let pull = W::read(&self.pull, at).max(zero);
            let long = rest * W::all(1. + self.crimp) + pull / stiff.max(W::all(1e-9));
            let over = (d.dot(d).root() - long) / rest;
            let pl = pull * W::read(&self.light, at);
            let cut = rest * W::all(0.3);
            now = now.max(cut.below(pl * hh, over, zero));
            coarse = coarse.max(cut.below(pl * hh4, over, zero));
        }
        if self.closed {
            let last_row = (self.rows - 1) * self.wide;
            for lane in (0..self.wide).step_by(N) {
                let at = last_row + lane;
                let (a, b) = (Way::<W>::read(go, at), Way::read(go, lane));
                let d = Way::read(&self.was, at) + b - a;
                let (rest, stiff) = (W::read(&self.rest, at), W::read(&self.firm, at));
                let pull = W::read(&self.pull, at).max(zero);
                let long = rest * W::all(1. + self.crimp) + pull / stiff.max(W::all(1e-9));
                let over = (d.dot(d).root() - long) / rest;
                let pl = pull * W::read(&self.light, at);
                let cut = rest * W::all(0.25);
                now = now.max(cut.below(pl * hh, over, zero));
                coarse = coarse.max(cut.below(pl * hh4, over, zero));
            }
        }
        (now, coarse)
    }
    /// The friction between yarns that they hold on to when a tick ends.
    #[inline(always)]
    fn hold<W: Wide>(&mut self, go: &Trio) {
        let wide = self.wide;
        let bends = if self.closed && self.rows >= 3 {
            self.rows
        } else {
            self.rows.saturating_sub(2)
        };
        for k in 0..bends {
            let [ka, kb, kc] = [k, (k + 1) % self.rows, (k + 2) % self.rows];
            for lane in (0..wide).step_by(N) {
                let (ia, ib, ic) = (ka * wide + lane, kb * wide + lane, kc * wide + lane);
                let [a, b, c] = [Way::<W>::read(go, ia), Way::read(go, ib), Way::read(go, ic)];
                let moved = (a - b) * W::read(&self.first, ia) + (c - b) * W::read(&self.last, ia);
                let cap = W::read(&self.cap, ia);
                let normal = Way::read(&self.normal, ib);
                let held = W::read(&self.held, ia) + W::read(&self.dry, ia) * normal.dot(moved);
                held.min(cap).max(-cap).write(&mut self.held, ia);
            }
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
            seam: None,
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
        if sheet.wrap[0] {
            let nv = sheet.size[1] - 1;
            let nu = sheet.size[0];
            let mut seam = SeamCells {
                nu,
                across: [vec![Vec3A::ZERO; nv], vec![Vec3A::ZERO; nv]],
                twisted: vec![Vec3A::ZERO; nv],
                scale: vec![0.; nv],
                rest: vec![0.; nv],
                stiff: vec![0.; nv],
                twist: vec![0.; nv],
                lean: vec![0.; nv],
                turned: vec![Vec3A::ZERO; nv],
                force: vec![0.; nv],
                screw: vec![Vec3A::ZERO; nv],
            };
            let i = nu - 1;
            for j in 0..nv {
                let local = [
                    (i as isize, j as isize),
                    (i as isize + 1, j as isize),
                    (i as isize + 1, j as isize + 1),
                    (i as isize, j as isize + 1),
                ];
                let pts = local.map(|(a, b)| sheet.flat_at(a, b));
                let [Some(p), Some(q), Some(r), Some(s)] = pts else {
                    continue;
                };
                let area = 0.5 * (r - p).perp_dot(s - q).abs();
                if area < SHORTEST * cell * cell {
                    continue;
                }
                let scale = 1. / (2. * 2. * area);
                seam.scale[j] = scale as f32;
                seam.rest[j] = ((r.distance_squared(p) - s.distance_squared(q)) * scale) as f32;
                seam.stiff[j] = (f.shear * area) as f32;
                seam.twist[j] = (2. * 2. * twist.max(0.) / area) as f32;
            }
            c.seam = Some(seam);
        }
        c
    }
    /// Clears shear and twist stiffness and warm-start forces for a torn cell `(ci, cj)`.
    fn tear_cell(&mut self, ci: usize, cj: usize, wide: usize, nu: usize) {
        if ci + 1 < nu {
            let at = cj * wide + ci;
            if at < self.scale.len() {
                self.scale[at] = 0.;
                self.stiff[at] = 0.;
                self.twist[at] = 0.;
                self.rest[at] = 0.;
                self.lean[at] = 0.;
                self.force[at] = 0.;
                self.screw.set(at, Vec3A::ZERO);
                self.turned.set(at, Vec3A::ZERO);
                for c in [at, at + 1, at + wide + 1, at + wide] {
                    if c < self.pushed.len() {
                        self.pushed.set(c, Vec3A::ZERO);
                    }
                }
            }
        } else if let Some(seam) = &mut self.seam
            && cj < seam.scale.len()
        {
            seam.scale[cj] = 0.;
            seam.stiff[cj] = 0.;
            seam.twist[cj] = 0.;
            seam.rest[cj] = 0.;
            seam.lean[cj] = 0.;
            seam.force[cj] = 0.;
            seam.screw[cj] = Vec3A::ZERO;
            seam.turned[cj] = Vec3A::ZERO;
            let row = cj * wide;
            for c in [row + seam.nu - 1, row, row + wide, row + wide + seam.nu - 1] {
                if c < self.pushed.len() {
                    self.pushed.set(c, Vec3A::ZERO);
                }
            }
        }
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
            if let Some(seam) = &mut self.seam {
                let rj = if down { rows - 1 - j } else { j };
                let scale = seam.scale[rj];
                if scale > 0. {
                    let corners = [row + seam.nu - 1, row, row + wide, row + wide + seam.nu - 1];
                    let [a, b, c, d] = corners.map(|k| go.get(k));
                    let [la, lb, lc, ld] = corners.map(|k| light[k]);
                    let p = seam.across[0][rj] + c - a;
                    let q = seam.across[1][rj] + d - b;
                    let lean = (p.dot(p) - q.dot(q)) * scale - seam.rest[rj];
                    let (gp, gq) = (p * (2. * scale), q * (2. * scale));
                    let stiff = seam.stiff[rj];
                    let lossy = stiff * (loss / h);
                    let was = seam.force[rj];
                    let force = stiff * lean + lossy * (lean - seam.lean[rj]) - was;
                    let give = (la + lc) * gp.dot(gp) + (lb + ld) * gq.dot(gq);
                    let force = force / (1. + h * h * (stiff + lossy) * 2. * give);
                    let whole = was + force;
                    seam.force[rj] = whole;
                    let (force, whole) = (force * h * h, whole * h * h);
                    seam.lean[rj] = lean - force * give;
                    let twist = seam.twist[rj];
                    let lossy = twist * (loss / h);
                    let turned = seam.twisted[rj] + a - b + c - d;
                    let give = la + lb + lc + ld;
                    let left = 1. / (1. + h * h * (twist + lossy) * 2. * give);
                    let last = seam.screw[rj];
                    let screw = (turned * twist + (turned - seam.turned[rj]) * lossy - last) * left;
                    let full = last + screw;
                    seam.screw[rj] = full;
                    let (screw, full) = (screw * h * h, full * h * h);
                    seam.turned[rj] = turned - screw * give;
                    let add_all = |dst: &mut Trio, f: f32, s: Vec3A| {
                        let deltas = [
                            (gp * f - s) * la,
                            (gq * -f + s) * lb,
                            (gp * -f - s) * lc,
                            (gq * f + s) * ld,
                        ];
                        for (k, dv) in corners.into_iter().zip(deltas) {
                            dst.set(k, dst.get(k) + dv);
                        }
                    };
                    add_all(go, force, screw);
                    add_all(&mut self.fresh, whole, full);
                }
            }
        }
        anew::<W>(go, &mut self.pushed, &mut self.fresh);
    }
}

#[inline(always)]
pub fn scale(t: &mut Trio, by: f32) {
    for v in [&mut t.x, &mut t.y, &mut t.z] {
        v.iter_mut().for_each(|v| *v *= by);
    }
}
#[inline(always)]
fn trust<W: Wide>(pushed: &mut Trio, before: &mut Trio, noise: &mut [Vec<f32>; 2]) {
    let solver = Solver::default();
    let (zero, one) = (W::all(0.), W::all(1.));
    let slow = W::all(solver.trust_decay);
    let gain = W::all(solver.trust_gain);
    for at in (0..pushed.len() / N * N).step_by(N) {
        let (new, old) = (Way::<W>::read(pushed, at), Way::read(before, at));
        new.write(before, at);
        let off = new - old;
        let size = new.dot(new) + old.dot(old) + W::all(1e-18);
        let a = off.dot(off) + W::read(&noise[0], at) * slow;
        let size = size + W::read(&noise[1], at) * slow;
        a.write(&mut noise[0], at);
        size.write(&mut noise[1], at);
        let keep = (one - (a / size).root() * gain).max(zero);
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
            dry_light: light.clone(),
            light,
            area,
            torn: vec![0; nu * nv],
            can_tear: fabric.strength.iter().any(|s| s.is_finite() && *s > 0.),
            has_tears: false,
        }
    }
    /// Whether the link from `(i, j)` along `axis` (`0` = warp `+i`, `1` = weft `+j`) is torn.
    pub fn link_torn(&self, i: usize, j: usize, axis: usize) -> bool {
        let [nu, nv] = self.sheet.size;
        if i >= nu || j >= nv || axis > 1 {
            return false;
        }
        (self.torn[j * nu + i] >> axis) & 1 != 0
    }
    /// 4-bit edge tear mask for cell `(ci, cj)`:
    /// bit 0 = bottom warp `(ci, cj)`, bit 1 = right weft `(ci+1, cj)`,
    /// bit 2 = top warp `(ci, cj+1)`, bit 3 = left weft `(ci, cj)`.
    pub fn cell_tear_mask(&self, ci: usize, cj: usize) -> u8 {
        if !self.has_tears {
            return 0;
        }
        let [nu, nv] = self.sheet.size;
        let next_i = if self.sheet.wrap[0] {
            (ci + 1) % nu
        } else {
            ci + 1
        };
        let next_j = if self.sheet.wrap[1] {
            (cj + 1) % nv
        } else {
            cj + 1
        };
        let mut m = 0u8;
        if self.link_torn(ci, cj, 0) {
            m |= 1;
        }
        if next_i < nu && self.link_torn(next_i, cj, 1) {
            m |= 2;
        }
        if next_j < nv && self.link_torn(ci, next_j, 0) {
            m |= 4;
        }
        if self.link_torn(ci, cj, 1) {
            m |= 8;
        }
        m
    }
    /// Whether any fabric link has been torn.
    pub fn has_tears(&self) -> bool {
        self.has_tears
    }
    /// Total number of torn fabric links.
    pub fn torn_link_count(&self) -> usize {
        self.torn.iter().map(|b| b.count_ones() as usize).sum()
    }
    /// Severs the intact link from `(i, j)` along `axis` (`0` = warp, `1` = weft), updating
    /// thread stiffness, crossing bends, adjacent cell shear/twist, and notch concentration.
    /// Returns `true` if an intact link was broken.
    pub(crate) fn tear_link(&mut self, i: usize, j: usize, axis: usize, notch: f32) -> bool {
        let [nu, nv] = self.sheet.size;
        if i >= nu || j >= nv || axis > 1 {
            return false;
        }
        if axis == 0 && !self.sheet.wrap[0] && i + 1 >= nu {
            return false;
        }
        if axis == 1 && !self.sheet.wrap[1] && j + 1 >= nv {
            return false;
        }
        let bit = 1u8 << axis;
        let idx = j * nu + i;
        if self.torn[idx] & bit != 0 {
            return false;
        }
        if axis == 0 {
            let at = i * self.warp.wide + j;
            if self.warp.stiff[at] <= 0. {
                return false;
            }
            self.torn[idx] |= bit;
            self.has_tears = true;
            self.warp.break_link(i, j);
            self.warp.apply_notch(i, j, nv, self.sheet.wrap[1], notch);
            // Adjacent cells sharing bottom/top warp edge `(i, j)`.
            if j + 1 < nv {
                self.cells.tear_cell(i, j, self.wide, nu);
            }
            if j > 0 {
                self.cells.tear_cell(i, j - 1, self.wide, nu);
            }
        } else {
            let at = j * self.weft.wide + i;
            if self.weft.stiff[at] <= 0. {
                return false;
            }
            self.torn[idx] |= bit;
            self.has_tears = true;
            self.weft.break_link(j, i);
            self.weft.apply_notch(j, i, nu, self.sheet.wrap[0], notch);
            // Adjacent cells sharing left/right weft edge `(i, j)`.
            let [cu, _] = self.sheet.cell_count();
            if i < cu {
                self.cells.tear_cell(i, j, self.wide, nu);
            }
            if i > 0 {
                self.cells.tear_cell(i - 1, j, self.wide, nu);
            } else if self.sheet.wrap[0] && cu > 0 {
                self.cells.tear_cell(cu - 1, j, self.wide, nu);
            }
        }
        true
    }
    /// Checks warp and weft links for dynamic tension tearing, returning newly broken
    /// `(i, j, axis)` links (up to 2 per substep for progressive zipping).
    pub(crate) fn check_tears(
        &mut self,
        h: f32,
        window: f32,
        params: &TearParams,
    ) -> Vec<(usize, usize, usize)> {
        if !params.enabled || !self.can_tear {
            return vec![];
        }
        let [nu, nv] = self.sheet.size;
        let mut out = vec![];
        for (i, j) in self
            .warp
            .check_tears(nv, h, window, params.strength_scale, 2)
        {
            if self.tear_link(i, j, 0, params.notch_factor) {
                out.push((i, j, 0));
            }
        }
        let left = 2usize.saturating_sub(out.len());
        if left > 0 {
            for (j, i) in self
                .weft
                .check_tears(nu, h, window, params.strength_scale, left)
            {
                if self.tear_link(i, j, 1, params.notch_factor) {
                    out.push((i, j, 1));
                }
            }
        }
        out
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
        self.dry_light[at] /= 1. - part;
        self.weigh(at, self.light[at] / (1. - part));
        mass as f32
    }
    /// Applies per-vertex wetness to inverse mass (`light`) and thread bending rigidity,
    /// leaving kinematically locked vertices (`locked[k] == true` or `light[k] == 0`) pinned.
    pub fn apply_wet(&mut self, wet: &Wet, params: &WetParams, locked: &[bool]) {
        let n = self.len().min(wet.level.len());
        let fabric = self.fabric;
        for k in 0..n {
            if locked.get(k).copied().unwrap_or(false) || self.light[k] == 0. {
                continue;
            }
            let dry = self.dry_light[k];
            if dry > 0. {
                let mf = wet.mass_factor(k, &fabric);
                self.weigh(k, dry / mf);
            }
        }
        let [nu, nv] = self.sheet.size;
        let (wide, rows) = (self.wide, self.rows);
        // Scale weft bends (middle vertex at `(i, j + 1)`).
        let weft_bends = if self.weft.closed && self.weft.rows >= 3 {
            self.weft.rows
        } else {
            self.weft.rows.saturating_sub(2)
        };
        for j in 0..weft_bends {
            let mid_j = (j + 1) % nv;
            for i in 0..nu {
                let at = j * wide + i;
                if self.weft.base_bend[at] == 0. && self.weft.base_dry[at] == 0. {
                    continue;
                }
                let bf = wet.bend_factor(mid_j * wide + i, &fabric, params);
                self.weft.bend[at] = self.weft.base_bend[at] * bf;
                self.weft.dry[at] = self.weft.base_dry[at] * bf;
                self.weft.cap[at] = self.weft.base_cap[at] * bf;
            }
        }
        // Scale warp bends (middle vertex at `(i + 1, j)`).
        let warp_bends = if self.warp.closed && self.warp.rows >= 3 {
            self.warp.rows
        } else {
            self.warp.rows.saturating_sub(2)
        };
        for i in 0..warp_bends {
            let mid_i = (i + 1) % nu;
            for j in 0..nv {
                let at = i * rows + j;
                if self.warp.base_bend[at] == 0. && self.warp.base_dry[at] == 0. {
                    continue;
                }
                let bf = wet.bend_factor(j * wide + mid_i, &fabric, params);
                self.warp.bend[at] = self.warp.base_bend[at] * bf;
                self.warp.dry[at] = self.warp.base_dry[at] * bf;
                self.warp.cap[at] = self.warp.base_cap[at] * bf;
            }
        }
    }
    /// What holds points in this step in place of what held them before, reusing the
    /// caller's tie buffer to avoid heap allocation.
    pub(crate) fn tie_buf(&mut self, ties: &mut Vec<Tie>, h: f32) {
        std::mem::swap(&mut self.ties, ties);
        let old = &*ties;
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
            let firm = t.firm.min(Solver::default().stiff_cap / (light * h * h));
            self.warp.ties[turn].tie(turned(t.at), t, firm * *share, t.rub * *share);
            let rest = 1. - *share;
            self.weft.ties[turn].tie(t.at, t, firm * rest, t.rub * rest);
        }
        self.ties.iter().for_each(|t| self.count[t.at] = 0);
    }
    /// What holds points in this step in place of what held them before. Several may
    /// hold the same point, and each pulls as it does alone.
    pub fn tie(&mut self, mut ties: Vec<Tie>, h: f32) {
        self.tie_buf(&mut ties, h);
    }
    /// Rotates directional warm-start caches by `q` and clears velocities for a rigid
    /// cloth relocation, preserving scalar tensions and air-frame invariants.
    pub(crate) fn rotate_caches(&mut self, q: glam::Quat) {
        let turn = |t: &mut Trio| {
            for k in 0..t.len() {
                t.set(k, q * t.get(k));
            }
        };
        self.speed.fill(0.);
        self.go.fill(0.);
        self.gone.fill(0.);
        turn(&mut self.pushed);
        for t in [&mut self.warp, &mut self.weft] {
            turn(&mut t.pushed);
            turn(&mut t.before);
            turn(&mut t.moment);
            turn(&mut t.moment_before);
            turn(&mut t.bent);
            turn(&mut t.angle);
        }
        turn(&mut self.cells.pushed);
        turn(&mut self.cells.screw);
        turn(&mut self.cells.turned);
        if let Some(seam) = &mut self.cells.seam {
            for s in &mut seam.screw {
                *s = q * *s;
            }
            for s in &mut seam.turned {
                *s = q * *s;
            }
        }
    }
    /// Clears velocities and all warm-start caches after a rigid teleport or motion reset.
    pub fn reset_caches(&mut self) {
        self.speed.fill(0.);
        self.pushed.fill(0.);
        self.go.fill(0.);
        self.gone.fill(0.);
        for t in [&mut self.warp, &mut self.weft] {
            t.pushed.fill(0.);
            t.before.fill(0.);
            t.noise[0].fill(0.);
            t.noise[1].fill(0.);
            t.moment.fill(0.);
            t.moment_before.fill(0.);
            t.unlike[0].fill(0.);
            t.unlike[1].fill(0.);
            t.bent.fill(0.);
            t.pull.fill(0.);
            t.held.fill(0.);
        }
        self.cells.pushed.fill(0.);
        self.cells.fresh.fill(0.);
        self.cells.force.fill(0.);
        self.cells.screw.fill(0.);
        if let Some(seam) = &mut self.cells.seam {
            seam.force.fill(0.);
            seam.screw.fill(Vec3A::ZERO);
        }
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
                } else if self.sheet.wrap[0] {
                    let k = i * rows + j;
                    let d = if self.warp.stiff[k] > 0. {
                        to(at, j * wide)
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
                } else if self.cell_tear_mask(i, j) == 0 {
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
        if let Some(seam) = &mut self.cells.seam {
            for j in 0..nv - 1 {
                let row = j * wide;
                let c = [row + seam.nu - 1, row, row + wide, row + wide + seam.nu - 1];
                if seam.scale[j] > 0. {
                    let (p, q) = (to(c[0], c[2]), to(c[1], c[3]));
                    seam.across[0][j] = p;
                    seam.across[1][j] = q;
                    seam.twisted[j] = to(c[1], c[0]) + to(c[3], c[2]);
                    let n = p.cross(q);
                    c.iter().for_each(|&k| normal[k] += n);
                }
            }
        }
        for (at, n) in normal.iter().enumerate() {
            self.normal.set(at, n.normalize_or_zero());
        }
        self.sums = normal;
        if first {
            for t in [&mut self.warp, &mut self.weft] {
                let bends = if t.closed && t.rows >= 3 {
                    t.rows
                } else {
                    t.rows.saturating_sub(2)
                };
                for row_k in 0..bends {
                    let next_row = (row_k + 1) % t.rows;
                    for lane in 0..t.wide {
                        let k = row_k * t.wide + lane;
                        let nk = next_row * t.wide + lane;
                        let a = t.was.get(nk) * t.last[k] - t.was.get(k) * t.first[k];
                        t.angle.set(k, a);
                    }
                }
            }
            for k in 0..self.cells.scale.len() {
                let (p, q) = (self.cells.across[0].get(k), self.cells.across[1].get(k));
                let scale = self.cells.scale[k];
                self.cells.lean[k] =
                    (p.length_squared() - q.length_squared()) * scale - self.cells.rest[k];
            }
            self.cells.turned = self.cells.twisted.clone();
            if let Some(seam) = &mut self.cells.seam {
                for j in 0..seam.scale.len() {
                    let (p, q) = (seam.across[0][j], seam.across[1][j]);
                    seam.lean[j] =
                        (p.length_squared() - q.length_squared()) * seam.scale[j] - seam.rest[j];
                    seam.turned[j] = seam.twisted[j];
                }
            }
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
        let kept = Solver::default().shear_kept * h / (h + self.fabric.loss[0] as f32);
        scale(&mut self.cells.pushed, kept);
        scale(&mut self.cells.screw, kept);
        self.cells.force.iter_mut().for_each(|f| *f *= kept);
        if let Some(seam) = &mut self.cells.seam {
            seam.force.iter_mut().for_each(|f| *f *= kept);
            seam.screw.iter_mut().for_each(|s| *s *= kept);
        }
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
    /// Ends a tick. Returns `(over_now, over_coarse)`: excess link strain at step `h`
    /// and at the next coarser step `2 * h`.
    #[inline(always)]
    pub fn end<W: Wide>(&mut self, h: f32) -> (f32, f32) {
        let spare = std::mem::take(&mut self.warp.apart);
        let go = Self::to_warp::<W>(&self.go, spare, self.rows, self.wide);
        self.warp.hold::<W>(&go);
        let (wn, wc) = self.warp.over::<W>(&go, h);
        let (fn_, fc) = self.weft.over::<W>(&self.go, h);
        let over = (most(wn.max(fn_)), most(wc.max(fc)));
        self.warp.apart = go;
        self.weft.hold::<W>(&self.go);
        over
    }
    /// Steps get longer by this factor from now on.
    pub fn stretch_time(&mut self, by: f32) {
        for t in [&mut self.warp, &mut self.weft] {
            scale(&mut t.pushed, by * by);
            scale(&mut t.before, by * by);
            if by == 0. {
                t.bent.fill(0.);
                t.moment.fill(0.);
                t.moment_before.fill(0.);
                t.pull.fill(0.);
            }
        }
        scale(&mut self.cells.pushed, by * by);
        if by == 0. {
            self.cells.force.fill(0.);
            self.cells.screw.fill(0.);
            if let Some(seam) = &mut self.cells.seam {
                seam.force.fill(0.);
                seam.screw.fill(Vec3A::ZERO);
            }
        }
    }
    /// Strain of every link that is there.
    pub fn strain<'a>(&'a self, x: &'a [DVec3]) -> impl Iterator<Item = f64> + 'a {
        let (rows, wide, nu) = (self.rows, self.wide, self.sheet.size[0]);
        let warp = (0..self.warp.rest.len()).filter(|&k| self.warp.stiff[k] > 0.);
        let warp = warp.map(move |k| {
            let (i, j) = (k / rows, k % rows);
            let a = j * wide + i;
            let b = j * wide + (i + 1) % nu;
            (a, b, self.warp.rest[k])
        });
        let weft = (0..self.weft.rest.len()).filter(|&k| self.weft.stiff[k] > 0.);
        let weft = weft.map(move |k| (k, k + wide, self.weft.rest[k]));
        warp.chain(weft)
            .map(|(a, b, rest)| x[a].distance(x[b]) / rest as f64 - 1.)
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

    /// A closed cylinder under uniform radial stretch contracts symmetrically around all
    /// 360°, with the closing seam indistinguishable from every interior warp link.
    #[test]
    fn a_wrapped_tube_is_symmetric_across_its_seam() {
        let f = Fabric::shell();
        let (around, along, cell) = (16, 4, 0.05);
        let mut w = Weave::new(Sheet::tube(around, along, cell, &f), f);
        // Stretch the ring uniformly by +5% radially.
        let r = 1.05 * (around as f64 * cell)
            / (2. * around as f64 * (std::f64::consts::PI / around as f64).sin());
        let mut x = vec![DVec3::ZERO; w.len()];
        for j in 0..along {
            for i in 0..around {
                let a = std::f64::consts::TAU * i as f64 / around as f64;
                x[w.at(i, j)] = DVec3::new(r * a.cos(), j as f64 * cell, r * a.sin());
            }
        }
        let h = 1. / 240.;
        for step in 0..4 {
            w.begin(&x, step == 0);
            w.go.fill(0.);
            w.relax::<Plain>(h, step % 2 == 1);
            for (k, p) in x.iter_mut().enumerate() {
                *p += w.go.get(k).as_dvec3();
            }
            let lengths: Vec<f64> = (0..around)
                .map(|i| x[w.at(i, 1)].distance(x[w.at((i + 1) % around, 1)]))
                .collect();
            let min_l = lengths.iter().copied().fold(f64::INFINITY, f64::min);
            let max_l = lengths.iter().copied().fold(0., f64::max);
            assert!(
                max_l - min_l < 1e-4,
                "step {step}: tube seam broke symmetry: min={min_l:.6}, max={max_l:.6}, seam={:.6}",
                lengths[around - 1],
            );
        }
        // After 1/60 s (4 substeps), the stretched ring has contracted back toward rest length.
        let seam = x[w.at(around - 1, 1)].distance(x[w.at(0, 1)]);
        assert!(
            (seam / cell - 1.).abs() < 0.02,
            "seam did not contract: {seam:.5} vs {cell}",
        );
    }
}
