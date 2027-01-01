//! Cloth against itself. No step ends with an edge through a triangle.
//!
//! Three sieves, each finer than the last. Cells whose boxes are apart by more than
//! their points may go are not looked at. Cells that are listed keep a distance
//! that they have at least, and each step takes off how much the two moved against
//! each other. Only where that runs out are their points, edges and triangles
//! measured, and a plane is put between each pair that is near.
//!
//! Why nothing crosses: if the points of a pair are on their own sides of a plane
//! when a step begins and when it ends, then on straight ways they were so all the
//! time, however fast both moved together. A pair that gets no plane is too far
//! apart for what the two moved against each other.
use crate::cloth::sheet::Sheet;
use crate::cloth::touch::{NONE as NOBODY, Touch, shares};
use crate::cloth::wide::{Job, N, Plain, Trio, Way, Wide, each, with};
use glam::{DVec3, Vec3A};

/// What there is between a point of the grid and the next ones: the point itself,
/// both edges that start there, one across, and two triangles.
#[derive(Clone, Copy, Debug)]
struct Cell {
    /// Corners in order around it. Where one is missing, another one twice.
    at: [u32; 4],
    /// The edge across goes from the second to the fourth corner.
    other: bool,
    /// Which of point, first and second triangle, edges along warp, along weft and
    /// across are there.
    has: u8,
}
impl Cell {
    fn side(&self, k: usize) -> [u32; 3] {
        let [a, b, c, d] = self.at;
        match (k, self.other) {
            (0, false) => [a, b, c],
            (0, true) => [a, b, d],
            (_, false) => [a, c, d],
            (_, true) => [b, c, d],
        }
    }
    fn edge(&self, k: usize) -> [u32; 2] {
        let [a, b, c, d] = self.at;
        match (k, self.other) {
            (0, _) => [a, b],
            (1, _) => [a, d],
            (_, false) => [a, c],
            (_, true) => [b, d],
        }
    }
}
/// Which pairs in two cells are there and share no point.
fn valid(p: &Cell, q: &Cell) -> u16 {
    let mut valid = 0;
    for slot in 0..SLOTS {
        let [w, x, y, z] = near_points(p, q, slot);
        let share = if slot < 4 {
            w == x || w == y || w == z
        } else {
            w == y || w == z || x == y || x == z
        };
        valid |= (!share as u16) << slot;
    }
    valid & first(p) & second(q)
}
/// Which pairs a cell can be the first of, and the second.
fn first(c: &Cell) -> u16 {
    let has = |k: usize| (c.has >> k & 1) as u16;
    (has(0) * 0b11)
        | (has(1) * 0b100)
        | (has(2) * 0b1000)
        | (0..3)
            .map(|e| (has(3 + e) * 0b111) << (4 + 3 * e))
            .sum::<u16>()
}
fn second(c: &Cell) -> u16 {
    let has = |k: usize| (c.has >> k & 1) as u16;
    (has(0) * 0b1100)
        | has(1)
        | (has(2) * 0b10)
        | (0..3)
            .map(|e| (has(3 + e) * 0b1001001) << (4 + e))
            .sum::<u16>()
}
/// Pairs within two cells: 4 of a point and a triangle, 9 of two edges.
const SLOTS: usize = 13;
/// Far away in the lanes that have a bit.
static FAR: [[f32; N]; 256] = {
    let mut far = [[0.; N]; 256];
    let mut k = 0;
    while k < 256 * N {
        if (k / N) >> (k % N) & 1 != 0 {
            far[k / N][k % N] = 1e9;
        }
        k += 1;
    }
    far
};

/// What a pair pushed in the last step, N: along its plane's normal, and friction.
#[derive(Clone, Copy, Debug, Default)]
struct Load(f32, Vec3A);
/// Loads by pair.
#[derive(Clone, Debug, Default)]
struct Loads {
    slots: Vec<(u64, Load)>,
}
impl Loads {
    fn place(&self, key: u64) -> usize {
        (key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as usize & (self.slots.len() - 1)
    }
    fn set(&mut self, all: impl ExactSizeIterator<Item = (u64, Load)>) {
        let size = if all.len() == 0 {
            0
        } else {
            (all.len() * 3).next_power_of_two()
        };
        self.slots.clear();
        self.slots.resize(size, (u64::MAX, Load::default()));
        for (key, load) in all {
            let mut k = self.place(key);
            while self.slots[k].0 != u64::MAX {
                k = (k + 1) & (size - 1);
            }
            self.slots[k] = (key, load);
        }
    }
    fn get(&self, key: u64) -> Load {
        if self.slots.is_empty() {
            return Load::default();
        }
        let mut k = self.place(key);
        while self.slots[k].0 != u64::MAX {
            if self.slots[k].0 == key {
                return self.slots[k].1;
            }
            k = (k + 1) & (self.slots.len() - 1);
        }
        Load::default()
    }
}

/// Pairs that are near in this step, either of a point and a triangle or of two
/// edges. All is from when the step began.
#[derive(Clone, Debug, Default)]
struct Pairs {
    /// Points of a pair: the first one or two are on the side of the normal.
    at: [Vec<u32>; 4],
    key: Vec<u64>,
    normal: Trio,
    /// Shares of the points in the nearest places, negative for the other side.
    by: [Vec<f32>; 4],
    gap: Vec<f32>,
    /// Without those that only fill up the last eight.
    count: usize,
}
impl Pairs {
    fn cut(&mut self, to: usize) {
        let Self {
            at,
            key,
            normal,
            by,
            gap,
            count,
        } = self;
        *count = to;
        at.iter_mut().for_each(|a| a.truncate(to));
        key.truncate(to);
        [&mut normal.x, &mut normal.y, &mut normal.z, gap]
            .into_iter()
            .chain(by)
            .for_each(|v| v.truncate(to));
    }
    /// Those of eight that have a bit in `hit`. `off` holds the normal and the gap.
    fn take(
        &mut self,
        near: &Near,
        slot: usize,
        mut hit: u32,
        ids: &[[u32; N]; 2],
        off: &[[f32; N]; 4],
        by: &[[f32; N]; 4],
    ) {
        while hit != 0 {
            let i = hit.trailing_zeros() as usize;
            hit &= hit - 1;
            let (a, b) = (ids[0][i], ids[1][i]);
            let at = near_points(&near.cells[a as usize], &near.cells[b as usize], slot);
            for k in 0..4 {
                self.at[k].push(at[k]);
                self.by[k].push(by[k][i]);
            }
            self.normal.x.push(off[0][i]);
            self.normal.y.push(off[1][i]);
            self.normal.z.push(off[2][i]);
            self.gap.push(off[3][i]);
            self.key
                .push(((a as u64) << 32 | b as u64) << 4 | slot as u64);
        }
    }
    fn fill(&mut self) {
        self.count = self.key.len();
        let to = self.count.div_ceil(N) * N;
        self.at.iter_mut().for_each(|a| a.resize(to, 0));
        self.key.resize(to, u64::MAX);
        self.normal.x.resize(to, 0.);
        self.normal.y.resize(to, 0.);
        self.normal.z.resize(to, 0.);
        self.by.iter_mut().for_each(|b| b.resize(to, 0.));
        // So far apart that nobody asks.
        self.gap.resize(to, 1e9);
    }
}

#[derive(Clone, Debug)]
pub struct Near {
    wide: usize,
    /// Number of columns if wrapped along warp, or 0 for open sheets.
    wrap_u: usize,
    cells: Vec<Cell>,
    /// Corners of the cells once more, by corner.
    corners: [Vec<u32>; 4],
    /// Mean distance of two points.
    pub cell: f32,
    pub thick: f32,
    pub grip: f32,
    /// Below 0 where the edge across a cell goes from its second corner.
    other: Vec<f32>,
    /// Where points are when a step begins and when it ends.
    was: Vec<[f32; 4]>,
    will: Vec<[f32; 4]>,
    /// Two cells each, the least distance they have, what will be left of it when
    /// the step ends, and which pairs in them count.
    two: [Vec<u32>; 2],
    clear: Vec<f32>,
    left: Vec<f32>,
    valid: Vec<u16>,
    /// Up to which distance all pairs were given a plane in this step.
    seen: Vec<f32>,
    pairs: [Pairs; 2],
    loads: Loads,
    /// Where points were at the last search, how far each may go from there, and
    /// how far all of them went.
    from: Trio,
    room: Vec<f32>,
    shift: Vec3A,
    /// Which pairs a cell can be the first and the second of, and which there are
    /// with each cell up to two further along and down.
    has: Vec<(u16, u16)>,
    local: Vec<u16>,
    /// Cells around which the cloth is folded, at the last search and now.
    folded: Vec<bool>,
    facing: Trio,
    /// 1 where a cell has all four corners. Others count as folded.
    whole: Vec<f32>,
    /// How large `facing` is where a cell is flat, squared.
    size: Vec<f32>,
    ragged: Vec<bool>,
    /// How a cell moves in this step, and how much more any of its corners.
    moves: Vec<[f32; 4]>,
    boxes: [Vec<f32>; 6],
    /// How many points there are.
    count: f32,
    list: Vec<(u32, f32)>,
    active: Vec<(u8, u32)>,
    /// Room for the pairs that the gate finds and for loads that are kept.
    wrongs: Vec<(u8, u32)>,
    loaded: Vec<(u64, Load)>,
    /// Reusable broad-phase cell-box scratch buffer (zero per-search allocation).
    all: Vec<((Vec3A, Vec3A), u32)>,
    pub tally: Tally,
    /// Whether layers feel each other. Straps and cloth far away can do without, and
    /// then may go through themselves. Set it between ticks, and back only while the
    /// cloth crosses itself nowhere: the gate keeps it as it finds it.
    pub enabled: bool,
    /// After how many turns it no longer looks for how far stopped points may go.
    pub turns: usize,
}
/// What it had to do, for tests and timings.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    pub searches: usize,
    /// Pairs of cells that are listed, that were measured, pairs with a plane, and
    /// those that touched.
    pub listed: usize,
    pub measured: usize,
    pub planes: usize,
    pub touching: usize,
    /// Pairs that the gate moved apart, and points it had to stop.
    pub gated: usize,
    pub stopped: usize,
    /// How often it ran out of turns, and moved these as one.
    pub spent: usize,
}

