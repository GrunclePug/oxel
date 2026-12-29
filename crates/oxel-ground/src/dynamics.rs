//! Unsplit finite-volume updates on a sparse set of square patches. A face
//! is owned by its negative-axis side. Hanging faces represent equal, disjoint
//! pieces of the physical edge, irrespective of the integration level.
use crate::{
    Diagnostics, Location,
    atlas::{Atlas, CellMask, Film, Patch, SIDE, add},
};
use fluid::Holds;
use oxel_hydro::{self as water, Forcing};
use oxel_soil::{self as soil, Layer};
use oxel_systems::GRAVITY;
use std::ops::Range;

#[derive(Clone, Copy)]
struct Edge {
    a: usize,
    b: usize,
    axis: usize,
    offset: f64,
}
/// Which edges of a [`Span`] there are.
#[derive(Clone, Copy, PartialEq)]
enum Weft {
    /// Some of the edges of the tiles.
    Tiles,
    /// Some of those of the leaves.
    Leaves,
    /// All that a sheet of 16 by 16 cells has inside.
    Whole,
    /// A complete side shared by two equally fine 16 by 16 sheets.
    Joint(u8),
}
struct Span {
    a: usize,
    b: usize,
    length: f64,
    distance: f64,
    edges: Range<usize>,
    weft: Weft,
}
/// Faces between cells, by the sheets they join: tiles, followed by leaves.
#[derive(Default)]
struct Network {
    revision: u64,
    tiles: Vec<usize>,
    edges: Vec<Edge>,
    spans: Vec<Span>,
    nodes: usize,
    /// Places in `edges` of the faces within a tile of each level, and of those between
    /// two by the axis and both levels. All tiles share them. Behind the first `drawn`
    /// come those of single tiles at the wall of a box.
    inner: [Range<usize>; LEVELS],
    joint: [[[Range<usize>; LEVELS]; LEVELS]; 2],
    drawn: usize,
    /// By sheet the spans that it is part of, in their order, and how many of them
    /// are of tiles.
    beside: Vec<(Vec<u32>, usize)>,
    /// The same for the cells of leaves and what they touch, of those alone
    /// that a slide may reach.
    weave: (u64, u64),
    live: Vec<usize>,
    threads: Vec<Edge>,
    seams: Vec<Span>,
    /// By leaf whether it is one of them.
    reached: Vec<bool>,
    /// Places in `threads` of the faces between a leaf and larger cells, by the ways in
    /// which the two can lie.
    borders: Vec<Option<Range<usize>>>,
}
const LEVELS: usize = SIDE.ilog2() as usize;
/// The edges of both kinds of sheets that lie between the walls of a box.
fn fence(
    walls: Option<[Location; 2]>,
    [a, b]: [&Patch; 2],
    edges: Range<usize>,
    all: &mut Vec<Edge>,
) -> Range<usize> {
    let Some(w) = walls else { return edges };
    let start = all.len();
    for n in edges {
        let e = all[n];
        if within(w, a, e.a) && within(w, b, e.b) {
            all.push(e);
        }
    }
    start..all.len()
}
impl Network {
    /// The faces that tiles of any level have inside and between each other.
    fn draw(&mut self) {
        let edges = &mut self.edges;
        for (level, own) in self.inner.iter_mut().enumerate() {
            let start = edges.len();
            inner(SIDE >> level, edges);
            *own = start..edges.len();
        }
        for (axis, joint) in self.joint.iter_mut().enumerate() {
            for (la, row) in joint.iter_mut().enumerate() {
                for (lb, own) in row.iter_mut().enumerate() {
                    let (n, m) = (SIDE >> la, SIDE >> lb);
                    let [dx, dy] = [la, lb].map(|l| crate::CELL * (1 << l) as f64);
                    let k = n.max(m);
                    let start = edges.len();
                    for u in 0..k {
                        let l = u * n / k;
                        let r = u * m / k;
                        let offset = (r as f64 + 0.5) * dy - (l as f64 + 0.5) * dx;
                        let (i, j) = if axis == 0 {
                            (l * n + n - 1, r * m)
                        } else {
                            ((n - 1) * n + l, r)
                        };
                        edges.push(Edge {
                            a: i,
                            b: j,
                            axis,
                            offset,
                        });
                    }
                    *own = start..edges.len();
                }
            }
        }
        self.drawn = edges.len();
    }
    fn build(&mut self, map: &mut Atlas) {
        if self.revision == map.geometry {
            return;
        }
        if self.drawn == 0 {
            self.draw();
        }
        self.tiles.clear();
        self.edges.truncate(self.drawn);
        self.spans.clear();
        self.tiles
            .extend((0..map.patches.len()).filter(|&i| map.patches[i].active));
        // No face crosses the wall of a closed box.
        let walls = map.site.corners();
        self.tiles.sort_unstable_by_key(|&i| map.patches[i].key);
        self.nodes = 0;
        for &i in &self.tiles {
            let t = &mut map.patches[i];
            t.first = self.nodes;
            self.nodes += t.data.len();
        }
        for &a in &self.tiles {
            let tile = &map.patches[a];
            let dx = tile.spacing();
            let edges = fence(
                walls,
                [tile; 2],
                self.inner[tile.level].clone(),
                &mut self.edges,
            );
            let weft = if tile.level == 0 && walls.is_none() {
                Weft::Whole
            } else {
                Weft::Tiles
            };
            self.spans.push(Span {
                a,
                b: a,
                length: dx,
                distance: dx,
                edges,
                weft,
            });
            for (axis, key) in [add(tile.key, 1, 0), add(tile.key, 0, 1)]
                .into_iter()
                .enumerate()
            {
                let Some(&b) = map.ids.get(&key) else {
                    continue;
                };
                let other = &map.patches[b];
                if !other.active {
                    continue;
                }
                let dy = other.spacing();
                let edges = fence(
                    walls,
                    [tile, other],
                    self.joint[axis][tile.level][other.level].clone(),
                    &mut self.edges,
                );
                self.spans.push(Span {
                    a,
                    b,
                    length: dx.min(dy),
                    distance: 0.5 * (dx + dy),
                    edges,
                    weft: if tile.level == 0 && other.level == 0 && walls.is_none() {
                        Weft::Joint(axis as u8)
                    } else {
                        Weft::Tiles
                    },
                });
            }
        }
        self.beside.iter_mut().for_each(|(ids, _)| ids.clear());
        self.beside
            .resize_with(self.beside.len().max(map.patches.len()), Default::default);
        list(&mut self.beside, &self.spans, 0);
        self.beside
            .iter_mut()
            .for_each(|(ids, tiles)| *tiles = ids.len());
        self.revision = map.geometry;
    }
    /// The faces of the leaves that a slide may reach as well.
    fn weave(&mut self, map: &mut Atlas) {
        self.build(map);
        let live = map.live();
        if self.weave == (map.geometry, map.weave) && self.live == live {
            return;
        }
        self.live = live;
        self.reached.clear();
        self.reached.resize(map.leaves.len(), false);
        self.live.iter().for_each(|&i| self.reached[i] = true);
        let first = map.patches.len();
        let split = map.split;
        let pitch = split.pitch();
        let walls = map.site.corners();
        let ways = (4 * LEVELS) << (2 * split.0);
        let Self {
            threads,
            seams,
            borders,
            reached,
            ..
        } = self;
        seams.clear();
        let own = 0..2 * SIDE * (SIDE - 1);
        let joint = [own.end..own.end + SIDE, own.end + SIDE..own.end + 2 * SIDE];
        if threads.is_empty() || walls.is_some() || borders.len() != ways {
            threads.clear();
            inner(SIDE, threads);
            for axis in [0, 1] {
                for u in 0..SIDE {
                    let (a, b) = if axis == 0 {
                        (u * SIDE + SIDE - 1, u * SIDE)
                    } else {
                        ((SIDE - 1) * SIDE + u, u)
                    };
                    threads.push(Edge {
                        a,
                        b,
                        axis,
                        offset: 0.,
                    });
                }
            }
            borders.clear();
            borders.resize(ways, None);
        }
        for &i in &self.live {
            let leaf = &map.leaves[i];
            let key = leaf.key;
            let me = first + i;
            let edges = fence(walls, [leaf; 2], own.clone(), threads);
            let weft = if walls.is_none() {
                Weft::Whole
            } else {
                Weft::Leaves
            };
            seams.push(Span {
                a: me,
                b: me,
                length: pitch,
                distance: pitch,
                edges,
                weft,
            });
            for axis in [0, 1] {
                for ahead in [true, false] {
                    let mut next = key;
                    next[axis] += if ahead { 1 } else { -1 };
                    if let Some(&j) = map.leaf_ids.get(&next) {
                        if ahead && reached[j] {
                            let edges =
                                fence(walls, [leaf, &map.leaves[j]], joint[axis].clone(), threads);
                            seams.push(Span {
                                a: me,
                                b: first + j,
                                length: pitch,
                                distance: pitch,
                                edges,
                                weft: if walls.is_none() {
                                    Weft::Joint(axis as u8)
                                } else {
                                    Weft::Leaves
                                },
                            });
                        }
                        continue;
                    }
                    // Cells of one tile lie along each open side.
                    let Some(&t) = map.ids.get(&split.host(next)) else {
                        continue;
                    };
                    let tile = &map.patches[t];
                    if !tile.active {
                        continue;
                    }
                    let dy = tile.spacing();
                    // Where it lies in its tile, how large the cells there are, and which side.
                    let way = next
                        .into_iter()
                        .map(|v| (v & ((1 << split.0) - 1)) as usize)
                        .chain([tile.level, axis, usize::from(ahead)])
                        .zip([1 << split.0, 1 << split.0, LEVELS, 2, 2])
                        .fold(0, |n, (k, count)| n * count + k);
                    let edges = borders[way]
                        .get_or_insert_with(|| {
                            let start = threads.len();
                            for u in 0..SIDE {
                                let own = if axis == 0 {
                                    [if ahead { SIDE - 1 } else { 0 }, u]
                                } else {
                                    [u, if ahead { SIDE - 1 } else { 0 }]
                                };
                                let mut beside = [0, 1].map(|k| (key[k] << 4) + own[k] as i128);
                                beside[axis] += if ahead { 1 } else { -1 };
                                let other = tile.index(split.cell(beside));
                                let along =
                                    [other % tile.n(), other / tile.n()][1 - axis] as f64 + 0.5;
                                let start = split.corner(key)[1 - axis] as f64 * crate::CELL;
                                let offset = along * dy - start - (u as f64 + 0.5) * pitch;
                                let own = own[0] + SIDE * own[1];
                                threads.push(if ahead {
                                    Edge {
                                        a: own,
                                        b: other,
                                        axis,
                                        offset,
                                    }
                                } else {
                                    Edge {
                                        a: other,
                                        b: own,
                                        axis,
                                        offset: -offset,
                                    }
                                });
                            }
                            start..threads.len()
                        })
                        .clone();
                    let (a, b) = if ahead { (me, t) } else { (t, me) };
                    let edges = fence(walls, [map.sheet(a), map.sheet(b)], edges, threads);
                    seams.push(Span {
                        a,
                        b,
                        length: pitch,
                        distance: 0.5 * (pitch + dy),
                        edges,
                        weft: Weft::Leaves,
                    });
                }
            }
        }
        self.beside
            .iter_mut()
            .for_each(|(ids, tiles)| ids.truncate(*tiles));
        self.beside.resize_with(
            self.beside.len().max(first + map.leaves.len()),
            Default::default,
        );
        list(&mut self.beside, &self.seams, self.spans.len());
        self.weave = (map.geometry, map.weave);
    }
    /// The span of a number, tiles first and then leaves.
    #[inline]
    fn span(&self, id: u32) -> &Span {
        let id = id as usize;
        self.spans
            .get(id)
            .unwrap_or_else(|| &self.seams[id - self.spans.len()])
    }
    fn edges(&self, s: &Span) -> &[Edge] {
        match s.weft {
            Weft::Tiles => &self.edges[s.edges.clone()],
            Weft::Leaves => &self.threads[s.edges.clone()],
            Weft::Whole => &self.edges[self.inner[0].clone()],
            Weft::Joint(axis) => &self.edges[self.joint[axis as usize][0][0].clone()],
        }
    }
    /// The spans of a sheet, in their order.
    fn beside(&self, k: usize) -> impl Iterator<Item = (u32, &Span)> {
        self.beside[k].0.iter().map(|&id| (id, self.span(id)))
    }
    /// The faces between open cells of a sheet and others, of those that the two
    /// masks for the cells of each side let through, in their order.
    #[inline]
    fn each_face(
        &self,
        map: &Atlas,
        k: usize,
        takes: impl Fn(&Span) -> Option<[Pick; 2]>,
        mut f: impl FnMut(u32, &Span, &Edge),
    ) {
        for (id, s) in self.beside(k) {
            let Some([p, q]) = takes(s) else { continue };
            if s.weft == Weft::Whole {
                let [right, down] = p.inside(map.sheet(k).covered);
                let edges = self.edges(s);
                for i in right.or(down).iter() {
                    // The two edges of a cell lie side by side, but in the last row and column.
                    let at = 2 * i - i / SIDE - if i >= SIDE * (SIDE - 1) { i % SIDE } else { 0 };
                    let across = usize::from(i % SIDE + 1 < SIDE);
                    if right.contains(i) {
                        f(id, s, &edges[at]);
                    }
                    if down.contains(i) {
                        f(id, s, &edges[at + across]);
                    }
                }
                continue;
            }
            // A slide usually occupies only the middle of a sheet. Skip
            // the whole seam before loading either of its neighbours.
            if let Weft::Joint(axis) = s.weft
                && !p.any.reaches(axis as usize, true)
                && !q.any.reaches(axis as usize, false)
            {
                continue;
            }
            let (a, b) = (map.sheet(s.a), map.sheet(s.b));
            for e in self.edges(s) {
                if p.any.contains(e.a) | q.any.contains(e.b)
                    && !(p.none.contains(e.a) | q.none.contains(e.b))
                    && e.open(a, b)
                {
                    f(id, s, e);
                }
            }
        }
    }
}
/// Which cells on one side of a span let a face through: one of `any` on either side
/// has to be there, and none of `none`.
#[derive(Clone, Copy, Default)]
struct Pick {
    any: CellMask,
    none: CellMask,
}
impl Pick {
    /// The cells of a sheet at full resolution with such a face to the next one along X,
    /// and along Z.
    fn inside(&self, covered: CellMask) -> [CellMask; 2] {
        let shut = covered.or(self.none);
        let open = CellMask::ALL.without(shut);
        [
            open.and(open.west()).and(self.any.or(self.any.west())),
            open.and(open.north()).and(self.any.or(self.any.north())),
        ]
    }
}
/// Adds spans to the lists of both of their sheets.
fn list(beside: &mut [(Vec<u32>, usize)], spans: &[Span], first: usize) {
    for (j, s) in spans.iter().enumerate() {
        let id = (first + j) as u32;
        beside[s.a].0.push(id);
        if s.b != s.a {
            beside[s.b].0.push(id);
        }
    }
}
/// Whether a cell lies between the walls of a box, whose finest cells may be
/// smaller than this one.
pub(crate) fn within([low, high]: [Location; 2], t: &Patch, i: usize) -> bool {
    let c = t.point(i);
    let ([x, _, z], [u, _, v]) = (c.relative_to(low), high.relative_to(c));
    [x, z, u, v].iter().all(|&d| d > 0.)
}
/// The faces between the cells of one sheet.
fn inner(n: usize, edges: &mut Vec<Edge>) {
    for i in 0..n * n {
        if i % n + 1 < n {
            edges.push(Edge {
                a: i,
                b: i + 1,
                axis: 0,
                offset: 0.,
            });
        }
        if i + n < n * n {
            edges.push(Edge {
                a: i,
                b: i + n,
                axis: 1,
                offset: 0.,
            });
        }
    }
}
impl Edge {
    /// Whether both cells take part themselves. Finer ones take the place of
    /// those that a leaf covers.
    #[inline]
    fn open(&self, a: &Patch, b: &Patch) -> bool {
        !a.covered.contains(self.a) && !b.covered.contains(self.b)
    }
}
impl Span {
    fn face(&self, e: &Edge) -> (soil::Face, [f64; 2]) {
        let normal = if e.axis == 0 { [1., 0.] } else { [0., 1.] };
        let face = soil::Face {
            normal,
            length: self.length,
            distance: self.distance,
        };
        let mut offset = [e.offset; 2];
        offset[e.axis] = self.distance;
        (face, offset)
    }
}
mod bank;
/// The two columns beside a face as the soil meets them where a body stands in the
/// lower one: as high as the body, but no higher than the other, so that nothing
/// flows in there or is pushed out.
#[inline]
fn blocked([a, b]: [&Patch; 2], [i, j]: [usize; 2], [mut l, mut r]: [Layer; 2]) -> [Layer; 2] {
    let stands = |t: &Patch, i: usize| t.stands.get(i).map_or(0., |v| f64::from(*v));
    let (sa, sb) = (stands(a, i), stands(b, j));
    if sa == 0. && sb == 0. {
        return [l, r];
    }
    let gap = r.height() - l.height();
    if gap > 0. {
        l.bed += gap.min(sa);
    } else {
        r.bed += (-gap).min(sb);
    }
    [l, r]
}
mod fluid;
mod seepage;
mod soil_flow;
pub use bank::BankParams;
pub(crate) use bank::Lay;
pub(crate) use fluid::Pace;
pub use soil_flow::SoilFlowParams;
// Specific discharge [m²/s] used by the long-distance wave clock.
const WAVE_DISCHARGE: f64 = 1e-6;
// Height [m] of the lowest wave that keeps a pool computed, and that over its
// depth. Nobody feels less: what floats rises by that much. Where the surface
// leans by more than LEAN, which turns a reflection by half the width of the
// sun, a wave shows sooner.
const FELT: [f64; 2] = [2e-3, 0.04];
const SEEN: [f64; 2] = [5e-4, 0.02];
const LEAN: f64 = 2e-3;
/// Water shallower than this [m] is a film. It runs on until it is gone, and what
/// keeps it computed scales down with it, so that a sheet draining off a slope is
/// never mistaken for a calm pool.
pub(crate) const FILM: f64 = SEEN[0] / SEEN[1];
/// Distance [m] from everybody up to which these limits hold. Beyond it they grow
/// with the distance. An eye tells 0.3 mm apart in each metre of distance, which is
/// 6 mm here.
const CLOSE: f64 = 20.;
/// Height [m] of the least wave for which what falls into water wakes it, beside
/// somebody. Rough ground keeps a film as thin as this in its hollows, so that
/// drops do not run off it before there is more, by assumption.
pub(crate) const STRIKES: f64 = 1e-3;
/// Height [m] of the wave by which the water of solver cell `i` stands out from the
/// cells beside it in its tile: how much higher it is, and what it would pile up
/// by how much faster it is.
pub(crate) fn stands_out(t: &Patch, i: usize) -> f64 {
    let (n, w, level) = (t.n(), &t.data[i].env.water, t.stage(i));
    let slow = (w.depth / GRAVITY).sqrt();
    let beside = [
        (!i.is_multiple_of(n)).then(|| i - 1),
        (i % n + 1 < n).then_some(i + 1),
        i.checked_sub(n),
        (i + n < n * n).then_some(i + n),
    ];
    beside
        .into_iter()
        .flatten()
        .map(|k| {
            let o = &t.data[k].env.water;
            (level - t.stage(k)).clamp(0., w.depth) + (w.vx - o.vx).hypot(w.vz - o.vz) * slow
        })
        .fold(0., f64::max)
}
/// Once a wake has stopped moving the free surface, the residual
/// circulation still gives momentum to the bed. Observe both space and
/// time over a full swing. A static hull interrupts the free surface.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Trail {
    elapsed: f64,
    /// Seconds that are still owed bed friction outside the face solver.
    pub(crate) drag: f64,
    pub(crate) free: bool,
}

