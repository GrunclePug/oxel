//! What water does to a body, and the body to it.
//!
//! The water of a world knows one depth and one speed per cell. A body in it is
//! cut into slices. What they displace raises the surface of the cells
//! under them, and the surface of the same cells, read at the same moment and
//! with the same weights, carries the slices. So both sides speak of one energy,
//! and a body that swings can only lose it: to waves, to the drag and to the
//! ground. The sideways push of the water is what its own faces book.
//!
//! Water close to a body that has to get out of its way moves in ways that one
//! speed per cell cannot tell. That part is the added mass and the drag here.
use crate::{
    seat::Cell,
    solid::{Drag, Forms, Part, Solid},
};
use oxel_ground::{CELL, Land, Location, Pool, Waves, swell::Wave};
use oxel_systems::{Quat, Six, Vec3, math::*};
use rapier3d_f64::{parry::query::Ray, prelude as engine};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, OnceLock},
};

pub(crate) const DENSE: f64 = 1000.;
const AREA: f64 = CELL * CELL;
/// Cells around a body whose water it does not displace, where it finds the
/// level that it swims in.
const RING: i64 = 3;

/// What a body keeps of the water from tick to tick.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub(crate) struct Swim {
    /// Level of the water that it displaces, m from the origin of its bubble.
    pub level: Option<f64>,
    /// What it displaces in each cell, in m over the whole cell, in their order.
    pub holds: Vec<(Cell, f64)>,
    /// Height of the middle of that, m from the origin of the bubble.
    pub middle: f64,
    /// The axis along which it is cut.
    way: Option<usize>,
    /// Whether it has been near water. One that lies in it from the start was put
    /// there, and its water goes.
    known: bool,
    /// So much of it went, m³. The world gets that back when it puts the body away. Of one that
    /// was saved nobody knows it any more, and the water that it pushed aside is all there is.
    #[serde(skip)]
    pub took: f64,
}
impl Swim {
    /// Whether the water around it knows that it is there.
    pub fn known(&self) -> bool {
        self.known
    }
    /// From here on water has to come to it, and nobody makes room for it any more.
    pub fn met(&mut self) {
        self.known = true;
    }
    /// Of a body that has another form now and displaces nothing yet.
    pub fn anew(&self) -> Self {
        Self {
            known: self.known,
            took: self.took,
            ..Self::default()
        }
    }
    fn held(&self, cell: Cell) -> f64 {
        self.holds
            .binary_search_by_key(&cell, |h| h.0)
            .map_or(0., |i| self.holds[i].1)
    }
    /// Every face where it displaces more on one side than on the other: the cell in
    /// front of it, its axis and by how much, m.
    fn faces(&self, mut face: impl FnMut(Cell, usize, f64)) {
        for &(cell, own) in &self.holds {
            for axis in 0..2 {
                let beside = |by: i128| {
                    if axis == 0 {
                        [cell[0] + by, cell[1]]
                    } else {
                        [cell[0], cell[1] + by]
                    }
                };
                let step = own - self.held(beside(1));
                if step != 0. {
                    face(cell, axis, step);
                }
                // Otherwise that cell has it.
                if self.held(beside(-1)) == 0. {
                    face(beside(-1), axis, -own);
                }
            }
        }
    }
}

