//! From one level to the next. A tile takes the level above it, keeps every
//! river that is large there, and solves the land between those rivers again
//! with cells half as long. The solution is a fixed number of steps that each
//! look one cell far, so a margin of that many cells makes a tile the same
//! whichever neighbour came first.
use crate::terrain::globe::*;
use crate::terrain::keep::{Keep, spread};
use crate::terrain::law::{self, Ground};
use crate::terrain::noise::{self, hash, unit};
use crate::terrain::sphere::*;
use crate::terrain::store::Globe;
use std::collections::BTreeSet;
use std::sync::Arc;

pub const SIDE: usize = 128;
/// Rivers draining at least this many cells keep their course for good.
const KEEP: f32 = 4.;
/// Rounds of "climb, then count catchments", and steps in each half.
const ROUNDS: usize = 2;
const CLIMB: usize = 10;
const COUNT: usize = 10;
/// Two more cells for the paths of the rivers that stay.
pub const MARGIN: usize = ROUNDS * (CLIMB + COUNT) + 4;
const _: () = assert!(MARGIN.is_multiple_of(2));
/// Spacing in cells of the lattice that carries causes and slow noise.
const COARSE: i32 = 8;
const VOID: u8 = 255;
/// Far below any silt.
const DRY: f32 = -1e3;
/// Slope at which silt spreads into the sea from a delta. It steepens with
/// depth, so that a front ends at the foot of the drowned valley and does not
/// fill a canyon.
fn front(brim: f32) -> f32 {
    0.02 + 2.2e-5 * brim.min(0.).powi(2)
}

pub struct Tile {
    pub flow: Vec<Flow>,
    /// Mean height of the ground in each cell, finer land included.
    pub mean: Vec<f32>,
    /// Only at the last level, for the step to single cells.
    pub ground: Vec<Ground>,
}
/// Cells that no climb reached, margins included, to watch the method.
pub static LOST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Level, face, column and row of a tile.
pub type Key = (u8, u8, i32, i32);
/// Tiles in memory, each half a megabyte or one. A new place needs about 90.
const ROOM: usize = 400;

pub struct World {
    pub globe: Arc<Globe>,
    tiles: Keep<Key, Tile>,
}

/// A square of cells around a tile, with every cell's true address.
struct Window {
    level: u8,
    side: usize,
    /// None behind a corner of the cube.
    id: Vec<Option<(Id, Turn)>>,
}
impl Window {
    fn new(s: &Sphere, level: u8, face: u8, from: [i32; 2], side: usize) -> Self {
        let id = (0..side * side)
            .map(|k| {
                s.resolve(Id {
                    level,
                    face,
                    i: from[0] + (k % side) as i32,
                    j: from[1] + (k / side) as i32,
                })
            })
            .collect();
        Self { level, side, id }
    }
}

pub fn step(side: usize) -> [isize; 8] {
    DIRS.map(|[x, y]| x as isize + y as isize * side as isize)
}

impl World {
    pub fn new(globe: Arc<Globe>) -> Self {
        Self {
            globe,
            tiles: Keep::new(ROOM),
        }
    }
    pub fn held(&self) -> usize {
        self.tiles.len()
    }

    pub fn tile(&self, level: u8, face: u8, x: i32, y: i32) -> Arc<Tile> {
        self.tiles
            .get((level, face, x, y), || self.make(level, face, x, y))
    }

    /// The tiles under a square window of cells no wider than a tile.
    pub(crate) fn under(
        &self,
        level: u8,
        face: u8,
        from: [i32; 2],
        side: usize,
    ) -> impl Iterator<Item = Key> {
        let ends = from.map(|v| [v, v + side as i32 - 1]);
        (0..4).filter_map(move |k| {
            let (c, _) = self.globe.sphere.resolve(Id {
                level,
                face,
                i: ends[0][k & 1],
                j: ends[1][k >> 1],
            })?;
            Some((level, c.face, c.i / SIDE as i32, c.j / SIDE as i32))
        })
    }