impl Trail {
    fn observe(&mut self, quiet: bool, crest: bool, dt: f64, turn: f64) {
        if quiet && crest {
            // A short crest in otherwise quiet water still needs to
            // pass. Its opposite extremum is at most one turn away.
            // Keep at most the preceding quiet half of the swing.
            self.elapsed = self.elapsed.min(turn);
            self.free = false;
        } else if quiet {
            self.elapsed += dt;
            self.free |= self.elapsed >= 2. * turn;
        } else {
            self.elapsed = 0.;
            self.free = false;
        }
    }
}

/// How many times higher a wave must be to count, so far [m] from everybody. It looks
/// smaller with the distance, and lower still, because the eye meets the water at an
/// angle that shrinks as well.
pub(crate) fn faded(distance: f64) -> f64 {
    // Even at a grazing angle the crest itself shows against the
    // horizon once its height subtends a minute of arc.
    const MINUTES_PER_DEGREE: u8 = 60;
    let arcminute = 1_f64.to_radians() / f64::from(MINUTES_PER_DEGREE);
    let distance = distance.max(CLOSE);
    let visible = distance * arcminute;
    (distance / CLOSE).powi(2).min(visible / FELT[0])
}
/// Whether water this deep and this fast carries a wave that somebody could feel
/// or, where the surface leans as much as `lean`, see. `far` is what [`faded`]
/// says of the place. A film that runs downhill counts wherever it is. At the edge
/// of a pond the water is as thin, but its surface is level.
#[inline]
pub(crate) fn carries_wave(depth: f64, speed: f64, far: f64, lean: impl FnOnce() -> f64) -> bool {
    // A progressive wave of height a moves a*c per metre of front.
    let over = |[height, share]: [f64; 2], far: f64| {
        depth * speed
            > WAVE_DISCHARGE.max((far * height).min(share * depth) * (GRAVITY * depth).sqrt())
    };
    // In a film no wave is higher than the water, so what shoots counts as well.
    if depth < FILM {
        return over([FELT[0], 1.], 1.) || over(SEEN, 1.) && lean() > LEAN;
    }
    over(FELT, far) || over(SEEN, far) && lean() > LEAN * far
}
/// Steepest fall of the surface of solver cell `i` to the cells beside it in its
/// tile, down to the ground of a dry one.
pub(crate) fn falls(t: &Patch, i: usize, inside: impl Fn(&Patch, usize) -> bool) -> f64 {
    let (n, level) = (t.n(), t.stage(i));
    let beside = [
        (!i.is_multiple_of(n)).then(|| i - 1),
        (i % n + 1 < n).then_some(i + 1),
        i.checked_sub(n),
        (i + n < n * n).then_some(i + n),
    ];
    beside
        .into_iter()
        .flatten()
        .filter(|&k| inside(t, k))
        .map(|k| level - t.stage(k))
        .fold(0., f64::max)
        / t.spacing()
}
/// In an open pool a small gradient need not last a whole turn.
/// Even if all the local kinetic energy went into lifting the water,
/// would the crests and their reflections still be below sight?
fn below_sight(t: &Patch, gravity: f64) -> bool {
    let Some(pool) = t.pool else { return false };
    // Keep the whole turn while even a wave too small to feel
    // could still show in the reflection.
    if t.far * SEEN[0] < FELT[0]
        || t.contacted
        || t.wake.is_some()
        || t.forcing_site
        || t.draining
        || t.film.any()
    {
        return false;
    }
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for (i, c) in t.data.iter().enumerate() {
        let w = &c.env.water;
        if w.depth <= FILM || w.cargo[0] > FROTH {
            return false;
        }
        let rise = t.stage(i) - pool;
        let height = (t.far * FELT[0]).min(w.depth * FELT[1]);
        if rise * rise + w.depth * (w.vx * w.vx + w.vz * w.vz) / gravity > height * height {
            return false;
        }
        low = low.min(rise);
        high = high.max(rise);
    }
    high - low <= t.spacing() * LEAN * t.far
}