/// A thin slice of a body, from one end to the other, in its own axes from its
/// solver frame.
#[derive(Clone, Copy, Debug)]
struct Slice {
    ends: [Vec3; 2],
    /// m² across it.
    area: f64,
}
/// A body cut along each of its axes. The cut that is closest to upright counts,
/// so that a box or a drum that leans a little has the same slices as before,
/// and not some more or less at its sides.
#[derive(Debug)]
pub(crate) struct Cuts {
    ways: [Vec<Slice>; 3],
    /// Between two slices along X, Y and Z, m.
    pitch: [Vec3; 3],
    volume: f64,
    /// Of a box around it, how much of its added mass it has along each axis, and
    /// how much of the added inertia about each: nothing for what is round.
    full: [Vec3; 2],
    /// Whether its ends along each axis are flat, 0 to 1.
    blunt: Vec3,
}
/// A body in the water of one tick.
pub(crate) struct Raft {
    cuts: Arc<Cuts>,
    way: usize,
    /// Level area of all its slices, m².
    plan: f64,
    /// The cells around it: where they begin, how many, and which spots they are.
    first: Cell,
    wide: [usize; 2],
    /// Middle of the first one from the origin of the bubble, in cells.
    shift: [f64; 2],
    spots: Vec<u32>,
    /// What it displaces in each, m.
    own: Vec<f64>,
    level: f64,
    /// The push of the waves over the whole step, N and N m.
    waves: Six,
    /// Height of the middle of what it displaces, m.
    middle: f64,
    /// How fast the waves that come through speed up along X and Z, m/s².
    slides: [f64; 2],
    /// Water that goes along with it for each axis, and about each, in kg and
    /// kg m².
    pub drags: Six,
}
/// A slice where the body is now, by the world's axes.
pub(crate) struct Placed {
    /// Its lower end, from the centre of mass.
    pub low: Vec3,
    /// How far it goes for each metre up.
    lean: Vec3,
    tall: f64,
    /// Level area, m².
    pub area: f64,
}
impl Placed {
    fn at(&self, up: f64) -> Vec3 {
        add(self.low, scale(self.lean, up))
    }
}
/// The part of a slice that is under water.
struct Under {
    /// Its middle, from the centre of mass.
    arm: Vec3,
    wet: f64,
    area: f64,
    /// Whether the rest of it looks out.
    out: bool,
    /// Of the water there, along X, Y and Z.
    flow: Vec3,
    /// The spots that it pushes on, with their shares.
    gives: [(u32, f64); 4],
}
#[derive(Clone, Copy)]
struct Spot {
    /// The step that read it.
    read: u64,
    /// Its water, waves that run through it from somewhere else included.
    pool: Pool,
    /// Those waves alone.
    passes: Wave,
    /// What all bodies of the bubble displace in it, m. It outlives a step.
    held: f64,
    /// So much of what a saved world says is displaced there has found its body again, m. The
    /// ground hears of them all only after the step.
    claimed: f64,
    /// What they gave to it, N s.
    stir: [f64; 2],
    /// What the water did to them on its faces towards +X and +Z, N s.
    wave: [f64; 2],
    /// How much each of them ends or begins there, all added up, m, and what is left of
    /// that where one ends and another one begins.
    steps: [f64; 2],
    left: [f64; 2],
}
/// Cells along a tile.
const SIDE: i128 = 16;
/// Cells along a block that asks once for the waves that pass.
const BLOCK: i128 = 2;
/// The water around the bodies of a bubble, read once and written once in a step,
/// tile by tile. Heights are from the origin of the bubble.
#[derive(Default)]
pub(crate) struct Basin {
    /// How strongly the place pulls down, m/s².
    pub pull: f64,
    pub motion: crate::tuning::Motion,
    step: u64,
    spots: Vec<Spot>,
    tiles: BTreeMap<Cell, u32>,
    last: Option<(Cell, u32)>,
    /// The cells that this step has read.
    known: Vec<(u32, Cell)>,
    /// Those with waves in this step.
    waved: Vec<u32>,
    /// Tiles beside some body whose water moves in wider cells for now.
    pub afar: Vec<Cell>,
    /// The waves that pass in the middle of each block of cells that this step asked for.
    /// None where that is dry.
    passing: HashMap<Cell, Option<Wave>>,
}

/// How a body stands and moves.
#[derive(Clone, Copy)]
pub(crate) struct Motion {
    /// World position of the centre of mass, and its offset in the solver frame.
    pub at: Vec3,
    local: Vec3,
    pub turn: Quat,
    pub twist: Six,
}
impl Motion {
    pub fn of(body: &engine::RigidBody) -> Self {
        let ([x, y, z], [a, b, c]) = (body.linvel().to_array(), body.angvel().to_array());
        Self {
            at: body.center_of_mass().to_array(),
            local: body.local_center_of_mass().to_array(),
            turn: body.rotation().to_array(),
            twist: [x, y, z, a, b, c],
        }
    }
}

