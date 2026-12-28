//! Boxes of cubes around the eye, each twice as wide and half as fine as the
//! one inside. Workers prepare a box and it is swapped as a whole, so what is
//! late stays coarse for a moment and never leaves a gap.
use crate::rock::{self, Cell, Edits, N, PITCH};
use oxel_chunks::{Address, ColumnSample, Loader, RayBrick, RayScene, RaySnapshot, Voxel};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

pub const LEVELS: usize = 11;
/// Level of the smallest cubes in an [`Address`]. A lower one is coarser.
const FINEST: u8 = 16;
/// A box is this many cubes wide and moves this many at once.
pub const WIDTH: i128 = 36;
const HOP: i128 = 4;
/// Drilled holes are drawn in this many boxes, out to about 500 m.
const DRILLED: usize = 4;
/// Positions in the walk are 32-bit, so its origin follows the eye.
const REBASE: i128 = 512;

pub fn address(level: usize, cube: Cell) -> Address {
    Address::flat(FINEST - level as u8, cube)
}

struct Request {
    level: usize,
    low: Cell,
    edits: Arc<Edits>,
    changed: Vec<Cell>,
}
/// Kept from job to job by the worker of its level.
struct Kept {
    scene: Option<(Cell, RayScene)>,
    volumes: BTreeMap<Cell, bool>,
    air: RayBrick,
}
struct Built {
    origin: Cell,
    view: RaySnapshot,
    cubes: usize,
    took: Duration,
}

/// A finished box, ready to draw.
pub struct Placed {
    pub low: Cell,
    pub origin: Cell,
}
#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub cubes: usize,
    pub bytes: usize,
    pub build_ms: f64,
}

struct Level {
    loader: Loader<Request, Kept, Built>,
    asked: Option<Cell>,
    busy: bool,
    changed: Vec<Cell>,
    placed: Option<Placed>,
    stats: Stats,
}
pub struct Levels(Vec<Level>);

impl Levels {
    pub fn new() -> anyhow::Result<Self> {
        let level = |_| {
            Ok(Level {
                loader: Loader::new(
                    1,
                    1,
                    || Kept {
                        scene: None,
                        volumes: BTreeMap::new(),
                        air: RayBrick::volume(|_| Voxel::default()),
                    },
                    build,
                )?,
                asked: None,
                busy: false,
                changed: vec![],
                placed: None,
                stats: Stats::default(),
            })
        };
        Ok(Self((0..LEVELS).map(level).collect::<anyhow::Result<_>>()?))
    }

    /// Drilled cubes. The next box of each level shows them.
    pub fn changed(&mut self, cubes: &[Cell]) {
        for level in &mut self.0[..DRILLED] {
            level.changed.extend(cubes);
        }
    }

    /// Take what is finished and ask for what the eye needs next. Never waits.
    pub fn update(
        &mut self,
        eye: Cell,
        edits: &Arc<Edits>,
        mut upload: impl FnMut(usize, RaySnapshot),
    ) {
        for (l, level) in self.0.iter_mut().enumerate() {
            if let Some(done) = level.loader.poll() {
                let Built {
                    origin,
                    view,
                    cubes,
                    took,
                } = done.result;
                level.stats = Stats {
                    cubes,
                    bytes: size_of_val(view.nodes()) + size_of_val(view.words()),
                    build_ms: took.as_secs_f64() * 1e3,
                };
                level.placed = Some(Placed {
                    low: done.request.low,
                    origin,
                });
                upload(l, view);
                level.busy = false;
            }
            let low = eye.map(|v| (v >> l).div_euclid(HOP) * HOP - (WIDTH - HOP) / 2);
            if level.busy || (level.asked == Some(low) && level.changed.is_empty()) {
                continue;
            }
            let request = Request {
                level: l,
                low,
                edits: edits.clone(),
                changed: std::mem::take(&mut level.changed),
            };
            match level.loader.try_submit(request) {
                Ok(()) => {
                    level.asked = Some(low);
                    level.busy = true;
                }
                Err(back) => level.changed = back.changed,
            }
        }
    }

    pub fn stats(&self) -> impl Iterator<Item = Stats> {
        self.0.iter().map(|l| l.stats)
    }

