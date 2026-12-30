//! The water of the tiles runs as [`oxel_hydro::flow`].
//!
//! A column owns its water, and everything else in a tick works on that. The
//! flow has a copy of the columns of every tile where water can move in this
//! tick. Before it runs it gets what others changed, and afterwards each column
//! gets what moved. A tile whose waves nobody can see or feel rests together with
//! its neighbours, see `Patch::rests`, and leaves the flow until something moves.
use super::{Network, within};
use crate::{
    Diagnostics, Location,
    atlas::{Atlas, CellMask, Film, KeyMap, Patch, SIDE},
    pressure::Load,
    workers,
};
use oxel_hydro::{
    Column, Relief,
    flow::{Body, Cargo, Crew, Flow, Place, Press, Water},
};
use oxel_systems::{GRAVITY, Ladder, Time};
use std::sync::Arc;

/// How much the lean of a surface may change per metre [1/m] before the coarsest
/// cells miss half a millimetre of it. An arc rises κ·dx²/8 above its chord.
const BEND: f64 = 8. * 5e-4 / (COARSE * COARSE);
const COARSE: f64 = 8. * crate::CELL;

/// What the water of a tile does.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Pace {
    /// Greatest change of its lean per metre [1/m] in about the last second.
    bend: f64,
    /// Whether the coarsest cells show its waves as well as smaller ones.
    pub(crate) smooth: bool,
    pub(crate) trail: super::Trail,
    /// Fine cells that somebody else touched since the water last ran.
    stirred: CellMask,
    /// What it holds, unless somebody touched it since that was counted.
    pub(crate) holds: Option<Holds>,
    /// Seconds for which air, snow, water and soil have still to exchange something.
    pub(crate) waits: f64,
    /// They do so in every step, because the water runs or something presses on it.
    pub(crate) hurries: bool,
    /// Some of the snow melted when they did so last.
    pub(crate) melts: bool,
    /// What woke it last.
    pub(crate) stirs: crate::unrest::Stirs,
}
/// Water, snow and sediment of a tile, m³.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Holds {
    pub sums: [f64; 3],
    /// Air, snow, water and soil exchange nothing more by themselves, see
    /// `Dynamics::sources`.
    pub settled: bool,
    /// No wave was in it while its water ran. Where it did not, nobody looked at its level.
    pub quiet: bool,
}
impl Holds {
    /// The same with a drop of so much water and silt, m³. It may soak in now.
    pub fn with(self, water: f64, silt: f64) -> Self {
        let [w, snow, s] = self.sums;
        Self {
            sums: [w + water, snow, s + silt],
            settled: false,
            ..self
        }
    }
}
impl Default for Pace {
    fn default() -> Self {
        Self {
            bend: 0.,
            smooth: true,
            trail: Default::default(),
            stirred: CellMask::ALL,
            holds: None,
            waits: 0.,
            hurries: false,
            melts: false,
            stirs: Default::default(),
        }
    }
}
impl Pace {
    /// Somebody touched these cells of the tile.
    pub fn stir(&mut self, cells: CellMask) {
        self.stirred.extend(cells);
        self.holds = None;
    }
}
/// Least and greatest pull on the water of a tile along X and Z [m/s²]. A surface
/// that leans by s pulls with g·s, so their spread says how much it is bent.
struct Spread([[f64; 2]; 2]);
impl Spread {
    fn new() -> Self {
        Self([[f64::INFINITY, f64::NEG_INFINITY]; 2])
    }
    #[inline]
    fn add(&mut self, pull: [f64; 2]) {
        for ([low, high], v) in self.0.iter_mut().zip(pull) {
            (*low, *high) = (low.min(v), high.max(v));
        }
    }
    /// Change of the lean per metre, over a tile `across` metres from the first
    /// cell to the last.
    fn bend(&self, across: f64) -> f64 {
        let [x, z] = self.0.map(|[low, high]| (high - low).max(0.));
        x.max(z) / (GRAVITY * across)
    }
}

impl Patch {
    /// When surface flow is off there is no bed drag. Leave no current
    /// behind to rub away the bank or to keep the pool awake.
    pub(crate) fn halt_water(&mut self, serial: u64) {
        if self.stop() {
            self.touch_water(serial, CellMask::ALL);
        }
        self.pace.stirred = CellMask::default();
        self.pace.holds = None;
        self.pace.hurries = false;
        self.wake = None;
        self.pace.trail = Default::default();
        self.awake = 0.;
        self.runs = false;
        self.jostled = false;
        self.draining = false;
        self.film = Film::default();
        self.received_drain = false;
        self.mark = None;
    }
    pub(crate) fn water_stirred(&self) -> bool {
        self.pace.stirred.any() || self.awake > 0. || self.jostled || self.draining
    }
}

/// Where the cells of a tile lie in the flow.
#[derive(Clone, Copy, Default)]
struct Spot {
    place: Place,
    square: usize,
    first: usize,
}
impl Spot {
    fn new(key: [i128; 2], level: usize) -> Self {
        let n = SIDE >> level;
        let [x, z] = key.map(|k| (k & ((1 << level) - 1)) as usize);
        let place = Place {
            level: level as u8,
            key: key.map(|k| k >> level),
        };
        Self {
            place,
            square: z << level | x,
            first: z * n * SIDE + x * n,
        }
    }
    /// The cell of the chunk that is cell `i` of a tile with `n` along a side.
    fn cell(&self, i: usize, n: usize) -> usize {
        self.first + i / n * SIDE + i % n
    }
}
/// What the flow must hear of a tile, and what the tile hears of the flow.
#[derive(Default)]
struct Block {
    spot: Spot,
    /// Whether it takes part in this tick, and whether that is new.
    runs: bool,
    joins: bool,
    /// A pending `Bank::judge` entry still refers to this tile.
    pending: bool,
    cells: Vec<(usize, Option<Water>)>,
    loads: Vec<(usize, Cargo)>,
    relief: Option<Arc<Relief>>,
    bodies: Vec<(usize, Body)>,
    /// Cells that a film ran into.
    incoming: Film,
    /// Its waves ask for cells of another size.
    refit: bool,
    /// Allocated only where grains travel along the bed.
    sand: Vec<MovingSand>,
    moved: CellMask,
    disturbed: CellMask,
    checked: CellMask,
    asked: CellMask,
    rolls: bool,
    /// True when every rolling candidate in this patch is deep and slow enough
    /// to return zero from `Column::bed_load` on any grade within 1 in 4.
    only_steep: bool,
}

#[derive(Default, Clone, Copy)]
struct MovingSand {
    /// Total demand from all downstream faces, m³.
    wanted: f64,
    /// Net change of mobile thickness, m.
    change: f64,
}

/// Signed sand fluxes (m³/s) across one span and the time for which
/// none of them would reverse the slope that drives it.
#[derive(Default)]
struct Rolling {
    rates: Vec<(usize, usize, f64)>,
    step: f64,
    /// Patch `bed_rev` values when `steep` was last measured for this span.
    stamps: [u64; 2],
    /// Whether `stamps` and `steep` belong to the current `Network::revision`.
    known: bool,
    /// Whether any edge in this span exceeds the 1-in-4 gentle-bed grade.
    steep: bool,
    #[cfg(test)]
    grades: usize,
    #[cfg(test)]
    checked: usize,
}

/// Grain diameter in metres and the gravity used for transport.
fn sand(map: &Atlas) -> (f64, f64) {
    (map.water.sand_mm * 1e-3, GRAVITY)
}