    /// Makes some tiles and everything above them that is missing, level by
    /// level on several threads. Else whoever asks first makes one after the
    /// other.
    pub fn ready(&self, want: impl IntoIterator<Item = Key>, threads: usize) {
        let mut level: BTreeSet<Key> = want.into_iter().filter(|k| !self.tiles.has(k)).collect();
        let mut all = Vec::new();
        while let Some(&(l, ..)) = level.first() {
            let up = l - 1;
            let next = level
                .iter()
                .filter(|_| up > self.globe.level)
                .flat_map(|&(_, f, x, y)| {
                    self.under(
                        up,
                        f,
                        [x, y].map(|t| (t * SIDE as i32 - MARGIN as i32) / 2 - 1),
                        SIDE / 2 + MARGIN + 2,
                    )
                })
                .filter(|k| !self.tiles.has(k))
                .collect();
            all.push(
                std::mem::replace(&mut level, next)
                    .into_iter()
                    .collect::<Vec<_>>(),
            );
        }
        for level in all.iter().rev() {
            spread(level, threads, |&(l, f, x, y)| {
                self.tile(l, f, x, y);
            });
        }
    }

    /// Nodes of a level at the cells of a window, directions turned to it.
    fn gather(&self, w: &Window) -> Vec<Flow> {
        let g = &self.globe;
        let mut last: Option<((u8, i32, i32), Arc<Tile>)> = None;
        w.id.iter()
            .map(|c| {
                let Some((id, turn)) = *c else {
                    return Flow {
                        to: VOID,
                        ..Flow::default()
                    };
                };
                let mut f = if w.level == g.level {
                    g.flow(index(id))
                } else {
                    let s = SIDE as i32;
                    let key = (id.face, id.i / s, id.j / s);
                    if last.as_ref().is_none_or(|l| l.0 != key) {
                        last = Some((key, self.tile(w.level, key.0, key.1, key.2)));
                    }
                    last.as_ref().expect("set just above").1.flow
                        [((id.j % s) * s + id.i % s) as usize]
                };
                f.to = turn_dir(f.to, turn.back());
                f
            })
            .collect()
    }

    pub fn make(&self, level: u8, face: u8, x: i32, y: i32) -> Tile {
        self.solve(level, face, [x, y].map(|t| t * SIDE as i32))
    }

