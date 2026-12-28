//! How wind carries what is in the air. What leaves a cell through a face comes into the
//! next one, so nothing gets lost however long the air is stirred. One way goes after
//! the other, each sharp but never beyond what is there (monotonized central slopes, van
//! Leer 1977, as in the cloud model of Stevens and others 2005). In between, air piles
//! up in some cells and thins out in others. Each cell keeps count of that, so that even
//! air stays even (Easter 1993).
use super::{Cell, MASS, Shape, Still};
use rayon::prelude::*;

/// Of its air a cell loses at most this share in one part of a step, all three ways taken
/// together. So something is left in it whichever way goes first.
const LEAVES: f32 = 0.9;
/// A wind that is too fast for so many parts is slowed down everywhere.
const PARTS: f32 = 12.;

/// Air that goes through the faces of each cell to the east, to the north and below,
/// kg/(m2 s). As much comes in as goes out.
#[derive(Default)]
pub(super) struct Flows {
    pub east: Vec<f32>,
    pub north: Vec<f32>,
    pub up: Vec<f32>,
}
impl Flows {
    pub fn new(cells: usize) -> Self {
        let none = || vec![0.; cells];
        Self {
            east: none(),
            north: none(),
            up: none(),
        }
    }
}

/// Moves all that is in `air` on by `dt` seconds. `next` is room, and `first` says which
/// way goes first: that should change from step to step.
pub(super) fn carry(
    shape: &Shape,
    still: &[Still],
    flows: &Flows,
    dt: f32,
    first: bool,
    air: &mut Vec<Cell>,
    next: &mut Vec<Cell>,
) {
    let (n, wrap, cell) = (shape.side, shape.side - 1, shape.cell as f32);
    let area = n * n;
    let across = |k: usize| 1. / (still[k].density * cell);
    // The largest share of the air at rest that leaves a cell in a second.
    let out = |low: f32, high: f32| high.max(0.) + (-low).max(0.);
    let level = |k: usize| {
        let (flat, up) = (across(k), 1. / still[k].mass());
        let [east, north, below] =
            [&flows.east, &flows.north, &flows.up].map(|f| &f[k * area..][..area]);
        let over = flows.up.get((k + 1) * area..(k + 2) * area);
        (0..area).fold(0f32, |most, at| {
            let west = (at & !wrap) + ((at + wrap) & wrap);
            let south = (at + area - n) & (area - 1);
            let leaves = flat * (out(east[west], east[at]) + out(north[south], north[at]))
                + up * out(below[at], over.map_or(0., |over| over[at]));
            most.max(leaves)
        })
    };
    let most = (0..shape.levels)
        .into_par_iter()
        .map(level)
        .reduce(|| 0., f32::max);
    let parts = (dt * most / LEAVES).ceil().clamp(1., PARTS);
    let dt = (dt / parts).min(LEAVES / most.max(1e-9));
    for part in 0..parts as usize {
        let forth = first ^ (part % 2 == 1);
        for way in if forth { [0, 1, 2] } else { [2, 1, 0] } {
            let from = &*air;
            next.par_chunks_mut(area).enumerate().for_each_init(
                || [vec![[0f32; 8]; n], vec![[0f32; 8]; n]],
                |rows, (k, into)| {
                    let level = &from[k * area..][..area];
                    match way {
                        0 => east(
                            level,
                            into,
                            &flows.east[k * area..][..area],
                            n,
                            dt * across(k),
                        ),
                        1 => {
                            let flows = &flows.north[k * area..][..area];
                            north(level, into, flows, n, dt * across(k), rows);
                        }
                        _ => up(from, into, &flows.up, k, still, dt),
                    }
                },
            );
            std::mem::swap(air, next);
        }
    }
}

