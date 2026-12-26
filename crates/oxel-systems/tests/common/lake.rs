//! Water on tiles of several levels that follow a body. One system per level
//! moves the water, one per pair of levels moves tiles between them. Tile
//! store, look and inbox share their slots, and what waits for a tile goes
//! with it.
use oxel_systems::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Cells along a side of a tile.
pub const N: usize = 16;
const RHO: f64 = 1000.;
const HEAT: f64 = 4186.;

amounts! {
    /// Water of one cell: kg, N s along x and z, J.
    pub struct Wet { kg, px, pz, joule }
}
type Key = [i64; 2];
type Coarser = (Read<Tiles>, Read<Look<Wet>>, Give<Wet>);
/// Tiles, water and inbox of a level, to change them.
type Whole = (Write<Tiles>, Write<Look<Wet>>, Write<Inbox<Wet>>);
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tile {
    key: Key,
    bed: Vec<f64>,
}
keep!(Tile { key, bed });
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tiles {
    pub store: Store<Tile>,
    at: BTreeMap<Key, Slot>,
}
keep!(Tiles { store, at });

/// How a lake lies: its size, its ground, its water, and which tiles of a
/// level are cut into four finer ones.
#[derive(Clone)]
pub struct Shape {
    pub levels: usize,
    /// Metres in the finest cell.
    pub cell: f64,
    /// Mean height of the ground over a square, from its corner and side.
    pub bed: fn(f64, f64, f64) -> f64,
    /// Depth, speed along x and along z at a point.
    pub water: Arc<dyn Fn(f64, f64) -> [f64; 3] + Send + Sync>,
    /// From level, corner and side of a tile, and where the body is.
    pub cut: fn(usize, [f64; 2], f64, f64) -> bool,
    /// Tiles of the coarsest level, by key. None: as far as `cut` says.
    pub all: Option<[i64; 2]>,
    pub speed: f64,
    /// kg/m²s, given once a beat over the whole beat.
    pub rain: f64,
    pub spread: bool,
    pub rates: bool,
}
impl Shape {
    fn side(&self, level: usize) -> f64 {
        self.cell * N as f64 * (1 << level) as f64
    }
    fn tile(&self, level: usize, key: Key) -> (Tile, Vec<Wet>) {
        let dx = self.cell * (1 << level) as f64;
        let corner = |i: usize| {
            [
                (key[0] * N as i64 + (i % N) as i64) as f64 * dx,
                (key[1] * N as i64 + (i / N) as i64) as f64 * dx,
            ]
        };
        let bed: Vec<_> = (0..N * N)
            .map(|i| (self.bed)(corner(i)[0], corner(i)[1], dx))
            .collect();
        // The level at the centre, so that a lake at rest is flat on any level.
        let wet = |i: usize| {
            let [x, z] = corner(i);
            let [level, u, w] = (self.water)(x + 0.5 * dx, z + 0.5 * dx);
            let kg = RHO * (level - bed[i]).max(0.) * dx * dx;
            Wet {
                kg,
                px: kg * u,
                pz: kg * w,
                joule: kg * HEAT * (10. + 5. * (0.1 * x).sin()),
            }
        };
        let water = (0..N * N).map(wet).collect();
        (Tile { key, bed }, water)
    }
}

/// The ports of one level.
#[derive(Clone)]
struct Level {
    tiles: Port<Tiles>,
    look: Port<Look<Wet>>,
    inbox: Port<Inbox<Wet>>,
}
/// Kept by the lake to compare: tiles beyond the horizon, what has entered,
/// how much changed tiles, how many tiles came and went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Far {
    tiles: BTreeMap<Key, Vec<Wet>>,
    /// Which of them are inside the horizon now.
    inside: BTreeMap<Key, bool>,
    /// A sum and what rounding has cut from it.
    entered: [Wet; 2],
    pub moved: Wet,
    pub changes: Vec<f64>,
}
keep!(Far {
    tiles,
    inside,
    entered,
    moved,
    changes
});