/// All threads of the solver pool. A chunk takes a few microseconds, so that a small
/// pond is done before anybody else has woken up.
struct Pool;
impl Crew for Pool {
    fn each<T: Send>(&self, items: &mut [T], work: impl Fn(&mut T) + Sync) {
        workers::each(items, 4, |_, item| work(item));
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Fluid {
    #[serde(with = "oxel_hydro::flow::snapshot")]
    flow: Flow,
    /// Its steps, from the ticks that it gets.
    ladder: Ladder,
    /// Tiles whose water is in it, with their levels.
    #[serde(with = "crate::checkpoint::members")]
    members: KeyMap<usize>,
    #[serde(skip)]
    blocks: Vec<Block>,
    /// Chunks that may not wait for longer than a tick.
    short: Vec<Place>,
    /// Scratch of `settle`.
    #[serde(skip)]
    runs: Vec<bool>,
    /// Nonzero sand transfers in face order, one list per span.
    #[serde(skip)]
    transfers: Vec<Rolling>,
    /// `Network::revision` that `transfers`' cached span grades match.
    #[serde(skip)]
    bed_revision: Option<u64>,
    #[cfg(test)]
    #[serde(skip)]
    press_lookups: usize,
    #[cfg(test)]
    #[serde(skip)]
    press_sorts: usize,
    /// How the water pushed on what stands in it in the last tick that it ran there, in
    /// each second. It goes on like that while both rest.
    pushes: Vec<Press>,
}
impl Fluid {
    pub(super) fn now(&self) -> Time {
        self.flow.now()
    }
    pub(super) fn new(now: Time) -> Self {
        let ladder = Ladder::new(oxel_systems::TICK, now);
        let mut flow = Flow::new(crate::CELL, now);
        flow.follow(ladder);
        Self {
            flow,
            ladder,
            members: Default::default(),
            blocks: vec![],
            short: vec![],
            runs: vec![],
            transfers: vec![],
            bed_revision: None,
            #[cfg(test)]
            press_lookups: 0,
            #[cfg(test)]
            press_sorts: 0,
            pushes: vec![],
        }
    }
}

/// Canonical total order over `Press` entries so sorting is independent of
/// thread scheduling and of which chunk went to sleep first.
fn compare_press(a: &Press, b: &Press) -> std::cmp::Ordering {
    (a.level, a.cell, a.axis)
        .cmp(&(b.level, b.cell, b.axis))
        .then_with(|| a.push[0].total_cmp(&b.push[0]))
        .then_with(|| a.push[1].total_cmp(&b.push[1]))
        .then_with(|| a.bodies[0].total_cmp(&b.bodies[0]))
        .then_with(|| a.bodies[1].total_cmp(&b.bodies[1]))
}

/// The truck reaches this far from its centre, with the cells at its edges [m].
const REACH: f64 = 4.;
/// All impulses on one face in order, while the same bodies hold it.
fn pressure_faces(presses: &[Press]) -> impl Iterator<Item = &[Press]> {
    presses.chunk_by(|a, b| {
        a.level == b.level && a.cell == b.cell && a.axis == b.axis && a.bodies == b.bodies
    })
}

/// Book the push of the water on what stands in it: on the truck, and on what else
/// floats by the cell in front of each face.
fn press(presses: &[Press], dt: f64, map: &mut Atlas, truck: Location, d: &mut Diagnostics) {
    let mut load = Load::default();
    // Find the two owners and the moment arm once. Add the individual
    // impulses in their original order, including on a shared face.
    for parts in pressure_faces(presses) {
        let Press {
            level,
            cell,
            axis,
            bodies,
            ..
        } = parts[0];
        let mut front = cell;
        front[axis] -= 1;
        let theirs = if level == 0 {
            map.floats.feel(
                [front, cell],
                bodies,
                axis,
                parts.iter().map(|p| p.push[0] * dt * 1000.),
            )
        } else {
            0.
        };
        let ours = 1. - theirs;
        if ours <= 0. {
            continue;
        }
        // The middle of the face.
        let mut at = [0.; 3];
        at[2 - 2 * axis] = 0.5 * crate::CELL * f64::from(1_u32 << level);
        let face = Location::at_cell(cell[0] << level, cell[1] << level).translated(at);
        let arm = face.relative_to(truck);
        // What holds back water further away is not the truck, nor is what another
        // vehicle holds back beside it.
        let near = arm[0].hypot(arm[2]) <= REACH;
        if near && crate::pressure::owner(&map.holders, face) == 0 {
            for p in parts {
                load.add(axis, 1., p.push.map(|v| v * dt * ours), arm);
            }
        }
    }
    for k in 0..3 {
        d.pressure_impulse_ns[k] += load.force[k];
        d.pressure_couple_nms[k] += load.torque[k];
    }
}

impl Fluid {
    /// One tick of `dt` seconds.
    #[expect(
        clippy::too_many_arguments,
        reason = "flow advance needs live bank parameters and pending ask list"
    )]
    pub(super) fn advance(
        &mut self,
        map: &mut Atlas,
        network: &Network,
        truck: Location,
        dt: f64,
        d: &mut Diagnostics,
        bank: &super::bank::BankParams,
        soil: &oxel_soil::SoilParams,
        asked: &mut Vec<(crate::atlas::Key, usize)>,
    ) {
        let now = self.flow.now();
        let ladder = Ladder::new(dt, now);
        if ladder.tick() != self.ladder.tick() {
            self.ladder = ladder;
            self.flow.follow(ladder);
        }
        self.flow.together = map.restless;
        self.flow.waves = map.water.detail == crate::WaterDetail::Surf && map.sea.is_some();
        self.settle(map, network, asked);
        self.enter(map);
        self.give(map, dt);
        let was = self.flow.done;
        self.flow.advance(self.ladder.after(now, 1), &Pool);
        if let Some(crate::Sea(meet)) = &mut map.sea {
            d.tide_m3 += meet(&mut self.flow, dt);
        }
        self.follow_films(map, network);
        // Pressure depends on which faces ran and what stood there.
        // Its order is independent of the new water and sand.
        let fresh = self.push(map, dt);
        let mut pushes = std::mem::take(&mut self.pushes);
        #[cfg(test)]
        let mut sorts = 0;
        let mut bed = || {
            self.take(map, dt);
            self.roll(map, network, dt, bank, soil, asked);
        };
        if !fresh || pushes.len() < 2 {
            bed();
        } else {
            workers::together(bed, || {
                // Which of them went to sleep first must not show in the last digits of a sum.
                #[cfg(test)]
                {
                    sorts += 1;
                }
                workers::sort(&mut pushes, compare_press);
            });
        }
        self.pushes = pushes;
        #[cfg(test)]
        {
            self.press_sorts += sorts;
        }
        press(&self.pushes, dt, map, truck, d);
        let done = self.flow.done;
        d.substeps += (done.steps - was.steps) as usize;
        d.water_cells += (done.cells - was.cells) as usize;
        d.transferred_m3 += done.crossed - was.crossed;
    }
    /// Take down how the water pushes on what stands in it. Where it does not run it
    /// pushes as before. Retention preserves the order, so only new impulses
    /// can require a sort.
    fn push(&mut self, map: &Atlas, dt: f64) -> bool {
        let Self {
            flow,
            blocks,
            pushes,
            ..
        } = self;
        // In a wholly running domain no face can keep yesterday's
        // pressure. Avoid two atlas lookups per displaced face.
        if blocks.iter().all(|b| b.runs) {
            pushes.clear();
        }
        // Adjacent impulses in the sorted list usually ask about the
        // same tile, including every substep on an interior face.
        let mut last = None;
        let mut find = |tile| {
            if let Some((key, status)) = last
                && key == tile
            {
                return status;
            }
            #[cfg(test)]
            {
                self.press_lookups += 1;
            }
            let status = map
                .ids
                .get(&tile)
                .map(|&k| (map.patches[k].contacted, blocks[k].runs));
            last = Some((tile, status));
            status
        };
        let shift = SIDE.ilog2();
        let mut last_pair = None;
        pushes.retain(|p| {
            let mut front = p.cell;
            front[p.axis] -= 1;
            let t0 = front.map(|v| v << p.level >> shift);
            let t1 = p.cell.map(|v| v << p.level >> shift);
            if let Some((a, b, keep)) = last_pair
                && a == t0
                && b == t1
            {
                return keep;
            }
            // One that is gone has taken what stood in it along.
            let keep = match [find(t0), find(t1)] {
                [Some((here, a)), Some((there, b))] => (here || there) && !(a && b),
                _ => false,
            };
            last_pair = Some((t0, t1, keep));
            keep
        });
        let kept = pushes.len();
        pushes.extend(flow.presses().map(|p| Press {
            push: p.push.map(|v| v / dt),
            ..p
        }));
        pushes.len() != kept
    }
    /// Find the tiles whose water runs in this tick, and stop the others. A wave
    /// must cross a resting tile before it wakes the next one, so the neighbours
    /// of what moves run too. Between two tiles at rest nothing passes.
    fn settle(&mut self, map: &mut Atlas, network: &Network, asked: &[(crate::atlas::Key, usize)]) {
        self.runs.clear();
        // The sea comes in only where the water runs.
        let all = map.restless || map.sea.is_some();
        self.runs.resize(map.patches.len(), all);
        self.blocks.resize_with(map.patches.len(), Block::default);
        for b in &mut self.blocks {
            b.runs = false;
            b.pending = false;
        }
        for &(key, _) in asked {
            if let Some(&k) = map.ids.get(&key) {
                self.blocks[k].pending = true;
            }
        }
        map.patches.iter_mut().for_each(Patch::moor);
        for s in &network.spans {
            let (a, b) = (&map.patches[s.a], &map.patches[s.b]);
            if !a.water_rests() || !b.water_rests() {
                self.runs[s.a] = true;
                self.runs[s.b] = true;
            }
            // Dry ground takes part where water can reach it.
            if a.wet || b.wet || a.contacted || b.contacted {
                self.blocks[s.a].runs = true;
                self.blocks[s.b].runs = true;
            }
        }
        for ((t, block), &runs) in map.patches.iter_mut().zip(&mut self.blocks).zip(&self.runs) {
            let dry_idle = !all
                && !block.runs
                && !block.pending
                && !t.wet
                && !t.contacted
                && !t.soil_active
                && !t.snow_active
                && !t.hosts
                && !t.draining
                && !t.jostled
                && !t.forcing_site
                && !t.film.any()
                && t.wake.is_none();
            if dry_idle && t.awake > 0. {
                t.awake = 0.;
                map.replan = true;
            }
            let runs = runs && (all || block.runs);
            if std::mem::replace(&mut t.runs, runs) && !runs {
                // The ordinary wave test can retire a neighbour before
                // it has observed a full swing. Its residual circulation
                // belongs to the columns too.
                if t.pool.is_some() && map.sea.is_none() {
                    t.pace.holds = None;
                    t.coast();
                } else if t.stop() {
                    t.touch_water(map.serial, CellMask::ALL);
                }
            }
            block.runs &= runs && t.active;
        }
    }
    /// Let go of the tiles that no longer take part, and find those that are new.
    fn enter(&mut self, map: &Atlas) {
        let Self {
            flow,
            members,
            blocks,
            ..
        } = self;
        for (block, t) in blocks.iter_mut().zip(&map.patches) {
            block.joins = block.runs;
            block.spot = Spot::new(t.key, t.level);
        }
        members.retain(|key, level| {
            let stays = map
                .ids
                .get(key)
                .filter(|&&k| blocks[k].runs && map.patches[k].level == *level);
            if let Some(&k) = stays {
                blocks[k].joins = false;
                return true;
            }
            let (spot, n) = (Spot::new(*key, *level), SIDE >> *level);
            flow.set(spot.place, (0..n * n).map(|i| (spot.cell(i, n), None)));
            flow.lay(spot.place, spot.square, None);
            false
        });
        for (t, _) in map.patches.iter().zip(blocks).filter(|(_, b)| b.joins) {
            members.insert(t.key, t.level);
        }
    }
    /// Tell the flow what others changed.
    fn give(&mut self, map: &mut Atlas, dt: f64) {
        let Self {
            flow,
            blocks,
            short,
            ..
        } = self;
        let walls = map.site.corners();
        let water = &*flow;
        workers::zip(&mut map.patches, blocks, |t, block| {
            if !block.runs || !block.joins && !t.pace.stirred.any() && !t.contacted {
                return;
            }
            let stirred = std::mem::take(&mut t.pace.stirred);
            let whole = block.joins || t.level > 0 || t.contacted;
            let (n, spot) = (t.n(), block.spot);
            let chunk = water.chunk(spot.place);
            let held = chunk.and_then(|c| c.relief(spot.square));
            block.relief = t
                .shapes
                .last()
                .filter(|s| held.is_none_or(|h| !Arc::ptr_eq(h, s) && h != *s))
                .cloned();
            for (i, c) in t.data.iter().enumerate() {
                if !whole && !stirred.contains(i) || walls.is_some_and(|walls| !within(walls, t, i))
                {
                    continue;
                }
                let (e, k) = (&c.env, spot.cell(i, n));
                let w = &e.water;
                let old = chunk.filter(|_| !block.joins).map(|c| c.water(k));
                let bed = e.hydraulic_bed();
                // The ground of a column does not change without its height.
                let [rough, dunes] = match old {
                    Some(o) if o.bed == bed => [o.rough, o.dunes],
                    _ => e.bumps(),
                };
                let new = Water {
                    bed,
                    depth: w.depth,
                    speed: [w.vx, w.vz],
                    rough,
                    dunes,
                };
                if old != Some(new) {
                    block.cells.push((k, Some(new)));
                }
                let body = (e.displacement, e.displacement_level_m);
                if chunk.map_or((0., None), |c| c.body(k)) != body {
                    block.bodies.push((k, body));
                }
                let load = chunk.and_then(|c| c.cargo(k)).unwrap_or(&[0.; 16]);
                if load != &w.cargo {
                    block.loads.push((k, w.cargo));
                }
            }
        });
        for block in blocks.iter_mut() {
            let Spot { place, square, .. } = block.spot;
            if !block.cells.is_empty() {
                flow.set(place, block.cells.drain(..));
            }
            if let Some(relief) = block.relief.take() {
                flow.lay(place, square, Some(relief));
            }
            if !block.bodies.is_empty() {
                flow.stand(place, block.bodies.drain(..));
            }
            if !block.loads.is_empty() {
                flow.load(place, block.loads.drain(..));
            }
        }
        // A body in the water needs its pressure in every tick, and a film would
        // soak in before it had run on.
        let hurries = map
            .patches
            .iter()
            .zip(&*blocks)
            .filter(|(t, b)| b.runs && (t.contacted || t.draining || t.film.any()));
        let mut places: Vec<_> = hurries.map(|(_, b)| b.spot.place).collect();
        places.sort_unstable();
        places.dedup();
        for place in std::mem::replace(short, places) {
            if short.binary_search(&place).is_err() {
                flow.hurry(place, f64::INFINITY);
            }
        }
        for &place in &*short {
            flow.hurry(place, dt);
        }
    }
    /// A tiny incident pulse can drain into a slightly deeper film on a falling
    /// bed. Up to critical flow the receiver cannot wake the wave clock if its
    /// h·√(g·h) is below that clock's discharge. Keep resolving those receivers
    /// until their donor is empty. A deeper pool runs on its own.
    fn follow_films(&mut self, map: &Atlas, network: &Network) {
        let Self { flow, blocks, .. } = self;
        for block in blocks.iter_mut() {
            block.incoming = Film::default();
        }
        let least = super::least_film(map);
        for s in &network.spans {
            let (a, b) = (&map.patches[s.a], &map.patches[s.b]);
            if !a.film.any() && !b.film.any() || a.level != 0 || b.level != 0 {
                continue;
            }
            if s.weft == super::Weft::Whole {
                let spot = blocks[s.a].spot;
                let Some(chunk) = flow.chunk(spot.place) else {
                    continue;
                };
                let film = a.film;
                let candidates = film
                    .west()
                    .or(film.east())
                    .or(film.north())
                    .or(film.south());
                for j in candidates.iter() {
                    let k = spot.cell(j, SIDE);
                    if !chunk.holds(k) {
                        continue;
                    }
                    let h = a.data[j].env.water.depth;
                    let now = chunk.water(k).depth;
                    if !(now > h && now > least) {
                        continue;
                    }
                    let reaches = |i: usize| film.contains(i) && h <= a.data[i].env.water.depth;
                    if super::below_wave_scale(h)
                        || !j.is_multiple_of(SIDE) && reaches(j - 1)
                        || j % SIDE + 1 < SIDE && reaches(j + 1)
                        || j >= SIDE && reaches(j - SIDE)
                        || j + SIDE < SIDE * SIDE && reaches(j + SIDE)
                    {
                        blocks[s.a].incoming.mark(j);
                    }
                }
                continue;
            }
            let (ab, ba) = match s.weft {
                super::Weft::Joint(axis) => (
                    a.film.reaches(axis as usize, true),
                    b.film.reaches(axis as usize, false),
                ),
                _ => (a.film.any(), b.film.any()),
            };
            if !ab && !ba {
                continue;
            }
            let [ca, cb] = [
                ba.then(|| flow.chunk(blocks[s.a].spot.place)).flatten(),
                ab.then(|| flow.chunk(blocks[s.b].spot.place)).flatten(),
            ];
            if ca.is_none() && cb.is_none() {
                continue;
            }
            for e in &network.edges[s.edges.clone()] {
                for ([from, i], [to, j], chunk) in
                    [([s.a, e.a], [s.b, e.b], cb), ([s.b, e.b], [s.a, e.a], ca)]
                {
                    let Some(chunk) = chunk else {
                        continue;
                    };
                    let (donor, taker) = (&map.patches[from], &map.patches[to]);
                    if !donor.film.contains(i) {
                        continue;
                    }
                    let k = blocks[to].spot.cell(j, SIDE);
                    if !chunk.holds(k) {
                        continue;
                    }
                    let (above, h) = (donor.data[i].env.water.depth, taker.data[j].env.water.depth);
                    let now = chunk.water(k).depth;
                    if now > h && now > least && (h <= above || super::below_wave_scale(h)) {
                        blocks[to].incoming.mark(j);
                    }
                }
            }
        }
    }
    /// Move sand along submerged faces. Both sides see the same volume,
    /// even where several narrow faces share a wide cell. Work in the old
    /// bed until every transfer has been counted.
    fn roll(
        &mut self,
        map: &mut Atlas,
        network: &Network,
        dt: f64,
        bank: &super::bank::BankParams,
        soil: &oxel_soil::SoilParams,
        asked: &mut Vec<(crate::atlas::Key, usize)>,
    ) {
        if !self.blocks.iter().any(|b| b.rolls) {
            return;
        }
        // A steep wet bank can change faster than the water above it.
        // Shorten only the bed step. A cap on the amount *per frame*
        // makes the same current scour faster on a fast display.
        let mut left = dt;
        let shortest = dt / 16.;
        let mut any_moved = false;
        while left > 0. {
            let (ran, moved) = self.roll_part(map, network, left, shortest.min(left), left == dt);
            left -= ran;
            any_moved |= moved;
        }
        if any_moved {
            self.finish_rolling(map, network, bank, soil, asked);
        }
    }