#[inline(always)]
fn pick<W: Wide>(from: &[f32], at: &[u32]) -> W {
    let at: &[u32; N] = at[..N].try_into().expect("one for each lane");
    W::of(each!(8, i => from[at[i] as usize]))
}
#[inline(always)]
fn way<W: Wide>(from: &Trio, at: &[u32]) -> Way<W> {
    Way(pick(&from.x, at), pick(&from.y, at), pick(&from.z, at))
}
#[inline(always)]
fn clamp<W: Wide>(x: W) -> W {
    x.max(W::all(0.)).min(W::all(1.))
}

/// An edge: where it begins, its way, and 1 over its length twice.
#[derive(Clone, Copy)]
struct Edge<W>(Way<W>, Way<W>, W);
#[inline(always)]
fn edge<W: Wide>(a: Way<W>, b: Way<W>) -> Edge<W> {
    let d = b - a;
    Edge(a, d, W::all(1.) / d.dot(d).max(W::all(1e-20)))
}
/// Shares of the corners of a triangle in its place nearest to `p`, and the way
/// from there to `p`. The edges go from a to b, from a to c and from b to c.
#[inline(always)]
fn point_side<W: Wide>(p: Way<W>, [ab, ac, bc]: [Edge<W>; 3]) -> ([W; 3], Way<W>) {
    let (zero, one) = (W::all(0.), W::all(1.));
    let (ap, bp) = (p - ab.0, p - bc.0);
    let (x, y) = (ab.1.dot(ap), ac.1.dot(ap));
    // The nearest place on each edge.
    let t = [clamp(x * ab.2), clamp(y * ac.2), clamp(bc.1.dot(bp) * bc.2)];
    let off = [ap - ab.1 * t[0], ap - ac.1 * t[1], bp - bc.1 * t[2]];
    let far = each!(3, k => off[k].dot(off[k]));
    // First, second and third share where the second or the third edge is nearer.
    let (least, n) = (far[0], far[1]);
    let out = [
        n.below(least, one - t[1], one - t[0]),
        n.below(least, zero, t[0]),
        n.below(least, t[1], zero),
    ];
    let way = off[1].below(n, least, off[0]);
    let (least, n) = (least.min(n), far[2]);
    let out = [
        n.below(least, zero, out[0]),
        n.below(least, one - t[2], out[1]),
        n.below(least, t[2], out[2]),
    ];
    let way = off[2].below(n, least, way);
    // Or inside of all edges.
    let (aa, cc, ac_ab) = (ab.1.dot(ab.1), ac.1.dot(ac.1), ab.1.dot(ac.1));
    let (vb, vc) = (cc * x - ac_ab * y, aa * y - ac_ab * x);
    let sum = (aa * cc - ac_ab * ac_ab).max(W::all(1e-20));
    let va = sum - vb - vc;
    let inside = va.min(vb).min(vc);
    let over = one / sum;
    let (v, w) = (vb * over, vc * over);
    let on = ap - ab.1 * v - ac.1 * w;
    let inner = [one - v - w, v, w];
    let out = each!(3, k => zero.below(inside, inner[k], out[k]));
    (out, on.below(zero, inside, way))
}
/// Where along two edges they are nearest, and the way from the second to the
/// first there.
#[inline(always)]
fn edge_edge<W: Wide>(a: Edge<W>, c: Edge<W>) -> (W, W, Way<W>) {
    let r = a.0 - c.0;
    let (uv, ur, vr) = (a.1.dot(c.1), a.1.dot(r), c.1.dot(r));
    let (over, one) = (a.2 * c.2, W::all(1.));
    // Shares of 1, whatever the lengths.
    let den = (one - uv * uv * over).max(W::all(1e-6));
    let s = clamp((uv * vr * over - ur * a.2) / den);
    let t = clamp((uv * s + vr) * c.2);
    let s = clamp((uv * t - ur) * a.2);
    (s, t, r + a.1 * s - c.1 * t)
}
/// The way from the second of two edges to the first where they are nearest, for one
/// pair: `r` from where the second begins to where the first does, `u` and `v` along them.
fn between(r: Vec3A, u: Vec3A, v: Vec3A) -> Vec3A {
    let (uu, vv) = (u.dot(u).max(1e-20), v.dot(v).max(1e-20));
    let (uv, ur, vr) = (u.dot(v), u.dot(r), v.dot(r));
    // Shares of 1, whatever the lengths.
    let den = (1. - uv * uv / (uu * vv)).max(1e-6);
    let s = ((uv * vr / (uu * vv) - ur / uu) / den).clamp(0., 1.);
    let t = ((uv * s + vr) / vv).clamp(0., 1.);
    let s = ((uv * t - ur) / uu).clamp(0., 1.);
    r + u * s - v * t
}
/// Shares of the four points of a pair, below 0 for the second, and the way
/// between them.
#[inline(always)]
fn on_side<W: Wide>(p: Way<W>, side: [Edge<W>; 3]) -> ([W; 4], Way<W>) {
    let (by, off) = point_side(p, side);
    ([W::all(1.), -by[0], -by[1], -by[2]], off)
}
#[inline(always)]
fn on_edge<W: Wide>(a: Edge<W>, b: Edge<W>) -> ([W; 4], Way<W>) {
    let ((s, t, off), one) = (edge_edge(a, b), W::all(1.));
    ([one - s, s, t - one, -t], off)
}
/// Lanes in which `a < b`, as bits.
#[inline(always)]
fn bits<W: Wide>(a: W, b: W) -> u32 {
    a.below(b, W::all(-1.), W::all(1.)).signs()
}