struct Water {
    n: usize,
    shape: Shape,
    /// Work of this step, the `first` tiles touch a finer level.
    list: Vec<Slot>,
    first: usize,
    tiles: Write<Tiles>,
    look: Write<Look<Wet>>,
    gives: Give<Wet>,
    takes: Take<Wet>,
    finer: Option<(Read<Tiles>, Read<Look<Wet>>)>,
    coarser: Option<Coarser>,
    cells: Write<f64>,
}
/// A column on either side of a face, speeds across and along it.
#[derive(Clone, Copy)]
struct Column {
    bed: f64,
    depth: f64,
    speed: [f64; 2],
    joule: f64,
}
/// Across x for `axis` 0, across z for 1.
fn column(w: Wet, bed: f64, dx: f64, axis: usize) -> Column {
    if w.kg <= 1e-9 * dx * dx {
        return Column {
            bed,
            depth: 0.,
            speed: [0.; 2],
            joule: 0.,
        };
    }
    let v = [w.px / w.kg, w.pz / w.kg];
    Column {
        bed,
        depth: w.kg / (RHO * dx * dx),
        speed: [v[axis], v[1 - axis]],
        joule: w.joule / w.kg,
    }
}
/// What the two sides of a face gain in `dt` over a width.
fn hand_over(l: Column, r: Column, axis: usize, area: f64) -> [Wet; 2] {
    if l.depth <= 0. && r.depth <= 0. {
        return [Wet::default(); 2];
    }
    let f = oxel_hydro::face(l.bed, l.depth, l.speed[0], r.bed, r.depth, r.speed[0]);
    let donor = if f.flux > 0. { l } else { r };
    let kg = f.flux * RHO * area;
    let side = |kg: f64, push: f64| {
        let p = [push * RHO * area, kg * donor.speed[1]];
        Wet {
            kg,
            px: p[axis],
            pz: p[1 - axis],
            joule: kg * donor.joule,
        }
    };
    [side(-kg, f.left), side(kg, f.right)]
}
const SIDES: [(i64, i64, usize); 4] = [(-1, 0, 0), (1, 0, 0), (0, -1, 1), (0, 1, 1)];