/// Mean depth and level of the pool in a tile, and how much the plane through its
/// surface leans.
fn tilt(t: &Patch, inside: impl Fn(&Patch, usize) -> bool) -> (f64, f64, f64) {
    let pool = || {
        t.data
            .iter()
            .enumerate()
            .filter(|(i, c)| c.env.water.depth > FILM && inside(t, *i))
            .map(|(i, c)| {
                (
                    [(i % t.n()) as f64, (i / t.n()) as f64, t.stage(i)],
                    c.env.water.depth,
                )
            })
    };
    let count = pool().count() as f64;
    if count == 0. {
        return (0., 0., 0.);
    }
    let (mut mean, mut deep) = ([0.; 3], 0.);
    for (p, h) in pool() {
        for (m, v) in mean.iter_mut().zip(p) {
            *m += v / count;
        }
        deep += h / count;
    }
    // Least squares over [x, z, height] from the middle.
    let mut s = [0.; 5];
    for (p, _) in pool() {
        let [x, z, h] = [0, 1, 2].map(|k| p[k] - mean[k]);
        for (sum, v) in s.iter_mut().zip([x * x, z * z, x * z, x * h, z * h]) {
            *sum += v;
        }
    }
    let [xx, zz, xz, xh, zh] = s;
    let det = xx * zz - xz * xz;
    let lean = if det > 1e-9 * xx * zz {
        (zz * xh - xz * zh).hypot(xx * zh - xz * xh) / (det * t.spacing())
    } else {
        0.
    };
    (deep, mean[2], lean)
}
#[cfg(test)]
mod wave_tests {
    use super::{GRAVITY, carries_wave};
    #[test]
    fn an_isolated_crest_needs_its_opposite_turn() {
        let mut wake = super::Trail::default();
        let turn = 3.;
        let tick = 0.25;
        for _ in 0..24 {
            wake.observe(true, false, tick, turn);
        }
        assert!(wake.free);
        // A crest at the edge of a quiet tile must wake it immediately.
        // Repeated peaks less than half a swing apart keep it running.
        for _ in 0..2 {
            wake.observe(true, true, tick, turn);
            assert!(!wake.free);
            for _ in 0..11 {
                wake.observe(true, false, tick, turn);
                assert!(!wake.free);
            }
        }
        wake.observe(true, false, tick, turn);
        assert!(wake.free);
        // A disturbance across the tile still needs a full swing.
        wake.observe(false, true, tick, turn);
        for _ in 0..23 {
            wake.observe(true, false, tick, turn);
            assert!(!wake.free);
        }
        wake.observe(true, false, tick, turn);
        assert!(wake.free);
    }

    #[test]
    fn a_pool_rests_once_its_waves_are_too_low_to_see() {
        for depth in [0.1_f64, 0.5, 3.] {
            let wave = |height: f64, long: f64| {
                carries_wave(depth, height * (GRAVITY / depth).sqrt(), 1., || {
                    height * std::f64::consts::TAU / long
                })
            };
            assert!(
                wave(5e-3, 20.) && wave(1e-3, 1.),
                "waves that show in {depth} m of water"
            );
            assert!(
                !wave(1.5e-3, 20.) && !wave(2e-4, 0.5),
                "ripples in {depth} m of water"
            );
        }
    }
    #[test]
    fn a_low_wave_ends_sooner_far_from_everybody() {
        let runs = |height: f64, distance: f64| {
            carries_wave(
                2.,
                height * (GRAVITY / 2.).sqrt(),
                super::faded(distance),
                || 0.,
            )
        };
        assert!(runs(3e-3, 0.) && runs(3e-3, 20.) && !runs(3e-3, 60.) && runs(0.03, 100.));
    }
    #[test]
    fn a_thin_sheet_draining_off_a_slope_stays_computed() {
        // Manning flow of a sheet on a 5 % grade.
        for depth in [2e-4_f64, 1e-3, 1e-2] {
            let speed = depth.powf(2. / 3.) * 0.05_f64.sqrt() / 0.03;
            assert!(
                carries_wave(depth, speed, 1., || 0.05),
                "{depth} m deep at {speed} m/s"
            );
        }
    }
}
#[inline]
pub(crate) fn below_wave_scale(depth: f64) -> bool {
    GRAVITY * depth * depth * depth <= WAVE_DISCHARGE.powi(2)
}
mod snow;
/// Steepest slope on which the snow of a cell stays.
pub(crate) fn snow_rest_slope(c: &crate::ground::GroundCell) -> f64 {
    snow::pack(c).rest_slope()
}
#[cfg(test)]
mod snow_tests;
#[cfg(test)]
mod thermal_tests;
#[derive(Default, Copy, Clone)]
struct Totals {
    drag: f64,
    thermal: bool,
    /// Its snow melts, or will in the next step.
    thaws: bool,
    /// By how much the exchange changed the depth of the water in any cell [m].
    shift: f64,
    conducting: bool,
    runoff: bool,
    source: Film,
    replan: bool,
    weather: f64,
    tide: f64,
    water: f64,
    snow: f64,
    sediment: f64,
    active: bool,
    remote: bool,
    /// By how much the soil of any cell looks different, see [`Patch::touch_silt`].
    silt: f64,
}

#[derive(Default)]
pub(crate) struct Environment {
    pub truck: crate::Location,
    pub forcing: Forcing,
    pub tide: bool,
}

/// Cells that answer for themselves in this step, by node, and their tiles.
///
/// A cell at rest was so among the neighbours of that moment. It is asked
/// again next to any that moves: a bank can become too steep across both axes
/// before any single face of it is.
#[derive(Default)]
struct Alert {
    /// By sheet.
    cells: Vec<CellMask>,
    /// The sheets with such cells and those beside them, in their order.
    busy: Vec<usize>,
    /// By sheet its place in there, if it has one.
    place: Vec<Option<u32>>,
}
impl Alert {
    fn rouse(
        &mut self,
        map: &Atlas,
        network: &Network,
        moving: impl Fn(&Patch) -> Option<&[bool]>,
    ) {
        let Self { cells, busy, place } = self;
        let count = map.patches.len();
        cells.clear();
        cells.resize(count + map.leaves.len(), CellMask::default());
        for k in network
            .tiles
            .iter()
            .copied()
            .chain(network.live.iter().map(|i| count + i))
        {
            let t = map.sheet(k);
            let Some(released) = moving(t).map(CellMask::of) else {
                continue;
            };
            cells[k].extend(released);
            let open = released.without(t.covered);
            if !open.any() {
                continue;
            }
            for (_, s) in network.beside(k) {
                if s.weft == Weft::Whole {
                    let around = [open.west(), open.east(), open.north(), open.south()]
                        .into_iter()
                        .fold(CellMask::default(), CellMask::or);
                    cells[k].extend(around.without(t.covered));
                    continue;
                }
                if let Weft::Joint(axis) = s.weft
                    && !open.reaches(axis as usize, s.a == k)
                {
                    continue;
                }
                let (a, b) = (map.sheet(s.a), map.sheet(s.b));
                for e in network.edges(s) {
                    if s.a == k && released.contains(e.a) && e.open(a, b) {
                        cells[s.b].mark(e.b);
                    }
                    if s.b == k && released.contains(e.b) && e.open(a, b) {
                        cells[s.a].mark(e.a);
                    }
                }
            }
        }
        place.clear();
        place.resize(cells.len(), None);
        for k in (0..cells.len()).filter(|&k| cells[k].any()) {
            place[k] = Some(0);
            for (_, s) in network.beside(k) {
                let other = if k == s.a { s.b } else { s.a };
                if place[other].is_some() {
                    continue;
                }
                // Gather only neighbours that can meet a face of this stencil.
                // A coarse edge may touch just part of a finer sheet.
                let reaches = match s.weft {
                    Weft::Joint(axis) => cells[k].reaches(axis as usize, k == s.a),
                    _ => network.edges(s).iter().any(|e| {
                        cells[k].contains(if k == s.a { e.a } else { e.b })
                            && e.open(map.sheet(s.a), map.sheet(s.b))
                    }),
                };
                if reaches {
                    place[other] = Some(0);
                }
            }
        }
        busy.clear();
        busy.extend((0..cells.len()).filter(|&k| place[k].is_some()));
        for (n, &k) in busy.iter().enumerate() {
            place[k] = Some(n as u32);
        }
    }
    /// The faces of a sheet that take part: those beside one of these cells.
    #[inline]
    fn each_face(
        &self,
        k: usize,
        map: &Atlas,
        network: &Network,
        f: impl FnMut(u32, &Span, &Edge),
    ) {
        let pick = |k: usize| Pick {
            any: self.cells[k],
            none: CellMask::default(),
        };
        network.each_face(
            map,
            k,
            |s| (self.cells[s.a].any() || self.cells[s.b].any()).then(|| [pick(s.a), pick(s.b)]),
            f,
        );
    }
}

/// What the soil that leaves and enters a column carries along, all in m³: soil,
/// its water that is still sinking and that of the ground water, and soil times
/// the share of its pores that was full before.
#[derive(Default, Copy, Clone)]
struct Carried {
    gained: f64,
    out: [f64; 2],
    came: f64,
    damp: f64,
}
impl Carried {
    /// Hand it over, to a column whose soil has moved already. The part of it that
    /// lies firm below is so deep, and the surface was at a height before.
    fn settle(
        &self,
        c: &mut crate::ground::GroundCell,
        area: f64,
        firm: f64,
        before: f64,
        wet: &mut bool,
    ) {
        let e = &mut c.env;
        let whole = c.layer.loose_depth() * area;
        let kept = (whole - self.gained).max(0.);
        // Losing soil leaves the same fraction of its pores damp. Multiplying
        // and dividing it back can round a whole layer past saturation.
        if self.gained > 0. && whole > 0. {
            e.damp = (e.damp * kept + self.damp) / (kept + self.gained).max(whole);
        }
        if self.out == [0.; 2] && self.came == 0. && e.pore_water == 0. {
            c.sync();
            return;
        }
        e.pore_water = (e.pore_water - (self.out[0] + self.out[1]) / area).max(0.);
        e.soak = (e.soak - self.out[0] / area).max(0.).min(e.pore_water);
        if e.soak > 0. {
            e.front = (e.front + c.layer.height() - before).max(0.);
        }
        c.sync();
        let e = &mut c.env;
        let came = self.came / area;
        // On firm ground that is not full it stays up there and sinks from there.
        if firm > 0. && e.ground_water() < 0.98 * firm {
            e.soak += came;
            e.front = e.front.max(c.layer.depth() - firm);
        }
        e.pore_water += came;
        crate::edit::expel_excess_pores(c, wet);
    }
}
/// Excess acceleration in m/s² below which a slide only just begins or has all
/// but ended: as for a parked pickup, or 0.04 degrees of slope.
const NUDGE: f64 = 6e-3;

/// Whether a slide only just begins or has all but ended: a push of less than
/// 6 mm/s² beyond what holds it, as for a parked pickup, or 0.04 degrees of slope.
#[inline]
fn hardly_moves(velocity: [f64; 2], dt: f64) -> bool {
    velocity[0].hypot(velocity[1]) < NUDGE * dt
}
/// How long the next step of a slide can be, in s, if `left` is what remains of a
/// tick of `dt` and nothing passes more than `rate` cells in a second.
///
/// A tick takes a handful of steps. If one needs very many, soil or snow has a
/// speed that nothing has, and that is a mistake somewhere else. A world that
/// somebody plays in goes on with a step that is too long for it, and counts that.
fn next_step(left: f64, dt: f64, rate: f64, cut: &mut usize) -> f64 {
    const MOST: f64 = 256.;
    let step = 0.4 / rate;
    if step >= dt / MOST {
        return left.min(step);
    }
    debug_assert!(false, "soil or snow passes {rate} cells in a second");
    *cut += 1;
    left.min(dt / MOST)
}
/// Depth in m that has to leave a cell at rest within `dt` for soil to slide:
/// 2 mm in a minute. A bank nears its slope of repose ever more slowly, and at
/// some point it stands. What moves already is not held; between rest and
/// `NUDGE * dt` the deadband fades linearly so there is no step in speed.
#[inline]
fn least_slide(velocity: [f64; 2], dt: f64) -> f64 {
    const CREEP: f64 = 3e-5;
    let limit = NUDGE * dt;
    let still = if limit > 0. {
        (1. - velocity[0].hypot(velocity[1]) / limit).clamp(0., 1.)
    } else {
        0.
    };
    CREEP * dt * still
}
/// Soft-threshold a donor-limited face transfer against `deadband` (m³) so
/// fluxes fade continuously to zero instead of jumping at the creep cutoff.
#[inline]
fn slide_share(raw: f64, share: f64, deadband: f64) -> f64 {
    let excess = raw - deadband;
    if excess > 0. && raw > 0. {
        share * (excess / raw)
    } else {
        0.
    }
}