#[inline(always)]
fn four<W: Wide>(from: &[[f32; 4]], at: &[u32]) -> Way<W> {
    let [x, y, z, _] = W::four(from, at[..N].try_into().expect("one for each lane"));
    Way(x, y, z)
}
fn quad(v: Vec3A) -> [f32; 4] {
    [v.x, v.y, v.z, 0.]
}

/// How cells move in this step.
struct Moves<'a>(&'a mut Near);
impl Job for Moves<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let near = self.0;
        for k in (0..near.cells.len()).step_by(N) {
            let c = &near.corners;
            let off =
                each!(4, i => four::<W>(&near.will, &c[i][k..]) - four(&near.was, &c[i][k..]));
            let mean = (off[0] + off[1] + off[2] + off[3]) * W::all(0.25);
            let mut more = W::all(0.);
            for o in off {
                let d = o - mean;
                more = more.max(d.dot(d));
            }
            let all = [
                mean.0.array(),
                mean.1.array(),
                mean.2.array(),
                more.root().array(),
            ];
            for i in 0..N {
                near.moves[k + i] = [all[0][i], all[1][i], all[2][i], all[3][i]];
            }
        }
    }
}

/// Takes from the distance of all listed cells what they move against each other.
/// Gives those for which it does not last, down to `least`.
struct Run<'a>(&'a mut Near, f32, &'a mut Vec<(u32, f32)>);
impl Job for Run<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self(near, least, out) = self;
        out.clear();
        let (least, tiny) = (W::all(least), W::all(1e-6));
        for k in (0..near.clear.len()).step_by(N) {
            let a = W::four(
                &near.moves,
                near.two[0][k..k + N].try_into().expect("one for each lane"),
            );
            let b = W::four(
                &near.moves,
                near.two[1][k..k + N].try_into().expect("one for each lane"),
            );
            let off = Way(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
            let moved = off.dot(off).root() + a[3] + b[3] + tiny;
            let clear = W::read(&near.clear, k);
            (clear - moved).write(&mut near.left, k);
            // What is nearer than it was looked for has a plane in this step.
            let seen = W::read(&near.seen, k);
            let mut short = bits(clear.max(seen) - moved, least);
            if short != 0 {
                let moved = moved.array();
                while short != 0 {
                    let i = short.trailing_zeros() as usize;
                    short &= short - 1;
                    out.push(((k + i) as u32, moved[i]));
                }
            }
        }
    }
}

/// The point, the edges of both triangles and the three edges of a cell each, and
/// the way it faces.
struct Parts<W>(Way<W>, [[Edge<W>; 3]; 2], [Edge<W>; 3], Way<W>);
#[inline(always)]
fn parts<W: Wide>(near: &Near, ids: &[u32; N]) -> Parts<W> {
    let [a, b, c, d] =
        each!(4, c => four::<W>(&near.was, &each!(8, i => near.corners[c][ids[i] as usize])));
    let (other, zero) = (pick::<W>(&near.other, ids), W::all(0.));
    let (first, second) = (d.below(other, zero, c), b.below(other, zero, a));
    let (ab, ad) = (edge(a, b), edge(a, d));
    let sides = [
        [ab, edge(a, first), edge(b, first)],
        [edge(second, c), edge(second, d), edge(c, d)],
    ];
    Parts(
        a,
        sides,
        [ab, ad, edge(second, first)],
        (c - a).cross(d - b),
    )
}

/// Below 0 where a way `off` leaves a cell that faces `face` straight.
#[inline(always)]
fn upright<W: Wide>(off: Way<W>, square: W, face: Way<W>) -> W {
    let on = off.dot(face);
    square * face.dot(face) * W::all(0.95) - on * on
}

/// Measures pairs in cells, and gives planes to all that could cross, if they had
/// none. With `press` also to those that may come nearer than the thickness, but
/// only once to each place: where layers lie flat on each other, points that press
/// on sides hold them apart and edges have nothing to add.
struct Measure<'a>(&'a mut Near, &'a [(u32, f32)], bool);
impl Job for Measure<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self(near, list, press) = self;
        let floor = near.thick * FLOOR;
        let more = W::all(near.thick - floor);
        let mut pairs = std::mem::take(&mut near.pairs);
        for p in &mut pairs {
            p.cut(p.count);
        }
        for eight in list.chunks(N) {
            let mut ids = [[0; N]; 2];
            let mut valid = [0; N];
            let (mut lo, mut hi) = ([0.; N], [0.; N]);
            for (i, &(k, moved)) in eight.iter().enumerate() {
                let k = k as usize;
                (ids[0][i], ids[1][i]) = (near.two[0][k], near.two[1][k]);
                (valid[i], lo[i], hi[i]) = (near.valid[k], near.seen[k], floor + moved);
            }
            let (p, q) = (parts::<W>(near, &ids[0]), parts::<W>(near, &ids[1]));
            let (from, to) = (W::of(lo), W::of(hi));
            let touch = (to + more) * (to + more);
            let mut rest = W::all(1e9);
            for slot in 0..SLOTS {
                let mut there = 0;
                for (i, v) in valid.iter().enumerate() {
                    there |= (v >> slot & 1) << i;
                }
                if there == 0 {
                    continue;
                }
                let (by, off) = if slot < 4 {
                    let (one, side) = if slot < 2 {
                        (p.0, q.1[slot])
                    } else {
                        (q.0, p.1[slot - 2])
                    };
                    on_side(one, side)
                } else {
                    on_edge(p.2[(slot - 4) / 3], q.2[(slot - 4) % 3])
                };
                let square = off.dot(off).max(W::of(FAR[!there as usize & 255]));
                rest = rest.min(square);
                let mut hit = bits(square, to * to) & !bits(square, from * from);
                if press {
                    let mut touch = bits(square, touch) & !hit;
                    if touch != 0 {
                        touch &= if slot < 4 {
                            let side = if slot < 2 { q.3 } else { p.3 };
                            let out = by[1].max(by[2]).max(by[3]);
                            !(bits(W::all(-1e-4), out) & upright(off, square, side).signs())
                        } else {
                            !(upright(off, square, p.3).signs() & upright(off, square, q.3).signs())
                        };
                    }
                    hit |= touch;
                }
                if hit != 0 {
                    let len = square.root();
                    let n = off * (W::all(1.) / len.max(W::all(1e-9)));
                    let n = [n.0.array(), n.1.array(), n.2.array(), len.array()];
                    let by = [by[0].array(), by[1].array(), by[2].array(), by[3].array()];
                    pairs[(slot >= 4) as usize].take(near, slot, hit, &ids, &n, &by);
                }
            }
            let rest = rest.root().array();
            for (i, &(k, moved)) in eight.iter().enumerate() {
                let k = k as usize;
                (near.clear[k], near.seen[k], near.left[k]) = (rest[i], hi[i], rest[i] - moved);
            }
        }
        pairs.iter_mut().for_each(Pairs::fill);
        near.pairs = pairs;
    }
}
/// The points of a pair by its number within two cells.
fn near_points(a: &Cell, b: &Cell, slot: usize) -> [u32; 4] {
    if slot < 4 {
        let (p, t) = if slot < 2 { (a, b) } else { (b, a) };
        let [x, y, z] = t.side(slot % 2);
        [p.at[0], x, y, z]
    } else {
        let ([p, q], [r, s]) = (a.edge((slot - 4) / 3), b.edge((slot - 4) % 3));
        [p, q, r, s]
    }
}

