//! The way of a patch over the ground, and when its edge went over each point.
//!
//! Between two places a patch moves on an arc, as anything does that keeps its
//! speed and its rate of turn. So the moment at which it left a point follows
//! from an equation, and it does not matter how far apart the two places are.
use super::{TEXEL, store::IMPRINT_TEXELS};
use crate::{
    CELL, Location,
    atlas::{Key, add},
};

use std::ops::Range;

const N: usize = IMPRINT_TEXELS;
/// An arc turns by less than this many radians. A parabola then stays within
/// half a millimetre of it over two metres.
const TURN: f64 = 0.25;
/// From the middle of a cell to that of its last texel, metres.
const ROUND: f64 = 0.5 * (N - 1) as f64 * TEXEL * std::f64::consts::SQRT_2;
/// Rounding of a place, metres.
const ROUNDING: f64 = 1e-9;

/// A rectangle on the ground.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Rect {
    pub centre: Location,
    /// A unit vector along it, as x and z.
    pub forward: [f64; 2],
    /// Half its width and its length, metres.
    pub half: [f64; 2],
}

/// The last moment at which a patch covered a point.
#[derive(Clone, Copy, Debug)]
pub(super) struct Moment {
    /// The number of the place before it, and the share of the way to the next.
    pub place: usize,
    pub share: f64,
    /// Metres to the right of the middle of the patch and ahead of it.
    pub at: [f64; 2],
    /// The patch still covers the point at the end of the way.
    pub stays: bool,
    /// The leg on which that was, among those of its cell, and where on it.
    leg: usize,
    u: f64,
}

/// A rectangle in metres from the origin of a way.
#[derive(Clone, Copy)]
struct Place {
    at: [f64; 2],
    forward: [f64; 2],
    half: [f64; 2],
}
impl Place {
    /// Across and along at the origin, and how they grow per metre of x and z.
    fn axes(&self) -> [[f64; 3]; 2] {
        let ([x, z], [fx, fz]) = (self.at, self.forward);
        [[fx * z - fz * x, fz, -fx], [-fx * x - fz * z, fx, fz]]
    }
    /// Radians from here to another heading.
    fn turn(&self, to: &Self) -> f64 {
        let ([ax, az], [bx, bz]) = (self.forward, to.forward);
        (az * bx - ax * bz).atan2(ax * bx + az * bz)
    }
    /// The middle of the arc to another place.
    fn halfway(&self, to: &Self) -> Self {
        let turn = self.turn(to);
        let [dx, dz] = [0, 1].map(|k| to.at[k] - self.at[k]);
        // The arc stands off its chord on the outer side.
        let bulge = 0.5 * (0.25 * turn).tan();
        let (sin, cos) = (0.5 * turn).sin_cos();
        let [fx, fz] = self.forward;
        Self {
            at: [
                self.at[0] + 0.5 * dx - bulge * dz,
                self.at[1] + 0.5 * dz + bulge * dx,
            ],
            forward: [fx * cos + fz * sin, fz * cos - fx * sin],
            half: [0, 1].map(|k| 0.5 * (self.half[k] + to.half[k])),
        }
    }
}

/// `c[0] + c[1] u + c[2] u²`.
type Curve = [f64; 3];
fn value([a, b, c]: Curve, u: f64) -> f64 {
    a + u * (b + u * c)
}
/// One curve and `t` times another.
#[inline]
fn plus(a: Curve, t: f64, b: Curve) -> Curve {
    [a[0] + t * b[0], a[1] + t * b[1], a[2] + t * b[2]]
}
/// Through the values at 0, 1/2 and 1.
fn through([a, b, c]: [f64; 3]) -> Curve {
    [a, 4. * b - 3. * a - c, 2. * (a + c) - 4. * b]
}
/// Something that a curve stays below from 0 to 1.
fn most(c: Curve) -> f64 {
    c[0].max(value(c, 1.)) + 0.25 * c[2].abs()
}
/// Where a curve goes through zero, as `t / c` and `a / t`. Not a number if it does not.
fn root([a, b, c]: Curve) -> f64 {
    -0.5 * (b + (b * b - 4. * a * c).sqrt().copysign(b))
}
/// The last moment before `u`, where the curve is above zero, at which it is not.
fn last_below([a, b, c]: Curve, u: f64) -> Option<f64> {
    let t = root([a, b, c]);
    let inside = |r: &f64| (0. ..=u).contains(r);
    // It mostly bends so little that the other one is far away.
    let other = if t.abs() > c.abs() {
        None
    } else {
        Some(t / c).filter(inside)
    };
    other
        .into_iter()
        .chain(Some(a / t).filter(inside))
        .reduce(f64::max)
}