/// Which tiles a tick asks, for tests.
#[cfg(test)]
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Asks {
    #[default]
    Few,
    /// Also those of which it knows that nothing happens there.
    Still,
    /// All of them, and none waits for its turn.
    All,
}
/// Seconds between two turns of a tile in which air, snow, water and soil exchange
/// something. Rain of 20 mm in an hour brings a thousandth of a millimetre in that time,
/// and a rut takes minutes to drain. Each law gets the time that has passed.
const EXCHANGE: f64 = 0.25;
/// How far such a turn may lift or lower water at once, m. Coarse sand and gravel drink
/// faster, and go along in every step.
const SIPS: f64 = 1e-4;
/// Stress on the ground below which nothing comes loose any more, Pa. The finest soil needs
/// 0.12.
const PRESSES: f64 = 0.05;
/// Air in the water below which nobody sees its foam fade, m. In bubbles of 2 mm it covers
/// less than a hundredth of the water.
pub(crate) const FROTH: f64 = 1e-5;
/// Whether a cell may not wait for that turn: its water runs through more than half of a
/// cell meanwhile and may take soil along, it carries foam, or something stirred it. A film
/// in the hollows of rough ground is too thin for bubbles.
fn hurries(c: &crate::ground::GroundCell, speed: f64, dx: f64) -> bool {
    let w = &c.env.water;
    w.depth > STRIKES && (speed * EXCHANGE > 0.5 * dx || w.cargo[0] > FROTH)
        || w.depth > 0. && c.env.stress_pa > PRESSES
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Dynamics {
    #[cfg(test)]
    #[serde(skip)]
    pub(crate) durations: [std::time::Duration; 5],
    #[serde(skip)]
    network: Network,
    fluid: Option<Box<fluid::Fluid>>,
    paused: oxel_systems::Time,
    #[serde(skip)]
    totals: Vec<Totals>,
    soil: soil_flow::Solver,
    bank: bank::Bank,
    #[serde(skip)]
    snow: snow::Solver,
    seepage: seepage::Seepage,
    /// The weather of the last tick.
    weather: Option<Forcing>,
    #[cfg(test)]
    #[serde(skip)]
    pub(crate) asks: Asks,
    /// Tiles that the last tick did not have to ask.
    #[cfg(test)]
    #[serde(skip)]
    pub(crate) spared: std::sync::atomic::AtomicUsize,
}
impl Dynamics {
    pub(crate) fn bank_params(&self) -> &bank::BankParams {
        &self.bank.params
    }
    pub(crate) fn set_bank_params(&mut self, params: bank::BankParams) {
        self.bank.params = params;
    }
    pub(crate) fn soil_flow_params(&self) -> &soil_flow::SoilFlowParams {
        &self.soil.params
    }
    pub(crate) fn set_soil_flow_params(&mut self, params: soil_flow::SoilFlowParams) {
        self.soil.params = params;
    }
    pub(crate) fn set_soil_params(&mut self, params: oxel_soil::SoilParams) {
        self.bank.soil = params;
    }
    /// All three passes of a tick, one after the other.
    #[cfg(test)]
    pub fn step(&mut self, map: &mut Atlas, env: Environment, dt: f64, d: &mut Diagnostics) {
        self.slide(map, dt, d);
        self.flow(map, env.truck, dt, d);
        self.sources(map, env, dt, d);
    }
    /// Soil and snow that are too steep give way, until they stand.
    pub fn slide(&mut self, map: &mut Atlas, dt: f64, d: &mut Diagnostics) {
        #[cfg(test)]
        let started = std::time::Instant::now();
        map.follow();
        self.network.weave(map);
        #[cfg(test)]
        {
            self.durations = Default::default();
            self.durations[0] = started.elapsed();
        }
        #[cfg(test)]
        let solids = std::time::Instant::now();
        self.slide_soil(map, dt, d);
        self.slide_snow(map, dt, d);
        map.hand_all_up();
        self.bank.crumble(map, &self.network);
        map.count_hosts();
        #[cfg(test)]
        {
            self.durations[1] = solids.elapsed();
        }
    }
    /// Keep the phase of incident waves while the boundary is paused.
    pub fn stop_flow(&mut self) {
        if let Some(fluid) = self.fluid.take() {
            self.paused = fluid.now();
        }
    }
    /// Free water runs downhill, carries its load and presses on the pickup
    /// at `truck`.
    pub fn flow(&mut self, map: &mut Atlas, truck: crate::Location, dt: f64, d: &mut Diagnostics) {
        d.pressure_impulse_ns = [0.; 3];
        d.pressure_couple_nms = [0.; 3];
        (d.substeps, d.water_cells) = (0, 0);
        #[cfg(test)]
        let begin = std::time::Instant::now();
        self.network.build(map);
        self.fluid
            .get_or_insert_with(|| Box::new(fluid::Fluid::new(self.paused)))
            .advance(map, &self.network, truck, dt, d);
        #[cfg(test)]
        {
            self.durations[2] += begin.elapsed();
        }
    }
    /// What the air, the snow, the water and the soil of each column exchange.
    #[cfg(test)]
    pub fn sources(&mut self, map: &mut Atlas, env: Environment, dt: f64, d: &mut Diagnostics) {
        self.sources_in(map, env, dt, d, GRAVITY);
    }

    pub fn sources_in(
        &mut self,
        map: &mut Atlas,
        env: Environment,
        dt: f64,
        d: &mut Diagnostics,
        gravity: f64,
    ) {
        #[cfg(test)]
        let started = std::time::Instant::now();
        self.network.build(map);
        #[cfg(test)]
        self.spared.store(0, std::sync::atomic::Ordering::Relaxed);
        #[cfg(test)]
        let (spared, asks) = (&self.spared, self.asks);
        let Environment { truck, tide, .. } = env;
        let falling = Forcing {
            time_s: map.now + dt,
            ..env.forcing
        };
        let dry = Forcing {
            rain_mps: 0.,
            snowfall_mps: 0.,
            ..falling
        };
        d.active_tiles = self.network.tiles.len();
        d.active_cells = self.network.nodes;
        d.dynamic_tiles = 0;
        d.offscreen_tiles = 0;
        d.water_m3 = 0.;
        d.snow_swe_m3 = 0.;
        d.sediment_m3 = 0.;
        self.totals.resize(map.patches.len(), Totals::default());
        let (site, serial, time) = (map.site.clone(), map.serial, d.time);
        // The stations of the sky melt and wet what rests, see `weathering.rs`.
        let weathered = map.under_sky;
        let least = least_film(map);
        let water = map.water;
        let flows = water.detail != crate::WaterDetail::Off;
        // What lies beyond the wall of a closed box never moves.
        let walls = site.corners();
        let pool = flows && walls.is_none() && !map.restless && map.sea.is_none();
        let inside = |t: &Patch, i: usize| walls.is_none_or(|walls| within(walls, t, i));
        // What a column exchanges follows from its state and the weather. So
        // where that changed no bit it changes none until one of them does.
        // The time is no weather. Snow ages by it whenever somebody asks. Nor is the
        // length of a tick: one that is still in short ones is so in longer ones, and a
        // moment in which the game slows down must not wake all of the land. The wind
        // only packs what falls.
        let weather = Some(Forcing {
            time_s: 0.,
            wind_mps: 0.,
            ..dry
        });
        let before = std::mem::replace(&mut self.weather, weather);
        let steady = before == weather;
        let soil = self.bank.soil;
        crate::workers::zip(&mut map.patches, &mut self.totals, |tile, row| {
            if !tile.active {
                return;
            }
            *row = Totals::default();
            // An edit or a moving body can impart speed even with flow off.
            if !flows && tile.water_stirred() {
                tile.halt_water(serial);
            }
            let area = tile.area();
            let mut changed = false;
            let mut signal = 0_f64;
            let mut creeps = false;
            let mut pushed = false;
            let mut wet = false;
            let mut revised = CellMask::default();
            let mut film = Film::default();
            let dx = tile.spacing();
            let n = tile.n();
            let sea = site.inlet().filter(|i| flows && tide && i.opens(tile.key));
            let inlet = sea.is_some();
            let mut wx = [0.; 16];
            let mut wz = [0.; 16];
            // A named catchment takes the world rain once, even when
            // the driver's storm overlaps it. A spring joins as liquid,
            // with the same zero horizontal impulse as incident rain.
            let supply = site.supply(tile.key);
            let mut local = falling;
            if let Some(spring) = supply {
                local.rain_mps += spring;
                if local.rain_mps > 0. || local.snowfall_mps > 0. {
                    wx.fill(1.);
                    wz.fill(1.);
                }
            } else if falling.rain_mps > 0. || falling.snowfall_mps > 0. {
                let p = tile.point(0).relative_to(truck);
                // Weather integrates over the actual fine area even when a
                // coarse cut cell contains both a beach and a channel.
                let offset = 0.5 * (dx - crate::CELL);
                storm_weights(p[0] - offset, crate::CELL, &mut wx);
                storm_weights(p[2] - offset, crate::CELL, &mut wz);
            }
            // An open, fully wetted cell takes the area mean, even in
            // the tapered part of the storm. Cut banks and snow keep
            // the finer footprint for infiltration and phase changes.
            let mean = |weights: &[f64; SIDE], j: usize| {
                let width = SIDE / n;
                weights[j * width..(j + 1) * width].iter().sum::<f64>() / width as f64
            };
            // Beyond the storm it is a day like any other.
            let precipitating = wx.iter().any(|&w| w > 0.) && wz.iter().any(|&w| w > 0.);
            let forcing = if precipitating { local } else { dry };
            // At equilibrium the submerged fine pores are already full.
            // Unsaturated dry subcells in a restricted column cannot draw
            // down an adjacent pool. Warming, rain and changes still act.
            if (site.rests(tile.key) || weathered && !tile.wet)
                && supply.is_none()
                && !tile.altered
                && !precipitating
                && !inlet
                && tile.awake <= 0.
                && !tile.soil_active
                && !tile.snow_active
                && forcing.air_temp_c == site.temperature()
                && forcing.solar_wm2 == 0.
            {
                row.water =
                    tile.baseline.water_m3 + tile.baseline.pore_m3 + tile.baseline.snow_liquid_m3;
                row.snow = tile.baseline.snow_swe_m3;
                // Water that nobody has touched comes to rest like any other, or the
                // whole lake would be worked out for as long as somebody is near.
                if tile.calm == 0. {
                    tile.mark = None;
                }
                row.replan |= tile.rest_for(dt, false);
                tile.still += dt;
                tile.coasts += dt;
                return;
            }
            let runs = |t: &Patch| {
                t.awake > 0. || t.draining || t.jostled || t.received_drain || t.film.any()
            };
            // Soil-free, snow-free tiles (level-invariant) can take liquid rain
            // between exchange turns without decoupling infiltration or snow
            // phase changes. Permeable ground and snow keep rain coupled with
            // pores and heat on their quarter-second turn.
            let liquid_only = precipitating
                && forcing.snowfall_mps == 0.
                && tile.data.iter().all(|c| {
                    c.env.soil == [0.; 4] && c.env.snow_swe == 0. && c.env.snow_liquid == 0.
                });
            let settled = steady
                && !precipitating
                && !runs(tile)
                && !tile.thermal
                && tile.pace.holds.is_some_and(|h| h.settled);
            // Whether it is the turn of the tile. One that is settled has only dry
            // snow to warm, if that.
            let due = if settled {
                tile.conducting && tile.conducts_at(forcing.time_s, dt)
            } else {
                !steady
                    || forcing.snowfall_mps > 0.
                    || supply.is_some_and(|s| s > 0.) && !liquid_only
                    || inlet
                    || tile.jostled
                    || tile.pace.hurries
                    || tile.turns(EXCHANGE, forcing.time_s, dt)
            };
            #[cfg(test)]
            let due =
                due || asks == Asks::All || asks == Asks::Still && settled && !tile.conducting;
            // Beside water that moves a wave may come in. That moves some of its own water.
            let known = tile.pace.holds.filter(|h| {
                !due && !liquid_only && !runs(tile) && (settled || !tile.runs || h.quiet)
            });
            #[cfg(test)]
            let known = known.filter(|_| asks == Asks::Few);
            let waited = if due {
                std::mem::take(&mut tile.pace.waits)
            } else {
                if !settled || tile.conducting {
                    tile.pace.waits += dt;
                }
                0.
            };
            if flows && !tile.runs && !settled {
                tile.pace.trail.drag += dt;
            }
            if due {
                row.drag = std::mem::take(&mut tile.pace.trail.drag);
            }
            if let Some(Holds { sums, .. }) = known {
                [row.water, row.snow, row.sediment] = sums;
                let local_input = precipitating && (supply.is_some() || tile.pool.is_none());
                row.replan |= tile.rest_for(dt, local_input);
                tile.still += dt;
                tile.coasts += dt;
                row.active = !settled && (tile.thermal || tile.conducting);
                row.remote = row.active && !tile.near;
                #[cfg(test)]
                spared.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            tile.pace.holds = None;
            // What passed under another weather comes before this one. What fell meanwhile
            // comes with this one.
            let then = before.filter(|_| waited > 0. && !steady && !precipitating);
            let mut hurried = false;
            let mut soon = false;
            let altered = tile.altered;
            let mut current = false;
            let mut quiet = pool
                && tile.wet
                && !inlet
                && !precipitating
                // Mooring already keeps the contact stencil running on
                // a change of displacement. An incident ripple can change
                // immersion even while a wheel stays perfectly still.
                && !tile.forcing_site
                && tile.wake.is_none()
                && !tile.draining
                && !tile.film.any()
                && tile.pool.is_some();
            // The free surface carries potential energy proportional
            // to the integral of squared elevation. A single cell at
            // a wheel may crest higher than the surrounding open water.
            let mut crest = false;
            let mut relief = 0.;
            let mut open = 0;
            let mut seeps = false;
            for i in 0..tile.data.len() {
                let stage = sea.filter(|_| i % n == n - 1).map(|sea| sea.level(time));
                let reservoir = stage.is_some();
                let e = &tile.data[i].env;
                quiet &= e.water.depth > FILM || e.displacement > 0.;
                let mut over = waited + dt;
                if e.water.depth == 0.
                    && e.snow_swe == 0.
                    && e.snow_liquid == 0.
                    && e.pore_water == 0.
                    && !precipitating
                    && !reservoir
                    && e.stress_pa == 0.
                {
                    continue;
                }
                if let Some(then) = then
                    && tile.dry_conduction(i, serial, then, dt, waited).is_some()
                {
                    over = dt;
                }
                let e = &tile.data[i].env;
                // Restriction and phase change do not commute. Retain
                // subcell exposure on cut banks and through melt, snowfall
                // and refreezing. Flat open water still advances in bulk.
                let on_fine = tile.level > 0
                    && (precipitating
                        && (forcing.snowfall_mps > 0.
                            || e.water.depth <= FILM
                            || e.pore_water < e.pore_capacity())
                        || e.snow_liquid > 0.
                        || e.snow_swe > 0.
                            && (e.water.depth > 0.
                                || forcing.solar_wm2 != 0.
                                || forcing.heat_transfer_wm2k > 0.
                                    && (e.snow_temp_c != forcing.air_temp_c || altered))
                        || tile
                            .shapes
                            .last()
                            .expect("a shape for each level")
                            .partially_wet(i, e.water.depth));
                if !precipitating && !reservoir && e.snow_swe > 0. && e.water.depth == 0. {
                    if weathered && e.snow_liquid <= 0.03 * e.snow_swe && e.stress_pa == 0. {
                        row.snow += area * e.snow_swe;
                        continue;
                    }
                    if let Some(heat) = due
                        .then(|| tile.dry_conduction(i, serial, forcing, dt, over))
                        .flatten()
                    {
                        row.snow += area * tile.data[i].env.snow_swe;
                        row.conducting |= heat.changed;
                        row.thermal |= heat.thaws[0];
                        row.thaws |= heat.thaws[0];
                        soon |= heat.thaws[1];
                        continue;
                    }
                }
                // Soil-free, snow-free tiles, snowfall and springs charge just
                // this step; permeable or snowy ground couples accumulated rain
                // with infiltration and heat across its quarter-second turn.
                let at = |k: usize| {
                    let share = if on_fine || n == SIDE {
                        wx[k % SIDE] * wz[k / SIDE]
                    } else {
                        mean(&wx, k % n) * mean(&wz, k / n)
                    };
                    let per_tick =
                        liquid_only || forcing.snowfall_mps > 0. || supply.is_some_and(|s| s > 0.);
                    let weight = if per_tick { share * (dt / over) } else { share };
                    Forcing {
                        rain_mps: forcing.rain_mps * weight,
                        snowfall_mps: forcing.snowfall_mps * weight,
                        ..forcing
                    }
                };
                // Soil-free, snow-free tiles take liquid rain between exchange
                // turns without disturbing infiltration or snow phase changes.
                // Permeable ground and snow wait for `due` so rain stays
                // coupled with pores and heat.
                let mut apply = |c: &mut crate::ground::GroundCell, k, area, boundary| {
                    let f = if precipitating { at(k) } else { forcing };
                    if !due {
                        let depth = f.rain_mps * dt;
                        c.env.water_input(depth);
                        row.weather += depth * area;
                        row.shift = row.shift.max(depth);
                        return depth > 0.;
                    }
                    let soak = c.env.soak;
                    let applied = advance_source(c, f, over, boundary, area, k, row, &soil);
                    seeps |= c.env.soak != soak;
                    applied
                };
                if due || liquid_only {
                    if on_fine {
                        changed |= tile.transform(i, |leaf, k| {
                            let boundary = stage.filter(|_| k % SIDE == SIDE - 1);
                            let applied = apply(leaf, k, crate::CELL * crate::CELL, boundary);
                            if applied {
                                revised.mark(k);
                            }
                            applied
                        });
                    } else if apply(&mut tile.data[i], i, area, stage) {
                        changed = true;
                        revised.mark_block(i, tile.level);
                    }
                }
                let c = &tile.data[i];
                let w = &c.env.water;
                wet |= w.depth > 0.;
                if w.depth > least && tile.film.contains(i) {
                    film.mark(i);
                }
                let u = w.vx.hypot(w.vz);
                current |= w.depth > 0. && u > 0.;
                if quiet {
                    // A wave can be at its turning point. Bound the head
                    // available to the water as well as its actual rise.
                    // A stationary immersed body hides part of the column.
                    // A few drops squeezed under a tyre can be fast.
                    // Compare their kinetic energy with that of the
                    // whole water column they would have to lift.
                    quiet = w.cargo[0] <= FROTH
                        && (w.depth <= least
                            || w.depth * u * u
                                <= (w.depth + c.env.displacement) * 2. * gravity * FELT[0]);
                    if c.env.displacement == 0. {
                        let dh = tile.stage(i) - tile.pool.expect("a level pool");
                        relief += dh * dh;
                        open += 1;
                        // Even a local crest must be below the amplitude
                        // of a full swing, from trough to peak.
                        quiet &= w.depth > FILM;
                        crest |= dh.abs() > 2. * FELT[0];
                    }
                }
                hurried |= hurries(c, u, dx);
                let lean = || falls(tile, i, inside);
                // A film that runs off goes on until it is gone.
                row.runoff |= tile.draining && w.depth < FILM && carries_wave(w.depth, u, 1., lean);
                if flows && carries_wave(w.depth, u, tile.far, lean) {
                    signal = signal.max(u + (gravity * w.depth).sqrt());
                    pushed = pushed
                        || tile.far == 1.
                        || w.depth < FILM
                        || u > water.drift_mps * tile.far
                        || carries_wave(w.depth, water.turn_s * gravity * lean(), tile.far, || 0.);
                }
                // The meniscus under a tyre is not a draining sheet.
                creeps |= w.depth + c.env.displacement < FILM
                    && w.depth * u > WAVE_DISCHARGE * 0.01
                    && lean() > LEAN;
                row.water += area * (w.depth + c.env.pore_water + c.env.snow_liquid);
                row.snow += area * c.env.snow_swe;
                row.sediment += area * w.cargo[4..].iter().sum::<f64>();
            }
            // A wave leans once in half a swing. What has not for longer is a current.
            tile.coasts = if pushed { 0. } else { tile.coasts + dt };
            if tile.coasts > 2. * water.turn_s {
                signal = 0.;
            }
            let mut stirs = crate::unrest::Stirs::Wave;
            tile.still = if signal > 0. { 0. } else { tile.still + dt };
            // A long swing stands still at its turn. What its lean would give
            // it before the turn counts as speed. If that does not come, the lean
            // is that of two pools in one tile and drives nothing.
            // At a shore it only rises and falls, without speed or lean.
            if signal == 0. && wet && tile.runs {
                let (deep, level, lean) = tilt(tile, inside);
                if tile.calm == 0. {
                    tile.mark = None;
                }
                let mark = *tile.mark.get_or_insert(level);
                let turns = tile.still < 2. * water.turn_s
                    && carries_wave(deep, water.turn_s * gravity * lean, tile.far, || 0.)
                    && !(pool && !precipitating && !inlet && below_sight(tile, gravity));
                if turns || deep > 0. && (level - mark).abs() > FELT[0] * tile.far {
                    stirs = if turns {
                        crate::unrest::Stirs::Turn
                    } else {
                        crate::unrest::Stirs::Level
                    };
                    signal = (gravity * deep).sqrt();
                }
            }
            // A pool enters quiet water on RMS amplitude. Leave it on
            // the peak limit above, so a wave crossing a tile boundary
            // cannot chatter between the two solvers at the RMS limit.
            quiet &= open > 0
                && (tile.pace.trail.free && !crest || relief <= f64::from(open) * FELT[0].powi(2));
            tile.pace.trail.observe(quiet, crest, dt, water.turn_s);
            if tile.pace.trail.free {
                signal = 0.;
            }
            if changed {
                tile.touch_silt(serial, revised, row.silt);
            }
            tile.seeping |= seeps;
            tile.pace.hurries = hurried || row.shift * EXCHANGE > SIPS * (waited + dt);
            if due {
                tile.pace.melts = row.thaws;
            } else {
                (row.thermal, row.conducting, row.thaws) =
                    (tile.thermal, tile.conducting, tile.pace.melts);
            }
            if tile.thermal != row.thermal || tile.conducting != row.conducting {
                tile.thermal = row.thermal;
                tile.conducting = row.conducting;
                row.replan = true;
            }
            tile.wet = wet;
            // A newly loaded guard can have its own sloping lake or tide.
            // Generating its next neighbour immediately would propagate the
            // activity signal one tile per tick, independent of wave speed.
            tile.front = (tile.front + signal * dt).min(crate::atlas::TILE);
            if let Some(s) = tile.wake {
                let before = (s * 2. / crate::atlas::TILE).floor();
                let next = s + signal * dt;
                let after = (next * 2. / crate::atlas::TILE).floor();
                tile.wake = (after <= 5.).then_some(next);
                row.replan |= after != before;
            }
            // A melt pulse enters after this tick's hydraulic solve.
            // Its receiving stencil must exist before the next one,
            // including on the tick that consumes the final ice.
            // An entire coarse cell of meltwater can still have a
            // one-cell wetting front. Keep the support of every new
            // local source, independent of unrelated melting elsewhere.
            film.extend(row.source);
            row.runoff |= (std::mem::take(&mut tile.received_drain) || row.thaws) && film.any();
            row.runoff &= flows;
            if !row.runoff {
                film = Film::default();
            }
            if tile.draining != row.runoff || tile.film.any() != film.any() {
                tile.draining = row.runoff;
                row.replan = true;
            }
            tile.film = film;
            if row.runoff {
                tile.front = crate::atlas::TILE;
            }
            // Where the water rests, frost and soil have changed its level by so much.
            if flows && tile.awake <= 0. {
                tile.fell += row.shift;
                // A spring can flow over a bank long before its rise
                // subtends a visible angle at a distant observer.
                let scale = if supply.is_some() { 1. } else { tile.far };
                if tile.fell > STRIKES * scale {
                    row.replan |= tile.rouse();
                }
            }
            if signal > 0. && tile.front >= crate::atlas::TILE {
                if tile.awake <= 0. {
                    row.replan = true;
                }
                tile.awake = Patch::AWAKE;
                tile.pace.stirs = stirs;
            }
            // Rain on a level pool adds no current. Its accumulated
            // rise wakes the faces above, just like a melt pulse. Keep
            // moving fronts and local discharges on their normal clock.
            let local_input = precipitating && (supply.is_some() || tile.pool.is_none());
            row.replan |= tile.rest_for(dt, signal > 0. || creeps || local_input || inlet);
            if tile.awake > 0. || tile.thermal || tile.conducting || tile.draining {
                row.active = true;
                if !tile.near {
                    row.remote = true;
                }
            }
            if tile.awake > 0. {
                tile.awake = (tile.awake - dt).max(0.);
                if tile.awake == 0. {
                    row.replan = true;
                }
            }
            // Drag may have been entirely handled by flow in this
            // exchange. The next interval can belong to the column.
            let settled = due
                && !((tile.pace.trail.free || !tile.runs) && current)
                && !changed
                && !soon
                && !precipitating
                && !inlet
                && signal == 0.
                && !creeps
                && !runs(tile)
                && !tile.thermal;
            tile.pace.holds = Some(Holds {
                sums: [row.water, row.snow, row.sediment],
                settled,
                quiet: signal == 0. && !creeps && tile.runs,
            });
        });
        for &k in &self.network.tiles {
            let row = &self.totals[k];
            map.replan |= row.replan;
            d.dynamic_tiles += usize::from(row.active);
            d.offscreen_tiles += usize::from(row.remote);
            d.weather_m3 += row.weather;
            d.tide_m3 += row.tide;
            d.water_m3 += row.water;
            d.snow_swe_m3 += row.snow;
            d.sediment_m3 += row.sediment;
        }
        self.seepage
            .step(map, &self.network, dt, &mut self.bank.soaked);
        map.end_climate(dry, dt);
        #[cfg(test)]
        {
            self.durations[4] = started.elapsed();
        }
    }
}

/// By what share grains that came or went change the look of the soil. One layer
/// of them hides bare rock. In deep soil they mix with what lies there, and what
/// counts is that the ground rises: 0.1 mm is the least that anybody can see.
fn silted(was: &[f64; 4], now: &[f64; 4]) -> f64 {
    use oxel_soil::measured::DIAMETER_M;
    let moved = was.iter().zip(now).map(|(a, b)| (a - b).abs()).sum::<f64>();
    moved / (DIAMETER_M + was.iter().sum::<f64>()).min(0.05)
}

/// Films keep their tiles busy until they are as thin as this, m. Under a sky that is a
/// thousandth of a millimetre, which dries up in seconds. On bare rock nothing soaks in,
/// and thinner ones ran on over the land for ever, a cell with each tick.
fn least_film(map: &Atlas) -> f64 {
    if map.under_sky { 1e-6 } else { 0. }
}

/// Local sources act on the connected stocks in this column only.
#[expect(
    clippy::too_many_arguments,
    reason = "cell source exchange takes per-cell forcing, boundary, geometry and live soil parameters"
)]
fn advance_source(
    c: &mut crate::ground::GroundCell,
    f: Forcing,
    dt: f64,
    stage: Option<f64>,
    area: f64,
    i: usize,
    row: &mut Totals,
    soil: &oxel_soil::SoilParams,
) -> bool {
    let previous = c.env;
    let moisture = c.layer.moisture;
    // A tile can have spent part of the exchange interval in the face
    // solver. Debit only the time for which it hasn't already paid drag.
    if row.drag > 0. {
        let rough = c.env.roughness();
        let w = &mut c.env.water;
        let keep = oxel_hydro::bed_velocity_factor(w.depth, rough, w.vx, w.vz, row.drag);
        w.vx *= keep;
        w.vz *= keep;
    }
    let exchange = water::exchange_column_with(&mut c.env, f, dt, soil);
    let grown = c.env.water.depth - previous.water.depth;
    if grown != 0. {
        // Of frost, of what soaks in and of a trace that melts into a pool the water
        // hears once it adds up to a wave. What soaks out of the hollows of rough ground
        // would not have run anywhere.
        if grown > 0. || previous.water.depth > STRIKES {
            row.shift = row.shift.max(grown.abs());
        }
        let deep = previous.water.depth >= FILM;
        let melts = exchange.melt_m > 0.
            || exchange.refreeze_m == 0. && c.env.snow_liquid < previous.snow_liquid;
        if grown > 0. && melts && !deep {
            row.runoff = true;
            // Resolve the footprint of *added* liquid even on a thin
            // pre-existing film.
            // Use the whole local melt supply, including liquid
            // retained in the snow. A thin pre-wetted surface can
            // still be dominated by this source. A pool receiving
            // a trace of melt retains its own hydraulic scale.
            if previous.water.depth <= previous.snow_swe + previous.snow_liquid
                || below_wave_scale(previous.water.depth)
            {
                row.source.mark(i);
            }
        }
        // What soaks in goes on doing so, wherever everybody is.
        row.thermal |= exchange.infiltration_m > 0.
            && c.env.water.depth > 0.
            && c.env.water.depth < FILM
            && c.env.pore_water < c.env.pore_capacity();
    }
    // Compare actual stocks on the finest exposed support. Melting can
    // feed retained liquid without a single moving free-water face.
    let soon = c.env.snow_swe > 0. && Atlas::thaws_next(f, dt, c);
    row.thaws |= exchange.melt_m > 0. || soon;
    row.thermal |= soon
        || c.env.snow_swe > 0.
            && (previous.snow_swe != c.env.snow_swe || previous.snow_liquid != c.env.snow_liquid);
    row.conducting |= c.env.snow_swe > 0. && previous.snow_temp_c != c.env.snow_temp_c;
    // The last drop can soak into the bed under a submerged tyre.
    // Its occupancy belongs to the contact pass. Erasing it here
    // opens a whole wheel-deep hole until the next pass.
    c.layer.moisture = c.surface_moisture(&exchange);
    row.weather += exchange.precipitation_m * area;
    if let Some(stage) = stage {
        // The tide is an external reservoir, reported separately from rain.
        let diff = (stage - c.env.hydraulic_bed()).max(0.) - c.env.water.depth;
        c.env.water.depth += diff;
        row.tide += diff * area;
    }
    if c.env == previous {
        row.silt = row.silt.max((c.layer.moisture - moisture).abs());
        return c.layer.moisture != moisture;
    }
    if c.env.snow_swe == 0. {
        c.snow_drift = [0.; 2];
    } else if f.snowfall_mps > 0. {
        let old_share = previous.snow_swe / (previous.snow_swe + f.snowfall_mps * dt);
        c.snow_drift = c.snow_drift.map(|v| v * old_share);
    }
    c.layer.soil = c.env.soil;
    c.sync();
    let (now, was) = (&c.env, &previous);
    let snow = now.snow_swe != was.snow_swe || now.snow_depth != was.snow_depth;
    row.silt = row.silt.max(if snow {
        f64::INFINITY
    } else {
        silted(&was.soil, &now.soil).max((c.layer.moisture - moisture).abs())
    });
    true
}