    fn roll_part(
        &mut self,
        map: &mut Atlas,
        network: &Network,
        left: f64,
        shortest: f64,
        first: bool,
    ) -> (f64, bool) {
        let fresh_graph = self.bed_revision != Some(network.revision);
        if fresh_graph {
            self.bed_revision = Some(network.revision);
        }
        let blocks = &mut self.blocks;
        let (diameter, gravity) = sand(map);
        // Read the bed in parallel. Each face has one owner, even at a
        // change of pitch. Apply its two shares in the original span order.
        self.transfers
            .resize_with(network.spans.len(), Rolling::default);
        workers::each(&mut self.transfers, 16, |index, transfers| {
            transfers.rates.clear();
            transfers.step = left;
            if fresh_graph {
                transfers.known = false;
            }
            let s = &network.spans[index];
            if !(blocks[s.a].rolls || blocks[s.b].rolls) || !(blocks[s.a].runs && blocks[s.b].runs)
            {
                return;
            }
            // Only a face touching a cell changed by a previous pass
            // can have started rolling since we last visited it.
            let [ma, mb] = [s.a, s.b].map(|k| blocks[k].moved);
            if !first && !ma.any() && !mb.any() {
                return;
            }
            let only_steep_a = blocks[s.a].only_steep;
            let only_steep_b = blocks[s.b].only_steep;
            if first && only_steep_a && only_steep_b {
                let stamps = [map.patches[s.a].bed_rev, map.patches[s.b].bed_rev];
                if !transfers.known || transfers.stamps != stamps {
                    transfers.steep = !network.edges[s.edges.clone()].iter().all(|edge| {
                        #[cfg(test)]
                        {
                            transfers.grades += 1;
                        }
                        let a = map.patches[s.a].data[edge.a].env.water.bed;
                        let b = map.patches[s.b].data[edge.b].env.water.bed;
                        ((a - b) / s.distance).abs() <= Column::MILD_GRADE
                    });
                    transfers.stamps = stamps;
                    transfers.known = true;
                }
                if !transfers.steep {
                    return;
                }
            }
            for edge in &network.edges[s.edges.clone()] {
                if !first && !ma.contains(edge.a) && !mb.contains(edge.b) {
                    continue;
                }
                #[cfg(test)]
                {
                    transfers.checked += 1;
                }
                let ends = [(s.a, edge.a), (s.b, edge.b)];
                let [a, b] = ends.map(|(k, i)| &map.patches[k].data[i].env);
                // A hull raises the hydraulic bed, not the sand beneath it.
                let tilt = (a.water.bed - b.water.bed) / s.distance;
                let gentle = first && tilt.abs() <= Column::MILD_GRADE;
                let check_a = !(gentle && only_steep_a);
                let check_b = !(gentle && only_steep_b);
                if !check_a && !check_b {
                    continue;
                }
                let load = |c: &Column, tilt| c.bed_load(edge.axis, tilt, diameter, gravity);
                let mut step = left;
                let mut rate = |c: &Column, other: &Column| {
                    if c.head() <= other.hydraulic_bed() || other.snow_depth > 0. {
                        return 0.;
                    }
                    let rate = load(c, tilt);
                    if rate == 0. {
                        return 0.;
                    }
                    // The part driven by the bed slope must not reverse it
                    // in one update. Four neighbours, two sides per face.
                    let flat = load(c, 0.).abs();
                    let fall = (c.water.bed - other.water.bed).max(0.);
                    let area = fall * s.length / 8.;
                    let extra = rate.abs() - flat;
                    if extra > 0. && area > 0. {
                        step = step.min(area / extra);
                    }
                    // Keep the same monotonicity bound even if a very
                    // short-lived front exhausts the subdivision budget.
                    let limit = flat + area / shortest;
                    rate.clamp(-limit, limit)
                };
                // A column can only give to the face downstream of it.
                let q = if check_a && [a.water.vx, a.water.vz][edge.axis] > 0. {
                    rate(a, b)
                } else {
                    0.
                };
                let r = if check_b && [b.water.vx, b.water.vz][edge.axis] < 0. {
                    rate(b, a)
                } else {
                    0.
                };
                let flux = s.length * (q + r);
                if flux == 0. {
                    continue;
                }
                // A current can scour around a buried body, but cannot pack
                // sand into the space it occupies. Leave that sand upstream.
                let (k, i) = ends[usize::from(flux > 0.)];
                if map.patches[k]
                    .stands
                    .get(i)
                    .is_some_and(|&up| f64::from(up) > crate::skin::STAND)
                {
                    continue;
                }
                transfers.step = transfers.step.min(step);
                transfers.rates.push((edge.a, edge.b, flux));
            }
        });
        let mut dt = left;
        let mut any_rates = false;
        for s in &self.transfers {
            dt = dt.min(s.step);
            any_rates |= !s.rates.is_empty();
        }
        if !any_rates {
            return (left, false);
        }
        let dt = dt.max(shortest);
        // A corner and a split face can have several exits. Share the
        // available sand in proportion to the flow through each. Reserving
        // half for each axis leaves half the sand behind on a straight run.
        let donor = |s: &super::Span, a: usize, b: usize, flux: f64| {
            if flux > 0. { (s.a, a) } else { (s.b, b) }
        };
        for (s, transfers) in network.spans.iter().zip(&self.transfers) {
            for &(a, b, flux) in &transfers.rates {
                let (k, i) = donor(s, a, b, flux);
                let sand = &mut blocks[k].sand;
                sand.resize(map.patches[k].data.len(), MovingSand::default());
                sand[i].wanted += dt * flux.abs();
            }
        }
        for (s, transfers) in network.spans.iter().zip(&self.transfers) {
            for &(a, b, flux) in &transfers.rates {
                let (k, i) = donor(s, a, b, flux);
                let tile = &map.patches[k];
                let stock = tile.data[i].env.soil[1] * tile.area();
                let wanted = blocks[k].sand[i].wanted;
                let mut volume = dt * flux;
                if wanted > stock {
                    volume *= stock / wanted;
                }
                for (k, i, v) in [(s.a, a, -volume), (s.b, b, volume)] {
                    let block = &mut blocks[k];
                    let tile = &map.patches[k];
                    block.sand.resize(tile.data.len(), MovingSand::default());
                    block.sand[i].change += v / tile.area();
                    block.moved.mark(i);
                }
            }
        }
        for (block, t) in blocks.iter_mut().zip(&mut map.patches) {
            if !block.moved.any() {
                continue;
            }
            for i in block.moved.iter() {
                let change = std::mem::take(&mut block.sand[i]).change;
                let c = &mut t.data[i];
                let before = c.layer.height();
                if change < 0. {
                    c.layer.lose([0., -change, 0., 0.]);
                } else if change > 0. {
                    c.layer
                        .deposit_moist([0., change, 0., 0.], 1., [0.; 2], c.layer.travel, 1.);
                } else {
                    continue;
                }
                t.slid[i] += (c.layer.height() - before).abs();
                if c.env.soak > 0. {
                    c.env.front = (c.env.front + c.layer.height() - before).max(0.);
                }
                crate::edit::expel_excess_pores(c, &mut t.wet);
                c.tear(change.abs());
            }
        }
        (dt, true)
    }

