//! Moves momentum and air with the water. What leaves one cell enters the next,
//! one direction after the other, so every sum is kept. A step may cross a cell
//! and more: the flux then reaches into the second cell upstream.
use crate::whitewater::{cells::*, lanes::*};

/// Fields that move: three speeds, each on the lower face of its cell, and two
/// shares of air in the middle.
pub const FIELDS: usize = 5;
pub const AIR: usize = 3;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    X = 0,
    Y = 1,
    Z = 2,
}

pub struct Sweep<'a> {
    pub axis: Axis,
    /// The last of the three directions: the cells are full again.
    pub last: bool,
    /// The lowest cell in use.
    pub low: usize,
    pub near: &'a [Near],
    pub q: &'a [Vec<Col>; FIELDS],
    /// Water in each cell, over that of a full one.
    pub mass: &'a [Col],
    /// Water that passes the lower face along the axis, in cells.
    pub flux: &'a [Col],
    /// Speed of the surface over each column, m/s.
    pub lid: &'a [f32],
    /// Share of its speed that water brings along which comes in from above
    /// while the surface falls, for each column.
    pub brings: &'a [f32],
    pub out: &'a [Shared<Col>; FIELDS],
    pub rest: &'a Shared<Col>,
    /// What leaves through a rim, for [`spilt`].
    pub spill: &'a Shared<Col>,
    /// Momentum along x and z that each tile gave to the water over its highest
    /// cells, less what came back from there, in cells.
    pub above: &'a Shared<[f32; 2]>,
}
/// Columns of spill that a tile has: eight at each of four sides, of every field.
pub const SPILL: usize = 4 * SIDE * FIELDS;
/// Index of the spill of a tile through side 0 to 3, west, east, north, south,
/// in `row` along that side.
#[inline(always)]
pub fn spilt(place: u32, side: usize, row: usize, field: usize) -> usize {
    place as usize * SPILL + (side * SIDE + row) * FIELDS + field
}

/// Which box a field stands in: its own cell, or one that is half a cell
/// further down along the sweep, across it, or below.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Cell,
    Along,
    Across,
    Below,
}
const KINDS: [Kind; 4] = [Kind::Cell, Kind::Along, Kind::Across, Kind::Below];

/// A face as the water passes it.
#[derive(Clone, Copy)]
struct Face<S: Lanes> {
    flux: S::V,
    /// Set where the water goes up along the axis.
    up: S::M,
    /// Share of the box upstream that leaves, at most all of it.
    share: S::V,
    /// Six parts of the weights of the two slopes, with the way they point.
    across: S::V,
    behind: S::V,
    /// What passes beyond the first box, and the mass of the second.
    more: S::V,
    second: S::V,
}

#[derive(Clone, Copy)]
struct Consts<S: Lanes> {
    zero: S::V,
    one: S::V,
    two: S::V,
    half: S::V,
    sixth: S::V,
}
// SAFETY: caller ensures CPU target features for `S` are enabled.
#[inline(always)]
unsafe fn consts<S: Lanes>() -> Consts<S> {
    // SAFETY: `S::splat` requires only `S` target features, guaranteed by caller.
    unsafe {
        Consts {
            zero: S::splat(0.),
            one: S::splat(1.),
            two: S::splat(2.),
            half: S::splat(0.5),
            sixth: S::splat(1. / 6.),
        }
    }
}