impl System for Water {
    fn step(&mut self, io: &Io, over: Span) -> Next {
        let dx = self.shape.cell * (1 << self.n) as f64;
        let tiles = io.write(&self.tiles);
        let mut look = io.write(&self.look);
        let finer = self.finer.as_ref().map(|f| (io.read(&f.0), io.read(&f.1)));
        let mut coarser = self
            .coarser
            .as_ref()
            .map(|c| (io.read(&c.0), io.read(&c.1), io.give(&c.2)));
        if io.part == 0 {
            // Take, freeze the state, and begin with the tiles that a finer
            // level will look at before the next call. The coarser level has
            // moved already.
            let mut takes = io.take(&self.takes);
            let edge = |t: &Tile| {
                finer.as_ref().is_some_and(|f| {
                    SIDES.iter().any(|s| {
                        f.0.at
                            .contains_key(&[2 * (t.key[0] + s.0), 2 * (t.key[1] + s.1)])
                    })
                })
            };
            self.list = tiles.at.values().copied().collect();
            self.list
                .sort_by_key(|s| !edge(tiles.store.get(*s).expect("every key leads to a tile")));
            self.first = self
                .list
                .iter()
                .filter(|s| edge(tiles.store.get(**s).expect("every key leads to a tile")))
                .count();
            for &slot in &self.list {
                let state = look.begin(slot).expect("every tile shows its water");
                takes.take(slot, over, |i, a| state[i] = state[i].plus(a));
                look.step(
                    slot,
                    Span {
                        from: over.from,
                        to: over.from,
                    },
                );
            }
        }
        // These in the first call, the rest in equal parts in the others.
        let (rest, parts) = (
            self.list.len() - self.first,
            if self.shape.spread { io.parts } else { 1 },
        );
        let part = |k: usize| {
            if k == 0 {
                0
            } else {
                self.first + rest * (k - 1) / (parts - 1).max(1)
            }
        };
        let part = part(io.part)..if io.part + 1 < parts {
            part(io.part + 1)
        } else {
            self.list.len()
        };
        *io.write(&self.cells) += (part.len() * N * N) as f64;
        let mut own = io.give(&self.gives);
        let mut change = vec![Wet::default(); N * N];
        for &slot in &self.list[part] {
            let tile = tiles.store.get(slot).expect("every key leads to a tile");
            change.fill(Wet::default());
            let area = dx * over.dt();
            let near = SIDES.map(|s| tiles.at.get(&[tile.key[0] + s.0, tile.key[1] + s.1]));
            // Neighbours have not moved yet or show where they were.
            let before = |s: Slot, i: usize| {
                look.at(s, i, over.from)
                    .expect("every tile shows its water")
            };
            let mine: Vec<Wet> = (0..N * N).map(|i| before(slot, i)).collect();
            for (s, (x, z, axis)) in SIDES.into_iter().enumerate() {
                let ahead = x + z > 0;
                let gain = |me: Column, other: Column, area: f64| {
                    let [a, b] = if ahead {
                        hand_over(me, other, axis, area)
                    } else {
                        hand_over(other, me, axis, area)
                    };
                    if ahead { [a, b] } else { [b, a] }
                };
                for i in 0..N * N {
                    let to = [(i % N) as i64 + x, (i / N) as i64 + z];
                    let me = column(mine[i], tile.bed[i], dx, axis);
                    let inside = (0..N as i64).contains(&to[0]) && (0..N as i64).contains(&to[1]);
                    let wrapped = to.map(|v| v.rem_euclid(N as i64) as usize);
                    let j = wrapped[0] + N * wrapped[1];
                    if inside {
                        change[i] = change[i]
                            .plus(gain(me, column(mine[j], tile.bed[j], dx, axis), area)[0]);
                    } else if let Some(&next) = near[s] {
                        let bed = tiles
                            .store
                            .get(next)
                            .expect("every key leads to a tile")
                            .bed[j];
                        change[i] = change[i]
                            .plus(gain(me, column(before(next, j), bed, dx, axis), area)[0]);
                    } else {
                        let cell = [
                            tile.key[0] * N as i64 + to[0],
                            tile.key[1] * N as i64 + to[1],
                        ];
                        let find = |t: &Tiles, c: Key| {
                            let slot = *t.at.get(&c.map(|v| v.div_euclid(N as i64)))?;
                            let [a, b] = c.map(|v| v.rem_euclid(N as i64) as usize);
                            Some((
                                slot,
                                a + N * b,
                                t.store.get(slot).expect("every key leads to a tile").bed
                                    [a + N * b],
                            ))
                        };
                        let mut found = false;
                        if let Some((tiles, look, inbox)) = &mut coarser
                            && let Some((slot, j, bed)) = find(tiles, cell.map(|v| v.div_euclid(2)))
                        {
                            // The finer side says what crosses, both book it.
                            let other = column(
                                look.at(slot, j, over.from)
                                    .expect("every tile shows its water"),
                                bed,
                                2. * dx,
                                axis,
                            );
                            let [a, b] = gain(me, other, area);
                            change[i] = change[i].plus(a);
                            inbox.give(slot, j, b, over);
                            found = true;
                        }
                        if let Some((tiles, look)) = &finer {
                            // Until then this side works with an estimate.
                            for half in 0..2 {
                                let near = if ahead { 0 } else { 1 };
                                let c = if axis == 0 {
                                    [2 * cell[0] + near, 2 * cell[1] + half]
                                } else {
                                    [2 * cell[0] + half, 2 * cell[1] + near]
                                };
                                if let Some((other, j, bed)) = find(tiles, c) {
                                    let other = column(
                                        look.last(other).expect("every tile shows its water")[j],
                                        bed,
                                        0.5 * dx,
                                        axis,
                                    );
                                    let a = gain(me, other, 0.5 * area)[0];
                                    change[i] = change[i].plus(a);
                                    own.give(slot, i, a.times(-1.), over);
                                    found = true;
                                }
                            }
                        }
                        if !found {
                            // The shore of the lake, or the horizon. Two
                            // levels never meet across a third, even while
                            // the tiles of this moment are being changed.
                            let end = self.shape.all.map_or([0; 2], |a| {
                                a.map(|a| (a << (self.shape.levels - self.n)) * N as i64)
                            });
                            let shore = self.shape.all.is_some()
                                && (0..2).any(|k| cell[k] < 0 || cell[k] >= end[k]);
                            assert!(
                                shore || self.n + 1 == self.shape.levels,
                                "level {} ends at {cell:?} without a neighbour",
                                self.n
                            );
                            let wall = Column {
                                speed: [-me.speed[0], me.speed[1]],
                                ..me
                            };
                            change[i] = change[i].plus(gain(me, wall, area)[0]);
                        }
                    }
                }
            }
            let after = look.step(slot, over).expect("every tile shows its water").1;
            after
                .iter_mut()
                .zip(&change)
                .for_each(|(w, d)| *w = w.plus(*d));
        }
        if io.part + 1 < parts {
            Next::More
        } else {
            Next::Again
        }
    }
    fn keep(&mut self, tape: &mut Tape) {
        self.list.keep(tape);
        self.first.keep(tape);
    }
}

