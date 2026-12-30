//! Boxes of cubes around the eye, each twice as wide and half as fine as the
//! one inside. A ray samples the finest box whose cells are at least a pixel
//! wide where it is, so the edge of a box never shows. Workers prepare a box
//! and it is swapped as a whole. What is late stays coarse for a moment.
use crate::rock::{self, Brick, Cell, Edits, N, PITCH};
use oxel_chunks::{Address, ColumnSample, Loader, RayBrick, RayPages, RayPatch, RayWords, Voxel};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

pub const LEVELS: usize = 10;
/// Level of the smallest cubes in an [`Address`]. A lower one is coarser.
const FINEST: u8 = 16;
/// A box is this many cubes wide and moves this many at once.
pub const WIDTH: i128 = 132;
const HOP: i128 = 4;
/// Cells from the eye that a finished box always covers.
pub const REACH: f32 = ((WIDTH - HOP) / 2 * N) as f32;
/// Drilled holes are drawn in this many boxes, out to about 2 km.
const DRILLED: usize = 6;
pub fn address(level: usize, cube: Cell) -> Address {
    Address::flat(FINEST - level as u8, cube)
}

/// A drilled cube and what is left of it.
pub type Hole = (Cell, Arc<Brick>);

/// One step on the way to the card, in this order.
pub enum Part<'a> {
    /// The words of this level need this much room.
    Room(u32),
    Words(u32, &'a [u32]),
    /// The words are complete. Draw this tree from now on.
    Tree(&'a [[u32; 8]]),
}
/// Words that go to the card in one picture. The rest follows in the next.
const WORDS: usize = 1 << 21;

/// Threads that share a large job, and how many cubes one of them does alone.
const HELPERS: usize = 6;
const ALONE: usize = 128;

struct Request {
    level: usize,
    low: Cell,
    holes: Vec<Hole>,
}
/// Kept from job to job by the worker of its level.
struct Kept {
    pages: RayPages,
    low: Option<Cell>,
    edits: Edits,
    /// Cubes that a hole opened to view, here and outside the box.
    open: BTreeSet<Cell>,
    /// What is on the card. True means cell by cell.
    held: BTreeMap<Cell, bool>,
}
struct Built {
    patch: RayPatch,
    cubes: usize,
    took: Duration,
}
/// A finished patch on its way to the card.
struct Moving {
    low: Cell,
    built: Built,
    /// Spans and words that are through.
    done: [usize; 2],
}

/// A finished box, ready to draw.
pub struct Placed {
    pub low: Cell,
}
#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub cubes: usize,
    pub bytes: usize,
    /// Bytes that the last change sent to the card.
    pub sent: usize,
    pub build_ms: f64,
}

struct Level {
    loader: Loader<Request, Kept, Built>,
    asked: Option<Cell>,
    busy: bool,
    /// Holes that the worker does not know yet, the latest of each cube.
    holes: BTreeMap<Cell, Arc<Brick>>,
    moving: Option<Moving>,
    placed: Option<Placed>,
    stats: Stats,
}
pub struct Levels(Vec<Level>);

impl Levels {
    pub fn new() -> anyhow::Result<Self> {
        let level = |l| {
            let pitch = (PITCH * (1_u64 << l) as f64) as f32;
            Ok(Level {
                loader: Loader::new(
                    1,
                    1,
                    || Kept {
                        pages: RayPages::new(pitch),
                        low: None,
                        edits: Edits::new(),
                        open: BTreeSet::new(),
                        held: BTreeMap::new(),
                    },
                    build,
                )?,
                asked: None,
                busy: false,
                holes: BTreeMap::new(),
                moving: None,
                placed: None,
                stats: Stats::default(),
            })
        };
        Ok(Self((0..LEVELS).map(level).collect::<anyhow::Result<_>>()?))
    }

    /// Drilled cubes. The next box of each level shows them.
    pub fn changed(&mut self, holes: &[Hole]) {
        for level in &mut self.0[..DRILLED] {
            level.holes.extend(holes.iter().cloned());
        }
    }