/// The part of each row of a cell that lies between two edges of a patch, before and
/// after a leg, in texels from the beginning of the row.
struct Strip {
    /// The middle in the first row, and what each further row adds.
    middle: [f64; 2],
    down: [f64; 2],
    /// Texels per metre across the edges.
    scale: [f64; 2],
    /// From the middle to an edge, metres.
    half: f64,
}
impl Strip {
    /// All that lay between the edges at some time, if they are `more` metres further out.
    #[inline]
    fn row(&self, row: f64, more: f64) -> [f64; 2] {
        let part = |n: usize| {
            let (middle, half) = (
                self.middle[n] + row * self.down[n],
                (self.half + more) * self.scale[n],
            );
            (middle - half, middle + half)
        };
        let (a, b) = (part(0), part(1));
        [a.0.min(b.0), a.1.max(b.1)]
    }
}
/// The texels whose middle lies in two parts of a row.
#[inline]
fn texels(a: [f64; 2], b: [f64; 2]) -> Range<usize> {
    let whole = |v: f64| (v + 0.5).clamp(0., N as f64) as u32 as usize;
    let first = whole(a[0].max(b[0]) - 1e-9);
    first..whole(a[1].min(b[1]) + 1e-9).max(first)
}
/// What a leg does to a cell.
struct Cut<'a> {
    leg: &'a Leg,
    across: Strip,
    along: Strip,
    /// Where the first texel lies across and along the patch on its way, and what one
    /// further right and one further down add.
    first: [Curve; 2],
    right: [Curve; 2],
    down: [Curve; 2],
    /// The same for the first texel of a row, and those of the row that the patch may
    /// have covered, with what was asked for beside it.
    seen: [Curve; 2],
    met: Range<usize>,
}
impl Cut<'_> {
    #[inline]
    fn sees(&self, texel: usize) -> [Curve; 2] {
        let along = texel as f64;
        [
            plus(self.seen[0], along, self.right[0]),
            plus(self.seen[1], along, self.right[1]),
        ]
    }
}