/// Pairs that are nearer than they may be where the points are now.
struct Touching<'a>(&'a mut Near);
impl Job for Touching<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let near = self.0;
        near.active.clear();
        let thick = W::all(near.thick);
        for (kind, p) in near.pairs.iter().enumerate() {
            for k in (0..p.gap.len()).step_by(N) {
                let n = Way::<W>::read(&p.normal, k);
                let mut gap = W::all(0.);
                for i in 0..4 {
                    gap += n.dot(four(&near.will, &p.at[i][k..])) * W::read(&p.by[i], k);
                }
                let mut hit = bits(gap, thick);
                for (i, key) in p.key[k..k + N].iter().enumerate() {
                    if *key == u64::MAX {
                        hit &= !(1 << i);
                    } else if hit >> i & 1 == 0 && near.loads.get(*key).0 > 0. {
                        hit |= 1 << i;
                    }
                }
                while hit != 0 {
                    let i = hit.trailing_zeros();
                    hit &= hit - 1;
                    near.active.push((kind as u8, k as u32 + i));
                }
            }
        }
    }
}

/// Pairs that end on the wrong side of their planes.
struct Wrong<'a>(&'a Near, &'a mut Vec<(u8, u32)>);
impl Job for Wrong<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self(near, out) = self;
        out.clear();
        let floor = near.thick * FLOOR;
        for (kind, p) in near.pairs.iter().enumerate() {
            for k in (0..p.gap.len()).step_by(N) {
                let n = Way::<W>::read(&p.normal, k);
                let on = each!(4, i => n.dot(four(&near.will, &p.at[i][k..])));
                let apart = if kind == 0 {
                    on[0] - on[1].max(on[2]).max(on[3])
                } else {
                    on[0].min(on[1]) - on[2].max(on[3])
                };
                let least = unsure(least(W::read(&p.gap, k), floor));
                let mut wrong = bits(apart, least);
                while wrong != 0 {
                    let i = wrong.trailing_zeros();
                    wrong &= wrong - 1;
                    if p.key[k + i as usize] != u64::MAX {
                        out.push((kind as u8, k as u32 + i));
                    }
                }
            }
        }
    }
}
/// Part of the thickness of the cloth that always stays between two layers.
const FLOOR: f32 = 0.1;
/// How near a pair may come in a step that begins with this gap. Those that are
/// nearer than the floor already may do so slowly, but not until f32 can no longer
/// tell their sides apart.
#[inline(always)]
fn least<W: Wide>(gap: W, floor: f32) -> W {
    W::all(floor).min((gap * W::all(0.5)).max(gap.min(W::all(0.1 * floor))))
}

/// How near a pair has to seem before it counts as nearer than `least`, for what f32
/// may be wrong by. Never 0 or less, or layers that lie closer than that would pass
/// through each other unseen.
#[inline(always)]
fn unsure<W: Wide>(least: W) -> W {
    (least - W::all(5e-7)).max(least * W::all(0.5))
}

/// Whether each point is still as near to where it was at the last search as the
/// search counted on, and no part of the cloth folded that was flat.
struct Fresh<'a>(&'a mut Near, &'a Trio, Vec3A);
impl Job for Fresh<'_> {
    type Out = bool;
    #[inline(always)]
    fn run<W: Wide>(self) -> bool {
        let Self(near, place, shift) = self;
        let shift = Way(W::all(shift.x), W::all(shift.y), W::all(shift.z));
        for k in (0..near.room.len()).step_by(N) {
            let off = Way::<W>::read(place, k) - Way::read(&near.from, k) - shift;
            let room = W::read(&near.room, k);
            if bits(room * room, off.dot(off)) != 0 {
                return false;
            }
        }
        near.face::<W>(place);
        let mut fresh = true;
        let round = near.around();
        near.folds::<W>(0.75, |k, near| {
            fresh &= round.iter().all(|o| near.folded[k + o])
        });
        fresh
    }
}