/// Weights of a parabola through three cell means, for the mean of the share of
/// a cell that leaves through its far face (QUICKEST, Leonard 1979).
// SAFETY: caller ensures CPU target features for `S` are enabled.
#[inline(always)]
unsafe fn weigh<S: Lanes>(k: &Consts<S>, share: S::V) -> (S::V, S::V) {
    // SAFETY: pure SIMD register arithmetic; `S` target features are guaranteed by caller.
    unsafe {
        let stays = S::mul(S::sub(k.one, share), k.sixth);
        (
            S::mul(stays, S::sub(k.two, share)),
            S::mul(stays, S::add(k.one, share)),
        )
    }
}
/// `m` are the masses of the boxes two and one below and one and two above.
// SAFETY: caller ensures CPU target features for `S` are enabled.
#[inline(always)]
unsafe fn face<S: Lanes>(k: &Consts<S>, flux: S::V, m: [S::V; 4], far: &mut bool) -> Face<S> {
    // SAFETY: pure SIMD register operations; `S` target features are guaranteed by caller.
    unsafe {
        let up = S::above(flux, k.zero);
        let all = S::max(flux, S::sub(k.zero, flux));
        let first = S::pick(up, m[1], m[2]);
        let beyond = S::above(all, first);
        let share = S::min(S::div(all, first), k.one);
        let (across, behind) = weigh::<S>(k, share);
        let (mut more, mut second) = (k.zero, k.one);
        if S::any(beyond) {
            *far = true;
            more = S::max(S::sub(all, first), k.zero);
            second = S::pick(up, m[0], m[3]);
        }
        Face {
            flux,
            up,
            share,
            across,
            behind,
            more,
            second,
        }
    }
}
/// The correction from the mean of a box to the mean of what leaves it. Tamed,
/// it makes no new highs and lows, for amounts that may not fall below 0.
// SAFETY: caller ensures CPU target features for `S` are enabled.
#[inline(always)]
unsafe fn bend<S: Lanes>(
    k: &Consts<S>,
    w: (S::V, S::V),
    share: S::V,
    across: S::V,
    behind: S::V,
    tame: bool,
) -> S::V {
    // SAFETY: pure SIMD register operations; `S` target features are guaranteed by caller.
    unsafe {
        let t = S::add(S::mul(w.0, across), S::mul(w.1, behind));
        if !tame {
            return t;
        }
        let stays = S::sub(k.one, share);
        // Between nothing and the smaller of the two slopes, on their side.
        let (a, b) = (S::mul(stays, across), S::mul(S::mul(stays, k.two), behind));
        let (t0, a0, b0) = (S::max(t, k.zero), S::max(a, k.zero), S::max(b, k.zero));
        let (t1, a1, b1) = (S::min(t, k.zero), S::min(a, k.zero), S::min(b, k.zero));
        S::add(S::min(S::min(t0, a0), b0), S::max(S::max(t1, a1), b1))
    }
}
/// What passes a face of a field, from three boxes on each side.
// SAFETY: caller ensures CPU target features for `S` are enabled.
#[inline(always)]
unsafe fn amount<S: Lanes>(
    k: &Consts<S>,
    f: &Face<S>,
    q: [S::V; 6],
    tame: bool,
    far: bool,
) -> S::V {
    // SAFETY: pure SIMD register operations; `S` target features are guaranteed by caller.
    unsafe {
        let [z, a, b, d, e, g] = q;
        let across = S::sub(d, b);
        let behind = S::pick(f.up, S::sub(b, a), S::sub(e, d));
        let own = S::pick(f.up, b, d);
        let t = bend::<S>(k, (f.across, f.behind), f.share, across, behind, tame);
        let own = S::pick(f.up, S::add(own, t), S::sub(own, t));
        let near = S::mul(f.flux, own);
        if !far {
            return near;
        }
        let share = S::min(S::div(f.more, f.second), k.one);
        let w = weigh::<S>(k, share);
        let next = S::pick(f.up, a, e);
        let (across, behind) = (
            S::pick(f.up, S::sub(b, a), S::sub(e, d)),
            S::pick(f.up, S::sub(a, z), S::sub(g, e)),
        );
        let t = bend::<S>(k, w, share, across, behind, tame);
        let next = S::pick(f.up, S::add(next, t), S::sub(next, t));
        let all = S::max(f.flux, S::sub(k.zero, f.flux));
        let sum = S::add(S::mul(S::sub(all, f.more), own), S::mul(f.more, next));
        let sum = S::pick(f.up, sum, S::sub(k.zero, sum));
        S::pick(S::above(f.more, k.zero), sum, near)
    }
}