    /// A square whose first cell has two even numbers.
    pub fn solve(&self, level: u8, face: u8, corner: [i32; 2]) -> Tile {
        let g = &self.globe;
        let sphere = &g.sphere;
        let side = SIDE + 2 * MARGIN;
        let from = corner.map(|v| v - MARGIN as i32);
        let w = Window::new(sphere, level, face, from, side);
        // The level above, with one more cell around.
        let up = Window::new(
            sphere,
            level - 1,
            face,
            from.map(|v| v / 2 - 1),
            side / 2 + 2,
        );
        let above = self.gather(&up);
        let h = pitch(level);
        let own = (h * h) as f32;
        let n = side * side;
        let near = step(side);
        let near_up = step(up.side);

        // Ground, hashes and distances of each cell, from its true address.
        let mut ground = vec![Ground::default(); n];
        let mut key = vec![0u64; n];
        let mut far = vec![[0f32; 4]; n];
        for f in 0..6u8 {
            let mut lo = [i32::MAX; 2];
            let mut hi = [i32::MIN; 2];
            for (id, _) in w.id.iter().flatten().filter(|c| c.0.face == f) {
                (lo[0], lo[1], hi[0], hi[1]) = (
                    lo[0].min(id.i),
                    lo[1].min(id.j),
                    hi[0].max(id.i),
                    hi[1].max(id.j),
                );
            }
            if lo[0] > hi[0] {
                continue;
            }
            let lattice = Lattice::new(g, level, f, lo, hi);
            let t = [0, 1].map(|a| Metric::new(level, lo[a], (hi[a] - lo[a] + 1) as usize));
            for k in 0..n {
                let Some((id, turn)) = w.id[k].filter(|c| c.0.face == f) else {
                    continue;
                };
                key[k] = noise::of(g.seed ^ 3, id);
                let (a, b) = ((id.i - lo[0]) as usize, (id.j - lo[1]) as usize);
                let p = sphere.turned(crate::terrain::sphere::from_tangents(
                    f, t[0].t[a], t[1].t[b],
                ));
                ground[k] = law::ground(
                    g.seed,
                    p,
                    &lattice.at(id.i, id.j),
                    COARSE as f64 * 4. * h,
                    h,
                );
                let [mut a, mut b, mut c] = Metric::at(&t[0], a, &t[1], b);
                if turn.0 & 1 == 1 {
                    (a, b, c) = (b, a, -c);
                }
                far[k] = [a, a + b + c, b, a + b - c].map(|v| (v.sqrt() * h) as f32);
            }
        }
        // Paths of equal length differ a little from pair to pair.
        let uneven: Vec<[f32; 4]> = (0..n)
            .map(|k| {
                std::array::from_fn(|d| {
                    let m = k as isize + near[d];
                    if m < 0 || m >= n as isize {
                        1.
                    } else {
                        0.75 + 0.5 * unit(hash(key[k] ^ key[m as usize], 0)) as f32
                    }
                })
            })
            .collect();

        // Rivers that stay, cell by cell of the level above.
        let mut flow = vec![Flow::default(); n];
        let mut held = vec![false; n];
        let mut guess = vec![own; n];
        let edge =
            |k: usize| k.is_multiple_of(side) || k % side == side - 1 || k < side || k >= n - side;
        let inner = up.side - 2;
        let least = KEEP * 4. * own;
        for q in 0..inner {
            for p in 0..inner {
                let k = (q + 1) * up.side + p + 1;
                let f = above[k];
                let child = |v: [i32; 2]| {
                    (2 * q + (v[1] > 0) as usize) * side + 2 * p + (v[0] > 0) as usize
                };
                if f.to == VOID || f.to == DEEP {
                    continue;
                }
                let me = noise::of(
                    g.seed ^ 4,
                    up.id[k]
                        .expect("cells behind a corner are void and skipped above")
                        .0,
                );
                // Where the river crosses to the next cell: left or right half
                // of a shared side, or the shared corner. Bends are cut on
                // their inner side, so that a river loses the angles of the
                // coarse grid, and straight reaches wander.
                let gate = |d: u8, next: u8, h: u64| -> [i32; 2] {
                    let v = DIRS[d as usize];
                    if d & 1 == 1 {
                        return v;
                    }
                    let l = DIRS[((d + if left(d, next, h) { 2 } else { 6 }) & 7) as usize];
                    [v[0] + l[0], v[1] + l[1]]
                };
                let beyond = if f.to < 8 {
                    above[(k as isize + near_up[f.to as usize]) as usize].to
                } else {
                    VOID
                };
                let out = if f.to == SINK {
                    child(DIRS[(2 * (me & 3) + 1) as usize])
                } else {
                    child(gate(f.to, beyond, me))
                };
                let stay = f.area >= least || f.to == SINK;
                guess[out] = f.area;
                if !stay {
                    continue;
                }
                flow[out] = f;
                held[out] = true;
                if beyond == DEEP && !edge(out) {
                    // The canyon ends on the deep floor.
                    let into = (out as isize + near[f.to as usize]) as usize;
                    let z = ground[into].top.min(f.z - 1.);
                    let z = if held[into] { z.min(flow[into].z) } else { z };
                    held[into] = true;
                    flow[into] = Flow {
                        z,
                        to: DEEP,
                        ..Flow::default()
                    };
                }
                for d in 0..8u8 {
                    let m = (k as isize + near_up[d as usize]) as usize;
                    let e = above[m];
                    if e.to != (d + 4) & 7 || e.area < least {
                        continue;
                    }
                    let them = noise::of(
                        g.seed ^ 4,
                        up.id[m].expect("nothing flows in from behind a corner").0,
                    );
                    // Same gate, seen from the cell below.
                    let v = gate(e.to, f.to, them);
                    let back = DIRS[e.to as usize];
                    let into = child([v[0] - 2 * back[0], v[1] - 2 * back[1]]);
                    if into == out {
                        continue;
                    }
                    let z = f.z + (0.4 + 0.2 * unit(hash(them, 9)) as f32) * (e.z - f.z);
                    let brim = if f.brim > DRY {
                        f.brim.max(0.5 * (f.brim + e.brim))
                    } else {
                        e.brim
                    };
                    let t = &mut flow[into];
                    if held[into] {
                        t.z = t.z.min(z);
                        t.area += e.area;
                        t.water += e.water;
                        t.load += e.load;
                    } else {
                        let to = near
                            .iter()
                            .position(|&s| into as isize + s == out as isize)
                            .expect("both cells lie in the same block of four")
                            as u8;
                        *t = Flow { z, to, brim, ..e };
                        held[into] = true;
                    }
                    guess[into] = t.area;
                }
            }
        }

        // A river that slips through a corner would stay a straight diagonal
        // for ever. Let it step aside through a cell that no river uses.
        for q in 1..inner - 1 {
            for p in 1..inner - 1 {
                let k = (q + 1) * up.side + p + 1;
                let f = above[k];
                if f.to >= 8 || f.to & 1 == 0 || f.area < least {
                    continue;
                }
                let v = DIRS[f.to as usize];
                let out = (2 * q + (v[1] > 0) as usize) * side + 2 * p + (v[0] > 0) as usize;
                let me = hash(
                    noise::of(
                        g.seed ^ 4,
                        up.id[k]
                            .expect("cells behind a corner are void and skipped above")
                            .0,
                    ),
                    17,
                );
                let into = (out as isize + near[f.to as usize]) as usize;
                if me & 3 == 0 || !held[into] || flow[out].to != f.to {
                    continue;
                }
                let beyond = above[(k as isize + near_up[f.to as usize]) as usize].to;
                let first = if left(f.to, beyond, me >> 3) { 1 } else { 7 };
                for d in [first, 8 - first].map(|t| (f.to + t) & 7) {
                    let m = (out as isize + near[d as usize]) as usize;
                    if held[m] || w.id[m].is_none() || ground[m].deep() {
                        continue;
                    }
                    held[m] = true;
                    let on = near
                        .iter()
                        .position(|&s| m as isize + s == into as isize)
                        .expect("a step aside stays next to the way ahead")
                        as u8;
                    flow[m] = Flow {
                        z: 0.5 * (flow[out].z + flow[into].z),
                        to: on,
                        ..f
                    };
                    flow[out].to = d;
                    guess[m] = f.area;
                    break;
                }
            }
        }

        // Silt around deltas as the level above has it, between its cells.
        let silted: Vec<f32> = (0..n)
            .map(|k| {
                let (x, y) = (k % side, k / side);
                let (p, q) = (x / 2 + 1, y / 2 + 1);
                let (a, b) = (
                    if x & 1 == 1 { p + 1 } else { p - 1 },
                    if y & 1 == 1 { q + 1 } else { q - 1 },
                );
                let at = |p: usize, q: usize| above[q * up.side + p].brim.max(DRY);
                let v = 0.5625 * at(p, q) + 0.1875 * (at(a, q) + at(p, b)) + 0.0625 * at(a, b);
                if w.id[k].is_none() || v < 0.5 * DRY {
                    f32::MIN
                } else {
                    v
                }
            })
            .collect();

        // The land between them.
        let mut z = vec![f32::MAX; n];
        let mut count = guess;
        let mut load = vec![0f32; n];
        let free: Vec<usize> = (0..n)
            .filter(|&k| !held[k] && w.id[k].is_some() && !ground[k].deep() && !edge(k))
            .collect();
        for k in 0..n {
            if held[k] {
                z[k] = flow[k].z;
            } else if w.id[k].is_some() && ground[k].deep() {
                z[k] = ground[k].top;
                flow[k] = Flow {
                    z: z[k],
                    to: DEEP,
                    ..Flow::default()
                };
            } else {
                let (p, q) = ((k % side) / 2, (k / side) / 2);
                flow[k] = Flow {
                    to: VOID,
                    pool: above[(q + 1) * up.side + p + 1].pool,
                    ..Flow::default()
                };
                load[k] = ground[k].lift.max(0.);
            }
        }

        let start = z.clone();
        // What a cell does in the climb: nothing, look for its way out, or keep
        // a river in its bed. Cells at the edge of the window stay as they are.
        const FREE: u8 = 1;
        const RIVER: u8 = 2;
        let mut kind = vec![0u8; n];
        // Steepest that the bed of a river may stand above the land beside it.
        let mut bank = vec![0f32; n];
        let mut rivers: Vec<u32> = Vec::new();
        for &k in &free {
            kind[k] = FREE;
        }
        for k in (0..n).filter(|&k| held[k] && flow[k].to < 8 && !edge(k)) {
            let d = flow[k].to as usize;
            let m = (k as isize + near[d]) as usize;
            let fall = if start[m] < f32::MAX {
                (start[k] - start[m]).max(0.)
            } else {
                0.
            };
            (kind[k], bank[k]) = (RIVER, fall / far[k][d & 3]);
            rivers.push(k as u32);
        }
        // News travels one cell a step. With `left` steps to go only cells this
        // close to the tile can still reach it.
        let ring: Vec<u8> = (0..n)
            .map(|k| {
                let (x, y) = (k % side, k / side);
                x.min(y).min(side - 1 - x).min(side - 1 - y) as u8
            })
            .collect();
        let matters = |k: usize, left: usize| ring[k] as usize + left >= MARGIN - 3;
        let own: Vec<[f32; 3]> = ground
            .iter()
            .map(|g| [own, own * g.runoff, own * g.lift * 1e-3])
            .collect();
        let mut slope = vec![law::Slope::default(); n];
        let mut steep = vec![0f32; n];
        let mut lost = 0;
        // What a river hands on to the land that drains to it: half the width
        // of flat valley floor still left, the height of its silt, and the
        // level of the sea or lake it ends in.
        let mut hand: Vec<[f32; 3]> = flow.iter().map(|f| [0., f.brim, f.pool]).collect();
        for &k in &rivers {
            let k = k as usize;
            let v = ground[k]
                .valley(flow[k].area, start[k])
                .max(ground[k].trough(flow[k].area, start[k]));
            // The foot of the hills takes a part of it, see `foot`.
            hand[k][0] = v + 1.2 * (h as f32 - foot(v, h as f32) * h as f32);
        }
        for k in (0..n).filter(|&k| flow[k].to == SINK) {
            hand[k][0] = 0.06 * flow[k].area.sqrt(); // a playa
        }
        // Only cells beside one that changed in the last step can change in
        // this one. All of a step sees the state before it.
        let mut changed: Vec<u32> = Vec::with_capacity(n);
        let mut list: Vec<u32> = Vec::with_capacity(n);
        let mut mark = vec![0u32; n];
        let mut tick = 0;

        for round in 0..ROUNDS {
            let later = (ROUNDS - 1 - round) * (CLIMB + COUNT + 1);
            for &k in free
                .iter()
                .filter(|&&k| matters(k, later + COUNT + 1 + CLIMB))
            {
                slope[k] = ground[k].slope(count[k], load[k]);
                steep[k] = if ground[k].sunk() {
                    slope[k].wall
                } else {
                    slope[k].cut
                };
                hand[k] = [0., f32::MIN, flow[k].pool];
            }
            z.copy_from_slice(&start);
            changed.clear();
            changed.extend((0..n as u32).filter(|&k| start[k as usize] < f32::MAX));
            let mut fresh: Vec<(u32, f32, [f32; 3], u8)> = Vec::with_capacity(n);
            for step in 0..CLIMB {
                let left = CLIMB - 1 - step + 1 + COUNT + later;
                tick += 1;
                list.clear();
                for &c in &changed {
                    for s in near {
                        let m = (c as isize + s) as usize;
                        if m < n && kind[m] != 0 && mark[m] != tick && matters(m, left) {
                            mark[m] = tick;
                            list.push(m as u32);
                        }
                    }
                }
                fresh.clear();
                for &k in &list {
                    let k = k as usize;
                    if kind[k] == RIVER {
                        // A river keeps its course, but it cannot hang above land
                        // beside it that came out lower than the level above thought.
                        let mut low = f32::MAX;
                        for d in 0..8 {
                            let m = (k as isize + near[d]) as usize;
                            low = low.min(z[m] + bank[k] * far[k][d & 3]);
                        }
                        let bed = z[(k as isize + near[flow[k].to as usize]) as usize];
                        // Nothing ever rises here either: land has settled on it.
                        let v = start[k].min(low).max(bed);
                        if v < z[k] {
                            fresh.push((k as u32, v, hand[k], flow[k].to));
                        }
                        continue;
                    }
                    // The lowest way out. It may lead between a side and a
                    // corner neighbour, or slopes would face eight ways only.
                    let mut best = (f32::MAX, 0f32, 0f32, VOID);
                    let floor_of = |d: usize, flat: &[f32; 8], length: &[f32; 8]| {
                        law::floor_slope(flat[d]).min(steep[k]) * length[d]
                    };
                    let mut open = [f32::MAX; 8];
                    let mut length = [0f32; 8];
                    let mut flat = [0f32; 8];
                    for d in 0..8 {
                        let m = (k as isize + near[d]) as usize;
                        if z[m] == f32::MAX {
                            continue;
                        }
                        // Two rivers must not cross between four cells.
                        if d & 1 == 1 && crosses(&flow, &held, &key, &near, k, m, d) {
                            continue;
                        }
                        open[d] = z[m];
                        flat[d] = hand[m][0];
                        length[d] = far[k][d & 3]
                            * if d < 4 {
                                uneven[k][d]
                            } else {
                                uneven[m][d - 4]
                            };
                        let high = steep[k] * length[d];
                        let c = if flat[d] > 0. {
                            let low = floor_of(d, &flat, &length);
                            z[m] + low + foot(flat[d], length[d]) * (high - low)
                        } else {
                            z[m] + high
                        };
                        if c < best.0 {
                            best = (c, z[m], length[d], d as u8);
                        }
                    }
                    for d in (0..8).step_by(2) {
                        if open[d] == f32::MAX || flat[d] > 0.5 * length[d] {
                            continue;
                        }
                        for e in [d + 1, (d + 7) & 7] {
                            if open[e] == f32::MAX || flat[e] > 0.5 * length[e] {
                                continue;
                            }
                            let s = (open[d] - open[e]) / (steep[k] * length[d]);
                            if !(0. ..0.707).contains(&s) {
                                continue;
                            }
                            let l = length[d] * (1. - s * s).sqrt();
                            let c = open[d] + steep[k] * l;
                            if c < best.0 {
                                best = (c, open[d], l, if s > 0.447 { e } else { d } as u8);
                            }
                        }
                    }
                    if best.3 == VOID {
                        continue;
                    }
                    let d = best.3 as usize;
                    let flood = flat[d] > 0.5 * length[d];
                    let up = ground[k].climb(best.1, slope[k], best.2);
                    let up = if flood {
                        let low = best.1 + floor_of(d, &flat, &length);
                        low + foot(flat[d], length[d]) * (up - low).max(0.)
                    } else {
                        up
                    };
                    // Heights only ever sink from step to step. So a cell
                    // always stands above the one it drains to.
                    if up < z[k] {
                        let from = hand[(k as isize + near[d]) as usize];
                        fresh.push((
                            k as u32,
                            up,
                            [
                                if flood { flat[d] - length[d] } else { 0. },
                                from[1],
                                from[2],
                            ],
                            best.3,
                        ));
                    }
                }
                changed.clear();
                for &(k, up, give, to) in &fresh {
                    changed.push(k);
                    let k = k as usize;
                    (z[k], hand[k], flow[k].to) = (up, give, to);
                }
            }

            // Long bare slopes may lie farther from a river than the climb
            // goes. There the height from the level above holds.
            for &k in free.iter().filter(|&&k| matters(k, COUNT + later)) {
                if z[k] == f32::MAX {
                    let (p, q) = ((k % side) / 2, (k / side) / 2);
                    let f = &above[(q + 1) * up.side + p + 1];
                    z[k] = f.z + steep[k] * 0.5 * h as f32;
                    hand[k] = [0., f.brim, f.pool];
                    lost += (round == ROUNDS - 1 && matters(k, 0)) as usize;
                    let low = (0..8).min_by(|&a, &b| {
                        let at = |d: usize| z[(k as isize + near[d]) as usize];
                        at(a).total_cmp(&at(b))
                    });
                    flow[k].to = low.expect("a cell has eight neighbours") as u8;
                }
            }
            for &k in &rivers {
                flow[k as usize].z = z[k as usize];
            }
            if round == 0 {
                // Silt fills a river's bed level from its mouth upwards.
                let mut silt: Vec<f32> = flow.iter().map(|f| f.brim).collect();
                for &k in &rivers {
                    let k = k as usize;
                    silt[k] = silt[k].max(ground[k].silt(z[k], &flow[k]));
                }
                let mut fill = silt.clone();
                for _ in 0..COUNT {
                    for &k in &rivers {
                        let k = k as usize;
                        fill[k] =
                            silt[k].max(silt[(k as isize + near[flow[k].to as usize]) as usize]);
                    }
                    std::mem::swap(&mut silt, &mut fill);
                }
                for &k in &rivers {
                    hand[k as usize][1] = silt[k as usize];
                }
            }
            if round == ROUNDS - 1 && (0..n).any(|k| hand[k][1] > DRY || silted[k] > DRY) {
                // Silt spreads from deltas into the sea around them.
                let mut brim: Vec<f32> = (0..n).map(|k| hand[k][1].max(silted[k])).collect();
                changed.clear();
                changed.extend((0..n as u32).filter(|&k| brim[k as usize] > f32::MIN));
                for step in 0..COUNT - 1 {
                    tick += 1;
                    list.clear();
                    for &c in &changed {
                        for s in near {
                            let m = (c as isize + s) as usize;
                            if m < n
                                && ring[m] > 0
                                && w.id[m].is_some()
                                && mark[m] != tick
                                && matters(m, COUNT - 1 - step)
                            {
                                mark[m] = tick;
                                list.push(m as u32);
                            }
                        }
                    }
                    fresh.clear();
                    for &k in &list {
                        let at = k as usize;
                        let high = (0..8)
                            .map(|d| (brim[(at as isize + near[d]) as usize], far[at][d & 3]))
                            .map(|(b, far)| b - front(b) * far)
                            .fold(f32::MIN, f32::max);
                        if high > brim[at] {
                            fresh.push((k, high, [0.; 3], 0));
                        }
                    }
                    changed.clear();
                    for f in &fresh {
                        brim[f.0 as usize] = f.1;
                        changed.push(f.0);
                    }
                }
                for k in 0..n {
                    hand[k][1] = brim[k];
                }
            }

            // Catchment, water and rock, handed down one cell per step.
            let mut donors = vec![0u8; n];
            for &k in &free {
                if flow[k].to < 8 {
                    donors[(k as isize + near[flow[k].to as usize]) as usize] |=
                        1 << (flow[k].to ^ 4);
                }
            }
            let mut sum = own.clone();
            list.clear();
            list.extend(free.iter().map(|&k| k as u32));
            for step in 0..COUNT {
                let left = COUNT - 1 - step + later;
                fresh.clear();
                for &k in list.iter().filter(|&&k| matters(k as usize, left)) {
                    let at = k as usize;
                    let mut t = own[at];
                    let mut from = donors[at];
                    while from != 0 {
                        let m = (at as isize + near[from.trailing_zeros() as usize]) as usize;
                        for i in 0..3 {
                            t[i] += sum[m][i];
                        }
                        from &= from - 1;
                    }
                    t[2] = t[2].max(0.);
                    if t != sum[at] {
                        fresh.push((k, 0., t, 0));
                    }
                }
                tick += 1;
                list.clear();
                for &(k, _, t, _) in &fresh {
                    let k = k as usize;
                    sum[k] = t;
                    if flow[k].to < 8 {
                        let m = (k as isize + near[flow[k].to as usize]) as usize;
                        if kind[m] == FREE && mark[m] != tick {
                            mark[m] = tick;
                            list.push(m as u32);
                        }
                    }
                }
            }
            for &k in &free {
                count[k] = sum[k][0];
                load[k] = sum[k][2] / sum[k][0] * 1e3;
                if round == ROUNDS - 1 {
                    let f = &mut flow[k];
                    (f.z, f.area, f.water, f.load) = (z[k], sum[k][0], sum[k][1], sum[k][2]);
                    (f.brim, f.pool) = (hand[k][1], hand[k][2]);
                }
            }
            for &k in &rivers {
                flow[k as usize].brim = hand[k as usize][1];
            }
        }

        LOST.fetch_add(lost, std::sync::atomic::Ordering::Relaxed);
        let core = (0..SIDE * SIDE).map(|k| (k / SIDE + MARGIN) * side + k % SIDE + MARGIN);
        // Mean heights, of the cells around the tile as well.
        let mean: Vec<f32> = (0..n)
            .map(|k| {
                let f = &flow[k];
                if !matters(k, 2) {
                    f32::MIN
                } else if f.to == DEEP {
                    f.z
                } else {
                    ground[k]
                        .drape(f.z + law::rise(&ground[k], f, h))
                        .max(f.brim)
                }
            })
            .collect();

        Tile {
            mean: core
                .clone()
                .map(|k| {
                    // The tip of a hill that is one cell wide is lower.
                    let high = near
                        .iter()
                        .map(|&s| mean[(k as isize + s) as usize])
                        .fold(f32::MIN, f32::max);
                    mean[k].min(high + 0.1 * (mean[k] - high).max(0.))
                })
                .collect(),
            ground: if level == crate::terrain::fine::LAST {
                core.clone().map(|k| ground[k]).collect()
            } else {
                Vec::new()
            },
            flow: core.map(|k| flow[k]).collect(),
        }
    }
}