impl Basin {
    /// Begin a step. `all` is what every body of the bubble displaces.
    pub fn begin<'a>(&mut self, all: impl Iterator<Item = &'a Swim> + Clone, waves: &Waves) {
        self.step += 1;
        self.afar.clear();
        self.passing.clear();
        self.known.clear();
        for i in self.waved.drain(..) {
            let spot = &mut self.spots[i as usize];
            (spot.wave, spot.steps, spot.left) = ([0.; 2], [0.; 2], [0.; 2]);
        }
        // Water that they have left long ago.
        let anew = self.tiles.len() > 256;
        if anew {
            *self = Self {
                step: self.step,
                ..Self::default()
            };
            all.clone().for_each(|swim| self.take(&swim.holds));
        }
        if anew || !self.tiles.is_empty() {
            for &((cell, axis), j) in waves {
                // Bodies have looked at all water around what they displace. The rest
                // belongs to other bubbles.
                if anew || self.tiles.contains_key(&cell.map(|c| c.div_euclid(SIDE))) {
                    let i = self.place(cell);
                    self.spots[i as usize].wave[axis] += j;
                    self.waved.push(i);
                }
            }
        }
        for swim in all {
            swim.faces(|cell, axis, step| {
                let i = self.place(cell);
                self.spots[i as usize].steps[axis] += step.abs();
                self.spots[i as usize].left[axis] += step;
                self.waved.push(i);
            });
        }
    }
    fn place(&mut self, cell: Cell) -> u32 {
        let tile = cell.map(|c| c.div_euclid(SIDE));
        let first = match self.last {
            Some((last, first)) if last == tile => first,
            _ => {
                let next = self.spots.len() as u32;
                let first = *self.tiles.entry(tile).or_insert(next);
                if first == next {
                    let empty = Spot {
                        read: 0,
                        pool: Pool::default(),
                        passes: Wave::default(),
                        held: 0.,
                        claimed: 0.,
                        stir: [0.; 2],
                        wave: [0.; 2],
                        steps: [0.; 2],
                        left: [0.; 2],
                    };
                    self.spots
                        .resize(next as usize + (SIDE * SIDE) as usize, empty);
                }
                self.last = Some((tile, first));
                first
            }
        };
        first + (cell[1].rem_euclid(SIDE) * SIDE + cell[0].rem_euclid(SIDE)) as u32
    }
    /// Somebody displaces this from now on, or not any more.
    pub fn take(&mut self, holds: &[(Cell, f64)]) {
        for &(cell, depth) in holds {
            let i = self.place(cell);
            self.spots[i as usize].held += depth;
        }
    }
    pub fn give(&mut self, holds: &[(Cell, f64)]) {
        for &(cell, depth) in holds {
            let i = self.place(cell);
            less(&mut self.spots[i as usize].held, depth);
        }
    }
    fn spot(&mut self, land: &Land, origin: Location, cell: Cell) -> u32 {
        let i = self.place(cell);
        let spot = &mut self.spots[i as usize];
        if spot.read != self.step {
            let mut pool = land.pool(cell).unwrap_or(Pool {
                bed: f64::INFINITY,
                ..Pool::default()
            });
            pool.bed -= origin.local[1];
            let film = self.motion.water_film;
            let passes = if pool.depth > film {
                // One look for a block, and from there along its slope. A wave that lifts a
                // body is much longer than that.
                let middle = cell.map(|v| (v & !(BLOCK - 1)) + BLOCK / 2);
                let near = *self.passing.entry(middle).or_insert_with(|| {
                    let deep = land.pool(middle).is_some_and(|p| p.depth > film);
                    deep.then(|| land.wave(middle))
                });
                near.map_or_else(
                    || land.wave(cell),
                    |mut wave| {
                        for k in 0..2 {
                            wave.height += wave.slope[k] * (cell[k] - middle[k]) as f64 * CELL;
                        }
                        wave
                    },
                )
            } else {
                Wave::default()
            };
            // In shallow water a trough ends at the ground.
            pool.depth = (pool.depth + passes.height).max(0.);
            pool.flow = [0, 1].map(|k| pool.flow[k] + passes.velocity[2 * k]);
            (spot.read, spot.pool, spot.passes, spot.stir) = (self.step, pool, passes, [0.; 2]);
            spot.claimed = 0.;
            self.known.push((i, cell));
        }
        i
    }
    /// Put a body into the water, if there is some around it.
    #[expect(
        clippy::too_many_arguments,
        reason = "inner entry step takes split borrows from Bubble::step"
    )]
    pub fn enter(
        &mut self,
        land: &mut Land,
        origin: Location,
        (solid, frame): (&Solid, Vec3),
        cuts: &OnceLock<Arc<Cuts>>,
        swim: &mut Swim,
        (now, bounds): (Motion, Option<engine::Aabb>),
        dt: f64,
    ) -> Option<Raft> {
        let all = bounds?;
        let (low, high) = (all.mins.to_array(), all.maxs.to_array());
        let cell = |x: f64, k: usize| (x / CELL).floor() as i64 + origin.cell[k] as i64;
        let more = RING + (dt * now.twist[0].hypot(now.twist[2]) / CELL).ceil() as i64;
        let first = [cell(low[0], 0) - more, cell(low[2], 1) - more];
        let last = [cell(high[0], 0) + more, cell(high[2], 1) + more];
        let tiles = |k: usize| (first[k] >> 4)..=(last[k] >> 4);
        let mut wet = false;
        let mut afar = false;
        for x in tiles(0).map(i128::from) {
            for z in tiles(1).map(i128::from) {
                wet |= land.wet([x, z]);
                if land.wet_afar([x, z]) {
                    afar = true;
                    self.afar.push([x, z]);
                }
            }
        }
        if !wet && afar {
            // It is still in the water, and keeps its place there until that is back in full
            // detail. The lake would fall into the hole, and be thrown out of it later.
            return None;
        }
        if !wet {
            self.give(&swim.holds);
            *swim = Swim {
                known: true,
                took: swim.took,
                ..Swim::default()
            };
            return None;
        }
        let wide = [0, 1].map(|k| (last[k] - first[k] + 1) as usize);
        let first = first.map(i128::from);
        let spots: Vec<u32> = (0..wide[0] * wide[1])
            .map(|i| {
                self.spot(
                    land,
                    origin,
                    [
                        first[0] + (i % wide[0]) as i128,
                        first[1] + (i / wide[0]) as i128,
                    ],
                )
            })
            .collect();
        // The level of the open water around it. Deep water counts for more: a film on a
        // yard is no part of the lake that the wall before it stands in.
        let film = self.motion.water_film;
        let open = |s: &&Spot| s.held == 0. && s.pool.others == 0. && s.pool.depth > film;
        let around = spots.iter().map(|&i| &self.spots[i as usize]).filter(open);
        let (sum, waves, all) = around.fold((0., 0., 0.), |(sum, waves, all), s| {
            let depth = s.pool.depth;
            (
                sum + depth * (s.pool.bed + depth - s.passes.height),
                waves + depth * s.passes.height,
                all + depth,
            )
        });
        let [mean, passes] = if all > 0. {
            [Some(sum / all), Some(waves / all)]
        } else {
            [None; 2]
        };
        // A level that follows every wave of its own would pump energy into the body.
        // So it follows small ones hardly at all, and a flood within half a second.
        let level = match (swim.level, mean) {
            (Some(old), Some(new)) if !swim.holds.is_empty() => {
                let off = new - old;
                old + off * (off / 0.1).powi(2).min(1.) * -(-dt / 0.5).exp_m1()
            }
            (old, new) => new.or(old)?,
        };
        swim.level = Some(level);
        // It rides on those that others have made.
        let level = level + passes.unwrap_or(0.);
        let put = !std::mem::replace(&mut swim.known, true) && low[1] < level;
        if low[1] - dt * now.twist[1].abs() > level + 0.5 {
            self.give(&swim.holds);
            swim.holds.clear();
            return None;
        }
        let waves = self.push(origin, swim, now.at, dt);
        let mut own = vec![0.; spots.len()];
        for &(cell, depth) in &swim.holds {
            let [i, j] = [0, 1].map(|k| (cell[k] - first[k]) as usize);
            if i < wide[0] && j < wide[1] {
                own[j * wide[0] + i] = depth;
            }
        }
        let shift = [0, 1].map(|k| (first[k] - origin.cell[k]) as f64 + 0.5);
        let cuts = cuts
            .get_or_init(|| Arc::new(Cuts::new(solid, frame)))
            .clone();
        // The same one for longer, so that it does not go back and forth.
        let (way, rise) = upright(now.turn);
        let way = swim
            .way
            .filter(|old| rise[*old] > rise[way] - 0.1)
            .unwrap_or(way);
        swim.way = Some(way);
        let mut raft = Raft {
            cuts,
            way,
            plan: 0.,
            first,
            wide,
            shift,
            spots,
            own,
            level,
            waves,
            middle: now.at[1],
            slides: [0.; 2],
            drags: [0.; 6],
        };
        if put {
            raft.displace(self, now);
            for (i, own) in raft.own.iter().enumerate().filter(|(_, own)| **own > 0.) {
                let (cell, spot) = (raft.cell(i), &mut self.spots[raft.spots[i] as usize]);
                // Before the world was saved it stood there too, and that water is gone.
                let had = own.min(land.leftover(cell) - spot.claimed).max(0.);
                spot.claimed += had;
                let went = land.drain(cell, own - had);
                spot.pool.depth -= went;
                swim.took += (had + went) * AREA;
            }
        }
        Some(raft)
    }
    /// The water keeps what it was pushed with.
    pub fn leave(&self, land: &mut Land) {
        for &(i, cell) in &self.known {
            let stir = self.spots[i as usize].stir;
            if stir != [0.; 2] {
                land.stir(cell, stir);
            }
        }
    }

    /// The push of the water since the last step on the faces around what a body displaces.
    /// The cells know what is displaced and not at what height. So it acts in the
    /// middle of the part under water, `deep` m over the centre of mass.
    fn push(&mut self, origin: Location, swim: &Swim, at: Vec3, dt: f64) -> Six {
        let deep = swim.middle - at[1];
        let mut sum = [0.; 6];
        swim.faces(|cell, axis, step| {
            let next = self.place(if axis == 0 {
                [cell[0] + 1, cell[1]]
            } else {
                [cell[0], cell[1] + 1]
            }) as usize;
            let spots = [self.place(cell) as usize, next].map(|i| self.spots[i]);
            let Spot {
                wave, steps, left, ..
            } = spots[0];
            if steps[axis] == 0. {
                return;
            }
            // Bodies that meet over a face share its push. Together they get no more of
            // it than the water gave, or they would drive each other. But the water knows
            // only what is left where one ends and another one begins. Each of them feels
            // the pressure on its own step, or their outer sides would press them together.
            let free = 0.5
                * spots
                    .iter()
                    .map(|s| (s.pool.depth - s.passes.height).max(0.))
                    .sum::<f64>();
            let press = DENSE * self.pull * free * CELL;
            let theirs = left[axis] * (step.abs() / steps[axis]) - step;
            let f = wave[axis] * step.abs() / steps[axis] / dt + press * theirs;
            let arm = |k: usize, i: usize| {
                ((cell[k] - origin.cell[k]) as f64 + if k == axis { 1. } else { 0.5 }) * CELL
                    - at[i]
            };
            let (x, z) = (arm(0, 0), arm(1, 2));
            act(
                &mut sum,
                [x, deep, z],
                if axis == 0 { [f, 0., 0.] } else { [0., 0., f] },
            );
        });
        sum
    }
}
/// Less of something, and nothing where only the rounding is left.
fn less(all: &mut f64, part: f64) {
    let left = *all - part;
    *all = if left > 1e-12 { left } else { 0. };
}