/// A local storm follows the experiment. Intensity is constant to 9 m
/// and tapers with a cubic smoothstep to zero at 18 m on each axis.
/// Integrate over each actual cell. Total footprint is exactly 27² m².
fn storm_weights(first_center: f64, dx: f64, out: &mut [f64]) {
    fn integral(x: f64) -> f64 {
        let a = x.abs();
        if a <= 9. {
            return x;
        }
        let t = ((a - 9.) / 9.).min(1.);
        (9. * (1. + t - t * t * t * (1. - 0.5 * t))).copysign(x)
    }
    let start = first_center - dx * 0.5;
    let mut prev = integral(start);
    for (i, v) in out.iter_mut().enumerate() {
        let next = integral(start + (i + 1) as f64 * dx);
        *v = ((next - prev) / dx).clamp(0., 1.);
        prev = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{CELL, site::Site};
    use oxel_soil::Layer;
    #[test]
    fn slides_only_schedule_sheets_within_two_faces() {
        let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        for z in -1..=1 {
            for x in -1..=1 {
                map.ensure([x, z], 0);
            }
        }
        let mut net = Network::default();
        net.weave(&mut map);
        let mut alert = Alert::default();
        let centre = map.ids[&[0, 0]];
        for i in 0..SIDE * SIDE {
            map.patches[centre].released.fill(false);
            map.patches[centre].released[i] = true;
            alert.rouse(&map, &net, |t| (t.key == [0, 0]).then_some(&t.released));
            assert!(alert.place[centre].is_some());
            for &k in &net.tiles {
                let [x, z] = map.patches[k].key;
                let gap = |d, u: usize| match d {
                    -1 => u + 1,
                    0 => 0,
                    _ => SIDE - u,
                };
                let distance = gap(x, i % SIDE) + gap(z, i / SIDE);
                assert_eq!(alert.place[k].is_some(), distance <= 2, "{i} to {x},{z}");
            }
        }
    }

    #[test]
    fn a_slide_meets_the_leaf_instead_of_the_cells_it_covers() {
        let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        let left = map.ensure([-1, 0], 1);
        let right = map.ensure([0, 0], 0);
        map.refine([[0, 0]]);
        let leaf = map.patches.len() + map.leaf_ids[&[0, 0]];
        map.patches[left].disturb(0);
        let mut net = Network::default();
        net.weave(&mut map);
        let mut alert = Alert::default();
        // The leaf covers the first four of the eight coarse rows. At the
        // join, the cell on the next row also has a face to check.
        for row in 0..8 {
            let tile = &mut map.patches[left];
            tile.released.fill(false);
            tile.released[8 * row + 7] = true;
            alert.rouse(&map, &net, |t| (t.key == [-1, 0]).then_some(&t.released));
            assert!(alert.place[left].is_some());
            assert_eq!(alert.place[leaf].is_some(), row <= 4, "row {row}");
            assert_eq!(alert.place[right].is_some(), row >= 3, "row {row}");
        }
    }

    #[test]
    fn slide_seams_match_every_face_of_a_full_sheet() {
        let mut net = Network::default();
        net.draw();
        for axis in [0, 1] {
            let edges = &net.edges[net.joint[axis][0][0].clone()];
            for i in 0..SIDE * SIDE {
                let mut mask = CellMask::default();
                mask.mark(i);
                assert_eq!(mask.reaches(axis, true), edges.iter().any(|e| e.a == i));
                assert_eq!(mask.reaches(axis, false), edges.iter().any(|e| e.b == i));
            }
        }
    }

    #[test]
    fn shedding_soil_does_not_saturate_the_rest() {
        let mut c = crate::ground::GroundCell::default();
        c.layer.soil[3] = 0.703;
        c.layer.moisture = oxel_soil::Strata::FULL;
        c.env.damp = c.layer.moisture;
        c.sync();
        // A slide has already removed soil. No other soil came in.
        assert!(!c.is_soaked());
        Carried::default().settle(&mut c, CELL * CELL, 0., 0.8, &mut false);
        assert_eq!(c.env.damp, oxel_soil::Strata::FULL);
        assert!(!c.is_soaked());
    }

    #[test]
    fn exchanging_the_last_drop_cannot_remove_the_body_above_it() {
        let mut c = crate::ground::GroundCell::default();
        c.env.displacement = 0.2;
        c.env.displacement_level_m = Some(0.2);
        advance_source(
            &mut c,
            Environment::default().forcing,
            1. / 60.,
            None,
            CELL * CELL,
            0,
            &mut Totals::default(),
            &oxel_soil::SoilParams::default(),
        );
        assert_eq!(c.env.water.depth, 0.);
        assert_eq!(c.env.head(), 0.2);
        assert_eq!(c.env.displacement_level_m, Some(0.2));
        c.env.begin_contact();
        assert_eq!(c.env.head(), 0.);
        assert_eq!(c.env.previous_displacement, 0.2);
    }

    #[test]
    fn a_distant_pool_can_rest_at_an_invisible_turn() {
        // The clock sees the same small lean at every visit. Multiplying
        // it by the whole turn time would predict a much larger wave.
        for (distance, rise, rests) in [
            (0., 0.0005, false),
            (30., 0.0005, false),
            (40., 0.0005, true),
            (40., 0.01, false),
        ] {
            for dt in [1. / 60., 0.037] {
                let mut map = Atlas::new(Site::new(std::sync::Arc::new(|_: [f64; 2]| {
                    crate::Column {
                        height: -4.,
                        water_level: Some(0.),
                        ..Default::default()
                    }
                })));
                let k = map.ensure([0, 0], 3);
                let t = &mut map.patches[k];
                assert_eq!(t.pool, Some(0.));
                t.runs = true;
                t.still = 0.;
                t.far = faded(distance);
                t.rouse();
                for (i, c) in t.data.iter_mut().enumerate() {
                    let w = &mut c.env.water;
                    w.depth += if i % 2 == 0 { -rise } else { rise };
                    w.vz = 0.001;
                }
                t.touch(1);
                let mut dynamics = Dynamics::default();
                let mut d = Diagnostics::default();
                while map.now < Patch::AWAKE + 2. * dt {
                    dynamics.sources(&mut map, Environment::default(), dt, &mut d);
                    map.now += dt;
                }
                let t = &map.patches[k];
                assert_eq!(t.rests(), rests, "{distance} m, rise {rise}, dt {dt}");
                assert_eq!(d.dynamic_tiles, usize::from(!rests));
                for (i, c) in t.data.iter().enumerate() {
                    let h = 4. + if i % 2 == 0 { -rise } else { rise };
                    let w = &c.env.water;
                    assert_eq!([w.depth, w.vx, w.vz], [h, 0., 0.001]);
                }
            }
        }
    }

    #[test]
    fn a_trickle_under_a_stationary_tyre_is_not_a_draining_beach() {
        use std::sync::Arc;
        let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
            height: -0.2,
            water_level: Some(0.),
            ..Default::default()
        }));
        let mut map = Atlas::new(site);
        let k = map.ensure([0, 0], 0);
        let t = &mut map.patches[k];
        t.pace.trail.free = true;
        t.calm = Patch::AWAKE;
        t.runs = true;
        t.contacted = true;
        let c = &mut t.data[1].env;
        c.displacement = 0.201;
        c.water.depth = 0.001;
        c.water.vx = 0.3;
        t.touch(1);
        Dynamics::default().sources(
            &mut map,
            Environment::default(),
            1. / 60.,
            &mut Diagnostics::default(),
        );
        let t = &map.patches[k];
        assert!(t.pace.trail.free);
        assert!(t.rests());
    }

    #[test]
    fn a_coasting_tile_pays_drag_only_while_the_flow_solver_is_out() {
        use std::sync::Arc;
        let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
            height: -1.,
            water_level: Some(0.),
            ..Default::default()
        }));
        let mut map = Atlas::new(site);
        let k = map.ensure([0, 0], 0);
        let t = &mut map.patches[k];
        t.pace.trail.free = true;
        t.calm = Patch::AWAKE;
        t.awake = 0.;
        for c in &mut t.data {
            c.env.water.vx = 0.04;
        }
        t.touch(1);
        let rough = t.data[0].env.roughness();
        let mut dynamics = Dynamics::default();
        let dt = 1. / 60.;
        // The first exchange is due immediately, while the face solver
        // is still engaged. The next straddles the change of solver.
        for step in 0..65 {
            map.patches[k].runs = step < 5;
            dynamics.sources(
                &mut map,
                Environment::default(),
                dt,
                &mut Diagnostics::default(),
            );
            map.now += dt;
        }
        let t = &map.patches[k];
        let elapsed = 1. - t.pace.trail.drag;
        assert!(elapsed >= 1. - EXCHANGE);
        let expected = 0.04 * oxel_hydro::bed_velocity_factor(1., rough, 0.04, 0., elapsed);
        assert!(
            (t.data[0].env.water.vx - expected).abs() < 1e-12,
            "got {} expected {expected} after {elapsed}",
            t.data[0].env.water.vx
        );
        assert_eq!(t.awake, 0.);

        // A second splash puts the same water back under the face solver.
        let t = &mut map.patches[k];
        t.data[0].env.water.depth += 0.01;
        t.touch(2);
        t.front = crate::atlas::TILE;
        dynamics.sources(
            &mut map,
            Environment::default(),
            dt,
            &mut Diagnostics::default(),
        );
        assert!(!map.patches[k].pace.trail.free);
        assert!(map.patches[k].awake > 0.);
    }

    #[test]
    fn a_film_and_a_channel_share_a_patch_but_not_an_activation_front() {
        // A channel runs along the lower edge of a wet bench. Both
        // cross the same patch boundary but only one carries the film.
        let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let left = map.ensure([-1, -4], 0);
        let mid = map.ensure([0, -4], 0);
        let right = map.ensure([1, -4], 0);
        for t in &mut map.patches {
            t.wet = true;
            for (i, c) in t.data.iter_mut().enumerate() {
                *c = Default::default();
                if i / 16 < 8 {
                    c.layer.bed = -0.375;
                    c.env.water.depth = 0.375;
                    c.env.water.vx = 0.12;
                }
                c.sync();
            }
        }
        let src = &mut map.patches[left];
        let i = 8 * 16 + 15;
        src.data[i].env.water.depth = 1e-7;
        src.data[i].env.water.vx = 0.25;
        src.draining = true;
        src.film.mark(i);
        let mut flow = fluid::Fluid::new(oxel_systems::Time(0));
        let mut graph = Network::default();
        let mut d = Diagnostics::default();
        graph.build(&mut map);
        for _ in 0..2 {
            flow.advance(&mut map, &graph, crate::Location::ZERO, 1. / 60., &mut d);
        }
        assert!(map.patches[mid].data[8 * 16].env.water.depth > 0.);
        assert!(map.patches[mid].film.any());
        assert!(
            !map.patches[right].film.any(),
            "unrelated through-flow inherited the film support"
        );
        let total = map
            .patches
            .iter()
            .flat_map(|t| &t.data)
            .map(|c| c.env.water.depth)
            .sum::<f64>();
        assert!((total - (384. * 0.375 + 1e-7)).abs() < 1e-12);
    }
    #[test]
    fn a_film_hands_off_to_the_receiver_when_the_source_soaks_in() {
        use crate::Location;
        // A thin pulse leaves porous sand for a sealed downslope cell.
        // All residual water on the donor infiltrates on the first step.
        for sign in [-1_i128, 1] {
            let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
            let a = m.ensure([0, -4], 0);
            let b = m.ensure([sign, -4], 0);
            for t in &mut m.patches {
                t.wet = false;
                for (i, c) in t.data.iter_mut().enumerate() {
                    *c = Default::default();
                    let x = t.key[0] * 16 + (i % 16) as i128;
                    c.layer.bed = -0.02 * (sign * x) as f64;
                    c.sync();
                }
            }
            let i = 16 * 8 + if sign > 0 { 15 } else { 0 };
            let j = 16 * 8 + if sign > 0 { 0 } else { 15 };
            let t = &mut m.patches[a];
            for c in &mut t.data {
                c.layer.soil[1] = 0.03;
                c.layer.bed -= c.layer.depth();
                c.sync();
            }
            let c = &mut t.data[i];
            c.env.water.depth = 1e-7;
            c.env.water.vx = sign as f64 * 0.2;
            t.wet = true;
            t.draining = true;
            t.film.mark(i);
            let mut d = Dynamics::default();
            let mut trace = Diagnostics::default();
            let truck = Location::at_cell(1 << 80, 0);
            d.step(
                &mut m,
                Environment {
                    truck,
                    ..Default::default()
                },
                1. / 60.,
                &mut trace,
            );
            let received = m.patches[b].data[j].env.water.depth;
            assert!(received > 0.);
            assert_eq!(m.patches[a].data[i].env.water.depth, 0.);
            assert!(!m.patches[a].draining);
            assert!((trace.water_m3 - 1e-7 * CELL * CELL).abs() < 1e-20);
            assert!(
                m.patches[b].draining && m.patches[b].film.any(),
                "lost {received:e} m heading {sign}"
            );
            m.activate(truck, truck);
            for k in [sign, 2 * sign] {
                let (index, _) = m.index([16 * k, -56]).unwrap();
                let t = &m.patches[index];
                assert!(t.active && t.level == 0);
            }
        }
    }
    /// Nothing soaks into rock, so the last of a film there runs on, ever thinner. Under
    /// a sky, which dries it up, that keeps no tile busy.
    #[test]
    fn a_trace_of_water_on_rock_keeps_no_tile_busy_under_a_sky() {
        use crate::{Column, Domain, Location};
        let busy = |depth: f64, sky: bool| {
            let mut w = Domain::new_empty(|[x, _]: [f64; 2]| Column {
                height: 0.2 * x,
                ..Column::default()
            });
            w.step_empty(1. / 60., Location::ZERO);
            w.bed.map.under_sky = sky;
            let (k, _) = w.bed.map.index([0, 0]).unwrap();
            let t = &mut w.bed.map.patches[k];
            for i in 0..64 {
                t.data[i].env.water.depth = depth;
                t.film.mark(i);
            }
            (t.wet, t.draining) = (true, true);
            for _ in 0..120 {
                w.step_empty(1. / 60., Location::ZERO);
            }
            let water = w.diagnostics().water_m3;
            assert!(
                (water / (64. * depth * CELL * CELL) - 1.).abs() < 1e-12,
                "{water} m3 left"
            );
            w.bed.map.patches.iter().filter(|t| t.film.any()).count()
        };
        assert!(busy(1e-3, true) > 0);
        assert!(busy(1e-8, false) > 0);
        assert_eq!(busy(1e-8, true), 0);
    }
    #[test]
    fn hydrostatic_pressure_uses_each_wet_face_and_its_true_lever_once() {
        use crate::{Location, atlas::TILE};
        // A flooded tank rests against a fully blocking moving-solid face.
        // Liquid rates are exactly zero but the solid still feels pressure.
        for (l, r) in [(0, 0), (0, 2), (2, 0), (1, 3)] {
            for axis in [0, 1] {
                for sign in [1., -1.] {
                    let q = 1_i128 << 92;
                    let key = [-q, q];
                    let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
                    let mut next = key;
                    next[axis] += 1;
                    let a = map.ensure(key, 0);
                    let b = map.ensure(next, 0);
                    for (t, flooded) in [(a, sign > 0.), (b, sign < 0.)] {
                        let tile = &mut map.patches[t];
                        tile.wet = flooded;
                        tile.contacted = !flooded;
                        for c in &mut tile.data {
                            *c = Default::default();
                            c.layer.bed = 1.25;
                            c.sync();
                            if flooded {
                                c.env.water.depth = 0.30;
                            } else {
                                c.env.displacement = 0.35;
                            }
                        }
                        tile.adapt(if t == a { l } else { r });
                    }
                    let base = Location::at_cell(key[0] * 16, key[1] * 16);
                    let truck = base.translated([0.2, 1.9, -0.4]);
                    let mut trace = Diagnostics::default();
                    let mut dynamics = Dynamics::default();
                    let dt = 1. / 60.;
                    dynamics.step(
                        &mut map,
                        Environment {
                            truck,
                            ..Default::default()
                        },
                        dt,
                        &mut trace,
                    );
                    let j = sign * 0.5 * 1000. * 9.81 * 0.30 * 0.30 * TILE * dt;
                    let dy = 1.25 + 0.30 / 3. - 1.9;
                    let moment = if axis == 0 {
                        [0., (TILE / 2. + 0.4) * j, -dy * j]
                    } else {
                        [dy * j, -(TILE / 2. - 0.2) * j, 0.]
                    };
                    assert!(
                        (trace.pressure_impulse_ns[axis * 2] - j).abs() < 1e-10,
                        "{l}:{r} axis {axis}, sign {sign}: {:?} vs {j}",
                        trace.pressure_impulse_ns
                    );
                    assert_eq!(trace.pressure_impulse_ns[1], 0.);
                    for (got, want) in trace.pressure_couple_nms.into_iter().zip(moment) {
                        assert!((got - want).abs() < 1e-10, "{got} vs {want}");
                    }
                    for tile in &mut map.patches {
                        tile.contacted = false;
                        for c in &mut tile.data {
                            c.env.displacement = 0.;
                        }
                        tile.touch(1);
                    }
                    dynamics.step(
                        &mut map,
                        Environment {
                            truck,
                            ..Default::default()
                        },
                        dt,
                        &mut trace,
                    );
                    assert_eq!(trace.pressure_impulse_ns, [0.; 3]);
                    assert_eq!(trace.pressure_couple_nms, [0.; 3]);
                }
            }
        }
    }
    fn edge(initial: f64) -> (Atlas, usize, usize) {
        let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        let l = map.ensure([-1, 0], 0);
        let r = map.ensure([0, 0], 0);
        for tile in &mut map.patches {
            for c in &mut tile.data {
                *c = Default::default();
                c.layer.soil[1] = 0.50;
                c.sync();
            }
        }
        let i = 8 * 16 + 15;
        map.patches[l].data[i].layer.soil[1] = initial;
        map.patches[l].data[i].sync();
        map.patches[l].disturb(i);
        (map, l, r)
    }
    #[test]
    fn mineral_scratch_tracks_incident_cells_only() {
        let (mut map, _, _) = edge(0.65);
        let mut d = Dynamics::default();
        let mut trace = Diagnostics::default();
        d.step(&mut map, Environment::default(), 1. / 240., &mut trace);
        assert_eq!(trace.soil_steps, 1);
        assert!(trace.moved_soil_m3 > 0.);
        // The disturbed cell and its four neighbours answer for themselves,
        // each over all of its faces: every cell within two steps, no more.
        assert_eq!(d.soil_cells(), 13);
        for t in &mut map.patches {
            t.soil_active = false;
            t.released.fill(false);
        }
        d.step(&mut map, Environment::default(), 1. / 240., &mut trace);
        assert_eq!(d.soil_cells(), 0);
    }
    #[test]
    fn ground_sleeps_at_once_behind_a_load_that_is_still_fading() {
        let (mut map, l, _) = edge(0.5);
        let i = 8 * 16 + 15;
        let depth = map.patches[l].data[i].layer.depth();
        map.patches[l].data[i].layer.confinement = 50_000.;
        let mut d = Dynamics::default();
        let mut trace = Diagnostics::default();
        let dt = 1. / 60.;
        let mut step = |map: &mut Atlas| {
            map.serial += 1;
            d.step(map, Environment::default(), dt, &mut trace);
        };
        step(&mut map);
        let t = &map.patches[l];
        assert!(!t.soil_active && !t.released[i] && t.fading);
        assert_eq!(t.stamp, 0, "a fading load is nothing to draw again");
        for _ in 1..30 {
            step(&mut map);
        }
        // The memory of the load goes on fading as in the moving solver.
        let load = map.patches[l].data[i].layer.confinement;
        let expected = 50_000. * (-30. * dt * (9.80665 / depth).sqrt()).exp();
        assert!(
            (load / expected - 1.).abs() < 1e-9,
            "{load} Pa for {expected}"
        );
        for _ in 0..900 {
            step(&mut map);
        }
        assert!(!map.patches[l].fading);
        assert_eq!(map.patches[l].data[i].layer.confinement, 0.);
    }
    #[test]
    fn a_bank_reaches_its_slope_of_repose_and_stands() {
        for initial in [0.62, 0.65, 0.9] {
            let (mut map, _, _) = edge(initial);
            let sum = |m: &Atlas| {
                m.patches
                    .iter()
                    .flat_map(|t| &t.data)
                    .map(|c| c.layer.loose_depth())
                    .sum::<f64>()
            };
            let before = sum(&map);
            let mut d = Dynamics::default();
            let mut trace = Diagnostics::default();
            for _ in 0..900 {
                d.step(&mut map, Environment::default(), 1. / 60., &mut trace);
            }
            assert!(trace.moved_soil_m3 > 0.);
            assert!((sum(&map) - before).abs() < 1e-12 * before);
            assert!(
                !map.patches.iter().any(|t| t.soil_active),
                "a heap from {initial} m still creeps after 15 s"
            );
        }
    }
    /// Ground that came to rest does not care whether anyone asks it again.
    #[test]
    fn heaps_that_stand_stay_put_when_every_cell_is_woken() {
        use crate::{Brush, Column, Contact, Domain, Location, Material, Tool};
        const DT: f64 = 1. / 60.;
        let idle = |w: &mut Domain, ticks| {
            for _ in 0..ticks {
                w.step_empty(DT, Location::ZERO);
            }
        };
        let heights = |w: &Domain| {
            w.bed
                .map
                .patches
                .iter()
                .filter(|t| t.active && t.level == 0)
                .map(|t| {
                    (
                        t.key,
                        t.data
                            .iter()
                            .map(|c| c.layer.height() + c.env.snow_depth)
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        for (material, pressed) in [
            (Material::Sand, false),
            (Material::Sand, true),
            (Material::Snow, false),
        ] {
            for heap in 0..4 {
                // Snow beside the steep wall of a hole in damp sand trickles for minutes.
                let moisture = if material == Material::Snow { 0. } else { 0.1 };
                let mut w = Domain::new_empty(move |_: [f64; 2]| Column {
                    soil: [0., 0.6, 0., 0.],
                    moisture,
                    ..Default::default()
                });
                // Low-discrepancy places, sizes and strengths.
                let mut k = 1000. * f64::from(heap);
                let mut pick = |low: f64, high: f64| {
                    k += 1.;
                    low + (high - low) * (k * 0.754_877_666_246_693).fract()
                };
                for _ in 0..60 {
                    let at = Location::new(pick(-2., 2.), 0., pick(-2., 2.));
                    let tool = if pick(0., 1.) < 0.6 {
                        Tool::PourSoil
                    } else {
                        Tool::Excavate
                    };
                    w.brush(
                        at,
                        Brush {
                            tool,
                            material,
                            moisture: 0.1,
                            radius: pick(0.2, 0.9),
                            strength: pick(1., 12.),
                        },
                        DT,
                    );
                    let foot = Location::new(pick(-2., 2.), 0., pick(-2., 2.));
                    for _ in 0..2 {
                        w.step_with(DT, Location::ZERO, |ground, origin, dt| {
                            if !pressed {
                                return;
                            }
                            let [x, _, z] = foot.relative_to(origin);
                            let bed = ground.sample(x, z);
                            ground.apply(Contact {
                                point: [x, bed.height, z],
                                normal: bed.normal,
                                forward: [0., 0., 1.],
                                impulse: [0., -4000. * dt, 0.],
                                normal_load: 4000.,
                                pressure: 25_000.,
                                length: 0.4,
                                width: 0.4,
                                dt,
                                ..Default::default()
                            });
                        });
                    }
                }
                idle(&mut w, 2400);
                let m = &w.bed.map;
                let moving: Vec<_> = m
                    .patches
                    .iter()
                    .flat_map(|t| {
                        (0..t.data.len())
                            .filter(|&i| t.released[i] || t.snow_released[i])
                            .map(|i| {
                                let k = crate::atlas::add(
                                    [t.key[0] * 16, t.key[1] * 16],
                                    (i % 16) as i128,
                                    (i / 16) as i128,
                                );
                                let around =
                                    [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]].map(|[x, z]| {
                                        let c = m.full(crate::atlas::add(k, x, z));
                                        (
                                            c.layer.height(),
                                            c.env.snow_depth,
                                            c.layer.velocity,
                                            c.env.snow_velocity,
                                        )
                                    });
                                format!(
                                    "{k:?} L{} soil {} snow {}: {around:.4?}",
                                    t.level, t.released[i], t.snow_released[i]
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect();
                assert!(
                    moving.is_empty(),
                    "{material:?} heap {heap}, pressed {pressed}: {moving:#?}"
                );
                let before = heights(&w);
                for t in &mut w.bed.map.patches {
                    if t.active && t.level == 0 && t.altered {
                        for i in 0..256 {
                            t.disturb(i);
                        }
                        t.awake = 1.;
                    }
                }
                w.bed.map.replan = true;
                idle(&mut w, 240);
                let after = heights(&w);
                let moved: Vec<f64> = before
                    .iter()
                    .filter_map(|(k, a)| Some((a, after.get(k)?)))
                    .flat_map(|(a, b)| a.iter().zip(b))
                    .map(|(a, b)| (a - b).abs())
                    .collect();
                // Damp sand stands on faces that are asked again when something moves
                // close by. One of them may have used up its strength to the last bit,
                // and then a slab of it breaks off.
                let slab = if material == Material::Sand { 24 } else { 0 };
                let count = moved.iter().filter(|&&m| m > 1e-4).count();
                assert!(
                    count <= slab,
                    "{material:?} heap {heap}, pressed {pressed}: {count} columns moved up to {} m once woken",
                    moved.iter().fold(0., |a: f64, b| a.max(*b))
                );
            }
        }
    }
    #[test]
    fn snow_slides_off_a_rock_face_and_the_dusting_left_on_it_sleeps() {
        for depth in [1e-12, 1e-6, 5e-5, 0.02] {
            let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
            for x in -1..=2 {
                map.ensure([x, 0], 0);
            }
            for t in &mut map.patches {
                t.wet = false;
                for i in 0..256 {
                    let x = (16 * t.key[0] + (i % 16) as i128) as f64 * CELL;
                    t.data[i] = Default::default();
                    let c = &mut t.data[i];
                    c.layer.bed = (2. - x).clamp(0., 2.);
                    if (4..12).contains(&(i / 16)) && (0.3..1.).contains(&x) {
                        c.env.snow_depth = depth;
                        c.env.snow_swe = 0.15 * depth;
                        c.env.snow_temp_c = -5.;
                        // Old round grains. New ones could stay on this slope.
                        c.env.snow_grain_m = 1.2e-3;
                        c.env.snow_velocity = [0.2, 0.];
                    }
                    c.sync();
                    if t.data[i].env.snow_swe > 0. {
                        t.disturb_snow(i);
                    }
                }
            }
            let ice = |m: &Atlas| {
                m.patches
                    .iter()
                    .flat_map(|t| &t.data)
                    .map(|c| c.env.snow_swe)
                    .sum::<f64>()
            };
            let before = ice(&map);
            let mut d = Dynamics::default();
            let mut trace = Diagnostics::default();
            let forcing = Forcing {
                air_temp_c: -5.,
                ..Default::default()
            };
            for _ in 0..1200 {
                d.step(
                    &mut map,
                    Environment {
                        forcing,
                        ..Default::default()
                    },
                    1. / 60.,
                    &mut trace,
                );
            }
            assert!(
                (ice(&map) / before - 1.).abs() < 1e-9,
                "{depth} m: ice {before} became {}",
                ice(&map)
            );
            assert!(
                !map.patches.iter().any(|t| t.snow_active),
                "{depth} m of snow still slides after 20 s"
            );
            let left = map
                .patches
                .iter()
                .flat_map(|t| &t.data)
                .filter(|c| (0.2..1.8).contains(&c.layer.bed))
                .map(|c| c.env.snow_depth)
                .fold(0., f64::max);
            assert!(left < 1.1e-4, "{left} m stayed on the face");
            assert_eq!(
                left > 0.99 * depth,
                depth < 1e-4,
                "{left} m stayed of {depth}"
            );
        }
    }
    #[test]
    fn a_new_receiver_feels_both_shoulders() {
        for wall in [false, true] {
            let (mut map, _, r) = edge(0.65);
            let j = 8 * 16;
            if wall {
                map.patches[r].data[j + 1].layer = Layer {
                    bed: 5.,
                    ..Default::default()
                };
            }
            let mut trace = Diagnostics::default();
            Dynamics::default().step(&mut map, Environment::default(), 1. / 60., &mut trace);
            let received = &map.patches[r].data[j].layer;
            assert!(received.loose_depth() > 0.5);
            assert_eq!(
                received.velocity, [0.; 2],
                "partial pressure stencil at wall={wall}"
            );
        }
    }
    #[test]
    fn mineral_courant_scan_includes_the_first_receiving_face() {
        let (mut map, _, r) = edge(0.5);
        let mut trace = Diagnostics::default();
        let c = &mut map.patches[r].data[8 * 16];
        c.layer.soil[1] = 4.;
        c.sync();
        assert!(0.4 / c.layer.courant_rate(CELL) < 1. / 60.);
        Dynamics::default().step(&mut map, Environment::default(), 1. / 60., &mut trace);
        assert!(
            trace.soil_steps > 1,
            "a tall donor outside the released patch was skipped"
        );
    }
    #[test]
    fn slide_start_follows_acceleration_not_step_length() {
        let dead = 1e-6;
        assert_eq!(slide_share(dead, 0.8, dead), 0.);
        let eps = 1e-12;
        let just_above = (dead + eps) * slide_share(dead + eps, 1., dead);
        assert!((just_above - eps).abs() < 1e-18);
        assert_eq!(slide_share(f64::NAN, 1., dead), 0.);
        let mut probe = crate::GroundCell::default();
        probe.layer.soil[1] = 0.05;
        probe.sync();
        let mu = probe.layer.grain_friction_with(&Default::default())[1];
        // Thin uniform dry-sand sheet (`depth < slope * CELL`, so repose-head
        // wave flux is zero at rest) on constant slope `mu + excess / g`.
        // One interior column is disturbed so its onset is governed purely by
        // the net push `excess` beyond static friction.
        let run = |excess: f64, hz: u32| -> (bool, f64) {
            let slope = mu + excess / oxel_systems::GRAVITY;
            let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
            let k = map.ensure([0, 0], 0);
            for (i, c) in map.patches[k].data.iter_mut().enumerate() {
                let x = (i % 16) as f64 * CELL;
                *c = crate::GroundCell::default();
                c.layer.bed = slope * x;
                c.layer.soil[1] = 0.05;
                c.sync();
            }
            let mid = 8 * 16 + 8;
            map.patches[k].disturb(mid);
            let mut d = Dynamics::default();
            let mut trace = Diagnostics::default();
            let dt = 1. / f64::from(hz);
            for _ in 0..(hz / 5).max(3) {
                d.step(&mut map, Environment::default(), dt, &mut trace);
            }
            let moved = trace.moved_soil_m3;
            let speed = map.patches[k].data[mid].layer.velocity;
            (
                map.patches[k].soil_active || moved > 0. || speed[0].hypot(speed[1]) > 0.,
                moved,
            )
        };
        for hz in [30_u32, 60, 144, 240, 288] {
            let (slides, moved) = run(0.012, hz);
            assert!(
                slides,
                "{hz} Hz: 0.012 m/s² excess push stayed frozen (moved={moved})"
            );
            let (holds_moves, held_moved) = run(0.003, hz);
            assert!(
                !holds_moves,
                "{hz} Hz: 0.003 m/s² excess push started sliding (moved={held_moved})"
            );
        }
        // Volume is conserved under the continuous deadband at 30, 60 and 144 Hz.
        for hz in [30_u32, 60, 144] {
            let (mut map, _, _) = edge(0.65);
            let volume = |m: &Atlas| -> f64 {
                m.patches
                    .iter()
                    .map(|p| p.data.iter().map(|c| c.layer.loose_depth()).sum::<f64>() * p.area())
                    .sum()
            };
            let before = volume(&map);
            let mut dyn_ = Dynamics::default();
            let mut trace = Diagnostics::default();
            for _ in 0..hz {
                dyn_.step(
                    &mut map,
                    Environment::default(),
                    1. / f64::from(hz),
                    &mut trace,
                );
            }
            let after = volume(&map);
            assert!(
                (after - before).abs() < 1e-11,
                "{hz} Hz: {before} -> {after}"
            );
        }
    }
}