/// Cuts tiles of level `n` into four of `n - 1` and joins them again, when
/// both levels stand at the same moment. Level `levels` is the far store.
struct Detail {
    n: usize,
    shape: Shape,
    fine: Whole,
    coarse: Option<Whole>,
    far: Write<Far>,
}
impl System for Detail {
    fn step(&mut self, io: &Io, over: Span) -> Next {
        let (fine, fine_look, fine_box) = (
            &mut *io.write(&self.fine.0),
            &mut *io.write(&self.fine.1),
            &mut *io.write(&self.fine.2),
        );
        let mut coarse = self
            .coarse
            .as_ref()
            .map(|c| (io.write(&c.0), io.write(&c.1), io.write(&c.2)));
        let mut far = io.write(&self.far);
        let shape = &self.shape;
        let (side, half) = (shape.side(self.n), shape.side(self.n - 1));
        // Near to anything on the way of this step. A finer level changes its
        // tiles after the water of this one has moved, and must not have left
        // it behind. These rings hold up to 118 m/s.
        let way = [over.from, over.to].map(|t| t.seconds() * shape.speed);
        let cut = |k: Key, behind: f64| {
            [way[0] - behind, way[1]]
                .iter()
                .any(|body| (shape.cut)(self.n, k.map(|v| v as f64 * side), side, *body))
        };
        // Join four that are far enough behind.
        let parents: Vec<Key> = fine
            .at
            .keys()
            .filter(|k| k[0].rem_euclid(2) == 0 && k[1].rem_euclid(2) == 0)
            .map(|k| k.map(|v| v / 2))
            .collect();
        for parent in parents.into_iter().filter(|p| !cut(*p, 0.1 * side)) {
            let mut water = vec![Wet::default(); N * N];
            let mut wait = vec![];
            for q in 0..4 {
                let key = [2 * parent[0] + q % 2, 2 * parent[1] + q / 2];
                let slot = fine.at.remove(&key).expect("four belong together");
                fine.store.remove(slot);
                let place = |i: usize| {
                    (i % N + N * q as usize % (2 * N)) / 2
                        + N * ((i / N + N * (q as usize / 2)) / 2)
                };
                for (i, w) in fine_look
                    .last(slot)
                    .expect("every tile shows its water")
                    .iter()
                    .enumerate()
                {
                    water[place(i)] = water[place(i)].plus(*w);
                }
                fine_look.leave(slot);
                wait.extend(fine_box.leave(slot).map(|(i, a, over)| (place(i), a, over)));
            }
            far.changes[self.n - 1] += 4.;
            water.iter().for_each(|w| far.moved = far.moved.plus(*w));
            if let Some((tiles, look, inbox)) = &mut coarse {
                let slot = tiles.store.add(shape.tile(self.n, parent).0);
                tiles.at.insert(parent, slot);
                look.set(slot, water);
                wait.into_iter()
                    .for_each(|(i, a, over)| inbox.give(slot, i, a, over));
            } else {
                // Beyond the horizon nothing moves, so all of it arrives.
                wait.into_iter()
                    .for_each(|(i, a, _)| water[i] = water[i].plus(a));
                far.inside.remove(&parent);
                far.tiles.insert(parent, water);
            }
        }
        // Cut what the body comes near to.
        let mut wanted: Vec<(Key, Option<Slot>)> = vec![];
        if let Some((tiles, ..)) = &coarse {
            wanted.extend(tiles.at.iter().map(|(k, s)| (*k, Some(*s))));
        } else {
            let at = (way[1] / side).floor() as i64;
            let reach = shape
                .all
                .map_or([at - 3..at + 4, -4..4], |a| [0..a[0], 0..a[1]]);
            let near = reach[1]
                .clone()
                .flat_map(|z| reach[0].clone().map(move |x| [x, z]));
            wanted.extend(
                near.filter(|k| !far.inside.contains_key(k))
                    .map(|k| (k, None)),
            );
        }
        for (key, slot) in wanted.into_iter().filter(|w| cut(w.0, 0.)) {
            let mut wait = vec![];
            let water;
            if let (Some(slot), Some((tiles, look, inbox))) = (slot, &mut coarse) {
                tiles.at.remove(&key);
                tiles.store.remove(slot);
                water = look
                    .last(slot)
                    .expect("every tile shows its water")
                    .to_vec();
                look.leave(slot);
                wait = inbox.leave(slot).collect();
            } else {
                far.inside.insert(key, true);
                water = far.tiles.remove(&key).unwrap_or_default();
            }
            let fresh = water.is_empty();
            let beds = shape.tile(self.n, key).0.bed;
            far.changes[self.n - 1] += 4.;
            let mut left = water.clone();
            let mut late: Vec<_> = wait.iter().map(|w| w.1).collect();
            for q in 0..4usize {
                let child = [2 * key[0] + q as i64 % 2, 2 * key[1] + q as i64 / 2];
                let (tile, mut new) = shape.tile(self.n - 1, child);
                let parent = |i: usize| (i % N + N * (q % 2)) / 2 + N * ((i / N + N * (q / 2)) / 2);
                if fresh {
                    new.iter().for_each(|w| more(&mut far.entered, *w));
                } else {
                    // The four cells of one share a level, a speed and a
                    // temperature. The last one gets what is left.
                    for (i, w) in new.iter_mut().enumerate() {
                        let p = parent(i);
                        let last = q == 3 && i % 2 == 1 && (i / N) % 2 == 1
                            || (i % 2, (i / N) % 2) == (1, 1);
                        let depth = water[p].kg / (RHO * side * side / (N * N) as f64);
                        let kg =
                            RHO * (depth + beds[p] - tile.bed[i]) * half * half / (N * N) as f64;
                        assert!(kg > 0., "a dry cell needs a level of its own");
                        *w = if last {
                            left[p]
                        } else {
                            water[p].times(kg / water[p].kg)
                        };
                        left[p] = left[p].plus(w.times(-1.));
                    }
                }
                let slot = fine.store.add(tile);
                fine.at.insert(child, slot);
                fine_look.set(slot, new);
                for (k, (p, a, over)) in wait.iter().enumerate() {
                    for i in (0..N * N).filter(|&i| parent(i) == *p) {
                        let part = if (i % 2, (i / N) % 2) == (1, 1) {
                            late[k]
                        } else {
                            a.times(0.25)
                        };
                        late[k] = late[k].plus(part.times(-1.));
                        fine_box.give(slot, i, part, *over);
                    }
                }
            }
            water.iter().for_each(|w| far.moved = far.moved.plus(*w));
        }
        Next::Again
    }
    fn keep(&mut self, _: &mut Tape) {}
}