/// A part of a way that a parabola follows.
struct Leg {
    /// The place where it begins, and how many steps it takes to other places.
    place: usize,
    steps: usize,
    /// Where between two places a leg of one step begins and how long it is.
    from: f64,
    span: f64,
    /// Across and along at the origin, and what a metre of x and of z adds.
    axes: [[Curve; 3]; 2],
    /// Half the width and the length.
    half: [Curve; 2],
    /// Least and greatest x and z that it reaches.
    bounds: [[f64; 2]; 2],
    /// Metres beside it for which it is asked.
    more: f64,
    /// It begins no earlier than the first place of the way, and it is the last of all.
    fresh: bool,
    last: bool,
}
impl Leg {
    /// From a place through one in the middle to another.
    fn new(place: usize, [from, span]: [f64; 2], [a, m, b]: [&Place; 3], more: f64) -> Self {
        let (first, second, third) = (a.axes(), m.axes(), b.axes());
        let (mut axes, mut half) = ([[[0.; 3]; 3]; 2], [[0.; 3]; 2]);
        for k in 0..2 {
            for n in 0..3 {
                axes[k][n] = through([first[k][n], second[k][n], third[k][n]]);
            }
            half[k] = through([a.half[k], m.half[k], b.half[k]]);
        }
        let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
        // Between those three places the arc stands off from the lines that join them.
        let stand = more + 0.1 * TURN * (b.at[0] - a.at[0]).hypot(b.at[1] - a.at[1]);
        for p in [a, m, b] {
            let reach = p.half[0].hypot(p.half[1]) + stand;
            for (k, [low, high]) in bounds.iter_mut().enumerate() {
                (*low, *high) = (low.min(p.at[k] - reach), high.max(p.at[k] + reach));
            }
        }
        Self {
            place,
            steps: 1,
            from,
            span,
            axes,
            half,
            bounds,
            more,
            fresh: false,
            last: false,
        }
    }
    /// Whether the patch passes a place at `u`, as far as anybody could see.
    fn passes(&self, place: &Place, u: f64) -> bool {
        const NEAR: f64 = 2e-4;
        let half = self.half.map(|c| value(c, u));
        let front = [0, 1].map(|k| place.at[k] + place.half[1] * place.forward[k]);
        let [middle, front] = [place.at, front].map(|p| self.seen(p).map(|c| value(c, u)));
        let off = [
            middle[0],
            middle[1],
            front[0],
            half[0] - place.half[0],
            half[1] - place.half[1],
        ];
        off.iter().all(|v| v.abs() < NEAR)
    }
    /// Where a point lies across and along the patch on its way.
    #[inline]
    fn seen(&self, [x, z]: [f64; 2]) -> [Curve; 2] {
        let [[a, ax, az], [b, bx, bz]] = &self.axes;
        [
            plus(plus(*a, x, *ax), z, *az),
            plus(plus(*b, x, *bx), z, *bz),
        ]
    }
    /// When a patch that is wider by `more` on both sides last covered a point that it
    /// sees like this, not later than `u`.
    fn last(&self, axes: [Curve; 2], more: f64, mut u: f64) -> Option<Moment> {
        // Its sides and its ends, how far away from the middle they are.
        let edges = [plus(self.half[0], more, [1., 0., 0.]), self.half[1]];
        // The edge that it lies beyond says when to look next. Each of the four can
        // go over it twice.
        for _ in 0..9 {
            let at = [value(axes[0], u), value(axes[1], u)];
            let beyond = |k: usize| at[k].abs() - value(edges[k], u) > ROUNDING;
            let k = if beyond(0) {
                0
            } else if beyond(1) {
                1
            } else {
                let gone = u * self.steps as f64;
                let whole = (gone as usize).min(self.steps - 1);
                let share = self.from + (gone - whole as f64) * self.span;
                return Some(Moment {
                    place: self.place + whole,
                    share,
                    at,
                    stays: self.last && u == 1.,
                    leg: 0,
                    u,
                });
            };
            let side = 1_f64.copysign(at[k]);
            let past = plus(
                [side * axes[k][0], side * axes[k][1], side * axes[k][2]],
                -1.,
                edges[k],
            );
            u = last_below(past, u)?;
        }
        None
    }
    /// Where the rows of the cell with this corner lie between its sides, or between its
    /// ends, on this leg or just when it is over.
    fn strip(&self, k: usize, [x, z]: [f64; 2], over: bool) -> Strip {
        /// A row that runs along an edge grows by this many metres per texel.
        const LEVEL: f64 = 1e-12;
        let [at, dx, dz] = self.axes[k];
        let ends = |c: Curve| {
            if over {
                [c.iter().sum(); 2]
            } else {
                [c[0], c.iter().sum()]
            }
        };
        let base = [0, 1, 2].map(|n| at[n] + x * dx[n] + (z + 0.5 * TEXEL) * dz[n]);
        let mut start = ends(base);
        let mut step = ends(dx).map(|v| v * TEXEL);
        let mut half = if over {
            value(self.half[k], 1.)
        } else {
            most(self.half[k])
        };
        if over {
            // Whoever is this close to the edge may be asked in vain.
            half -= 100. * ROUNDING;
        } else {
            // It bends beyond where it is before and after.
            half += 0.25 * (base[2].abs() + CELL * (dx[2].abs() + dz[2].abs())) + ROUNDING;
            if step[0] * step[1] <= 0. {
                // It turned through the direction of the rows.
                let off = step.map(|v| 0.5 * N as f64 * v);
                start = [start[0] + off[0], start[1] + off[1]];
                half += off[0].abs().max(off[1].abs());
                step = [0.; 2];
            }
        }
        let each = step.map(|v| 1. / v.abs().max(LEVEL).copysign(v));
        let down = ends(dz);
        Strip {
            middle: [0, 1].map(|n| -start[n] * each[n]),
            down: [0, 1].map(|n| -down[n] * TEXEL * each[n]),
            scale: each.map(f64::abs),
            half,
        }
    }
    /// What it does to the cell with this corner.
    fn cut(&self, corner: [f64; 2]) -> Cut<'_> {
        let first = self.seen(corner.map(|v| v + 0.5 * TEXEL));
        let [right, down] = [1, 2].map(|n| self.axes.map(|a| a[n].map(|v| v * TEXEL)));
        let [across, along] = [0, 1].map(|k| self.strip(k, corner, false));
        Cut {
            leg: self,
            across,
            along,
            first,
            right,
            down,
            seen: first,
            met: 0..0,
        }
    }
    /// How far from its sides the patch had a point between them at most, metres, or
    /// `known` if that is about as much. Less than zero if it stayed beside it.
    fn depth(&self, point: [f64; 2], known: f64) -> f64 {
        /// Nobody sees so little of a texel.
        const LITTLE: f64 = 0.02 * TEXEL;
        let ([across, along], [half, long]) = (self.seen(point), self.half);
        let (from, to) = (across[0], value(across, 1.));
        let beside = if from * to > 0. {
            from.abs().min(to.abs())
        } else {
            0.
        };
        if most(half) - beside + 0.25 * across[2].abs() < known + LITTLE
            || !self.nears(&[across, along], 0.)
        {
            return known;
        }
        // It is deepest where it turns, or as the patch comes and goes.
        let (mut depth, mut sides) = (known, [false; 2]);
        let mut look = |u: f64| {
            let on = (0. ..=1.).contains(&u) && value(along, u).abs() <= value(long, u) + ROUNDING;
            if on {
                let at = value(across, u);
                depth = depth.max(value(half, u) - at.abs());
                sides[usize::from(at > 0.)] = true;
            }
            on
        };
        let whole = [look(0.), look(1.)] == [true; 2];
        look(-0.5 * across[1] / across[2]);
        if !whole {
            for end in [1., -1.] {
                let past = plus([end * along[0], end * along[1], end * along[2]], -1., long);
                let t = root(past);
                look(t / past[2]);
                look(past[0] / t);
            }
        }
        // The middle went over it.
        if sides == [true; 2] {
            depth.max(value(half, 0.5))
        } else {
            depth
        }
    }
    /// Whether the patch comes within `round` metres of a point that it sees like this.
    fn nears(&self, axes: &[Curve; 2], round: f64) -> bool {
        let near = |[a, b, c]: Curve, half: Curve, more: f64| {
            // It leaves the line between its ends by a quarter of `c` at most.
            let end = a + b + c;
            let reach = most(half) + more + round + 0.25 * c.abs() + ROUNDING;
            a.min(end) <= reach && a.max(end) >= -reach
        };
        near(axes[1], self.half[1], 0.) && near(axes[0], self.half[0], self.more)
    }
    /// Whether it comes near a cell.
    fn meets(&self, corner: [f64; 2]) -> bool {
        self.nears(&self.seen(corner.map(|v| v + 0.5 * CELL)), ROUND)
    }
}