    /// Take what is finished and ask for what the eye needs next. Never waits.
    pub fn update(&mut self, eye: Cell, mut upload: impl FnMut(usize, Part<'_>)) {
        let mut budget = WORDS;
        for (l, level) in self.0.iter_mut().enumerate() {
            if let Some(done) = level.loader.poll() {
                upload(l, Part::Room(done.result.patch.room));
                level.moving = Some(Moving {
                    low: done.request.low,
                    built: done.result,
                    done: [0; 2],
                });
            }
            if let Some(moving) = &mut level.moving
                && moving.go(&mut budget, |part| upload(l, part))
            {
                level.stats = Stats {
                    cubes: moving.built.cubes,
                    bytes: moving.built.patch.room as usize * 4,
                    sent: moving.built.patch.words.len() * 4,
                    build_ms: moving.built.took.as_secs_f64() * 1e3,
                };
                level.placed = Some(Placed { low: moving.low });
                level.moving = None;
                level.busy = false;
            }
            let low = eye.map(|v| (v >> l).div_euclid(HOP) * HOP - (WIDTH - HOP) / 2);
            if level.busy || (level.asked == Some(low) && level.holes.is_empty()) {
                continue;
            }
            let request = Request {
                level: l,
                low,
                holes: std::mem::take(&mut level.holes).into_iter().collect(),
            };
            match level.loader.try_submit(request) {
                Ok(()) => {
                    level.asked = Some(low);
                    level.busy = true;
                }
                Err(back) => level.holes = back.holes.into_iter().collect(),
            }
        }
    }

    pub fn stats(&self) -> impl Iterator<Item = Stats> {
        self.0.iter().map(|l| l.stats)
    }

    /// The nearest box shows every hole.
    pub fn shown(&self) -> bool {
        !self.0[0].busy && self.0[0].holes.is_empty()
    }

    /// Every box is where it should be and shows every hole.
    pub fn settled(&self) -> bool {
        self.0.iter().all(|l| !l.busy && l.holes.is_empty())
    }

    /// Finished boxes that hold the eye, finest first.
    pub fn around(&self, eye: Cell) -> impl Iterator<Item = (usize, &Placed)> {
        self.0.iter().enumerate().filter_map(move |(l, level)| {
            let placed = level.placed.as_ref()?;
            let inside = |k: usize| (0..WIDTH).contains(&((eye[k] >> l) - placed.low[k]));
            (0..3).all(inside).then_some((l, placed))
        })
    }
}

impl Moving {
    /// Send what the budget allows. True once the tree is through as well.
    fn go(&mut self, budget: &mut usize, mut send: impl FnMut(Part<'_>)) -> bool {
        let patch = &self.built.patch;
        let [span, word] = &mut self.done;
        while let Some(&[to, count]) = patch.spans.get(*span) {
            if *budget == 0 {
                return false;
            }
            send(Part::Words(to, &patch.words[*word..][..count as usize]));
            *budget = budget.saturating_sub(count as usize);
            *word += count as usize;
            *span += 1;
        }
        send(Part::Tree(&patch.nodes));
        true
    }
}

#[expect(clippy::disallowed_methods, reason = "shows how long a box takes")]
fn build(ask: &Request, kept: &mut Kept) -> Built {
    let start = Instant::now();
    let (l, low) = (ask.level, ask.low);
    let inside = |c: &Cell| (0..3).all(|k| (0..WIDTH).contains(&(c[k] - low[k])));

    // Buried rock is never asked for. A drilled cube is open to view, and so
    // is each cube behind one of its six sides where the drill came through.
    let mut dirty = BTreeSet::new();
    let mut fresh = vec![];
    for (cube, brick) in &ask.holes {
        kept.edits.insert(*cube, brick.clone());
        dirty.insert(cube.map(|v| v >> l));
    }
    for &cube in &dirty {
        let cells = cells(l, cube, &kept.edits);
        if cells.contains(&0) {
            fresh.extend(kept.open.insert(cube).then_some(cube));
        }
        for k in 0..3 {
            for (side, layer) in [(-1, 0), (1, N - 1)] {
                let through = (0..N * N).any(|i| {
                    let mut c = [i % N, i / N, layer];
                    c.rotate_left(k);
                    // The fixed axis moved from the last place to 2 - k.
                    cells[rock::index(c)] == 0
                });
                if through {
                    let mut next = cube;
                    next[2 - k] += side;
                    fresh.extend(kept.open.insert(next).then_some(next));
                }
            }
        }
    }

    let Kept {
        pages,
        edits,
        held,
        open,
        low: before,
    } = kept;
    let new: Vec<(Cell, bool)> = if *before == Some(low) {
        // The box stands still, so only holes matter.
        dirty.extend(fresh);
        let seen = dirty.iter().filter(|&c| inside(c) && open.contains(c));
        seen.map(|&c| (c, true)).collect()
    } else {
        // The top layer can always be seen.
        let mut wanted = BTreeMap::new();
        if (0..WIDTH).contains(&(-1 - low[2])) {
            for i in 0..WIDTH {
                wanted.extend((0..WIDTH).map(|j| ([low[0] + i, low[1] + j, -1], false)));
            }
        }
        let slab = [low[0], i128::MIN, i128::MIN]..[low[0] + WIDTH, i128::MIN, i128::MIN];
        wanted.extend(open.range(slab).filter(|c| inside(c)).map(|&c| (c, true)));
        held.retain(|cube, _| {
            let stays = wanted.contains_key(cube);
            if !stays {
                pages.remove(address(l, *cube));
            }
            stays
        });
        let missing = |&(ref c, volume): &(Cell, bool)| {
            held.get(c) != Some(&volume) || (volume && dirty.contains(c))
        };
        wanted.into_iter().filter(missing).collect()
    };
    *before = Some(low);
    let edits = &*edits;
    // Somebody who comes back to a place full of holes needs thousands at once.
    std::thread::scope(|s| {
        let part = new.len().div_ceil(HELPERS).max(ALONE);
        let mut parts = new.chunks(part);
        let mine = parts.next().unwrap_or_default();
        let make = move |part: &[(Cell, bool)]| -> Vec<RayWords> {
            part.iter()
                .map(|&(c, volume)| RayWords::new(&brick(l, c, volume, edits)))
                .collect()
        };
        let others: Vec<_> = parts
            .map(|part| (part, s.spawn(move || make(part))))
            .collect();
        let mut keep = |part: &[(Cell, bool)], bricks: Vec<RayWords>| {
            for (&(cube, volume), brick) in part.iter().zip(bricks) {
                pages.insert_packed(address(l, cube), &brick);
                held.insert(cube, volume);
            }
        };
        keep(mine, make(mine));
        for (part, bricks) in others {
            keep(part, bricks.join().expect("no brick panics"));
        }
    });
    Built {
        patch: pages.publish(address(l, low)),
        cubes: held.len(),
        took: start.elapsed(),
    }
}

fn brick(level: usize, cube: Cell, volume: bool, edits: &Edits) -> RayBrick {
    if !volume {
        return RayBrick::columns(|i, j| ColumnSample {
            height: N as f32,
            water: 0.,
            material: rock::rock(sample(level, cube, [i.into(), j.into(), N - 1])),
        });
    }
    let cells = cells(level, cube, edits);
    RayBrick::volume(|c| Voxel {
        material: cells[rock::index(c.map(i128::from))].into(),
        density: 0,
    })
}

/// The one small cell that stands for a cell of a coarser box, at its top so
/// that the ground keeps its turf.
fn sample(level: usize, cube: Cell, c: Cell) -> Cell {
    let edge = 1_i128 << level;
    let low = |k: usize| (cube[k] * N + c[k]) * edge;
    [low(0) + edge / 2, low(1) + edge / 2, low(2) + edge - 1]
}

/// Whether at least half of a coarser cell is rock. A hole then keeps its
/// size at every distance, neither grown nor eaten away.
fn mostly(level: usize, cube: Cell, c: Cell, edits: &Edits) -> bool {
    let edge = 1_i128 << level;
    let low: Cell = std::array::from_fn(|k| (cube[k] * N + c[k]) * edge);
    let mut home = rock::cube_of(low);
    let mut drilled = edits.get(&home);
    let solid = (0..8).filter(|corner| {
        let at: Cell = std::array::from_fn(|k| {
            low[k]
                + if corner >> k & 1 == 0 {
                    edge / 4
                } else {
                    edge - 1 - edge / 4
                }
        });
        if rock::cube_of(at) != home {
            home = rock::cube_of(at);
            drilled = edits.get(&home);
        }
        drilled.map_or(at[2] < 0, |d| {
            d[rock::index(at.map(|v| v.rem_euclid(N)))] != 0
        })
    });
    solid.count() >= 4
}

fn cells(level: usize, cube: Cell, edits: &Edits) -> Arc<Brick> {
    if level == 0
        && let Some(brick) = edits.get(&cube)
    {
        return brick.clone();
    }
    // Neighbouring cells mostly share a cube.
    let mut last: Option<(Cell, Option<&Arc<Brick>>)> = None;
    let mut brick = [0; size_of::<Brick>()];
    for c in rock::cells() {
        let cell = sample(level, cube, c);
        if level > 0 && !mostly(level, cube, c, edits) {
            continue;
        }
        let home = rock::cube_of(cell);
        let drilled = match last {
            Some((held, drilled)) if held == home => drilled,
            _ => edits.get(&home),
        };
        last = Some((home, drilled));
        let left = drilled.map_or(0, |d| d[rock::index(cell.map(|v| v.rem_euclid(N)))]);
        brick[rock::index(c)] = if left == 0 { rock::rock(cell) } else { left };
    }
    Arc::new(brick)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(levels: &mut Levels, eye: Cell) {
        loop {
            levels.update(eye, |_, _| ());
            if levels.settled() {
                return;
            }
            std::thread::yield_now();
        }
    }

    #[test]
    fn deep_rock_costs_nothing_until_somebody_drills() {
        let mut edits = Edits::new();
        let mut levels = Levels::new().unwrap();
        let eye = [5, 5, -100_000_000];
        settle(&mut levels, eye);
        assert_eq!(levels.stats().map(|s| s.cubes).sum::<usize>(), 0);
        levels.changed(&rock::drill(&mut edits, eye, [2.; 3], 1.));
        settle(&mut levels, eye);
        assert_eq!(
            levels.stats().next().unwrap().cubes,
            1,
            "no side was opened"
        );
        levels.changed(&rock::drill(&mut edits, eye, [4., 2., 2.], 1.));
        settle(&mut levels, eye);
        assert_eq!(levels.stats().next().unwrap().cubes, 2);
        levels.changed(&rock::drill(&mut edits, eye, [2., 2., 3.5], 0.5));
        settle(&mut levels, eye);
        assert_eq!(
            levels.stats().next().unwrap().cubes,
            3,
            "opened to the cube above"
        );
    }

    #[test]
    fn every_open_side_has_a_cube_behind_it() {
        let mut edits = Edits::new();
        let mut kept = Kept {
            pages: RayPages::new(1.),
            low: None,
            edits: Edits::new(),
            open: BTreeSet::new(),
            held: BTreeMap::new(),
        };
        for n in 0..60 {
            let at = [n * 7 % 31, n * 11 % 29, n * 5 % 23].map(f64::from);
            let holes = rock::drill(&mut edits, [0, 0, -9], at, 1.7);
            build(
                &Request {
                    level: 0,
                    low: [-66, -66, -75],
                    holes,
                },
                &mut kept,
            );
        }
        let mut sides = 0;
        for &cube in edits.keys() {
            for c in rock::cells() {
                let here = std::array::from_fn(|k| cube[k] * N + c[k]);
                if rock::at(&edits, here) != 0 {
                    continue;
                }
                for k in 0..3 {
                    for d in [-1, 1] {
                        let mut next = here;
                        next[k] += d;
                        if rock::at(&edits, next) != 0 {
                            assert_eq!(kept.held.get(&rock::cube_of(next)), Some(&true));
                            sides += 1;
                        }
                    }
                }
            }
        }
        assert!(sides > 1000);
    }
}