impl Near {
    pub fn new(sheet: &Sheet, wide: usize, rows: usize, thick: f32, grip: f32) -> Self {
        let nu = sheet.size[0];
        let to = |k: usize| (k / nu * wide + k % nu) as u32;
        let n = wide * rows;
        let mut cells: Vec<_> = (0..n)
            .map(|k| Cell {
                at: [k as u32; 4],
                other: false,
                has: 0,
            })
            .collect();
        for (k, m) in sheet.mass.iter().enumerate() {
            cells[to(k) as usize].has |= (*m > 0.) as u8;
        }
        let mut area = 0.;
        let [cu, cv] = sheet.cell_count();
        let mut cell_size = vec![0.; n + N];
        for j in 0..cv {
            for i in 0..cu {
                let (rises, halves) = sheet.halves(i, j);
                let ids = sheet.corners(i, j);
                let local = [
                    (i as isize, j as isize),
                    (i as isize + 1, j as isize),
                    (i as isize + 1, j as isize + 1),
                    (i as isize, j as isize + 1),
                ];
                let pts = local.map(|(a, b)| sheet.flat_at(a, b));
                let ci = j * wide + i;
                for (half_idx, half) in halves.into_iter().enumerate() {
                    let Some(t) = half else { continue };
                    let slots: [usize; 3] = match (rises, half_idx) {
                        (true, 0) => [0, 1, 2],
                        (true, _) => [0, 2, 3],
                        (false, 0) => [0, 1, 3],
                        (false, _) => [1, 2, 3],
                    };
                    let [pa, pb, pc] =
                        slots.map(|s| pts[s].expect("a triangle has all of its corners"));
                    area += 0.5 * (pb - pa).perp_dot(pc - pa).abs();
                    let cell = &mut cells[ci];
                    for (k, c) in t.iter().zip(slots) {
                        cell.at[c] = to(*k);
                    }
                    let lacks = 6 - slots.iter().sum::<usize>();
                    cell.other = lacks % 2 == 0;
                    cell.has |= if lacks > 1 { 2 } else { 4 } | 32;
                    for (p, q) in [(0, 1), (1, 2), (2, 0)] {
                        let (sa, sb) = (slots[p].min(slots[q]), slots[p].max(slots[q]));
                        let (ka, kb) = (to(t[p]), to(t[q]));
                        let (ka, kb) = if slots[p] < slots[q] {
                            (ka, kb)
                        } else {
                            (kb, ka)
                        };
                        match (sa, sb) {
                            (0, 1) => {
                                cells[ci].has |= 8;
                                cells[ci].at[1] = kb;
                            }
                            (0, 3) => {
                                cells[ci].has |= 16;
                                cells[ci].at[3] = kb;
                            }
                            (1, 2) => {
                                let ni = if sheet.wrap[0] { (i + 1) % nu } else { i + 1 };
                                let next = j * wide + ni;
                                cells[next].has |= 16;
                                cells[next].at[0] = ka;
                                cells[next].at[3] = kb;
                            }
                            (2, 3) => {
                                let nj = if sheet.wrap[1] {
                                    (j + 1) % sheet.size[1]
                                } else {
                                    j + 1
                                };
                                let next = nj * wide + i;
                                cells[next].has |= 8;
                                cells[next].at[0] = kb;
                                cells[next].at[1] = ka;
                            }
                            _ => {}
                        }
                    }
                }
                if ids.iter().all(Option::is_some) {
                    let [a, b, c, d] = pts.map(|p| p.expect("a whole cell has all of its corners"));
                    cell_size[ci] = (c - a).perp_dot(d - b).powi(2) as f32;
                }
            }
        }
        // A corner that is missing stands where another one does.
        for c in &mut cells {
            let own = c.at[0];
            if c.has & 1 == 0
                && let Some(k) = c.at.iter().find(|k| **k != own)
            {
                c.at[0] = *k;
            }
        }
        let count = |c: &Cell| (c.has >> 1 & 1) + (c.has >> 2 & 1);
        let mut local = vec![0; n * 15];
        for (k, l) in local.iter_mut().enumerate() {
            let (a, down, over) = (k / 15, k % 15 / 5, k % 5);
            let b = a + down * wide + over;
            if a % wide + over >= 2 && a % wide + over < wide + 2 && b < n + 2 && b >= a + 2 {
                *l = if b - 2 == a {
                    0
                } else {
                    valid(&cells[a], &cells[b - 2])
                };
            }
        }
        let mut whole: Vec<f32> = cells
            .iter()
            .map(|c| if count(c) == 2 { 1. } else { 0. })
            .collect();
        whole.resize(n + N, 0.);
        let size = cell_size;
        let cell_len = if sheet.count() > 0 && area > 0. {
            (area / sheet.count() as f64).sqrt() as f32
        } else {
            1.
        };
        let wrap_u = if sheet.wrap[0] { nu } else { 0 };
        Self {
            wide,
            wrap_u,
            cell: cell_len,
            thick,
            grip,
            two: Default::default(),
            clear: vec![],
            valid: vec![],
            seen: vec![],
            pairs: Default::default(),
            loads: Loads::default(),
            // Far away, so that the first step searches.
            from: Trio {
                x: vec![1e9; n],
                ..Trio::new(n)
            },
            room: vec![0.; n],
            shift: Vec3A::ZERO,
            folded: vec![false; n],
            has: cells.iter().map(|c| (first(c), second(c))).collect(),
            local,
            facing: Trio::new(n + 2 * wide + N),
            whole,
            size,
            ragged: cells.iter().map(|c| c.has != 0 && count(c) < 2).collect(),
            moves: vec![[0.; 4]; n],
            was: vec![[0.; 4]; n + N],
            will: vec![[0.; 4]; n + N],
            left: vec![],
            other: cells
                .iter()
                .map(|c| if c.other { -1. } else { 1. })
                .collect(),
            corners: std::array::from_fn(|k| cells.iter().map(|c| c.at[k]).collect()),
            cells,
            boxes: Default::default(),
            count: sheet.count() as f32,
            list: vec![],
            active: vec![],
            wrongs: vec![],
            loaded: vec![],
            all: vec![],
            enabled: true,
            tally: Tally::default(),
            turns: TURNS,
        }
    }
    /// The way each cell faces, not of length 1.
    #[inline(always)]
    fn face<W: Wide>(&mut self, place: &Trio) {
        let wide = self.wide;
        for k in (0..self.room.len() - wide).step_by(N) {
            // The last of a row reads the first of the next. It has no cell.
            let at = [k, k + 1, k + wide + 1, k + wide];
            let [a, b, c, d] = each!(4, c => Way::<W>::read(place, at[c]));
            ((c - a).cross(d - b) * W::read(&self.whole, k)).write(&mut self.facing, k);
        }
    }
    /// From a cell that faces another way than one of the neighbours after it to
    /// all that may be that one.
    fn around(&self) -> [usize; 5] {
        [0, 1, self.wide - 1, self.wide, self.wide + 1]
    }
    /// Cells that face another way than a neighbour or are crushed. `least` is the
    /// cosine, and which part of its area a cell still shows.
    #[inline(always)]
    fn folds<W: Wide>(&self, least: f32, mut each: impl FnMut(usize, &Self)) {
        let wide = self.wide;
        let zero = W::all(0.);
        let least = W::all(least * least);
        // Up to the last row that can have cells. The one after it faces nowhere, and so
        // it is no fold.
        for k in (0..self.room.len() - wide).step_by(N) {
            let n = Way::<W>::read(&self.facing, k);
            let nn = n.dot(n);
            // Of each two neighbours one looks at the other. A fold shows in both.
            let mut worst = nn - W::read(&self.size, k) * least * W::all(0.5);
            for o in [1, wide - 1, wide, wide + 1] {
                let m = Way::<W>::read(&self.facing, k + o);
                let (mm, mn) = (m.dot(m), n.dot(m));
                // Below 0 where the cosine is too small.
                worst = worst.min(mn * mn.max(zero - mn) - nn * mm * least);
            }
            let mut folded = bits(worst, zero);
            while folded != 0 {
                each(k + folded.trailing_zeros() as usize, self);
                folded &= folded - 1;
            }
        }
    }
    /// Clears cached broad-phase state and warm-start loads after a rigid teleport.
    pub fn reset(&mut self) {
        self.from.x.fill(1e9);
        self.room.fill(0.);
        self.shift = Vec3A::ZERO;
        self.loads = Loads::default();
        self.pairs[0].cut(0);
        self.pairs[1].cut(0);
        self.two[0].clear();
        self.two[1].clear();
        self.clear.clear();
        self.left.clear();
        self.valid.clear();
        self.seen.clear();
    }
    /// Updates self-collision cell topology after tearing link `(i, j)` along `axis`
    /// (`0` = warp, `1` = weft), keeping opposing torn flaps self-colliding with zero crossings.
    pub(crate) fn tear_link(&mut self, i: usize, j: usize, axis: usize, nu: usize, nv: usize) {
        let wide = self.wide;
        let n = self.cells.len();
        let mut clear_cell = |ci: usize, cj: usize, drop_edge_bit: u8| {
            let idx = cj * wide + ci;
            if idx >= n {
                return;
            }
            let c = &mut self.cells[idx];
            c.has &= !(2 | 4 | 32 | drop_edge_bit);
            // Collapse unused corner slots onto `at[0]` so AABBs and slabs never span a rip.
            if c.has & 8 == 0 {
                c.at[1] = c.at[0];
            }
            if c.has & 16 == 0 {
                c.at[3] = c.at[0];
            }
            c.at[2] = c.at[0];
            for corner in 0..4 {
                self.corners[corner][idx] = c.at[corner];
            }
            self.whole[idx] = 0.;
            self.size[idx] = 0.;
            self.has[idx] = (first(c), second(c));
            // Mark the 1-ring ragged so opposing torn flaps enable `Near::valid` checks.
            for dv in -1isize..=1 {
                let rj = cj as isize + dv;
                if !(0..nv as isize).contains(&rj) {
                    continue;
                }
                for du in -1isize..=1 {
                    let ri = ci as isize + du;
                    let ri = if self.wrap_u > 0 {
                        ri.rem_euclid(self.wrap_u as isize) as usize
                    } else if (0..nu as isize).contains(&ri) {
                        ri as usize
                    } else {
                        continue;
                    };
                    let nb = rj as usize * wide + ri;
                    if nb < self.ragged.len() {
                        self.ragged[nb] = true;
                    }
                }
            }
        };
        if axis == 0 {
            clear_cell(i, j, 8);
            if j > 0 {
                clear_cell(i, j - 1, 0);
            }
        } else {
            clear_cell(i, j, 16);
            if i > 0 {
                clear_cell(i - 1, j, 0);
            } else if self.wrap_u > 0 {
                clear_cell(self.wrap_u - 1, j, 0);
            }
        }
        // Recompute `local` validity entries touching the modified neighborhood.
        let min_j = j.saturating_sub(3);
        let max_j = (j + 2).min(nv.saturating_sub(1));
        for aj in min_j..=max_j {
            for ai in 0..nu {
                let a = aj * wide + ai;
                for down in 0..3 {
                    for over in 0..5 {
                        let k = a * 15 + down * 5 + over;
                        let b = a + down * wide + over;
                        if a % wide + over >= 2
                            && a % wide + over < wide + 2
                            && b < n + 2
                            && b >= a + 2
                        {
                            self.local[k] = if b - 2 == a {
                                0
                            } else {
                                valid(&self.cells[a], &self.cells[b - 2])
                            };
                        }
                    }
                }
            }
        }
        self.reset();
    }
    /// Places are now told from somewhere else.
    pub fn moved(&mut self, by: glam::DVec3) {
        self.shift -= by.as_vec3a();
    }
    /// How far the cloth moves as a whole in this step.
    fn mean(&self) -> Vec3A {
        // What is not there does not move.
        let all = self.will.iter().zip(&self.was);
        all.map(|(a, b)| Vec3A::from_slice(a) - Vec3A::from_slice(b))
            .sum::<Vec3A>()
            / self.count.max(1.)
    }
    /// Before the contacts of a step are solved: finds all pairs that come near on
    /// their way from `from` to `place`.
    pub fn look(&mut self, from: &Trio, place: &Trio) {
        if !self.enabled {
            // Nobody counts how far its points go now. So the next look searches.
            self.from.x[0] = 1e9;
            self.pairs.iter_mut().for_each(|p| p.cut(0));
            self.loads.slots.clear();
            return;
        }
        for (to, x) in [(&mut self.was, from), (&mut self.will, place)] {
            for (k, to) in to.iter_mut().enumerate() {
                *to = quad(x.get(k));
            }
        }
        self.seen.fill(0.);
        self.pairs.iter_mut().for_each(|p| p.cut(0));
        self.fresh(from, place);
        self.widen(self.thick, true);
        self.tally.planes = self.pairs.iter().map(|p| p.count).sum();
    }
    /// Whether the last search counts for this step. Searches again if not.
    fn fresh(&mut self, from: &Trio, place: &Trio) -> bool {
        let mean = self.mean();
        let fresh = with(Fresh(self, place, self.shift + mean));
        if !fresh {
            self.pairs.iter_mut().for_each(|p| p.cut(0));
            self.search(from, place, mean);
            self.seen.fill(0.);
        }
        fresh
    }
    /// Gives planes to all pairs whose distance may not last, and says whether
    /// there were any that had none.
    fn widen(&mut self, least: f32, press: bool) -> bool {
        with(Moves(self));
        let mut list = std::mem::take(&mut self.list);
        with(Run(self, least, &mut list));
        // What has a plane up to there already need not be looked at again.
        list.retain(|(k, moved)| self.seen[*k as usize] < self.thick * FLOOR + moved);
        let before = self.pairs.each_ref().map(|p| p.count);
        if !list.is_empty() {
            self.tally.measured += list.len();
            with(Measure(self, &list, press));
        }
        self.list = list;
        self.pairs.iter().zip(before).any(|(p, b)| p.count > b)
    }
    /// Lists the cells that can come near, from where the points are, where a step
    /// takes them, and that all of them move by `shift`.
    fn search(&mut self, from: &Trio, to: &Trio, shift: Vec3A) {
        self.tally.searches += 1;
        with(Search(self, from, to, shift));
        self.tally.listed = self.clear.len();
    }
}