    fn finish_rolling(
        &mut self,
        map: &mut Atlas,
        network: &Network,
        bank: &super::bank::BankParams,
        soil: &oxel_soil::SoilParams,
        asked: &mut Vec<(crate::atlas::Key, usize)>,
    ) {
        use super::bank::{Kind, Mover};
        let blocks = &mut self.blocks;
        // The picture and the bank solver need only the final terrain.
        for (block, t) in blocks.iter().zip(&mut map.patches) {
            if block.moved.any() {
                let mut changed = CellMask::default();
                for i in block.moved.iter() {
                    changed.mark_block(i, t.level);
                }
                t.seeping = true;
                t.touch_cells(map.serial, changed);
            }
        }
        // A few grains rolling on a level bed do not start a landslide
        // and pin nine tiles at the finest resolution. Disturb directly
        // where loose sand exceeds repose or rubble already runs; queue
        // firm cohesive columns for `Bank::judge` and `Bank::crumble` once
        // scour reaches scale so standing banks do not wake the full slide
        // solver or replan.
        let gentle = bank.gentle;
        for s in &network.spans {
            let [a, b] = [s.a, s.b].map(|k| blocks[k].moved);
            if !a.any() && !b.any() {
                continue;
            }
            for edge in &network.edges[s.edges.clone()] {
                if !a.contains(edge.a) && !b.contains(edge.b) {
                    continue;
                }
                let ends = [(s.a, edge.a), (s.b, edge.b)];
                if ends
                    .iter()
                    .any(|&(k, i)| map.patches[k].soil_active && map.patches[k].released[i])
                {
                    continue;
                }
                let [left, right] = ends.map(|(k, i)| map.patches[k].data[i].env.water.bed);
                let slope = (left - right).abs() / s.distance;
                if slope <= gentle
                    || !ends
                        .iter()
                        .any(|&(k, i)| map.patches[k].slid[i] > 1e-4 * map.patches[k].far.min(50.))
                {
                    continue;
                }
                let movers = ends.map(|(k, i)| {
                    let t = &map.patches[k];
                    Mover::of(&t.data[i], t.rubble.runs(i), bank.runs_away, soil)
                });
                let high = usize::from(right > left);
                let direct =
                    ends.iter()
                        .zip(&movers)
                        .enumerate()
                        .any(|(side, (_, m))| match m.kind {
                            Kind::Loose => {
                                side == high && m.layer.loose_depth() > 0. && slope > m.grip.rest
                            }
                            Kind::Firm => false,
                            Kind::Rubble | Kind::Dragged => true,
                        });
                if direct {
                    for (k, i) in ends {
                        blocks[k].disturbed.mark(i);
                    }
                } else {
                    for (&(k, i), m) in ends.iter().zip(&movers) {
                        blocks[k].checked.mark(i);
                        if m.kind == Kind::Firm {
                            blocks[k].asked.mark_block(i, map.patches[k].level);
                        }
                    }
                }
            }
        }
        for (block, t) in blocks.iter_mut().zip(&mut map.patches) {
            if block.disturbed.any() {
                for i in block.disturbed.iter() {
                    map.replan |= !t.soil_active;
                    t.disturb(i);
                }
            }
            if block.checked.any() {
                for i in block.checked.without(block.disturbed).iter() {
                    t.slid[i] = 0.;
                }
            }
            if block.asked.any() {
                for fine in block.asked.iter() {
                    asked.push((t.key, fine));
                }
            }
            block.disturbed = CellMask::default();
            block.checked = CellMask::default();
            block.asked = CellMask::default();
            block.moved = CellMask::default();
        }
    }