/// Where a patch went, from the first of some places to the last.
pub(super) struct Way {
    /// The cell whose corner it counts from. Wherever that is, all else is the same.
    origin: Key,
    legs: Vec<Leg>,
    /// Metres beside it for which it is asked.
    more: f64,
}
impl Way {
    /// A patch that stays has one place. Points are asked for up to `more` metres
    /// beside it. What it did before the `first` place only tells how far it got into a
    /// texel.
    pub fn new(places: &[Rect], first: usize, more: f64) -> Self {
        let origin = places.last().map_or([0; 2], |p| p.centre.cell);
        let corner = Location::at_cell(origin[0], origin[1]);
        let place = |r: &Rect| {
            let [x, _, z] = r.centre.relative_to(corner);
            Place {
                at: [x, z],
                forward: r.forward,
                half: r.half,
            }
        };
        let places: Vec<Place> = places.iter().map(place).collect();
        let mut legs = Vec::with_capacity(places.len());
        let last = places.len() - 1;
        if first > 0 {
            join(&mut legs, &places, 0..first, more);
        }
        if first < last || last == 0 {
            join(&mut legs, &places, first..last, more);
        }
        if let Some(leg) = legs.last_mut() {
            leg.last = true;
        }
        for leg in &mut legs {
            leg.fresh = leg.last || leg.place >= first;
        }
        Self { origin, legs, more }
    }
    /// The cells that the patch may have touched since its first place, each once.
    pub fn cells(&self) -> Vec<Key> {
        let mut all: Vec<[i64; 2]> = Vec::new();
        for leg in self.legs.iter().filter(|leg| leg.fresh) {
            let [xs, zs] = leg.bounds.map(|b| b.map(|v| (v / CELL).floor() as i64));
            all.extend((zs[0]..=zs[1]).flat_map(|z| (xs[0]..=xs[1]).map(move |x| [z, x])));
        }
        all.sort_unstable();
        all.dedup();
        all.into_iter()
            .map(|[z, x]| add(self.origin, x.into(), z.into()))
            .collect()
    }
    /// What it did in one of them after the other, see [`Over::go`].
    pub fn over(&self) -> Over<'_> {
        Over {
            way: self,
            first: [0.; 2],
            row: 0.,
            legs: vec![],
            cuts: vec![],
            end: None,
        }
    }
}
/// Add the way through some places, on few legs.
fn join(legs: &mut Vec<Leg>, places: &[Place], Range { start, end }: Range<usize>, more: f64) {
    let (a, b, steps) = (&places[start], &places[end], end - start);
    let middle = start + steps / 2;
    if steps < 2 {
        return bend(legs, start, [0., 1.], a, b, more);
    }
    // One leg takes equal steps, on a parabola.
    if steps % 2 == 0 && a.turn(b).abs() <= TURN {
        let leg = Leg {
            steps,
            ..Leg::new(start, [0., 1.], [a, &places[middle], b], more)
        };
        if (1..steps).all(|k| leg.passes(&places[start + k], k as f64 / steps as f64)) {
            return legs.push(leg);
        }
    }
    join(legs, places, start..middle, more);
    join(legs, places, middle..end, more);
}
/// Add the arc from one place to another in parts that turn little.
fn bend(
    legs: &mut Vec<Leg>,
    place: usize,
    [from, span]: [f64; 2],
    a: &Place,
    b: &Place,
    more: f64,
) {
    if a.turn(b).abs() <= TURN || span < 1e-3 {
        legs.push(Leg::new(place, [from, span], [a, &a.halfway(b), b], more));
        return;
    }
    let (m, half) = (a.halfway(b), 0.5 * span);
    bend(legs, place, [from, half], a, &m, more);
    bend(legs, place, [from + half, half], &m, b, more);
}