/// Corners of cells, their middles and the ways they face.
#[inline(always)]
fn slabs<W: Wide>(near: &Near, ids: &[u32; N]) -> ([Way<W>; 4], Way<W>, Way<W>) {
    let at = each!(4, c => four::<W>(&near.was, &each!(8, i => near.corners[c][ids[i] as usize])));
    let n = way::<W>(&near.facing, ids);
    let mid = (at[0] + at[1] + at[2] + at[3]) * W::all(0.25);
    (
        at,
        mid,
        n * (W::all(1.) / n.dot(n).root().max(W::all(1e-9))),
    )
}
/// From where to where points lie along `n`.
#[inline(always)]
fn span<W: Wide>(n: Way<W>, at: &[Way<W>; 4]) -> (W, W) {
    let on = each!(4, k => n.dot(at[k]));
    (
        on[0].min(on[1]).min(on[2]).min(on[3]),
        on[0].max(on[1]).max(on[2]).max(on[3]),
    )
}
struct Search<'a>(&'a mut Near, &'a Trio, &'a Trio, Vec3A);
impl Job for Search<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self(near, from, to, shift) = self;
        let n = near.room.len();
        let round = near.around();
        for v in [
            (&mut near.from.x, &from.x),
            (&mut near.from.y, &from.y),
            (&mut near.from.z, &from.z),
        ] {
            v.0.copy_from_slice(&v.1[..n]);
        }
        near.shift = Vec3A::ZERO;
        for k in 0..n {
            let way = (to.get(k) - from.get(k) - shift).length();
            // Cap velocity lookahead so runaway whip spikes do not inflate cell boxes
            // across the entire cloth, while giving ordinary storm flapping 5-8 substeps.
            let extra = (way * AHEAD).min(way * (2. * 2. + 1.) + (1. - 0.25) * near.cell);
            near.room[k] = extra.max(way * (1. + 0.5)) + SLACK * near.cell;
        }
        let mut folded = std::mem::take(&mut near.folded);
        folded.copy_from_slice(&near.ragged);
        for place in [to, from] {
            near.face::<W>(place);
            near.folds::<W>(0.85, |k, _| {
                for o in round {
                    folded[k + o] = true;
                }
            });
        }
        near.folded = folded;
        // Boxes of the cells that are there.
        let mut spread = (Vec3A::INFINITY, Vec3A::NEG_INFINITY);
        let mut all = std::mem::take(&mut near.all);
        all.clear();
        for (k, c) in near.cells.iter().enumerate().filter(|(_, c)| c.has != 0) {
            let mut size = (Vec3A::INFINITY, Vec3A::NEG_INFINITY);
            for &c in &c.at {
                let (p, r) = (
                    from.get(c as usize),
                    Vec3A::splat(near.room[c as usize] + 0.5 * near.thick),
                );
                size = (size.0.min(p - r), size.1.max(p + r));
            }
            spread = (spread.0.min(size.0), spread.1.max(size.1));
            all.push((size, k as u32));
        }
        let e = spread.1 - spread.0;
        let axis = if e.x >= e.y && e.x >= e.z {
            0
        } else if e.y >= e.z {
            1
        } else {
            2
        };
        all.sort_unstable_by(|a, b| a.0.0[axis].total_cmp(&b.0.0[axis]).then(a.1.cmp(&b.1)));
        near.boxes.iter_mut().for_each(|b| b.clear());
        for ((lo, hi), _) in &all {
            for d in 0..3 {
                near.boxes[2 * d].push(lo[(axis + d) % 3]);
                near.boxes[2 * d + 1].push(hi[(axis + d) % 3]);
            }
        }
        for (d, b) in near.boxes.iter_mut().enumerate() {
            // What is past the end overlaps nothing.
            b.extend(
                [if d % 2 == 0 {
                    f32::INFINITY
                } else {
                    f32::NEG_INFINITY
                }; N],
            );
        }
        near.two.iter_mut().for_each(|t| t.clear());
        near.valid.clear();
        for a in 0..all.len() {
            let one = |k: usize| W::all(near.boxes[k][a]);
            let (end, lo1, hi1, lo2, hi2) = (near.boxes[1][a], one(2), one(3), one(4), one(5));
            let mut b = a + 1;
            while b < all.len() && near.boxes[0][b] < end {
                let read = |k: usize| W::read(&near.boxes[k], b);
                // Overlap in all: each lower end below the other's upper end.
                let worst = (read(0) - W::all(end))
                    .max(read(2) - hi1)
                    .max(lo1 - read(3))
                    .max(read(4) - hi2)
                    .max(lo2 - read(5));
                let mut hit = bits(worst, W::all(0.));
                while hit != 0 {
                    let i = hit.trailing_zeros() as usize;
                    hit &= hit - 1;
                    let (p, q) = (all[a].1, all[b + i].1);
                    let (p, q) = (p.min(q), p.max(q));
                    let valid = near.valid(p as usize, q as usize);
                    if valid != 0 {
                        near.two[0].push(p);
                        near.two[1].push(q);
                        near.valid.push(valid);
                    }
                }
                b += N;
            }
        }
        near.all = all;
        // A cell that folds along its edge across can put its point through its
        // other half.
        for (k, c) in near.cells.iter().enumerate() {
            if c.other && near.folded[k] && c.has & 5 == 5 {
                near.two.iter_mut().for_each(|t| t.push(k as u32));
                near.valid.push(2);
            }
        }
        // Lanes that fill up are of two cells that never meet.
        let count = near.valid.len();
        let to = count.div_ceil(N) * N;
        near.two.iter_mut().for_each(|t| t.resize(to, 0));
        near.valid.resize(to, 0);
        near.seen.resize(to, 0.);
        near.left.resize(to, 0.);
        near.clear.clear();
        near.clear.resize(to, 1e30);
        // A first distance, from balls and slabs around both.
        near.face::<W>(from);
        for k in (0..to).step_by(N) {
            let ids = each!(2, s => near.two[s][k..k + N].try_into().expect("one for each lane"));
            let (a, b) = (slabs::<W>(near, &ids[0]), slabs::<W>(near, &ids[1]));
            let between = b.1 - a.1;
            let long = between.dot(between).root().max(W::all(1e-9));
            let mut best = W::all(0.);
            for n in [a.2, b.2, between * (W::all(1.) / long)] {
                let (a, b) = (span(n, &a.0), span(n, &b.0));
                best = best.max(a.0 - b.1).max(b.0 - a.1);
            }
            best.write(&mut near.clear, k);
        }
        near.clear[count..].fill(1e30);
    }
}
/// For how many steps of its present speed a point has room until the next search.
const AHEAD: f32 = 8.;
/// And how much more, in cells.
const SLACK: f32 = 0.1;