    /// Hand the columns what moved.
    fn take(&mut self, map: &mut Atlas, dt: f64) {
        let Self { flow, blocks, .. } = self;
        let (serial, water) = (map.serial, &*flow);
        let (diameter, gravity) = sand(map);
        let valid_sand = diameter.is_finite() && diameter > 0.;
        let mut replan = false;
        workers::zip(&mut map.patches, blocks, |t, block| {
            block.refit = false;
            block.rolls = false;
            block.only_steep = false;
            block.sand.clear();
            if !block.runs {
                return;
            }
            let (n, spot) = (t.n(), block.spot);
            // The water clock can skip a tick of steady flow. Sand
            // continues rolling at the last measured speed between solves.
            // Keep the original eligibility for the whole step. Even a tile
            // whose only moving sand is under snow can receive sand on bare
            // ground and pass it on in a later part of the same step.
            let carries_sand = |t: &Patch| -> (bool, bool) {
                if !valid_sand {
                    return (false, true);
                }
                let mut rolls = false;
                let mut only_steep = true;
                for c in &t.data {
                    let w = &c.env.water;
                    if c.env.soil[1] <= 0. || (w.vx == 0. && w.vz == 0.) {
                        continue;
                    }
                    rolls |= c.env.soil[1] > 0.;
                    only_steep &= c.env.snow_depth > 0.
                        || w.depth <= 0.
                        || c.env.still_on_mild_bed(diameter, gravity);
                    if rolls && !only_steep {
                        break;
                    }
                }
                (rolls, only_steep)
            };
            let Some(chunk) = water.chunk(spot.place).filter(|c| c.moved().any()) else {
                (block.rolls, block.only_steep) = carries_sand(t);
                return;
            };
            let mut changed = CellMask::default();
            block.refit = !t.film.any() && block.incoming.any();
            t.film.extend(block.incoming);
            let film = t.film;
            // How far any of it moved, for a picture.
            let mut by = 0_f64;
            let width = t.spacing();
            let shape = t.shapes.last().filter(|_| t.level > 0);
            let moved = (0..n * n)
                .map(|i| (i, spot.cell(i, n)))
                .filter(|(_, k)| chunk.moved().has(*k));
            for (i, k) in moved {
                changed.mark_block(i, t.level);
                let now = chunk.water(k);
                let w = &mut t.data[i].env.water;
                let load = chunk.cargo(k);
                // Once the tile shows a change, its exact size no longer
                // matters. Every moved cell still goes into the edit mask.
                if by <= 1. {
                    let part = shape
                        .filter(|s| s.partially_wet(i, now.depth))
                        .map(|s| s.range(i));
                    by = by.max(crate::view::steps(w, &now, load, width, part));
                }
                // Skin friction can arrest the velocity after this pass while a
                // pressure gradient still moves liquid.
                t.received_drain |= film.contains(i) && now.depth > 0. && now.depth != w.depth;
                (w.depth, w.vx, w.vz) = (now.depth, now.speed[0], now.speed[1]);
                if let Some(load) = load {
                    w.cargo = *load;
                }
                t.wet |= now.depth > 0.;
            }
            (block.rolls, block.only_steep) = carries_sand(t);
            if !changed.any() {
                return;
            }
            t.run_water(serial, changed, by);
            t.pace.stirred = CellMask::default();
            if t.level == 0 {
                return;
            }
            let mut spread = Spread::new();
            for i in 0..n * n {
                spread.add(chunk.pull(spot.cell(i, n)));
            }
            let bend = spread.bend(t.spacing() * (n - 1) as f64);
            t.pace.bend = bend.max(t.pace.bend * (1. - dt).max(0.));
            // It must be twice as bent to get its finer cells back.
            // A chord can miss as much of the crest as a ripple that
            // would be invisible here. Keep the near limit at every shore.
            let most = BEND * t.far * if t.level > 2 { 2. } else { 1. };
            let deep = t.data.iter().all(|c| c.env.water.depth > super::FILM);
            let smooth = deep && !t.contacted && t.pace.bend < most;
            block.refit |= t.level > 1 && smooth != t.pace.smooth;
            t.pace.smooth = smooth;
        });
        for block in &*blocks {
            replan |= block.refit;
        }
        map.replan |= replan;
        flow.seen();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{CELL, atlas::Patch, site::Site};

    #[test]
    fn pressure_on_a_seam_is_integrated_once_per_face() {
        let impulse = |parts: usize| {
            let mut map = Atlas::new(Site::new(Arc::new(|_: [f64; 2]| crate::Column {
                height: 0.,
                water_level: Some(1.),
                ..Default::default()
            })));
            let k = map.ensure([0, 0], 0);
            map.ensure([1, 0], 0);
            map.restless = true;
            let t = &mut map.patches[k];
            t.contacted = true;
            let c = &mut t.data[2 * SIDE - 1].env;
            c.water.depth = 0.5;
            c.displacement = 0.5;
            c.displacement_level_m = Some(1.);
            let mut network = Network::default();
            network.build(&mut map);
            let mut water = Fluid::new(Time(0));
            let dt = 0.125 / parts as f64;
            let mut sum = [[0.; 2]; 4];
            let mut asked = Vec::new();
            let bank = super::super::bank::BankParams::default();
            let soil = oxel_soil::SoilParams::default();
            for _ in 0..parts {
                water.advance(
                    &mut map,
                    &network,
                    Location::ZERO,
                    dt,
                    &mut Diagnostics::default(),
                    &bank,
                    &soil,
                    &mut asked,
                );
                let faces = pressure_faces(&water.pushes);
                assert!(water.pushes.len() > 4, "several hydraulic substeps");
                assert!(water.pushes.iter().any(|p| p.cell == [SIDE as i128, 1]));
                let mut seen = 0;
                for (face, samples) in faces.enumerate() {
                    for p in samples {
                        for (v, rate) in sum[face].iter_mut().zip(p.push) {
                            *v += rate * dt;
                        }
                    }
                    seen += 1;
                }
                assert_eq!(seen, 4);
            }
            assert_eq!(water.press_sorts, parts);
            sum
        };
        for (a, b) in impulse(1)
            .into_iter()
            .flatten()
            .zip(impulse(4).into_iter().flatten())
        {
            assert_ne!(a, 0.);
            assert!((a - b).abs() < 1e-12, "{a} against {b}");
        }
    }

    #[test]
    fn a_submerged_slope_rolls_the_same_sand_in_the_same_time() {
        // Two columns and a current that carries grains from the higher
        // one into the lower. Leave the water velocity fixed so this tests
        // the bed solver alone, including the time scale of its limiter.
        let rolls = |hz: f64| {
            let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
            let k = map.ensure([0, 0], 0);
            for c in &mut map.patches[k].data {
                *c = Default::default();
                c.env.water.depth = 0.25;
            }
            let i = SIDE + 1;
            let donor = &mut map.patches[k].data[i];
            donor.layer.soil[1] = 0.025;
            donor.sync();
            donor.env.water.vx = 2.;
            let mut network = Network::default();
            network.build(&mut map);
            let mut flow = Fluid::new(Time(0));
            flow.blocks.resize_with(map.patches.len(), Block::default);
            flow.blocks[k].runs = true;
            flow.blocks[k].rolls = true;
            let mut left = 1. / 30.;
            let bank = super::super::bank::BankParams::default();
            let soil = oxel_soil::SoilParams::default();
            let mut asked = Vec::new();
            while left > 1e-12 {
                let dt = f64::min(left, 1. / hz);
                flow.blocks[k].sand.clear();
                flow.roll(&mut map, &network, dt, &bank, &soil, &mut asked);
                left -= dt;
            }
            let sand = |j: usize| map.patches[k].data[j].env.soil[1];
            assert!((sand(i) + sand(i + 1) - 0.025).abs() < 1e-14);
            sand(i + 1)
        };
        let moved = [30., 60., 144., 480.].map(rolls);
        println!("sand moved through the same face in 1/30 s: {moved:?}");
        assert!(moved[3] > 0. && moved[3] <= 0.0125);
        for h in moved {
            assert!((h - moved[3]).abs() < 0.001, "{moved:?}");
        }
    }

    #[test]
    fn rolling_sand_cannot_fill_a_column_occupied_by_a_body() {
        let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let k = map.ensure([0, 0], 0);
        let tile = &mut map.patches[k];
        for c in &mut tile.data {
            *c = Default::default();
            c.env.water.depth = 0.02;
        }
        // The same current towards two neighbours, one behind a buried face.
        let i = SIDE + 1;
        tile.stands = vec![0.; tile.data.len()];
        tile.stands[i + 1] = 0.1;
        let donor = &mut tile.data[i];
        donor.layer.soil[1] = 0.01;
        donor.sync();
        donor.env.water.vx = 3.;
        donor.env.water.vz = 3.;
        let mut network = Network::default();
        network.build(&mut map);
        let mut flow = Fluid::new(Time(0));
        flow.blocks.resize_with(map.patches.len(), Block::default);
        flow.blocks[k].runs = true;
        flow.blocks[k].rolls = true;
        flow.roll(
            &mut map,
            &network,
            1. / 60.,
            &super::super::bank::BankParams::default(),
            &oxel_soil::SoilParams::default(),
            &mut Vec::new(),
        );
        let sand = |j: usize| map.patches[k].data[j].env.soil[1];
        assert!(sand(i + SIDE) > 0.);
        assert_eq!(sand(i + 1), 0.);
        assert!((sand(i) + sand(i + SIDE) - 0.01).abs() < 1e-14);
    }

    #[test]
    fn a_wide_cell_shares_its_last_sand_across_a_split_face() {
        let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let left = map.ensure([0, 0], 1);
        let right = map.ensure([1, 0], 0);
        for t in &mut map.patches {
            for c in &mut t.data {
                *c = Default::default();
                c.env.water.depth = 0.02;
            }
        }
        let i = map.patches[left].n() - 1;
        let donor = &mut map.patches[left].data[i];
        donor.layer.soil[1] = 1e-6;
        donor.sync();
        donor.env.pore_water = donor.env.pore_capacity();
        donor.env.water.vx = 3.;
        let dt = 1. / 60.;
        // There is no current on the other axis. This one can carry
        // the entire layer over the width of the cell in a single step.
        let carries = donor.env.bed_load(0, 0., map.water.sand_mm * 1e-3, GRAVITY) * dt;
        assert!(carries > donor.env.soil[1] * map.patches[left].spacing());
        let total = |map: &Atlas| {
            let mut all = [0., 0.];
            for t in &map.patches {
                for c in &t.data {
                    all[0] += t.area() * c.env.soil[1];
                    all[1] += t.area() * c.env.water_equivalent();
                }
            }
            all
        };
        let before = total(&map);
        let mut network = Network::default();
        network.build(&mut map);
        let mut flow = Fluid::new(Time(0));
        flow.blocks.resize_with(map.patches.len(), Block::default);
        for b in &mut flow.blocks {
            b.runs = true;
        }
        flow.blocks[left].rolls = true;
        flow.roll(
            &mut map,
            &network,
            dt,
            &super::super::bank::BankParams::default(),
            &oxel_soil::SoilParams::default(),
            &mut Vec::new(),
        );
        let tile = &map.patches[right];
        let received = |j: usize| tile.data[j].env.soil[1];
        assert!(received(0) > 0.);
        assert_eq!(received(0), received(SIDE));
        let donor = &map.patches[left].data[i].env;
        assert!(donor.soil[1] < 1e-14, "{} m left behind", donor.soil[1]);
        assert!(donor.pore_water <= donor.pore_capacity());
        assert!(donor.water.depth > 0.02);
        for (a, b) in before.into_iter().zip(total(&map)) {
            assert!((a - b).abs() < 1e-14, "{a} to {b}");
        }
    }

    #[test]
    fn an_unchanged_coarse_bed_does_not_wake_restored_water() {
        let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
            water_level: Some(0.1),
            ..Default::default()
        }));
        let mut map = Atlas::new(site);
        map.ensure([0, 0], 1);
        map.ensure([0, 1], 1);
        map.restless = true;
        let mut network = Network::default();
        network.build(&mut map);
        let mut water = Fluid::new(Time(0));
        water.settle(&mut map, &network, &[]);
        water.enter(&map);
        water.give(&mut map, 1. / 60.);
        assert!(water.flow.awake() > 0);
        for _ in 0..120 {
            water
                .flow
                .advance(water.ladder.after(water.flow.now(), 1), &Pool);
            if water.flow.awake() == 0 {
                break;
            }
        }
        assert_eq!(water.flow.awake(), 0);
        let mut restored: Fluid =
            postcard::from_bytes(&postcard::to_allocvec(&water).unwrap()).unwrap();
        for f in [&mut water, &mut restored] {
            map.patches[0].pace.stirred = CellMask::ALL;
            f.settle(&mut map, &network, &[]);
            f.enter(&map);
            assert!(f.blocks[0].runs && !f.blocks[0].joins);
            assert!(!map.patches[0].shapes.is_empty());
            f.give(&mut map, 1. / 60.);
            assert_eq!(f.flow.awake(), 0);
        }
    }

    #[test]
    fn release_the_short_step_after_contact_on_restart() {
        let site = Site::new(std::sync::Arc::new(|_: [f64; 2]| crate::Column {
            water_level: Some(0.1),
            ..Default::default()
        }));
        let mut map = Atlas::new(site);
        map.ensure([0, 0], 0);
        map.ensure([0, 1], 0);
        map.restless = true;
        let mut network = Network::default();
        network.build(&mut map);
        let mut flow = Fluid::new(Time(0));
        flow.settle(&mut map, &network, &[]);
        flow.enter(&map);
        map.patches[0].contacted = true;
        flow.give(&mut map, 1. / 60.);
        assert!(!flow.short.is_empty());
        let mut other: Fluid =
            postcard::from_bytes(&postcard::to_allocvec(&flow).unwrap()).unwrap();
        assert_eq!(flow.short, other.short);
        map.patches[0].contacted = false;
        for f in [&mut flow, &mut other] {
            f.settle(&mut map, &network, &[]);
            f.enter(&map);
            f.give(&mut map, 1. / 60.);
            assert!(f.short.is_empty());
        }
        assert_eq!(
            postcard::to_allocvec(&flow).unwrap(),
            postcard::to_allocvec(&other).unwrap()
        );
    }

    #[test]
    fn counteracting_pressures_can_still_exert_a_couple() {
        let mut t = Patch::new([0, 0], &Site::divide(Scenario::Rollover, 42), 0);
        for (i, z, h, d) in [(0, 0., 0.25, 0.0625), (1, 0.125, 0.125, 0.1875)] {
            let c = &mut t.data[i].env;
            c.water.bed = z;
            c.water.depth = h;
            c.displacement = d;
            // The incident stage constrains pressure beneath the lower
            // occupied column, including its otherwise hidden interval.
            c.displacement_level_m = Some(0.3125);
        }
        // Two hydrostatic loads have equal area but different centroids.
        let (p, my) = oxel_hydro::column_pressure_moment(&t.data[0].env, &t.data[1].env);
        assert_eq!(p, 0.);
        let f = 0.5 * 9.81 * 0.25 * 0.25;
        let centre1 = 0.0625 + 0.25 / 3.;
        let centre2 = 0.125 * (0.3125 + 2. * 0.1875) / (3. * (0.3125 + 0.1875));
        assert!(
            (my - f * (centre1 - centre2)).abs() < 1e-13,
            "missing pressure moment {my}"
        );
    }

    fn evolve(map: &mut Atlas, steps: usize) -> Diagnostics {
        let mut flow = Fluid::new(Time(0));
        let mut graph = Network::default();
        let mut trace = Diagnostics::default();
        graph.build(map);
        for t in &mut map.patches {
            t.pace = Default::default();
        }
        let bank = super::super::bank::BankParams::default();
        let soil = oxel_soil::SoilParams::default();
        let mut asked = Vec::new();
        for _ in 0..steps {
            flow.advance(
                map,
                &graph,
                Location::ZERO,
                1. / 60.,
                &mut trace,
                &bank,
                &soil,
                &mut asked,
            );
        }
        trace
    }

    #[test]
    fn only_a_nearby_ripple_needs_the_finer_grid() {
        for (distance, smooth) in [(0., false), (80., true)] {
            let mut map = Atlas::new(Site::new(Arc::new(|_: [f64; 2]| crate::Column {
                height: -2.,
                water_level: Some(0.),
                ..Default::default()
            })));
            let k = map.ensure([0, 0], 2);
            let t = &mut map.patches[k];
            t.far = super::super::faded(distance);
            t.rouse();
            t.data[5].env.water.depth += 0.01;
            let volume =
                |t: &Patch| t.area() * t.data.iter().map(|c| c.env.water.depth).sum::<f64>();
            let before = volume(t);
            let d = evolve(&mut map, 2);
            assert!(d.transferred_m3 > 0.);
            let t = &mut map.patches[k];
            assert_eq!(
                t.pace.smooth, smooth,
                "at {distance} m, bend {}",
                t.pace.bend
            );
            if smooth {
                t.adapt(3);
            }
            assert!((volume(t) - before).abs() < 1e-12);
        }
    }

    #[test]
    fn a_graded_dry_footprint_balances_across_an_occupied_patch() {
        for slope in [-0.025, 0.025] {
            let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
            for k in -1..=1 {
                let id = m.ensure([k, 0], 0);
                let t = &mut m.patches[id];
                t.wet = k != 0;
                t.contacted = k == 0;
                for (i, c) in t.data.iter_mut().enumerate() {
                    *c = Default::default();
                    let x = (16 * k + (i % 16) as i128) as f64 - 7.5;
                    c.layer.bed = 1. + slope * x;
                    c.sync();
                    let h = 2. - c.env.water.bed;
                    if k == 0 {
                        c.env.displacement = h + 0.08;
                        c.env.displacement_level_m = Some(2.);
                    } else {
                        c.env.water.depth = h;
                    }
                }
            }
            let d = evolve(&mut m, 1);
            assert!(
                d.pressure_impulse_ns
                    .into_iter()
                    .chain(d.pressure_couple_nms)
                    .all(|j| j.abs() < 1e-10),
                "unbalanced pressure on a stationary bottom step {:?} {:?}",
                d.pressure_impulse_ns,
                d.pressure_couple_nms
            );
        }
    }

    #[test]
    fn deep_parallel_gutter_respects_its_open_width() {
        for l in 1..=3 {
            let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
            let k = map.ensure([0, 0], 0);
            let t = &mut map.patches[k];
            t.wet = true;
            for (i, c) in t.data.iter_mut().enumerate() {
                *c = Default::default();
                let x = i % 16;
                c.layer.bed = if x == 7 || x == 8 { 0. } else { 15. };
                c.sync();
                c.env.water.depth = match x {
                    7 => 8.503,
                    8 => 8.497,
                    _ => 0.,
                };
            }
            t.adapt(l);
            let mut graph = Network::default();
            graph.build(&mut map);
            for _ in 0..180 {
                evolve(&mut map, 1);
                for c in &map.patches[k].data {
                    let h = c.env.water.depth * (1 << l) as f64;
                    assert!(
                        h == 0. || (h - 8.5).abs() < 0.004,
                        "amplified L{l} wave to {h}"
                    );
                }
            }
        }
    }

    #[test]
    fn coast_keeps_still_water_through_every_resolution() {
        let mut map = Atlas::new(Site::divide(Scenario::SandcastleCoast, 42));
        let spawn = map.site.spawn();
        map.activate(spawn, spawn);
        let mut levels = [0; 4];
        for t in &map.patches {
            for i in 0..256 {
                let c = t.fine(i);
                if c.env.water.depth > 0. {
                    assert!((c.env.head() - 0.38).abs() < 1e-13);
                    levels[t.level] += 1;
                }
            }
        }
        assert!(levels.iter().all(|n| *n > 0));
        // Isolate hydrodynamics from rain, erosion and infiltration.
        let trace = evolve(&mut map, 24);
        let mut peak = 0_f64;
        let mut stage = 0_f64;
        for t in &map.patches {
            for i in 0..256 {
                let c = t.fine(i);
                let w = c.env.water;
                if w.depth > 0. {
                    peak = peak.max(w.vx.hypot(w.vz));
                    stage = stage.max((c.env.head() - 0.38).abs());
                }
            }
        }
        assert!(
            peak < 1e-11 && stage < 1e-11 && trace.transferred_m3 < 1e-10,
            "coast at rest: {peak:e} m/s, {stage:e} m stage error, {:e} m³ gross flux",
            trace.transferred_m3
        );
    }

    #[test]
    fn narrow_dry_sill_separates_pools_after_restriction() {
        for (a, b) in [(0, 1), (1, 0), (2, 2), (1, 3), (3, 1)] {
            let mut map = Atlas::new(Site::divide(Scenario::DamBreak, 42));
            for (side, level) in [(0, a), (1, b)] {
                let id = map.ensure([side, 0], 0);
                let t = &mut map.patches[id];
                t.wet = true;
                for (i, c) in t.data.iter_mut().enumerate() {
                    *c = Default::default();
                    let x = (i % 16) as i128 + 16 * side;
                    let stage = if x < 16 { 0.45 } else { 0.19 };
                    c.layer.bed = if x == 15 || x == 16 { 0.78 } else { 0. };
                    c.sync();
                    c.env.water.depth = (stage - c.env.water.bed).max(0.);
                }
                t.adapt(level);
            }
            let d = evolve(&mut map, 24);
            assert!(
                d.transferred_m3 < 1e-11,
                "levels {a},{b}: lost barrier, gross flux {} m³",
                d.transferred_m3
            );
            // Lower one physical cell pair. Continue on exactly the same grid.
            for side in [0, 1] {
                let t = &mut map.patches[side];
                t.adapt(0);
                t.data[128 + (1 - side) * 15].layer.bed = 0.;
                t.data[128 + (1 - side) * 15].sync();
                t.adapt([a, b][side]);
            }
            let d = evolve(&mut map, 20);
            assert!(
                d.transferred_m3 > 1e-5 * CELL * CELL,
                "levels {a},{b}: blocked aperture"
            );
        }
    }

    #[test]
    fn follow_films_matches_edge_scan_across_seams_and_walls() {
        let check = |site: Site| {
            let mut map = Atlas::new(site);
            map.under_sky = true;
            for z in 0..2 {
                for x in 0..2 {
                    let k = map.ensure([x, z], 0);
                    let t = &mut map.patches[k];
                    t.wet = true;
                    t.draining = true;
                    for (i, c) in t.data.iter_mut().enumerate() {
                        *c = Default::default();
                        let (cx, cz) = (i % SIDE, i / SIDE);
                        let is_donor = (cx == 5 && cz == 5)
                            || (x == 0 && cx == SIDE - 1 && cz.is_multiple_of(3))
                            || (x == 1 && cx == 0 && cz % 4 == 1)
                            || (z == 0 && cz == SIDE - 1 && cx % 3 == 2)
                            || (z == 1 && cz == 0 && cx.is_multiple_of(5));
                        if is_donor {
                            t.film.mark(i);
                            c.env.water.depth = if (cx + cz).is_multiple_of(2) {
                                4e-3
                            } else {
                                2e-5
                            };
                        } else if (cx + 2 * cz).is_multiple_of(7) {
                            c.env.water.depth = 0.2;
                        } else if (cx + cz).is_multiple_of(5) {
                            c.env.water.depth = 5e-4;
                        }
                    }
                }
            }
            let mut network = Network::default();
            network.build(&mut map);
            let mut fluid = Fluid::new(Time(0));
            fluid.settle(&mut map, &network, &[]);
            fluid.enter(&map);
            fluid.give(&mut map, 1. / 60.);
            fluid
                .flow
                .advance(fluid.ladder.after(fluid.flow.now(), 1), &Pool);
            fluid.follow_films(&map, &network);

            let least = super::super::least_film(&map);
            let mut expected = vec![Film::default(); map.patches.len()];
            for s in &network.spans {
                let (a, b) = (&map.patches[s.a], &map.patches[s.b]);
                if !a.film.any() && !b.film.any() || a.level != 0 || b.level != 0 {
                    continue;
                }
                for e in &network.edges[s.edges.clone()] {
                    for ([from, i], [to, j]) in [([s.a, e.a], [s.b, e.b]), ([s.b, e.b], [s.a, e.a])]
                    {
                        let (donor, taker) = (&map.patches[from], &map.patches[to]);
                        if !donor.film.contains(i) {
                            continue;
                        }
                        let (above, h) =
                            (donor.data[i].env.water.depth, taker.data[j].env.water.depth);
                        let spot = fluid.blocks[to].spot;
                        let now = fluid
                            .flow
                            .get(spot.place, spot.cell(j, SIDE))
                            .map_or(h, |w| w.depth);
                        if now > h
                            && now > least
                            && (h <= above || super::super::below_wave_scale(h))
                        {
                            expected[to].mark(j);
                        }
                    }
                }
            }
            assert!(expected.iter().any(|f| f.any()), "film must advance");
            for (k, (got, want)) in fluid
                .blocks
                .iter()
                .map(|b| b.incoming)
                .zip(expected)
                .enumerate()
            {
                assert!(got == want, "patch {k}: incoming film mismatch");
            }
        };
        let open = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
        check(open);
        let walled = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default())).within(
            [
                Location::at_cell(2, 2),
                Location::at_cell(2 * SIDE as i128 - 2, 2 * SIDE as i128 - 2),
            ],
            false,
        );
        check(walled);
    }

    #[test]
    fn trace_rolling_waits_for_a_tenth_millimetre_before_asking_the_bank() {
        let bank = super::super::bank::BankParams::default();
        let soil_params = oxel_soil::SoilParams::default();
        let setup = |slope: f64, firm: bool| {
            let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
            let k = map.ensure([0, 0], 0);
            for c in &mut map.patches[k].data {
                *c = Default::default();
                c.env.water.depth = 0.1;
            }
            let i = SIDE + 1;
            let soil = if firm {
                [0., 0.05, 0.15, 0.15]
            } else {
                [0., 0.05, 0., 0.]
            };
            let donor = &mut map.patches[k].data[i];
            donor.layer.bed = slope * CELL - soil.iter().sum::<f64>();
            donor.layer.soil = soil;
            if firm {
                donor.layer.moisture = 0.3;
                donor.sync();
                donor.env.pore_water = donor.env.pore_capacity() * 0.5;
            } else {
                donor.sync();
            }
            donor.env.water.vx = if firm { 0.210 } else { 0.203 };
            let mut network = Network::default();
            network.build(&mut map);
            let mut flow = Fluid::new(Time(0));
            flow.blocks.resize_with(map.patches.len(), Block::default);
            flow.blocks[k].runs = true;
            flow.blocks[k].rolls = true;
            (map, k, i, network, flow)
        };

        // Cohesive bank on a stable 0.25 slope accumulates scour across steps
        // and queues Bank::judge at the same elapsed time across tick rates
        // without waking soil_active or replanning.
        let ask_time = |hz: f64| {
            let (mut map, k, i, network, mut flow) = setup(0.25, true);
            let dt = 1. / hz;
            let mut asked = Vec::new();
            map.replan = false;
            flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
            assert!(
                map.patches[k].data[i + 1].env.soil[1] > 0.,
                "sand must roll at {hz} Hz"
            );
            assert!(
                asked.is_empty() && !map.patches[k].soil_active && !map.replan,
                "trace scour {:.2e} m asked bank early at {hz} Hz",
                map.patches[k].slid[i]
            );
            let mut elapsed = dt;
            while asked.is_empty() && elapsed < 2. {
                flow.blocks[k].sand.clear();
                flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
                elapsed += dt;
            }
            assert!(
                !asked.is_empty() && !map.patches[k].soil_active && !map.replan,
                "standing cohesive bank should queue bank.asked without replan at {hz} Hz"
            );
            assert_eq!(map.patches[k].slid[i], 0.);
            elapsed
        };
        let times = [30., 60., 144.].map(ask_time);
        for t in times {
            assert!(
                (t - times[2]).abs() <= 1. / 30. + 1e-9,
                "ask times diverged across tick rates: {times:?}"
            );
        }

        // Standing cohesive bank with settled broken rubble on a gentle slope
        // still routes through Bank::judge rather than waking soil_active.
        let (mut map, k, i, network, mut flow) = setup(0.25, true);
        let top = map.patches[k].data[i].layer.height();
        map.patches[k].rubble.breaks(i, top, 0.02);
        let mut dyn_ = super::super::Dynamics::default();
        let mut diag = Diagnostics::default();
        let dt = 1. / 60.;
        let mut asked = Vec::new();
        while asked.is_empty() {
            flow.blocks[k].sand.clear();
            flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
        }
        assert!(
            !map.patches[k].soil_active,
            "settled rubble on a gentle slope must not wake soil directly"
        );
        map.patches[k].adapt(1);
        dyn_.network.build(&mut map);
        dyn_.bank.asked.append(&mut asked);
        map.replan = false;
        dyn_.slide_soil(&mut map, dt, &mut diag);
        dyn_.bank.crumble(&mut map, &dyn_.network);
        assert!(
            !map.patches[k].soil_active && !map.replan && diag.soil_steps == 0,
            "standing cohesive bank should skip soil_flow and replan"
        );

        // Broken firm column scoured along a gentle x-face still reaches
        // Bank::crumble when a perpendicular z-face is too steep.
        let (mut map, k, i, network, mut flow) = setup(0.25, true);
        let z_drop = 0.20;
        map.patches[k].data[i + SIDE].layer.bed = -z_drop;
        map.patches[k].data[i + SIDE].sync();
        let top = map.patches[k].data[i].layer.height();
        map.patches[k].rubble.breaks(i, top, 0.20);
        let mut dyn_ = super::super::Dynamics::default();
        dyn_.network.build(&mut map);
        let mut diag = Diagnostics::default();
        let mut asked = Vec::new();
        while asked.is_empty() {
            flow.blocks[k].sand.clear();
            flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
        }
        dyn_.bank.asked.append(&mut asked);
        map.replan = false;
        dyn_.slide_soil(&mut map, dt, &mut diag);
        dyn_.bank.crumble(&mut map, &dyn_.network);
        assert!(
            map.patches[k].soil_active && map.patches[k].rubble.runs(i) > 0. && map.replan,
            "broken firm column with steep perpendicular face must crumble via bank.asked"
        );

        // Accumulated scour in Patch::slid survives Patch::adapt while !soil_active.
        let (mut map, k, i2, network, mut flow) = setup(0.25, true);
        assert_eq!(i, i2);
        flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
        let before = map.patches[k].slid[i];
        assert!(before > 0. && before < 1e-4);
        map.patches[k].adapt(1);
        map.patches[k].adapt(0);
        assert_eq!(map.patches[k].slid[i], before);

        // Loose sand below repose does not wake soil_active or bank.asked;
        // loose sand above repose disturbs directly and slides on a bank lip.
        let (mut map, k, _, network, mut flow) = setup(0.25, false);
        for _ in 0..20 {
            flow.blocks[k].sand.clear();
            flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
        }
        assert!(
            asked.is_empty() && !map.patches[k].soil_active,
            "loose sand below repose must not wake soil or bank"
        );

        let (mut map, k, i, network, mut flow) = setup(0.90, false);
        let donor = &mut map.patches[k].data[i];
        donor.layer.bed = 0.;
        donor.layer.soil = [0., 0.90 * CELL, 0., 0.];
        donor.sync();
        donor.env.water.vx = 0.25;
        let mut dyn_ = super::super::Dynamics::default();
        dyn_.network.build(&mut map);
        let mut diag = Diagnostics::default();
        map.replan = false;
        flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
        assert!(
            map.patches[k].soil_active && map.replan,
            "scoured loose sand lip above repose must disturb directly"
        );
        dyn_.slide_soil(&mut map, dt, &mut diag);
        assert!(
            diag.moved_soil_m3 > 0.,
            "unstable scoured loose sand lip must slide"
        );

        // Far from every player and vehicle the check scale grows with `far`.
        let (mut map, k, i, network, mut flow) = setup(0.25, true);
        map.patches[k].far = 10.;
        while map.patches[k].slid[i] <= 2e-4 {
            flow.blocks[k].sand.clear();
            flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
        }
        assert!(
            asked.is_empty(),
            "distant bank asked at {:.2e} m before 1 mm",
            map.patches[k].slid[i]
        );
        let mut steps = 0;
        while asked.is_empty() && steps < 400 {
            flow.blocks[k].sand.clear();
            flow.roll(&mut map, &network, dt, &bank, &soil_params, &mut asked);
            steps += 1;
        }
        assert!(
            !asked.is_empty(),
            "distant bank must still ask once 1 mm scours"
        );
    }

    #[test]
    fn a_dry_tile_with_no_wet_neighbours_sleeps_after_slides_rest() {
        let mut map = Atlas::new(Site::new(Arc::new(|_: [f64; 2]| crate::Column::default())));
        let a = map.ensure([0, 0], 0);
        let b = map.ensure([1, 0], 0);
        map.patches[a].awake = 2.;
        map.replan = false;
        let mut network = Network::default();
        network.build(&mut map);
        let mut fluid = Fluid::new(Time(0));
        fluid.settle(&mut map, &network, &[]);
        assert!(
            map.patches[a].awake == 0. && !map.patches[a].runs && map.replan,
            "dry idle tile with dry neighbours must sleep"
        );

        // A pending Bank::judge check must keep the tile resident until judged.
        map.patches[a].awake = 1.;
        map.replan = false;
        fluid.settle(&mut map, &network, &[([0, 0], 0)]);
        assert_eq!(map.patches[a].awake, 1.);

        // A dry tile carrying a rim wake halo stays awake until the wake ends.
        map.patches[a].awake = 1.;
        map.patches[a].wake = Some(0.);
        fluid.settle(&mut map, &network, &[]);
        assert_eq!(map.patches[a].awake, 1.);
        map.patches[a].wake = None;

        // Next to wet ground the dry tile must stay awake so water can reach it.
        map.patches[b].wet = true;
        map.patches[b].data[0].env.water.depth = 0.2;
        map.patches[a].awake = 2.;
        map.replan = false;
        fluid.settle(&mut map, &network, &[]);
        assert!(
            map.patches[a].awake == 2. && fluid.blocks[a].runs,
            "dry tile beside wet ground must remain awake for water"
        );
    }

    #[test]
    fn gentle_ripples_over_mild_sandy_beds_skip_rolling_edges_bit_identically() {
        let dt = 1. / 60.;
        let bank = super::super::bank::BankParams::default();
        let soil = oxel_soil::SoilParams::default();
        let build_lake = |steep_cell: Option<(usize, f64)>, vx: f64, depth: f64| {
            let mut map = Atlas::new(Site::new(Arc::new(|[x, _]: [f64; 2]| crate::Column {
                height: 0.10 * x,
                soil: [0., 0.25, 0., 0.],
                water_level: Some(2.0),
                ..Default::default()
            })));
            let a = map.ensure([0, 0], 0);
            let b = map.ensure([1, 0], 0);
            for k in [a, b] {
                let t = &mut map.patches[k];
                t.wet = true;
                for c in &mut t.data {
                    c.env.water.depth = depth;
                    c.env.water.vx = vx;
                }
            }
            if let Some((i, add_sand)) = steep_cell {
                let c = &mut map.patches[a].data[i];
                c.layer.soil[1] += add_sand;
                c.sync();
            }
            let mut network = Network::default();
            network.build(&mut map);
            let mut fluid = Fluid::new(Time(0));
            fluid.blocks.resize_with(map.patches.len(), Block::default);
            for b in &mut fluid.blocks {
                b.runs = true;
            }
            (map, network, fluid)
        };

        // The first pass measures each grade. The next reuses every one.
        let (mut map, network, mut fluid) = build_lake(None, 0.05, 0.5);
        let edges = network.spans.iter().map(|s| s.edges.len()).sum::<usize>();
        assert_eq!(edges, 2 * 2 * SIDE * (SIDE - 1) + SIDE);
        for _ in 0..2 {
            fluid.take(&mut map, dt);
            assert!(fluid.blocks.iter().all(|b| b.rolls && b.only_steep));
            let mut asked = Vec::new();
            fluid.roll(&mut map, &network, dt, &bank, &soil, &mut asked);
            assert_eq!(
                fluid.transfers.iter().map(|s| s.grades).sum::<usize>(),
                edges
            );
            assert!(fluid.transfers.iter().all(|s| s.checked == 0));
            assert!(asked.is_empty());
        }

        // Raising a steep bank via `touch_silt` (below SHOWS) invalidates the cached
        // mild grade and rolls sand bit-identically to an unskipped full scan.
        let cell = 4 * SIDE + 4;
        let step_raise = 0.70 * CELL;
        let (mut fast_map, fast_net, mut fast_fluid) = build_lake(None, 0.02, 0.5);
        fast_fluid.take(&mut fast_map, dt);
        fast_fluid.roll(&mut fast_map, &fast_net, dt, &bank, &soil, &mut Vec::new());
        assert!(fast_fluid.transfers.iter().all(|s| s.checked == 0));
        {
            let p = &mut fast_map.patches[0];
            p.data[cell].layer.soil[1] += step_raise;
            p.data[cell].sync();
            let mut mask = CellMask::default();
            mask.mark(cell);
            p.touch_silt(1, mask, 1e-6);
        }
        let (mut ref_map, ref_net, mut ref_fluid) = build_lake(Some((cell, step_raise)), 0.02, 0.5);
        for b in &mut ref_fluid.blocks {
            b.rolls = true;
            b.only_steep = false;
        }
        let (mut fast_asked, mut ref_asked) = (Vec::new(), Vec::new());
        fast_fluid.take(&mut fast_map, dt);
        assert!(fast_fluid.blocks[0].only_steep);
        fast_fluid.roll(&mut fast_map, &fast_net, dt, &bank, &soil, &mut fast_asked);
        ref_fluid.roll(&mut ref_map, &ref_net, dt, &bank, &soil, &mut ref_asked);
        assert!(fast_map.patches[0].data[cell].env.soil[1] < 0.25 + step_raise);
        assert_eq!(fast_asked, ref_asked);
        for (a, b) in fast_map.patches.iter().zip(&ref_map.patches) {
            assert_eq!(a.soil_active, b.soil_active);
            assert_eq!(a.slid, b.slid);
            for (ca, cb) in a.data.iter().zip(&b.data) {
                assert_eq!(ca.env.soil, cb.env.soil);
                assert_eq!(ca.env.water.bed.to_bits(), cb.env.water.bed.to_bits());
                assert_eq!(ca.env.water.depth.to_bits(), cb.env.water.depth.to_bits());
            }
        }

        // A whole-patch edit also invalidates the cached grades.
        let (mut touch_map, touch_net, mut touch_fluid) = build_lake(None, 0.02, 0.5);
        touch_fluid.take(&mut touch_map, dt);
        touch_fluid.roll(
            &mut touch_map,
            &touch_net,
            dt,
            &bank,
            &soil,
            &mut Vec::new(),
        );
        assert!(touch_fluid.transfers.iter().all(|s| s.checked == 0));
        {
            let p = &mut touch_map.patches[0];
            p.data[cell].layer.soil[1] += step_raise;
            p.data[cell].sync();
            p.touch(2);
        }
        touch_fluid.take(&mut touch_map, dt);
        touch_fluid.roll(
            &mut touch_map,
            &touch_net,
            dt,
            &bank,
            &soil,
            &mut Vec::new(),
        );
        assert_eq!(
            touch_map.patches[0].data[cell].env.soil[1].to_bits(),
            ref_map.patches[0].data[cell].env.soil[1].to_bits()
        );

        // Shallow water (< 100 grain diameters) is never marked `only_steep` and
        // matches the unskipped scan bit for bit.
        let (mut s_fast, s_net, mut sf) = build_lake(None, -0.14, 0.003);
        let (mut s_ref, sr_net, mut sr) = build_lake(None, -0.14, 0.003);
        sf.take(&mut s_fast, dt);
        assert!(sf.blocks[0].rolls && !sf.blocks[0].only_steep);
        for b in &mut sr.blocks {
            b.rolls = true;
            b.only_steep = false;
        }
        sf.roll(&mut s_fast, &s_net, dt, &bank, &soil, &mut Vec::new());
        sr.roll(&mut s_ref, &sr_net, dt, &bank, &soil, &mut Vec::new());
        assert!(s_fast.patches[0].data[0].env.soil[1] > 0.25);
        for (a, b) in s_fast.patches.iter().zip(&s_ref.patches) {
            for (ca, cb) in a.data.iter().zip(&b.data) {
                assert_eq!(ca.env.soil, cb.env.soil);
                assert_eq!(ca.env.water.bed.to_bits(), cb.env.water.bed.to_bits());
            }
        }
    }

    #[test]
    fn incoming_sand_can_roll_on_in_the_same_step() {
        // A steep lip shortens the bed step. The second tile has moving
        // water over bare rock and sand only under an unrelated snow bank.
        let run = |dt: f64, full_scan: bool| {
            let mut map = Atlas::new(Site::new(Arc::new(|_: [f64; 2]| crate::Column::default())));
            let a = map.ensure([0, 0], 0);
            let b = map.ensure([1, 0], 0);
            let i = 4 * SIDE;
            let donor = &mut map.patches[a].data[i + SIDE - 1];
            donor.layer.soil[1] = 0.06;
            donor.env.water.depth = 0.5;
            donor.env.water.vx = 3.;
            donor.sync();
            let receiver = &mut map.patches[b].data[i];
            receiver.env.water.depth = 0.5;
            receiver.env.water.vx = 2.;
            let bank = &mut map.patches[b].data[0];
            bank.layer.soil[1] = 0.05;
            bank.env.snow_depth = 0.05;
            bank.env.water.depth = 0.5;
            bank.env.water.vx = 1.;
            bank.sync();
            let mut network = Network::default();
            network.build(&mut map);
            let mut fluid = Fluid::new(Time(0));
            fluid.blocks.resize_with(2, Block::default);
            for block in &mut fluid.blocks {
                block.runs = true;
                block.rolls = true;
            }
            if !full_scan {
                fluid.take(&mut map, dt);
            }
            fluid.roll(
                &mut map,
                &network,
                dt,
                &super::super::bank::BankParams::default(),
                &oxel_soil::SoilParams::default(),
                &mut Vec::new(),
            );
            let stock = [
                map.patches[a].data[i + SIDE - 1].env.soil[1],
                map.patches[b].data[i].env.soil[1],
                map.patches[b].data[i + 1].env.soil[1],
            ];
            assert!((stock.iter().sum::<f64>() - 0.06).abs() < 1e-14);
            stock.map(f64::to_bits)
        };
        for hz in [30., 60., 144.] {
            let expected = run(1. / hz, true);
            assert!(f64::from_bits(expected[2]) > 0.);
            assert_eq!(run(1. / hz, false), expected);
        }
    }

    #[test]
    fn parallel_pressure_sort_and_cached_retain_match_reference() {
        let mut raw = Vec::with_capacity(4800);
        for step in 0..8_u32 {
            for k in 0..600_i128 {
                let x = (k * 17 + i128::from(step) * 3) % 41 - 20;
                let z = (k * 31 + i128::from(step) * 7) % 37 - 18;
                raw.push(Press {
                    level: (k % 3) as u8,
                    cell: [x, z],
                    axis: (k as usize) & 1,
                    push: [
                        f64::from(step) * 0.25 - (k % 11) as f64,
                        (k % 7) as f64 * 0.1 - f64::from(step) * 0.05,
                    ],
                    bodies: [0.1 + (k % 5) as f64 * 0.02, (k % 3) as f64 * 0.05],
                });
            }
        }
        let mut seq = raw.clone();
        // The original sequential order. Each entry here has a distinct key
        // or impulse. In play equal impulses can have different body heights.
        seq.sort_unstable_by(|a, b| {
            (a.level, a.cell, a.axis)
                .cmp(&(b.level, b.cell, b.axis))
                .then_with(|| a.push[0].total_cmp(&b.push[0]))
                .then_with(|| a.push[1].total_cmp(&b.push[1]))
        });
        let mut par = raw;
        workers::inside(|| workers::sort(&mut par, compare_press));
        assert_eq!(par.len(), seq.len());
        for (a, b) in par.iter().zip(&seq) {
            assert_eq!(a.level, b.level);
            assert_eq!(a.cell, b.cell);
            assert_eq!(a.axis, b.axis);
            assert_eq!(a.push[0].to_bits(), b.push[0].to_bits());
            assert_eq!(a.push[1].to_bits(), b.push[1].to_bits());
            assert_eq!(a.bodies[0].to_bits(), b.bodies[0].to_bits());
            assert_eq!(a.bodies[1].to_bits(), b.bodies[1].to_bits());
        }

        // Cached tile-pair retention in `Fluid::push` matches per-entry lookup across
        // repeated substeps, contacted/sleeping pairs and missing neighbours.
        let mut map = Atlas::new(Site::new(Arc::new(|_: [f64; 2]| crate::Column::default())));
        let a = map.ensure([0, 0], 0);
        let b = map.ensure([1, 0], 0);
        let c = map.ensure([2, 0], 0);
        map.patches[a].contacted = true;
        map.patches[c].contacted = true;
        let mut fluid = Fluid::new(Time(0));
        fluid.blocks.resize_with(map.patches.len(), Block::default);
        fluid.blocks[a].runs = true;
        fluid.blocks[b].runs = false;
        fluid.blocks[c].runs = true;
        let make = |cell: [i128; 2], axis: usize, v: f64| Press {
            level: 0,
            cell,
            axis,
            push: [v, 0.],
            bodies: [0.2, 0.],
        };
        let entries = vec![
            // Running here on both sides.
            make([4, 2], 0, 1.),
            make([4, 2], 0, 2.),
            // Keep both substeps along the sleeping tile.
            make([SIDE as i128, 2], 0, 3.),
            make([SIDE as i128, 2], 0, 4.),
            make([2 * SIDE as i128, 2], 0, 5.),
            // A missing neighbour and a face with neither side contacted.
            make([3 * SIDE as i128, 2], 0, 6.),
            make([SIDE as i128 + 3, 2], 0, 7.),
        ];
        fluid.pushes = entries;
        assert!(!fluid.push(&map, 1. / 60.));
        // a, b, c, missing, b. Repeated seams reuse the pair.
        assert_eq!(fluid.press_lookups, 5);
        let kept: Vec<_> = fluid.pushes.iter().map(|p| (p.cell, p.push[0])).collect();
        assert_eq!(
            kept,
            vec![
                ([SIDE as i128, 2], 3.),
                ([SIDE as i128, 2], 4.),
                ([2 * SIDE as i128, 2], 5.),
            ]
        );
        for tile in &mut map.patches {
            tile.calm = Patch::AWAKE;
            tile.awake = 0.;
        }
        let mut network = Network::default();
        network.build(&mut map);
        fluid.advance(
            &mut map,
            &network,
            Location::ZERO,
            1. / 60.,
            &mut Diagnostics::default(),
            &super::super::bank::BankParams::default(),
            &oxel_soil::SoilParams::default(),
            &mut Vec::new(),
        );
        assert_eq!(fluid.pushes.len(), 3);
        assert_eq!(fluid.press_sorts, 0);
    }
}