/// The part of a way that may have touched a cell, seen from one row of it.
pub(super) struct Over<'a> {
    way: &'a Way,
    /// The middle of its first texel.
    first: [f64; 2],
    row: f64,
    legs: Vec<&'a Leg>,
    /// What those did to it that are fresh.
    cuts: Vec<Cut<'a>>,
    /// What the patch covers when all is over.
    end: Option<[Strip; 2]>,
}
impl Over<'_> {
    /// Go to a cell.
    pub fn go(&mut self, cell: Key) {
        let way = self.way;
        let corner = [0, 1].map(|k| (cell[k] - way.origin[k]) as f64 * CELL);
        self.legs.clear();
        self.legs
            .extend(way.legs.iter().filter(|leg| leg.meets(corner)));
        self.cuts.clear();
        self.cuts.extend(
            self.legs
                .iter()
                .filter(|leg| leg.fresh)
                .map(|leg| leg.cut(corner)),
        );
        self.end = way
            .legs
            .last()
            .map(|leg| [0, 1].map(|k| leg.strip(k, corner, true)));
        (self.first, self.row) = (corner.map(|v| v + 0.5 * TEXEL), 0.);
    }
    /// Go to a row, and tell which of its texels the patch may have gone over. If it is
    /// not `gone` from the end of its way, without those that it still covers.
    pub fn row(&mut self, row: usize, gone: bool) -> impl Iterator<Item = usize> + use<> {
        let down = row as f64;
        self.row = down;
        let (mut least, mut most) = (N, 0);
        for cut in &mut self.cuts {
            cut.met = texels(cut.along.row(down, 0.), cut.across.row(down, self.way.more));
            if !cut.met.is_empty() {
                (least, most) = (least.min(cut.met.start), most.max(cut.met.end));
                cut.seen = [
                    plus(cut.first[0], down, cut.down[0]),
                    plus(cut.first[1], down, cut.down[1]),
                ];
            }
        }
        let all = least..most.max(least);
        let end = self.end.as_ref().filter(|_| !gone && !all.is_empty());
        let under = end.map_or(N..N, |[across, along]| {
            texels(across.row(down, 0.), along.row(down, 0.))
        });
        let after = under.end.max(all.start)..all.end;
        (all.start..under.start.min(all.end)).chain(after)
    }
    /// It did not come there.
    pub fn is_empty(&self) -> bool {
        self.cuts.is_empty()
    }
    /// When the patch, or one that is wider by `more` on both sides, last covered the
    /// middle of a texel of the row. None if it did not since its first place.
    pub fn last(&self, texel: usize, more: f64) -> Option<Moment> {
        self.search(texel, more, self.cuts.len(), 1.)
    }
    /// The same for a patch that is narrower than the one which gave this moment.
    pub fn before(&self, texel: usize, more: f64, moment: &Moment) -> Option<Moment> {
        self.search(texel, more, moment.leg + 1, moment.u)
    }
    /// Look on the first `legs`, and on the last of them not later than `u`.
    #[inline]
    fn search(&self, texel: usize, more: f64, legs: usize, u: f64) -> Option<Moment> {
        let mut u = u;
        for (leg, cut) in self.cuts[..legs].iter().enumerate().rev() {
            let from = std::mem::replace(&mut u, 1.);
            if !cut.met.contains(&texel) {
                continue;
            }
            if let Some(m) = cut.leg.last(cut.sees(texel), more, from) {
                return Some(Moment { leg, ..m });
            }
        }
        None
    }
    /// Where the middle of a texel of the row lies across and along the patch at the end
    /// of its way, metres.
    pub fn at_end(&self, texel: usize) -> [f64; 2] {
        let leg = self.way.legs.last().expect("a way has a leg");
        leg.seen(self.point(texel)).map(|c| value(c, 1.))
    }
    /// The middle of a texel of the row, in metres from the origin of the way.
    fn point(&self, texel: usize) -> [f64; 2] {
        [
            self.first[0] + texel as f64 * TEXEL,
            self.first[1] + self.row * TEXEL,
        ]
    }
    /// How far the patch got into a texel of the row from its side, as a share of it. So
    /// an edge that runs across the grid has no steps.
    pub fn share(&self, texel: usize) -> f64 {
        let point = self.point(texel);
        let depth = self
            .legs
            .iter()
            .rev()
            .fold(f64::NEG_INFINITY, |known, leg| leg.depth(point, known));
        (0.5 + depth / TEXEL).clamp(0., 1.)
    }
}