impl Near {
    /// Which pairs in two cells can touch at all: those that are there and share no
    /// point. None, if the cells are neighbours in cloth that is not folded there.
    #[inline(always)]
    fn valid(&self, a: usize, b: usize) -> u16 {
        let column = |k: usize| (k % self.wide) as isize;
        let raw_diff = column(b) - column(a);
        let mut diff = raw_diff;
        if self.wrap_u > 0 {
            let w = self.wrap_u as isize;
            if diff > w / 2 {
                diff -= w;
            } else if diff < -w / 2 {
                diff += w;
            }
        }
        let (over, down) = (diff + 2, b / self.wide - a / self.wide);
        if !(0..=4).contains(&over) || down > 2 {
            return self.has[a].0 & self.has[b].1;
        }
        if self.folded[a] || self.folded[b] {
            if diff == raw_diff {
                self.local[a * 15 + down * 5 + over as usize]
            } else {
                valid(&self.cells[a], &self.cells[b])
            }
        } else {
            0
        }
    }

    /// Contacts of layers that would come too near. `start` is where the points
    /// were when the tick began, `gone` how far they were from there when the step
    /// began.
    pub fn touches(&mut self, start: &Trio, gone: &Trio, out: &mut Vec<Touch>) {
        if !self.enabled {
            return;
        }
        with(Touching(self));
        self.tally.touching = self.active.len();
        for (kind, k) in &self.active {
            let (p, i) = (&self.pairs[*kind as usize], *k as usize);
            let load = self.loads.get(p.key[i]);
            let at = p.at.each_ref().map(|a| a[i] as usize);
            let by = p.by.each_ref().map(|b| b[i]);
            let n = p.normal.get(i);
            let sum = |of: &Trio| (0..4).map(|i| of.get(at[i]) * by[i]).sum::<Vec3A>();
            let want = p.gap[i] + (self.thick - p.gap[i]).max(0.) * EASE;
            let rub = (load.1 - n * n.dot(load.1)) * KEPT;
            out.push(Touch {
                at,
                by,
                normal: n,
                base: n.dot(sum(start)) - want.min(self.thick),
                was: sum(gone),
                grip: self.grip,
                body: NOBODY,
                arm: Vec3A::ZERO,
                load: load.0 * KEPT,
                rub: rub.clamp_length_max(self.grip * load.0 * KEPT),
                from: *k * 2 + *kind as u32,
            });
        }
    }
    /// Keeps the loads for the next step.
    pub fn keep(&mut self, touches: &[Touch]) {
        let key = |t: &Touch| self.pairs[t.from as usize % 2].key[t.from as usize / 2];
        let loaded = touches.iter().filter(|t| t.load > 0.);
        self.loaded.clear();
        self.loaded
            .extend(loaded.map(|t| (key(t), Load(t.load, t.rub))));
        self.loads.set(self.loaded.iter().copied());
    }