pub struct Lake {
    pub graph: Graph,
    pub shape: Shape,
    levels: Vec<Level>,
    pub far: Port<Far>,
    cells: Vec<Port<f64>>,
    rained: Port<[Wet; 2]>,
}
impl Lake {
    pub fn new(shape: Shape) -> Self {
        let mut graph = Graph::new(Time(0));
        let mut levels = vec![];
        for n in 0..shape.levels {
            levels.push(Level {
                tiles: graph.port(format!("tiles·{n}"), "", Tiles::default()),
                look: graph.port(format!("water·{n}"), "kg, N s, J", Look::default()),
                inbox: graph.port(format!("to water·{n}"), "kg, N s, J", Inbox::default()),
            });
        }
        let far = graph.port(
            "far",
            "kg, N s, J",
            Far {
                changes: vec![0.; shape.levels],
                ..Far::default()
            },
        );
        let cells: Vec<_> = (0..shape.levels)
            .map(|n| graph.port(format!("work·{n}"), "cells", 0.))
            .collect();
        let rained = graph.port("rained", "kg, N s, J", [Wet::default(); 2]);
        let step = |n: usize| Step::new(if shape.rates { n as i8 } else { 0 });
        for n in 1..=shape.levels {
            graph.add(
                format!("detail·{n}"),
                Step::new(if shape.rates { n.min(6) as i8 } else { 0 }),
                |w| {
                    // Before the water of its step, the coarsest pair first.
                    w.rank(-2 - n as i32);
                    let mut all =
                        |l: &Level| (w.writes(&l.tiles), w.writes(&l.look), w.writes(&l.inbox));
                    let (fine, coarse) = (all(&levels[n - 1]), levels.get(n).map(all));
                    Detail {
                        n,
                        shape: shape.clone(),
                        fine,
                        coarse,
                        far: w.writes(&far),
                    }
                },
            );
        }
        if shape.rain > 0. {
            graph.add("rain", Step::new(6), |w| {
                w.rank(-1);
                let ports: Vec<_> = levels
                    .iter()
                    .map(|l| (w.reads(&l.tiles), w.gives(&l.inbox)))
                    .collect();
                let (shape, rained) = (shape.clone(), w.writes(&rained));
                move |io: &Io, over: Span| {
                    let mut rained = io.write(&rained);
                    for (n, (tiles, inbox)) in ports.iter().enumerate() {
                        let kg = shape.rain * over.dt() * (shape.side(n) / N as f64).powi(2);
                        let (tiles, mut inbox) = (io.read(tiles), io.give(inbox));
                        for slot in tiles.at.values() {
                            for i in 0..N * N {
                                // Uneven, so that a mistake in the places shows.
                                let drop = Wet {
                                    kg,
                                    joule: kg * HEAT * (i % 7) as f64,
                                    ..Wet::default()
                                };
                                inbox.give(*slot, i, drop, over);
                                more(&mut rained, drop);
                            }
                        }
                    }
                    Next::Again
                }
            });
        }
        for n in 0..shape.levels {
            graph.add(format!("water·{n}"), step(n), |w| Water {
                n,
                shape: shape.clone(),
                list: vec![],
                first: 0,
                tiles: w.writes(&levels[n].tiles),
                look: w.writes(&levels[n].look),
                gives: w.gives(&levels[n].inbox),
                takes: w.takes(&levels[n].inbox),
                finer: (n > 0)
                    .then(|| (w.reads(&levels[n - 1].tiles), w.reads(&levels[n - 1].look))),
                coarser: levels
                    .get(n + 1)
                    .map(|l| (w.reads(&l.tiles), w.reads(&l.look), w.gives(&l.inbox))),
                cells: w.writes(&cells[n]),
            });
        }
        Self {
            graph,
            shape,
            levels,
            far,
            cells,
            rained,
        }
    }
    /// Everything there is less everything that came from outside. Constant.
    pub fn balance(&self) -> Wet {
        let mut parts = vec![];
        for l in &self.levels {
            let (tiles, look) = (self.graph.look(&l.tiles), self.graph.look(&l.look));
            tiles
                .at
                .values()
                .for_each(|s| parts.extend(look.last(*s).expect("every tile shows its water")));
            parts.extend(self.graph.look(&l.inbox).all().map(|a| a.2));
            parts.push(self.graph.look(&l.inbox).lost);
        }
        let far = self.graph.look(&self.far);
        far.tiles.values().for_each(|w| parts.extend(w));
        parts.extend(
            far.entered
                .iter()
                .chain(&*self.graph.look(&self.rained))
                .map(|w| w.times(-1.)),
        );
        let lane = |f: fn(&Wet) -> f64| exact(parts.iter().map(f));
        Wet {
            kg: lane(|w| w.kg),
            px: lane(|w| w.px),
            pz: lane(|w| w.pz),
            joule: lane(|w| w.joule),
        }
    }
    /// Amounts given to a tile that had left. Must be nothing.
    pub fn lost(&self) -> Wet {
        self.levels.iter().fold(Wet::default(), |s, l| {
            s.plus(self.graph.look(&l.inbox).lost)
        })
    }
    pub fn work(&self) -> f64 {
        self.cells.iter().map(|c| *self.graph.look(c)).sum()
    }
    pub fn tiles(&self) -> Vec<usize> {
        self.levels
            .iter()
            .map(|l| self.graph.look(&l.tiles).at.len())
            .collect()
    }
    /// Level, centre x and z, side, height of the surface, speed of every cell.
    pub fn cells(&self) -> Vec<(usize, [f64; 2], f64, f64, f64)> {
        let mut out = vec![];
        for (n, l) in self.levels.iter().enumerate() {
            let (tiles, look) = (self.graph.look(&l.tiles), self.graph.look(&l.look));
            let dx = self.shape.cell * (1 << n) as f64;
            for (key, slot) in &tiles.at {
                let bed = &tiles
                    .store
                    .get(*slot)
                    .expect("every key leads to a tile")
                    .bed;
                for (i, w) in look
                    .last(*slot)
                    .expect("every tile shows its water")
                    .iter()
                    .enumerate()
                {
                    let at = [
                        (key[0] * N as i64 + (i % N) as i64) as f64 + 0.5,
                        (key[1] * N as i64 + (i / N) as i64) as f64 + 0.5,
                    ]
                    .map(|v| v * dx);
                    let speed = if w.kg > 0. {
                        (w.px * w.px + w.pz * w.pz).sqrt() / w.kg
                    } else {
                        0.
                    };
                    out.push((n, at, dx, bed[i] + w.kg / (RHO * dx * dx), speed));
                }
            }
        }
        out
    }
}
/// Add to a sum that keeps what rounding cuts off. A plain one of a million
/// equal amounts would be noisier than the books.
fn more(sum: &mut [Wet; 2], w: Wet) {
    let two = |a: f64, b: f64| {
        let (s, big) = (a + b, a.abs() >= b.abs());
        (s, if big { (a - s) + b } else { (b - s) + a })
    };
    let [a, b, c, d] = [
        two(sum[0].kg, w.kg),
        two(sum[0].px, w.px),
        two(sum[0].pz, w.pz),
        two(sum[0].joule, w.joule),
    ];
    sum[0] = Wet {
        kg: a.0,
        px: b.0,
        pz: c.0,
        joule: d.0,
    };
    sum[1] = sum[1].plus(Wet {
        kg: a.1,
        px: b.1,
        pz: c.1,
        joule: d.1,
    });
}
/// Neumaier's sum.
fn exact(all: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut rest) = (0_f64, 0.);
    for v in all {
        let next = sum + v;
        rest += if sum.abs() >= v.abs() {
            (sum - next) + v
        } else {
            (v - next) + sum
        };
        sum = next;
    }
    sum + rest
}