impl Cuts {
    /// Twelve slices or more each way.
    pub fn new(solid: &Solid, frame: Vec3) -> Self {
        let place = |p: &Part| {
            (
                p.shape.engine(),
                crate::solid::pose(sub(p.at, frame), p.turn),
            )
        };
        let shapes: Vec<_> = solid
            .parts
            .iter()
            .filter(|p| p.touches)
            .map(place)
            .collect();
        let boxes = shapes.iter().map(|(shape, pose)| shape.compute_aabb(pose));
        let all = boxes
            .reduce(|a, b| engine::BoundingVolume::merged(&a, &b))
            .expect("a body in water has a form");
        let (low, high) = (all.mins.to_array(), all.maxs.to_array());
        let mut pitch = [[0.; 3]; 3];
        let ways = [0, 1, 2].map(|k| {
            let (u, v) = ((k + 1) % 3, (k + 2) % 3);
            let count =
                [u, v].map(|i| ((2. * (high[i] - low[i]) / CELL).ceil() as usize).clamp(12, 40));
            pitch[k][u] = (high[u] - low[u]) / count[0] as f64;
            pitch[k][v] = (high[v] - low[v]) / count[1] as f64;
            let tall = high[k] - low[k];
            let mut slices: Vec<Slice> = Vec::with_capacity(count[0] * count[1]);
            let mut cuts: Vec<[f64; 2]> = Vec::new();
            for i in 0..count[0] * count[1] {
                let at = |along: f64| {
                    let mut p = [0.; 3];
                    p[u] = low[u] + ((i % count[0]) as f64 + 0.5) * pitch[k][u];
                    p[v] = low[v] + ((i / count[0]) as f64 + 0.5) * pitch[k][v];
                    p[k] = along;
                    p
                };
                cuts.clear();
                for (shape, pose) in &shapes {
                    let cast = |from: f64, way: f64| {
                        let along = std::array::from_fn(|i| if i == k { way } else { 0. });
                        let ray = Ray::new(
                            engine::Vector::from_array(at(from)),
                            engine::Vector::from_array(along),
                        );
                        shape
                            .cast_ray(pose, &ray, 2. * tall + 2., false)
                            .map(|far| from + way * far)
                    };
                    if let (Some(a), Some(b)) = (cast(low[k] - 0.5, 1.), cast(high[k] + 0.5, -1.)) {
                        cuts.push([a, b]);
                    }
                }
                // Parts may lie in each other.
                cuts.sort_by(|a, b| a[0].total_cmp(&b[0]));
                let mut top = f64::NEG_INFINITY;
                for &[a, b] in &cuts {
                    let a = a.max(top);
                    if b > a {
                        slices.push(Slice {
                            ends: [at(a), at(b)],
                            area: pitch[k][u] * pitch[k][v],
                        });
                        top = b;
                    }
                }
            }
            slices
        });
        let size = |slices: &[Slice]| {
            slices
                .iter()
                .map(|s| s.area * norm(sub(s.ends[1], s.ends[0])))
                .sum::<f64>()
        };
        // The slices of a round form miss a little or have too much.
        let volume = if let [part] = &shapes[..] {
            part.0.mass_properties(1.).mass()
        } else {
            size(&ways[1])
        };
        let mut full = [[0.; 3]; 2];
        let mut blunt = [0.; 3];
        for k in 0..3 {
            let area: f64 = ways[k].iter().map(|s| s.area).sum();
            let plan = area
                / ((high[(k + 1) % 3] - low[(k + 1) % 3]) * (high[(k + 2) % 3] - low[(k + 2) % 3]));
            let side = size(&ways[k]) / (area * (high[k] - low[k]));
            // A ball has 0.5 of its own volume, a round bar across 1.
            full[0][k] = plan * side.min(1.).powf(1.7);
            let corners = |share: f64| ((share - 0.785) / 0.215).clamp(0., 1.);
            full[1][k] = corners(plan);
            blunt[k] = corners(side);
        }
        let ways = ways.map(|mut slices| {
            let share = volume / size(&slices);
            slices.iter_mut().for_each(|s| s.area *= share);
            slices
        });
        Self {
            ways,
            pitch,
            volume,
            full,
            blunt,
        }
    }
    /// Where the slices of one way are when the body lies like this.
    pub fn placed(&self, way: usize, now: Motion) -> Vec<Placed> {
        let axes = [X, Y, Z].map(|a| rotate(now.turn, a));
        let whirl = |v: Vec3| {
            add(
                add(scale(axes[0], v[0]), scale(axes[1], v[1])),
                scale(axes[2], v[2]),
            )
        };
        // All slices of one way lie side by side.
        let (up, rise) = (axes[way], axes[way][1]);
        let lean = scale(up, 1. / rise);
        let place = |s: &Slice| {
            let long = s.ends[1][way] - s.ends[0][way];
            // The same volume with an upright height.
            Placed {
                low: whirl(sub(s.ends[usize::from(rise < 0.)], now.local)),
                lean,
                tall: long * rise.abs(),
                area: s.area / rise.abs(),
            }
        };
        self.ways[way].iter().map(place).collect()
    }
}
/// The cells that a body fills from the ground up, and the elevation of its top in each. It
/// covers most of the cell, and what it leaves open under it is little of the water there.
/// `level` is that of the water, and `bed` tells the ground under a cell, all from `origin`.
pub(crate) fn tops(
    places: &[Placed],
    now: Motion,
    origin: Location,
    level: f64,
    bed: impl Fn(Cell) -> f64,
) -> Vec<(Cell, f64)> {
    let mut over: BTreeMap<Cell, [f64; 3]> = BTreeMap::new();
    for slice in places {
        let low = now.at[1] + slice.low[1];
        let long = (level - low).clamp(0., slice.tall);
        if long <= 0. {
            continue;
        }
        let at = add(now.at, slice.at(0.5 * long));
        let part = |k: usize| at[2 * k] / CELL - 0.5;
        let [i, j] = [0, 1].map(|k| part(k).floor());
        let (a, b) = (part(0) - i, part(1) - j);
        for (di, dj, share) in [
            (0, 0, (1. - a) * (1. - b)),
            (1, 0, a * (1. - b)),
            (0, 1, (1. - a) * b),
            (1, 1, a * b),
        ] {
            let cell = [
                i as i128 + di + origin.cell[0],
                j as i128 + dj + origin.cell[1],
            ];
            let area = share * slice.area / AREA;
            let sum = over.entry(cell).or_default();
            *sum = [
                sum[0] + area,
                sum[1] + area * low,
                sum[2] + area * (low + slice.tall),
            ];
        }
    }
    over.into_iter()
        .filter(|(_, [area, ..])| *area > 0.5)
        .map(|(cell, [area, low, top])| (cell, low / area, top / area))
        .filter(|&(cell, low, _)| low - bed(cell) < 0.25 * (level - bed(cell)))
        .map(|(cell, _, top)| (cell, top))
        .collect()
}
/// The axis that is closest to upright, and how close each is.
pub(crate) fn upright(turn: Quat) -> (usize, Vec3) {
    let rise = [X, Y, Z].map(|a| rotate(turn, a)[1].abs());
    (
        (0..3)
            .max_by(|a, b| rise[*a].total_cmp(&rise[*b]))
            .expect("there are three axes"),
        rise,
    )
}