/// Causes and slow noise at every eighth cell of a face, whichever tile asks.
pub struct Lattice {
    from: [i32; 2],
    wide: usize,
    data: Vec<[f32; law::SLOW]>,
}
impl Lattice {
    pub fn new(g: &Globe, level: u8, face: u8, lo: [i32; 2], hi: [i32; 2]) -> Self {
        let from = lo.map(|v| v.div_euclid(COARSE));
        let size = [0, 1].map(|a| (hi[a].div_euclid(COARSE) - from[a] + 2) as usize);
        let h = pitch(level);
        let down = 1. / (1u64 << (level - g.level)) as f64;
        let data = (0..size[0] * size[1])
            .map(|k| {
                let at = [
                    from[0] + (k % size[0]) as i32,
                    from[1] + (k / size[0]) as i32,
                ]
                .map(|v| (v * COARSE) as f64 + 0.5);
                let c = g.sample((face, at[0] * down, at[1] * down));
                law::slow(
                    g.seed,
                    g.sphere.at(level, face, at[0], at[1]),
                    &c,
                    COARSE as f64 * 4. * h,
                )
            })
            .collect();
        Self {
            from,
            wide: size[0],
            data,
        }
    }
    pub fn at(&self, i: i32, j: i32) -> [f32; law::SLOW] {
        let (a, b) = (
            i.div_euclid(COARSE) - self.from[0],
            j.div_euclid(COARSE) - self.from[1],
        );
        let (u, v) = (
            i.rem_euclid(COARSE) as f32 / COARSE as f32,
            j.rem_euclid(COARSE) as f32 / COARSE as f32,
        );
        let k = b as usize * self.wide + a as usize;
        let [p, q, r, s] = [k, k + 1, k + self.wide, k + self.wide + 1].map(|k| &self.data[k]);
        std::array::from_fn(|n| {
            (p[n] * (1. - u) + q[n] * u) * (1. - v) + (r[n] * (1. - u) + s[n] * u) * v
        })
    }
}