    /// Every box is where it should be and shows every hole.
    #[cfg(test)]
    pub fn settled(&self) -> bool {
        self.0.iter().all(|l| !l.busy && l.changed.is_empty())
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

#[expect(clippy::disallowed_methods, reason = "shows how long a box takes")]
fn build(ask: &Request, kept: &mut Kept) -> Built {
    let start = Instant::now();
    let l = ask.level;
    let inside = |c: &Cell| (0..3).all(|k| (0..WIDTH).contains(&(c[k] - ask.low[k])));
    let near = |origin: &Cell| (0..3).all(|k| (origin[k] - ask.low[k]).abs() <= REBASE);
    if !kept.scene.as_ref().is_some_and(|(o, _)| near(o)) {
        let scene = RayScene::new(address(l, ask.low), (PITCH * (1_u64 << l) as f64) as f32, 1);
        kept.scene = Some((ask.low, scene));
        kept.volumes.clear();
    }
    let (origin, scene) = kept.scene.as_mut().expect("set above");

    // Buried rock is never asked for. The top layer can be seen, and so can
    // drilled cubes with the six around them. True means cell by cell.
    let mut wanted = BTreeMap::new();
    if (0..WIDTH).contains(&(-1 - ask.low[2])) {
        for j in 0..WIDTH {
            wanted.extend((0..WIDTH).map(|i| ([ask.low[0] + i, ask.low[1] + j, -1], false)));
        }
    }
    if l < DRILLED {
        for cube in ask
            .edits
            .keys()
            .map(|c| c.map(|v| v >> l))
            .collect::<BTreeSet<_>>()
        {
            wanted.insert(cube, true);
            for k in 0..3 {
                for side in [-1, 1] {
                    let mut next = cube;
                    next[k] += side;
                    wanted.insert(next, true);
                }
            }
        }
        wanted.retain(|c, _| inside(c));
    }
    let changed: BTreeSet<Cell> = ask.changed.iter().map(|c| c.map(|v| v >> l)).collect();
    kept.volumes.retain(|cube, _| {
        let stays = wanted.contains_key(cube);
        if !stays {
            scene.insert(address(l, *cube), kept.air.clone());
        }
        stays
    });
    for (&cube, &volume) in &wanted {
        if kept.volumes.get(&cube) == Some(&volume) && !(volume && changed.contains(&cube)) {
            continue;
        }
        let brick = if volume {
            solid(l, cube, &ask.edits)
        } else {
            RayBrick::columns(|i, j| ColumnSample {
                height: N as f32,
                water: 0.,
                material: rock::rock(sample(l, cube, [i, j, 15])),
            })
        };
        scene.insert(address(l, cube), brick);
        kept.volumes.insert(cube, volume);
    }
    Built {
        origin: *origin,
        view: scene.snapshot(),
        cubes: wanted.len(),
        took: start.elapsed(),
    }
}

/// The one small cell that stands for a cell of a coarser box, at its top so
/// that the ground keeps its turf.
fn sample(level: usize, cube: Cell, c: [u32; 3]) -> Cell {
    let edge = 1_i128 << level;
    let low = |k: usize| (cube[k] * N + i128::from(c[k])) * edge;
    [low(0) + edge / 2, low(1) + edge / 2, low(2) + edge - 1]
}

fn solid(level: usize, cube: Cell, edits: &Edits) -> RayBrick {
    // Neighbouring cells mostly share a cube.
    let mut last = None;
    RayBrick::volume(|c| {
        let cell = sample(level, cube, c);
        let home = rock::cube_of(cell);
        let brick = match last {
            Some((held, brick)) if held == home => brick,
            _ => edits.get(&home),
        };
        last = Some((home, brick));
        let material = match brick {
            Some(brick) => brick[rock::index(cell.map(|v| v.rem_euclid(N)))],
            None => rock::rock(cell),
        };
        Voxel {
            material: material.into(),
            density: 0,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(levels: &mut Levels, eye: Cell, edits: &Arc<Edits>) -> Vec<Option<RaySnapshot>> {
        let mut views: Vec<_> = (0..LEVELS).map(|_| None).collect();
        loop {
            levels.update(eye, edits, |l, view| views[l] = Some(view));
            if levels.settled() {
                return views;
            }
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_ray_falls_through_a_drilled_shaft_in_every_drilled_box() {
        let far = 1 << 90;
        let mut edits = Arc::new(Edits::new());
        for depth in 0..40 {
            rock::drill(&mut edits, [far, far, 0], [2., 2., -f64::from(depth)], 3.);
        }
        let mut levels = Levels::new().unwrap();
        let views = settle(&mut levels, [far, far, 0], &edits);
        for (l, placed) in levels.around([far, far, 0]) {
            let view = views[l].as_ref().unwrap();
            let from = |k: usize| ((far - (placed.origin[k] << l)) as f64 * rock::CUBE + 2.) as f32;
            let up = (-(placed.origin[2] << l) as f64 * rock::CUBE + 1.) as f32;
            let trace = view.ray([from(0), from(1), up], [0., 0., -1.], 0., 1e5);
            let fell = trace.hit.expect("rock below").distance;
            let edge = (PITCH * (1 << l) as f64) as f32;
            let depth = if l < DRILLED { 43. } else { 1. };
            assert!((fell - depth).abs() <= edge + 0.5, "box {l} fell {fell} m");
        }
    }

    #[test]
    fn deep_rock_costs_nothing_until_somebody_drills() {
        let mut edits = Arc::new(Edits::new());
        let mut levels = Levels::new().unwrap();
        let eye = [5, 5, -100_000_000];
        settle(&mut levels, eye, &edits);
        assert_eq!(levels.stats().map(|s| s.cubes).sum::<usize>(), 0);
        let changed = rock::drill(&mut edits, eye, [2.; 3], 1.);
        levels.changed(&changed);
        settle(&mut levels, eye, &edits);
        assert_eq!(levels.stats().next().unwrap().cubes, 7);
    }
}