    /// Pairs that would cross, among all that could.
    fn wrong(&mut self, from: &Trio, place: &Trio, out: &mut Vec<(u8, u32)>) {
        // Contacts and the gate take points somewhere else than it seemed.
        self.fresh(from, place);
        self.widen(self.thick * FLOOR, false);
        with(Wrong(self, out));
        out.retain(|&w| self.crosses(w));
    }
    /// The gate. Whatever happened in a step, it ends with no pair crossed. Moves
    /// points of pairs that would cross, and in the end holds them back.
    pub fn gate(
        &mut self,
        start: &Trio,
        place: &mut Trio,
        go: &mut Trio,
        light: &[f32],
        from: &Trio,
    ) {
        self.gate_with(start, place, go, light, from, true);
    }
    /// Like [`Near::gate`], skipping the redundant round-0 `fresh`+`widen` pass when
    /// `press` left `place` identical to what [`Near::look`] just measured.
    pub(crate) fn gate_with(
        &mut self,
        start: &Trio,
        place: &mut Trio,
        go: &mut Trio,
        light: &[f32],
        from: &Trio,
        place_changed: bool,
    ) {
        if !self.enabled {
            return;
        }
        if place_changed {
            for (k, to) in self.will.iter_mut().enumerate() {
                *to = quad(place.get(k));
            }
        }
        let mut wrong = std::mem::take(&mut self.wrongs);
        for round in 0.. {
            if round == 0 && !place_changed {
                with(Wrong(self, &mut wrong));
                wrong.retain(|&w| self.crosses(w));
            } else {
                self.wrong(from, place, &mut wrong);
            }
            if wrong.is_empty() || round == ROUNDS {
                break;
            }
            self.tally.gated += wrong.len();
            for &(kind, k) in &wrong {
                let (p, k) = (&self.pairs[kind as usize], k as usize);
                let at = p.at.each_ref().map(|a| a[k] as usize);
                let n = p.normal.get(k);
                let ours = if kind == 0 { 1 } else { 2 };
                let least = self.least(p.gap[k]) * 1.5;
                for &i in &at[..ours] {
                    for &j in &at[ours..] {
                        let off = least - n.dot(place.get(i) - place.get(j));
                        let give = light[i] + light[j];
                        if off > 0. && give > 0. {
                            for (k, s) in [(i, light[i]), (j, -light[j])] {
                                go.set(k, go.get(k) + n * (off * s / give));
                                place.set(k, start.get(k) + go.get(k));
                                self.will[k] = quad(place.get(k));
                            }
                        }
                    }
                }
            }
        }
        if !wrong.is_empty() {
            self.stop(start, place, go, from, &mut wrong);
        }
        self.wrongs = wrong;
        self.shift += self.mean();
        std::mem::swap(&mut self.clear, &mut self.left);
    }
    /// Points beside another part of the cloth, where they leave that and how far it is.
    /// Both may move, and so each has half of what is between them.
    pub(crate) fn rooms(&self, x: &[DVec3]) -> impl Iterator<Item = (usize, Vec3A, f32)> {
        let thick = self.thick;
        self.pairs.iter().enumerate().flat_map(move |(kind, p)| {
            (0..p.count).flat_map(move |k| {
                let (n, at) = (p.normal.get(k), [0, 1, 2, 3].map(|i| p.at[i][k] as usize));
                let off = |i: usize| (x[at[i]] - x[at[0]]).as_vec3a() * p.by[i][k];
                let gap = 0.5 * (n.dot(off(1) + off(2) + off(3)) + thick);
                [0, 1, 2, 3].map(|i| (at[i], if i <= kind { n } else { -n }, gap))
            })
        })
    }
    fn least(&self, gap: f32) -> f32 {
        least(Plain::all(gap), self.thick * FLOOR).array()[0]
    }
    /// Whether a pair that ends on wrong sides of its first plane has no other. A
    /// plane that lies between them in the beginning and in the end did so all the
    /// time. Pairs that slip around each other have one in between.
    fn crosses(&self, (kind, k): (u8, u32)) -> bool {
        let (p, k) = (&self.pairs[kind as usize], k as usize);
        let at = p.at.each_ref().map(|a| a[k] as usize);
        let from = at.map(|a| Vec3A::from_slice(&self.was[a]));
        let to = at.map(|a| Vec3A::from_slice(&self.will[a]));
        let ours = if kind == 0 { 1 } else { 2 };
        let least = unsure(Plain::all(self.least(p.gap[k]))).array()[0];
        let apart = |x: &[Vec3A; 4], n: Vec3A| {
            let on = x.map(|x| n.dot(x));
            let low = on[..ours].iter().fold(f32::INFINITY, |a, b| a.min(*b));
            low - on[ours..].iter().fold(f32::NEG_INFINITY, |a, b| a.max(*b))
        };
        let nearest = |[a, b, c, d]: [Vec3A; 4]| {
            let off = if kind == 0 {
                let by = shares(a - b, c - b, d - b);
                a - b - (c - b) * by.y - (d - b) * by.z
            } else {
                between(a - c, b - a, d - c)
            };
            off.normalize_or_zero()
        };
        let mid = std::array::from_fn(|i| (from[i] + to[i]) * 0.5);
        ![to, mid].into_iter().any(|x| {
            let n = nearest(x);
            apart(&from, n) >= least && apart(&to, n) >= least
        })
    }
    /// Points of pairs that cannot be moved apart keep to their side of a plane
    /// that moves with all of them. That is always possible, also where a hand or
    /// a body leads them: then the hand has to wait.
    ///
    /// What one turn lets go may need a new search, and that forgets the planes of the
    /// turn before. So nothing says that they agree in the end. After [`Near::turns`]
    /// of them the points that are stopped go nowhere against each other, but all as
    /// one, and after as many times more points the whole cloth does. Nothing crosses
    /// what does not move against it.
    fn stop(
        &mut self,
        start: &Trio,
        place: &mut Trio,
        go: &mut Trio,
        from: &Trio,
        wrong: &mut Vec<(u8, u32)>,
    ) {
        let n = self.room.len();
        let mut stopped = vec![false; n];
        let before: Vec<Vec3A> = (0..n).map(|k| place.get(k) - from.get(k)).collect();
        let points = |near: &Self, wrong: &[(u8, u32)]| -> Vec<usize> {
            let at = |&(kind, k): &(u8, u32)| {
                near.pairs[kind as usize]
                    .at
                    .each_ref()
                    .map(|a| a[k as usize] as usize)
            };
            wrong.iter().flat_map(at).collect()
        };
        let first = points(self, wrong);
        let mean = first.iter().map(|k| before[*k]).sum::<Vec3A>() / first.len() as f32;
        for more in 0..=self.turns {
            let all = more == self.turns;
            if all {
                self.cells
                    .iter()
                    .filter(|c| c.has != 0)
                    .flat_map(|c| c.at)
                    .for_each(|k| stopped[k as usize] = true);
            }
            for k in points(self, wrong) {
                stopped[k] = true;
            }
            for turn in 0..=self.turns {
                let last = all || turn == self.turns;
                self.tally.spent += usize::from(last);
                let part = if last {
                    vec![0.; n]
                } else {
                    self.parts(&stopped, &before, mean)
                };
                for k in (0..n).filter(|k| stopped[*k]) {
                    let to = from.get(k) + mean + (before[k] - mean) * part[k];
                    go.set(k, to - start.get(k));
                    place.set(k, to);
                    self.will[k] = quad(to);
                }
                // That may bring points near to others that were far.
                let fresh = self.fresh(from, place);
                if !self.widen(self.thick * FLOOR, false) && fresh || last {
                    break;
                }
            }
            if all {
                break;
            }
            with(Wrong(self, wrong));
            wrong.retain(|&(kind, k)| {
                let at = &self.pairs[kind as usize].at;
                !at.iter().all(|a| stopped[a[k as usize] as usize]) && self.crosses((kind, k))
            });
            if wrong.is_empty() {
                break;
            }
        }
        self.tally.stopped += stopped.iter().filter(|s| **s).count();
    }
    /// Which part of their way against all of them points that are stopped may go.
    fn parts(&self, stopped: &[bool], before: &[Vec3A], mean: Vec3A) -> Vec<f32> {
        let mut part = vec![1f32; stopped.len()];
        for (kind, p) in self.pairs.iter().enumerate() {
            let ours = if kind == 0 { 1 } else { 2 };
            for k in 0..p.count {
                let at = p.at.each_ref().map(|a| a[k] as usize);
                if !at.iter().all(|&a| stopped[a]) {
                    continue;
                }
                // Both may come nearer by less than half of what is between them.
                let may = 0.45 * (p.gap[k] - self.least(p.gap[k]));
                for (i, &a) in at.iter().enumerate() {
                    let side = if i < ours { -1. } else { 1. };
                    let toward = p.normal.get(k).dot(before[a] - mean) * side;
                    if toward > may {
                        part[a] = part[a].min(may / toward);
                    }
                }
            }
        }
        part
    }
}
/// How many turns the search for places of stopped points gets, and how often there may
/// be more of these.
const TURNS: usize = 16;
/// How often the gate moves pairs apart before it stops them.
const ROUNDS: usize = 12;
/// How much of what they lack in distance layers get back in a step.
const EASE: f32 = 0.2;
/// How much of a push between layers is a good guess of the next one.
const KEPT: f32 = 0.8;

/// How many edges go through triangles of the same cloth. 0 is the only good
/// answer. For tests: it looks at everything.
pub fn crossed(sheet: &Sheet, x: &[glam::DVec3], at: impl Fn(usize) -> usize) -> usize {
    let sides = sheet.triangles();
    let mut edges: Vec<[usize; 2]> = sides
        .iter()
        .flat_map(|t| [(0, 1), (1, 2), (2, 0)].map(|(a, b)| [t[a].min(t[b]), t[a].max(t[b])]))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let p = |k: usize| x[at(k)];
    let mut boxes: Vec<_> = sides
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(p);
            (a.min(b).min(c), a.max(b).max(c), *t)
        })
        .collect();
    boxes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let widest = boxes.iter().map(|b| b.1.x - b.0.x).fold(0., f64::max);
    let mut count = 0;
    for e in edges {
        let [a, b] = e.map(p);
        let (lo, hi) = (a.min(b), a.max(b));
        let from = boxes.partition_point(|t| t.0.x < lo.x - widest);
        for (tlo, thi, t) in &boxes[from..] {
            if tlo.x > hi.x {
                break;
            }
            if thi.cmplt(lo).any() || tlo.cmpgt(hi).any() || t.iter().any(|k| e.contains(k)) {
                continue;
            }
            let [c, d, f] = t.map(p);
            let side = |p: glam::DVec3| (d - c).cross(f - c).dot(p - c);
            let round = |u: glam::DVec3, v: glam::DVec3| (b - a).cross(u - a).dot(v - a);
            let turns = [round(c, d), round(d, f), round(f, c)];
            let through = turns.iter().all(|t| *t > 0.) || turns.iter().all(|t| *t < 0.);
            count += (side(a) * side(b) < 0. && through) as usize;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloth::{Fabric, Weave};

    /// Cells of the last row that are crushed and face the way they did. Eight rows of points
    /// leave no spare one after them, and none of the rows before tells.
    #[test]
    fn the_last_row_of_cells_can_be_crushed() {
        let f = Fabric::canvas();
        for rows in [7, 8, 9, 16] {
            let w = Weave::new(Sheet::rectangle([9, rows], 0.1, &f), f);
            let mut near = Near::new(&w.sheet, w.wide, w.rows, f.thick as f32, 0.3);
            let mut place = Trio::new(w.len() + N);
            for (i, j) in (0..rows).flat_map(|j| (0..9).map(move |i| (i, j))) {
                let far = if j == rows - 1 { 0.8 } else { 0. };
                let flat = Vec3A::new(i as f32, 0., j as f32 - far);
                place.set(w.at(i, j), flat * 0.1);
            }
            near.look(&place, &place);
            let folded = |j: usize| (0..8).filter(|i| near.folded[w.at(*i, j)]).count();
            assert_eq!((folded(rows - 2), folded(rows - 4)), (8, 0), "{rows} rows");
        }
    }
}