/// How far a step over `length` metres has left the flat floor of a valley, of
/// which `left` metres remain, and climbs like the hills: 0 on the floor, 1
/// beyond. Hills end in a hollow foot and not in a wall one cell wide.
fn foot(left: f32, length: f32) -> f32 {
    let t = ((left / length - 0.5) / 2.5).clamp(0., 1.);
    1. - t * t * (3. - 2. * t)
}

/// Whether a river in direction `d` that goes on in direction `next` keeps to
/// its left.
fn left(d: u8, next: u8, h: u64) -> bool {
    let turn = if next < 8 { (next + 8 - d) & 7 } else { 0 };
    match turn {
        1..=3 if h & 14 != 0 => true,
        5..=7 if h & 14 != 0 => false,
        _ => h & 1 == 0,
    }
}

/// Whether draining from `k` to its diagonal neighbour `m` would cut through
/// the way between the two cells beside, `a` and `b`.
fn crosses(
    flow: &[Flow],
    held: &[bool],
    key: &[u64],
    near: &[isize; 8],
    k: usize,
    m: usize,
    d: usize,
) -> bool {
    let a = (k as isize + near[d - 1]) as usize;
    let b = (k as isize + near[(d + 1) & 7]) as usize;
    // From a to b is the direction two steps on from d.
    let on = ((d + 2) & 7) as u8;
    if held[a] && flow[a].to == on || held[b] && flow[b].to == on ^ 4 {
        return true;
    }
    // Both could want it: the pair with the larger number has the right.
    !held[a] && !held[b] && key[k].max(key[m]) < key[a].max(key[b])
}