/// The four cells around a place, by their index in a window, and their shares.
type Corners = [(Option<usize>, f64); 4];
fn corners(raft: &Raft, [x, _, z]: Vec3) -> Corners {
    let place = |v: f64, k: usize| v / CELL - raft.shift[k];
    let (u, v) = (place(x, 0), place(z, 1));
    let (i, j) = (u.floor(), v.floor());
    let (a, b) = (u - i, v - j);
    [
        (0, 0, (1. - a) * (1. - b)),
        (1, 0, a * (1. - b)),
        (0, 1, (1. - a) * b),
        (1, 1, a * b),
    ]
    .map(|(di, dj, share)| {
        let (i, j) = (i as i64 + di, j as i64 + dj);
        let inside = i >= 0 && j >= 0 && (i as usize) < raft.wide[0] && (j as usize) < raft.wide[1];
        (
            inside.then(|| j as usize * raft.wide[0] + i as usize),
            share,
        )
    })
}

impl Raft {
    /// The cell of a spot.
    fn cell(&self, i: usize) -> Cell {
        [
            self.first[0] + (i % self.wide[0]) as i128,
            self.first[1] + (i / self.wide[0]) as i128,
        ]
    }
    fn places(&self, now: Motion) -> Vec<Placed> {
        self.cuts.placed(self.way, now)
    }
    /// Displace the water where the body is now.
    pub fn displace(&mut self, basin: &mut Basin, now: Motion) {
        let places = self.places(now);
        self.hold(&mut basin.spots, now, &places);
    }
    /// The answer is over which cells each slice is, taken in the middle of what is
    /// under the level of the open water.
    fn hold(&mut self, spots: &mut [Spot], now: Motion, places: &[Placed]) -> Vec<Corners> {
        for (own, &i) in self.own.iter_mut().zip(&self.spots) {
            less(&mut spots[i as usize].held, std::mem::take(own));
        }
        let (mut middle, mut deepest) = ([0.; 2], 0f64);
        let mut over = Vec::with_capacity(places.len());
        for slice in places {
            let low = now.at[1] + slice.low[1];
            let long = (self.level - low).clamp(0., slice.tall);
            let cells = corners(self, add(now.at, slice.at(0.5 * long)));
            over.push(cells);
            if long <= 0. {
                continue;
            }
            deepest = deepest.max(long);
            let part = slice.area * long;
            middle = [middle[0] + part, middle[1] + part * (low + 0.5 * long)];
            for (place, share) in cells {
                let Some(place) = place else { continue };
                let bed = spots[self.spots[place] as usize].pool.bed;
                self.own[place] += share * slice.area * (long - (bed - low).max(0.)).max(0.) / AREA;
            }
        }
        if middle[0] > 0. {
            self.middle = middle[1] / middle[0];
        }
        for (own, &i) in self.own.iter_mut().zip(&self.spots) {
            let spot = &mut spots[i as usize];
            // Over the edge of a fall the water is far below that level, which follows it
            // late, and a body does not push away what it does not touch. In a trough no
            // deeper than its draught it still swims.
            let high = spot.pool.bed + spot.pool.depth + spot.pool.others + spot.held + *own;
            if *own > 0. {
                *own *= (2. - 2. * (self.level - high) / deepest).clamp(0., 1.);
                spot.held += *own;
            }
        }
        over
    }
    /// Displace it, and answer with what the water does, in N and N m.
    pub fn press(
        &mut self,
        basin: &mut Basin,
        now: Motion,
        drag: &Drag,
        dt: f64,
        mass: f64,
        rest: Six,
    ) -> Six {
        let places = self.places(now);
        let pull = basin.pull;
        let spots = &mut basin.spots[..];
        let over = self.hold(spots, now, &places);
        self.plan = places.iter().map(|s| s.area).sum();
        // The surface carries it.
        let mut sum = self.waves;
        let mut under = Vec::with_capacity(places.len());
        let mut slides = [0.; 2];
        for (slice, cells) in places.iter().zip(over) {
            let low = now.at[1] + slice.low[1];
            let (mut wet, mut flow, mut slope, mut gives) = (0., [0.; 3], [0.; 2], [(0, 0.); 4]);
            for (give, (place, share)) in gives.iter_mut().zip(cells) {
                let Some(place) = place else { continue };
                let Spot {
                    pool, passes, held, ..
                } = &spots[self.spots[place] as usize];
                let head = pool.bed + pool.depth + pool.others + held;
                // Nothing is squeezed out over a bed that lies far below.
                let far = ((low - pool.bed) / basin.motion.bed_close - 1.).clamp(0., 1.);
                let open = (pool.depth / basin.motion.water_film).min(1.).max(far);
                let head = if open > 0. {
                    self.level + (head - self.level) * open
                } else {
                    self.level
                };
                let long = share * (head.min(low + slice.tall) - low.max(pool.bed)).max(0.);
                wet += long;
                *give = (self.spots[place], long * open);
                let moves = [pool.flow[0], passes.velocity[1], pool.flow[1]];
                flow = [0, 1, 2].map(|k| flow[k] + long * open * moves[k]);
                slope = [0, 1].map(|k| slope[k] + long * passes.slope[k]);
            }
            if wet > 0. {
                let arm = slice.at(0.5 * wet);
                // The water that it stands in for would slide down the wave. The slope of the
                // cells' own water comes with what they push on its faces.
                let push = |along: f64| DENSE * pull * slice.area * along;
                act(&mut sum, arm, [-push(slope[0]), push(wet), -push(slope[1])]);
                slides = [0, 1].map(|k| slides[k] - pull * slope[k] * slice.area);
                let free: f64 = gives.iter().map(|g| g.1).sum();
                let part = if free > 0. { 1. / free } else { 0. };
                let gives = gives.map(|(spot, long)| (spot, long * part));
                let out = wet < 0.999 * slice.tall;
                under.push(Under {
                    arm,
                    wet,
                    area: slice.area,
                    out,
                    flow: flow.map(|f| f * part),
                    gives,
                });
            }
        }
        self.carry(spots, &under, now.turn);
        // What goes along with it would do the same.
        let sunk: f64 = under.iter().map(|s| s.area * s.wet).sum();
        self.slides = slides.map(|s| if sunk > 0. { s / sunk } else { 0. });
        sum[0] += self.drags[0] * self.slides[0];
        sum[2] += self.drags[2] * self.slides[1];
        // At the end of the step: what else pushes counts too.
        let soon = Motion {
            twist: std::array::from_fn(|k| {
                now.twist[k]
                    + if k < 3 {
                        dt * (sum[k] + rest[k]) / mass
                    } else {
                        0.
                    }
            }),
            ..now
        };
        self.resist(spots, &under, soon, drag, dt, mass, &mut sum);
        sum
    }
    /// The drag of the slices, each at its own speed past the water.
    #[expect(
        clippy::too_many_arguments,
        reason = "inner drag step takes split borrows from Raft::press"
    )]
    fn resist(
        &self,
        spots: &mut [Spot],
        under: &[Under],
        now: Motion,
        drag: &Drag,
        dt: f64,
        mass: f64,
        sum: &mut Six,
    ) {
        let [x, y, z, a, b, c] = now.twist;
        let past = |s: &Under| {
            let spin = cross([a, b, c], s.arm);
            sub(add([x, y, z], spin), s.flow)
        };
        let wet: f64 = under.iter().map(|s| s.area * s.wet).sum();
        let mean = under.iter().fold([0.; 3], |sum, s| {
            add(sum, scale(past(s), s.area * s.wet / wet))
        });
        let across = unit_or([mean[0], 0., mean[2]], X);
        let [side, end] =
            [across, Y].map(|way| 0.5 * DENSE * drag.in_water(inverse(now.turn, way), norm(mean)));
        let axes = [X, Y, Z].map(|a| rotate(now.turn, a)[1].powi(2));
        let half = 0.05 + 0.45 * (0..3).map(|k| axes[k] * self.cuts.blunt[k]).sum::<f64>();
        let mut stiff = 0.;
        let drags: Vec<Vec3> = under
            .iter()
            .map(|s| {
                let [u, v, w] = past(s);
                let sides = side * (s.area * s.wet / self.cuts.volume) * u.hypot(w);
                // While the upper end looks out there is no wake behind the lower
                // one, and water closes around a round one without any.
                let ends = end * (s.area / self.plan) * v.abs() * if s.out { half } else { 1. };
                stiff += sides.max(ends);
                [-sides * u, -ends * v, -sides * w]
            })
            .collect();
        // As at the end of the step, so that no drag turns a body around.
        let calm = 1. / (1. + dt * stiff / mass);
        for (s, drag) in under.iter().zip(drags) {
            let force = scale(drag, calm);
            act(sum, s.arm, force);
            for (spot, share) in s.gives {
                let stir = &mut spots[spot as usize].stir;
                stir[0] -= force[0] * share * dt;
                stir[1] -= force[2] * share * dt;
            }
        }
    }
    /// The water that has to go along, as far as the cells do not show it.
    ///
    /// Values for boxes, plates and cylinders far from walls after
    /// DNVGL-RP-C205 (2017), tables D-1 and D-2, joined by curves of our own that
    /// meet them within 7 %. A body at the surface has half of what it has
    /// together with its mirror image. That is the limit for fast swings.
    fn carry(&mut self, spots: &[Spot], under: &[Under], turn: Quat) {
        self.drags = [0.; 6];
        let sunk: f64 = under.iter().map(|s| s.area * s.wet).sum();
        if sunk <= 0. {
            return;
        }
        let span = |k: usize| {
            let ends = under
                .iter()
                .fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], s| {
                    [a.min(s.arm[k]), b.max(s.arm[k])]
                });
            let pitch = self.cuts.pitch[self.way];
            let wide = [X, Y, Z].map(|a| rotate(turn, a)[k].abs());
            ends[1] - ends[0] + (0..3).map(|i| wide[i] * pitch[i]).sum::<f64>()
        };
        let deep = under.iter().map(|s| s.wet).fold(0., f64::max);
        let out = under.iter().filter(|s| s.out).map(|s| s.area).sum::<f64>()
            / under.iter().map(|s| s.area).sum::<f64>();
        let [long, wide] = [span(0), span(2)];
        // Two parts: one is mirrored in the surface, the other is not.
        let sizes = [long, deep * (1. + out), wide];
        let half = 1. - 0.5 * out;
        let (count, bed) = under
            .iter()
            .flat_map(|s| s.gives)
            .filter(|g| g.1 > 0.)
            .fold((0., 0.), |(n, sum), (spot, share)| {
                (n + share, sum + share * spots[spot as usize].pool.bed)
            });
        // Water that is squeezed through a gap under the body moves along the
        // ground, and that the cells do show.
        let gap = if count > 0. {
            (1. - deep / (self.level - bed / count).max(deep)).clamp(0., 1.)
        } else {
            0.
        };
        // From the axes of the body to those of the world.
        let axes = [X, Y, Z].map(|a| rotate(turn, a));
        let share = |own: Vec3, k: usize| {
            (0..3)
                .map(|i| own[i] * axes[i][k] * axes[i][k])
                .sum::<f64>()
        };
        for k in 0..3 {
            let (a, b) = (sizes[(k + 1) % 3], sizes[(k + 2) % 3]);
            let (small, large) = (a.min(b), a.max(b));
            let shape = (0.8 - 0.345 * (-1.06 * sizes[k] / small).exp())
                * (1. + 0.75 * (1. - small / large));
            self.drags[k] =
                half * gap * share(self.cuts.full[0], k) * shape * DENSE * a * b * small;
            // The same about that axis: a plate has 0.125 and a square 0.234.
            let (radius, flat) = (0.5 * large, small / large);
            let turns = (0.125 + 0.109 * flat) * std::f64::consts::PI * radius.powi(4) * sizes[k];
            self.drags[k + 3] = half * gap * share(self.cuts.full[1], k) * DENSE * turns * sizes[k]
                / (sizes[k] + large);
        }
    }
    /// The water that goes along takes its part of a force. `stands` is what
    /// the ground and other bodies bore in the last step: a body that rests has
    /// no water to move.
    pub fn share(&self, basin: &mut Basin, force: Six, stands: Six, heavy: Six, dt: f64) -> Six {
        let speeds: Six = std::array::from_fn(|k| {
            let bears = if stands[k] * force[k] < 0. {
                stands[k].abs().min(force[k].abs()).copysign(stands[k])
            } else {
                0.
            };
            (force[k] + bears) / (heavy[k] + self.drags[k])
        });
        let all: f64 = self.own.iter().sum();
        if all > 0. {
            // The cells do not know of the waves that come through, nor of what they carry along.
            let push =
                [0, 1].map(|k| self.drags[2 * k] * (speeds[2 * k] - self.slides[k]) * dt / all);
            for (own, &i) in self.own.iter().zip(&self.spots) {
                let stir = &mut basin.spots[i as usize].stir;
                stir[0] += push[0] * own;
                stir[1] += push[1] * own;
            }
        }
        std::array::from_fn(|k| force[k] - self.drags[k] * speeds[k])
    }
    /// How much of it is under water, 0 to 1.
    pub fn sunk(&self) -> f64 {
        (self.own.iter().sum::<f64>() * AREA / self.cuts.volume).min(1.)
    }
    /// What it displaces from now on.
    pub fn rest(&self, swim: &mut Swim) {
        let cells = self.own.iter().enumerate().filter(|(_, own)| **own > 0.);
        let mut holds: Vec<_> = cells.map(|(i, own)| (self.cell(i), *own)).collect();
        holds.sort_unstable_by_key(|h| h.0);
        swim.holds = holds;
        swim.middle = self.middle;
    }
}
fn act(sum: &mut Six, arm: Vec3, force: Vec3) {
    let couple = cross(arm, force);
    for k in 0..3 {
        sum[k] += force[k];
        sum[k + 3] += couple[k];
    }
}