// SAFETY: caller ensures `S` target features are enabled, `TALL - s.low` is divisible by `S::N`, all `Sweep` buffers cover `map.len()` tiles, `place` and its `near` entries are valid, and no two threads process the same `place` (upheld by `Block::carry`, not enforced by `pub fn tile`).
#[inline(always)]
unsafe fn tile_inner<S: Lanes>(s: &Sweep<'_>, place: u32) {
    // SAFETY: forwards caller's `Sweep` and target-feature preconditions to `stand`/`lie`; rim slice `[rim..rim + 2 * SIDE]` is disjoint per `place` and distinct from `[first(place)..first(place) + AREA]`.
    unsafe {
        if s.axis == Axis::Y {
            stand::<S>(s, place)
        } else {
            lie::<S>(s, place)
        }
        for c in [0, 2] {
            // The far rim keeps its speed until the pressure changes it.
            let rim = first(place) + AREA;
            s.out[c]
                .part(rim, 2 * SIDE)
                .copy_from_slice(&s.q[c][rim..rim + 2 * SIDE]);
        }
    }
}
wide! {
    /// Moves all fields of one tile along one axis.
    pub fn tile(s: &Sweep<'_>, place: u32) = tile_inner, TALL - s.low
}

/// A cell field over around the lower face of each cell. On
/// the bed that is half a cell.
// SAFETY: caller ensures `S` target features are enabled, `S::N <= 16`, `p` is valid for `S::N` `f32` reads, and if `!first` then `p.sub(1)` is also valid for `S::N` `f32` reads.
#[inline(always)]
unsafe fn sunk<S: Lanes>(k: &Consts<S>, p: *const f32, first: bool) -> S::V {
    // SAFETY: `shifted` holds 16 `f32`s (`>= S::N`), so copying `S::N - 1` elements at offset 1 and loading `S::N` elements is in bounds; `p` and (when `!first`) `p.sub(1)` validity are guaranteed by caller.
    unsafe {
        let below = if first {
            let mut shifted = [0f32; 16];
            std::ptr::copy_nonoverlapping(p, shifted.as_mut_ptr().add(1), S::N - 1);
            S::load(shifted.as_ptr())
        } else {
            S::load(p.sub(1))
        };
        S::mul(k.half, S::add(below, S::load(p)))
    }
}

/// The highest cell swells and shrinks with the surface. When water leaves it
/// upwards, the rest keeps its speed. When the surface falls, the water that
/// comes in after it `brings` a share of that speed.
// SAFETY: caller ensures CPU target features for `S` are enabled.
#[inline(always)]
unsafe fn refill<S: Lanes>(k: &Consts<S>, rest: S::V, brings: f32) -> S::V {
    // SAFETY: pure SIMD register operations; `S` target features are guaranteed by caller.
    unsafe {
        let all = S::div(k.one, rest);
        let missing = S::max(S::sub(k.one, rest), k.zero);
        let part = S::add(k.one, S::mul(S::mul(missing, S::splat(brings)), all));
        S::pick(S::above(rest, k.one), all, part)
    }
}

/// The last lane.
// SAFETY: caller ensures CPU target features for `S` are enabled and `S::N <= 16`.
#[inline(always)]
unsafe fn top<S: Lanes>(v: S::V) -> f32 {
    let mut lanes = [0f32; 16];
    // SAFETY: `lanes` has 16 `f32`s (`>= S::N`), and `S` target features are guaranteed by caller.
    unsafe { S::store(lanes.as_mut_ptr(), v) };
    lanes[S::N - 1]
}
/// Set in the last lane.
// SAFETY: caller ensures CPU target features for `S` are enabled and `S::N <= 16`.
#[inline(always)]
unsafe fn highest<S: Lanes>() -> S::M {
    const LAST: [f32; 16] = {
        let mut l = [0.; 16];
        l[15] = 1.;
        l
    };
    // SAFETY: `S::N <= 16`, so `LAST[16 - S::N..16]` has `S::N` valid `f32`s and `S` target features are guaranteed by caller.
    unsafe { S::above(S::load(LAST.as_ptr().add(16 - S::N)), S::splat(0.5)) }
}

/// Along x or z: line by line, eight boxes and the nine faces around them.
// SAFETY: caller ensures `S` target features are enabled, `TALL - s.low` is divisible by `S::N`, all `Sweep` buffers cover `map.len()` tiles (`Col` has zero padding), `place` and `s.near[place]` are valid, and no two threads process the same `place`.
#[inline(always)]
unsafe fn lie<S: Lanes>(s: &Sweep<'_>, place: u32) {
    // SAFETY: reads stay within valid columns of `s.mass`, `s.flux`, `s.q`, `s.brings` (`j + S::N <= TALL`); writes target only `place`'s own `AREA` columns in `s.out`/`s.rest` and `place`'s slots in `s.spill`/`s.above`, disjoint per thread under caller's preconditions.
    unsafe {
        let k = consts::<S>();
        let near = &s.near[place as usize];
        let along_x = s.axis == Axis::X;
        let (before, after) = if along_x {
            (near[WEST], near[EAST])
        } else {
            (near[NORTH], near[SOUTH])
        };
        let corners = if along_x {
            [near[0], near[1], near[2]]
        } else {
            [near[0], near[3], near[6]]
        };
        let (mass, flux) = (s.mass.as_ptr().cast::<f32>(), s.flux.as_ptr().cast::<f32>());
        let field = |c: usize| s.q[c].as_ptr().cast::<f32>();
        let fields = [field(0), field(1), field(2), field(3), field(4)];
        let above = &mut s.above.part(place as usize, 1)[0];
        for row in 0..SIDE {
            let own = line(before, place, after, along_x, row);
            // The line beside this one, on the lower side across.
            let side = if row > 0 {
                line(before, place, after, along_x, row - 1)
            } else {
                line(corners[0], corners[1], corners[2], along_x, SIDE - 1)
            };
            let mut j = s.low;
            while j < TALL {
                let (m, f) = (mass.add(j), flux.add(j));
                let mut ms = [k.one; 14];
                let mut fs = [k.zero; 14];
                let mut i = 0;
                while i < 14 {
                    ms[i] = S::load(m.add(own[i] * TALL));
                    fs[i] = S::load(f.add(own[i] * TALL));
                    i += 1;
                }
                if before == STILL {
                    // Outside the water goes on as it does at the rim, or the
                    // box that lies half outside could lose all it has.
                    (fs[0], fs[1], fs[2]) = (fs[3], fs[3], fs[3]);
                }
                for kind in KINDS {
                    // Masses of the boxes 1 to 12 and fluxes through the faces 3 to 11.
                    let (mut boxes, mut passing) = (ms, fs);
                    let mut i = 1;
                    while i < 13 && kind != Kind::Cell {
                        match kind {
                            Kind::Along => {
                                boxes[i] = S::mul(k.half, S::add(ms[i - 1], ms[i]));
                                passing[i] = S::mul(k.half, S::add(fs[i - 1], fs[i]));
                            }
                            Kind::Across => {
                                boxes[i] =
                                    S::mul(k.half, S::add(S::load(m.add(side[i] * TALL)), ms[i]));
                                passing[i] =
                                    S::mul(k.half, S::add(S::load(f.add(side[i] * TALL)), fs[i]));
                            }
                            _ => {
                                boxes[i] = sunk::<S>(&k, m.add(own[i] * TALL), j == s.low);
                                passing[i] = sunk::<S>(&k, f.add(own[i] * TALL), j == s.low);
                            }
                        }
                        i += 1;
                    }
                    let mut far = false;
                    let blank = Face::<S> {
                        flux: k.zero,
                        up: S::above(k.zero, k.zero),
                        share: k.zero,
                        across: k.zero,
                        behind: k.zero,
                        more: k.zero,
                        second: k.one,
                    };
                    let mut faces = [blank; SIDE + 1];
                    let mut i = 0;
                    while i <= SIDE {
                        faces[i] = face::<S>(
                            &k,
                            passing[i + 3],
                            [boxes[i + 1], boxes[i + 2], boxes[i + 3], boxes[i + 4]],
                            &mut far,
                        );
                        i += 1;
                    }
                    let mut rest = [k.one; SIDE];
                    let mut inverse = [k.one; SIDE];
                    let mut i = 0;
                    while i < SIDE {
                        rest[i] = S::sub(S::add(boxes[i + 3], passing[i + 3]), passing[i + 4]);
                        if !s.last {
                            inverse[i] = S::div(k.one, rest[i]);
                        } else if kind != Kind::Cell && j + S::N == TALL {
                            let high =
                                refill::<S>(&k, rest[i], *s.brings.get_unchecked(own[i + 3]));
                            inverse[i] = S::pick(highest::<S>(), high, k.one);
                        }
                        i += 1;
                    }
                    let (from, count) = match (kind, along_x) {
                        (Kind::Cell, _) => (AIR, 2),
                        (Kind::Along, true) | (Kind::Across, false) => (0, 1),
                        (Kind::Along, false) | (Kind::Across, true) => (2, 1),
                        _ => (1, 1),
                    };
                    for c in from..from + count {
                        let mut q = [k.zero; 14];
                        let mut i = 0;
                        while i < 14 {
                            q[i] = S::load(fields[c].add(own[i] * TALL + j));
                            i += 1;
                        }
                        let tame = c >= AIR;
                        let mut left = amount::<S>(
                            &k,
                            &faces[0],
                            [q[0], q[1], q[2], q[3], q[4], q[5]],
                            tame,
                            far,
                        );
                        let spill = |side: usize, what: S::V| {
                            let side = side + if along_x { 0 } else { 2 };
                            let to = s
                                .spill
                                .start()
                                .add(spilt(place, side, row, c))
                                .cast::<f32>()
                                .add(j);
                            S::store(to, S::add(S::load(to), what));
                        };
                        if before == STILL {
                            spill(0, S::sub(k.zero, left));
                        }
                        let out = s.out[c].start().cast::<f32>().add(j);
                        let mut i = 0;
                        while i < SIDE {
                            let right = amount::<S>(
                                &k,
                                &faces[i + 1],
                                [q[i + 1], q[i + 2], q[i + 3], q[i + 4], q[i + 5], q[i + 6]],
                                tame,
                                far,
                            );
                            let sum = S::sub(S::add(S::mul(boxes[i + 3], q[i + 3]), left), right);
                            let new = S::mul(sum, inverse[i]);
                            S::store(out.add(own[i + 3] * TALL), new);
                            if s.last && j + S::N == TALL && (c == 0 || c == 2) {
                                above[c / 2] += top::<S>(S::sub(sum, new));
                            }
                            left = right;
                            i += 1;
                        }
                        if after == STILL {
                            spill(1, left);
                        }
                    }
                    if kind == Kind::Cell {
                        let out = s.rest.start().cast::<f32>().add(j);
                        let mut i = 0;
                        while i < SIDE {
                            S::store(out.add(own[i + 3] * TALL), rest[i]);
                            i += 1;
                        }
                    }
                }
                j += S::N;
            }
        }
        // Nothing moves through the bed below the lowest cell.
        for i in 0..AREA {
            s.out[1].part(first(place) + i, 1)[0][s.low] = 0.;
        }
    }
}

/// Up and down within each column. Nothing passes the bed or the surface.
// SAFETY: caller ensures `S` target features are enabled, `TALL - s.low` is divisible by `S::N`, all `Sweep` buffers cover `map.len()` tiles (`Col` has zero padding), `place` and `s.near[place]` are valid, and no two threads process the same `place`.
#[inline(always)]
unsafe fn stand<S: Lanes>(s: &Sweep<'_>, place: u32) {
    const PAD: usize = 3;
    const LONG: usize = TALL + 2 * PAD;
    // SAFETY: stack buffers (`m`: `TALL`, `f`/`low`: `TALL + 1`, `boxes`/`q`: `TALL + 6`) keep all `j + d + S::N` accesses in bounds when `j + S::N <= TALL`; writes target only `place`'s own columns in `s.out`/`s.rest` and `s.above[place]`, disjoint per thread.
    unsafe {
        let k = consts::<S>();
        let near = &s.near[place as usize];
        // A column with three more cells at each end that go on as it ends.
        #[inline(always)]
        fn pad(c: &[f32; TALL], low: usize) -> [f32; LONG] {
            let mut p = [0.; LONG];
            p[PAD..PAD + TALL].copy_from_slice(c);
            for k in 0..PAD {
                (p[low + k], p[PAD + TALL + k]) = (c[low], c[TALL - 1]);
            }
            p
        }
        let above = &mut s.above.part(place as usize, 1)[0];
        for i in 0..AREA {
            let own = first(place) + i;
            let [west, _, north, _] = beside(near, place, i);
            for kind in KINDS {
                let (beside, from, count) = match kind {
                    Kind::Cell => (own, AIR, 2),
                    Kind::Along => (west, 0, 1),
                    Kind::Across => (north, 2, 1),
                    Kind::Below => (own, 1, 1),
                };
                // Mass of each box, flux through its lower face and, one
                // further, through the upper one of the highest box.
                let mut m = [0f32; TALL];
                let mut f = [0f32; TALL + 1];
                let (ma, mb) = (
                    s.mass.as_ptr().add(beside).cast::<f32>(),
                    s.mass.as_ptr().add(own).cast::<f32>(),
                );
                let (fa, fb) = (
                    s.flux.as_ptr().add(beside).cast::<f32>(),
                    s.flux.as_ptr().add(own).cast::<f32>(),
                );
                let mut j = s.low;
                while j < TALL {
                    let (a, b) = if kind == Kind::Below {
                        (
                            sunk::<S>(&k, mb.add(j), j == s.low),
                            sunk::<S>(&k, fb.add(j), j == s.low),
                        )
                    } else {
                        (
                            S::mul(k.half, S::add(S::load(ma.add(j)), S::load(mb.add(j)))),
                            S::mul(k.half, S::add(S::load(fa.add(j)), S::load(fb.add(j)))),
                        )
                    };
                    S::store(m.as_mut_ptr().add(j), a);
                    S::store(f.as_mut_ptr().add(j), b);
                    j += S::N;
                }
                f[s.low] = 0.;
                if kind == Kind::Below {
                    // Half of the highest box lies above the surface.
                    f[TALL] = 0.5 * *fb.add(TALL - 1);
                }
                let boxes = pad(&m, s.low);
                let brings = s.brings[own];
                let mut low = [[0f32; TALL + 1]; 2];
                for (n, low) in low.iter_mut().enumerate().take(count) {
                    let c = from + n;
                    let old = &*s.q[c].as_ptr().add(own);
                    let q = pad(old, s.low);
                    let mut j = s.low;
                    while j < TALL {
                        let box_at = |d: usize| S::load(boxes.as_ptr().add(j + d));
                        let mut far = false;
                        let face = face::<S>(
                            &k,
                            S::load(f.as_ptr().add(j)),
                            [box_at(1), box_at(2), box_at(3), box_at(4)],
                            &mut far,
                        );
                        let at = |d: usize| S::load(q.as_ptr().add(j + d));
                        let sum = amount::<S>(
                            &k,
                            &face,
                            [at(0), at(1), at(2), at(3), at(4), at(5)],
                            c >= AIR,
                            far,
                        );
                        S::store(low.as_mut_ptr().add(j), sum);
                        j += S::N;
                    }
                    // Only the box around the lowest face of the highest cell has
                    // water above it, which moves up and down as the surface does.
                    low[TALL] = f[TALL]
                        * if f[TALL] > 0. {
                            old[TALL - 1]
                        } else {
                            s.lid[own] * s.brings[own]
                        };
                    let out = s.out[c].start().add(own).cast::<f32>();
                    let mut j = s.low;
                    while j < TALL {
                        let own = S::mul(S::load(m.as_ptr().add(j)), S::load(old.as_ptr().add(j)));
                        let mut sum = S::sub(
                            S::add(own, S::load(low.as_ptr().add(j))),
                            S::load(low.as_ptr().add(j + 1)),
                        );
                        let rest = S::sub(
                            S::add(S::load(m.as_ptr().add(j)), S::load(f.as_ptr().add(j))),
                            S::load(f.as_ptr().add(j + 1)),
                        );
                        if !s.last {
                            sum = S::div(sum, rest);
                        } else if kind != Kind::Cell && j + S::N == TALL {
                            let new = S::pick(
                                highest::<S>(),
                                S::mul(sum, refill::<S>(&k, rest, brings)),
                                sum,
                            );
                            if c != 1 {
                                above[c / 2] += top::<S>(S::sub(sum, new));
                            }
                            sum = new;
                        }
                        S::store(out.add(j), sum);
                        j += S::N;
                    }
                    if kind == Kind::Below {
                        *out.add(s.low) = 0.;
                    }
                }
                if kind == Kind::Cell {
                    let out = s.rest.start().add(own).cast::<f32>();
                    let mut j = s.low;
                    while j < TALL {
                        let rest = S::sub(
                            S::add(S::load(m.as_ptr().add(j)), S::load(f.as_ptr().add(j))),
                            S::load(f.as_ptr().add(j + 1)),
                        );
                        S::store(out.add(j), rest);
                        j += S::N;
                    }
                }
            }
        }
    }
}