fn east(level: &[Cell], into: &mut [Cell], flows: &[f32], n: usize, part: f32) {
    let wrap = n - 1;
    let rows = level.chunks_exact(n).zip(into.chunks_exact_mut(n));
    for ((row, into), flows) in rows.zip(flows.chunks_exact(n)) {
        let at = |i: usize| {
            let four = [i + wrap, i, i + 1, i + 2].map(|i| &row[i & wrap]);
            face(flows[i] * part, four, [1.; 2])
        };
        let mut west = at(wrap);
        for i in 0..n {
            let east = at(i);
            into[i] = moved(&row[i], &west, &east, 1.);
            west = east;
        }
    }
}
fn north(
    level: &[Cell],
    into: &mut [Cell],
    flows: &[f32],
    n: usize,
    part: f32,
    rows: &mut [Vec<Cell>; 2],
) {
    let wrap = n - 1;
    let [south, north] = rows;
    let faces = |j: usize, to: &mut [Cell]| {
        let [a, b, c, d] = [j + wrap, j, j + 1, j + 2].map(|j| &level[(j & wrap) * n..][..n]);
        let flows = &flows[j * n..][..n];
        for i in 0..n {
            let four = [&a[i], &b[i], &c[i], &d[i]];
            to[i] = face(flows[i] * part, four, [1.; 2]);
        }
    };
    faces(wrap, south);
    for j in 0..n {
        faces(j, north);
        for i in 0..n {
            into[j * n + i] = moved(&level[j * n + i], &south[i], &north[i], 1.);
        }
        std::mem::swap(south, north);
    }
}
fn up(air: &[Cell], into: &mut [Cell], flows: &[f32], k: usize, still: &[Still], dt: f32) {
    let (area, levels) = (into.len(), still.len());
    // The face below a level. None at the ground, and none at the top.
    let faces = |k: usize| {
        (k > 0 && k < levels).then(|| {
            let level = |k: usize| &air[k * area..][..area];
            let four = [
                level(k.saturating_sub(2)),
                level(k - 1),
                level(k),
                level((k + 1).min(levels - 1)),
            ];
            let mass = [still[k - 1].mass(), still[k].mass()];
            (four, mass, &flows[k * area..][..area])
        })
    };
    let at = |face_at: &Option<Faces>, i: usize| match face_at {
        Some((four, mass, flows)) => face(flows[i] * dt, four.map(|level| &level[i]), *mass),
        None => [0.; 8],
    };
    let (low, high, mass) = (faces(k), faces(k + 1), still[k].mass());
    let level = &air[k * area..][..area];
    for (i, into) in into.iter_mut().enumerate() {
        *into = moved(&level[i], &at(&low, i), &at(&high, i), mass);
    }
}

/// The levels next to the faces between two of them, the masses of those two and what flows
/// through each face.
type Faces<'a> = ([&'a [Cell]; 4], [f32; 2], &'a [f32]);

/// What goes with a `flow` through the face between the middle two of four cells, of
/// which each has `mass` when it is at rest.
#[inline]
fn face(flow: f32, [a, b, c, d]: [&Cell; 4], mass: [f32; 2]) -> Cell {
    let (before, from, after, mass) = if flow >= 0. {
        (a, b, c, mass[0])
    } else {
        (d, c, b, mass[1])
    };
    let half = 0.5 * (1. - (flow.abs() / (from[MASS] * mass)).min(1.));
    let mut goes = [0f32; 8];
    for f in 0..8 {
        let (x, y) = (from[f] - before[f], after[f] - from[f]);
        let mean = 0.5 * (x + y);
        let least = 2. * x.abs().min(y.abs());
        let slope = mean.abs().min(least).copysign(mean);
        let slope = if x * y > 0. { slope } else { 0. };
        goes[f] = flow * (from[f] + half * slope);
    }
    goes[MASS] = flow;
    goes
}
/// What a cell is after some came in and some went out.
#[inline]
fn moved(cell: &Cell, comes: &Cell, goes: &Cell, mass: f32) -> Cell {
    let was = cell[MASS] * mass;
    // Never empty, see `LEAVES`.
    let is = was + comes[MASS] - goes[MASS];
    let mut now = [0f32; 8];
    for f in 0..8 {
        now[f] = (cell[f] * was + comes[f] - goes[f]) / is;
    }
    now[MASS] = is / mass;
    now
}