/// Uneven ground whose mean over a square is known, so that levels agree.
pub fn uneven(x: f64, z: f64, side: f64) -> f64 {
    let mean = |k: f64, a: f64| ((k * (a + side)).sin() - (k * a).sin()) / (k * side);
    -1.2 + 0.25 * mean(0.9, x) * mean(0.7, z) + 0.2 * mean(0.13, x) * mean(0.17, z)
}
/// A level begins at 8, 16, 32 m from the body, in squares.
pub fn rings(level: usize, corner: [f64; 2], side: f64, body: f64) -> bool {
    let far = |low: f64, at: f64| (low - at).max(at - low - side).max(0.);
    far(corner[0], body).max(far(corner[1], 0.)) < 8. * (1 << (level - 1)) as f64
}
/// A body drives over a lake.
pub fn drive(speed: f64, rain: f64) -> Shape {
    Shape {
        levels: 7,
        cell: 9. / 64.,
        bed: uneven,
        water: Arc::new(|_, _| [0.; 3]),
        cut: rings,
        all: None,
        speed,
        rain,
        spread: true,
        rates: true,
    }
}

/// A lake of fixed levels with a ridge of 5 cm that runs along `way`, from
/// `start` metres along it. 1 m deep, cells of 0.28 m and coarser.
pub fn ridge(
    levels: usize,
    all: [i64; 2],
    way: [f64; 2],
    start: f64,
    cut: fn(usize, [f64; 2], f64, f64) -> bool,
) -> Shape {
    let water = move |x: f64, z: f64| {
        let rise = 0.05 * (-((x * way[0] + z * way[1] - start) / 4.).powi(2)).exp();
        let speed = 2. * ((9.81 * (1. + rise)).sqrt() - 9.81_f64.sqrt());
        [rise, speed * way[0], speed * way[1]]
    };
    Shape {
        levels,
        cell: 9. / 32.,
        bed: |_, _, _| -1.,
        water: Arc::new(water),
        cut,
        all: Some(all),
        speed: 0.,
        rain: 0.,
        spread: true,
        rates: true,
    }
}
/// The surface as fields of `side` metres, averaged over the cells in them.
pub fn fields(cells: &[(usize, [f64; 2], f64, f64, f64)], side: f64) -> BTreeMap<Key, f64> {
    let mut out: BTreeMap<Key, [f64; 2]> = BTreeMap::new();
    for (_, at, dx, level, _) in cells {
        let sum = out
            .entry(at.map(|v| (v / side).floor() as i64))
            .or_default();
        (sum[0], sum[1]) = (sum[0] + level * dx * dx, sum[1] + dx * dx);
    }
    out.into_iter().map(|(k, [a, b])| (k, a / b)).collect()
}
/// Largest difference of two surfaces over fields whose centre passes.
pub fn apart(
    a: &BTreeMap<Key, f64>,
    b: &BTreeMap<Key, f64>,
    side: f64,
    inside: impl Fn(f64, f64) -> bool,
) -> f64 {
    let centre = |k: &Key| k.map(|v| (v as f64 + 0.5) * side);
    let picked = a.iter().filter(|(k, _)| inside(centre(k)[0], centre(k)[1]));
    picked.map(|(k, v)| (v - b[k]).abs()).fold(0., f64::max)
}
