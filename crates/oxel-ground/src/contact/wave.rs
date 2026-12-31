//! Bounded per-vehicle worker worlds for concurrent guest stepping.
//!
//! Each disjoint guest vehicle runs all of its substeps on a bounded local
//! [`Coupling`] holding only the active level-0 tiles in its read box. Cell
//! buffers are shared copy-on-write, so read-only halo tiles copy no cell data.
//! Any access outside the slice or write to a read-only tile marks rollback and
//! falls back cleanly to serial execution without touching the live world.
use super::{Contact, Coupling};
use crate::{
    Location,
    atlas::{Atlas, Key, distance, tile},
    pressure::{Afloat, Floats, Holder},
};
use oxel_systems::{Froth, ground::Immersion};
use oxel_vehicle::{Controls, Rolling, Vehicle};

/// Diagnostics update deferred by a worker and replayed in exact vehicle order.
pub(crate) enum TraceOp {
    ResetDisplaced,
    Book {
        impulse: [f64; 3],
        displaced_m3: f64,
        drag_ns: f64,
        entry_ns: f64,
        tread_ns: f64,
    },
    Contact {
        impulse: [f64; 3],
        normal: [f64; 3],
        normal_proj: f64,
        work: f64,
        is_wheel: bool,
        has_target: bool,
        tangent_mag: f64,
        is_wet: bool,
    },
    Mobile([f64; 2]),
    Dug(f64),
    Cargo([f64; 3]),
}

/// Underwater murk update deferred by a worker and replayed in exact vehicle order.
pub(crate) enum MurkOp {
    Turned {
        wheel: usize,
        origin: Location,
        immersion: Box<Immersion>,
        air: f64,
    },
    Rolled {
        wheel: usize,
        air: f64,
    },
    Cut {
        wheel: usize,
        floats: [f64; 4],
    },
    Breathe {
        origin: Location,
        at: [f64; 3],
        velocity: [f64; 3],
        air_m3: f64,
        largest_m: f64,
    },
}

/// Foam injection deferred by a worker.
pub(crate) struct FrothOp {
    from: Location,
    to: Location,
    radius: f64,
    froth: Froth,
}

/// Tyre imprint note deferred by a worker and replayed in exact vehicle order.
pub(crate) struct ImprintOp {
    contact: Contact,
    wheel: Rolling,
    centre: Location,
    elapsed: f64,
    has_tread: bool,
}

/// Deferred non-ground side effects recorded while a vehicle runs on a worker.
pub(crate) struct WaveLog {
    pub(crate) guest_key: Key,
    /// `11 x 11` bitmask centered on `guest_key` of active level-0 tiles in `bed.map`.
    active_level0: u128,
    /// `11 x 11` bitmask centered on `guest_key` of active wet tiles in `bed.map`.
    active_wet: u128,
    pub(crate) allow_nested: bool,
    traces: Vec<TraceOp>,
    murk: Vec<MurkOp>,
    froths: Vec<FrothOp>,
    imprints: Vec<ImprintOp>,
}

impl WaveLog {
    pub(crate) fn new(
        guest_key: Key,
        active_level0: u128,
        active_wet: u128,
        allow_nested: bool,
    ) -> Self {
        Self {
            guest_key,
            active_level0,
            active_wet,
            allow_nested,
            traces: Vec::new(),
            murk: Vec::new(),
            froths: Vec::new(),
            imprints: Vec::new(),
        }
    }

    #[inline]
    fn bit(guest_key: Key, k: Key) -> Option<u32> {
        let dx = k[0] - guest_key[0] + 5;
        let dz = k[1] - guest_key[1] + 5;
        if (0..11).contains(&dx) && (0..11).contains(&dz) {
            Some((dz * 11 + dx) as u32)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn is_active_level0(&self, k: Key) -> bool {
        Self::bit(self.guest_key, k).is_some_and(|b| (self.active_level0 & (1_u128 << b)) != 0)
    }

    /// Exact `wet_around(key)` within `±2` tiles of `guest_key`, or `None` if out of range.
    pub(crate) fn wet_near(&self, key: Key, patches: &[crate::atlas::Patch]) -> Option<bool> {
        if distance(key, self.guest_key) > 2 {
            return None;
        }
        if self.active_wet != 0 {
            for dz in -3..=3 {
                for dx in -3..=3 {
                    let k = [key[0] + dx, key[1] + dz];
                    if let Some(b) = Self::bit(self.guest_key, k)
                        && (self.active_wet & (1_u128 << b)) != 0
                    {
                        return Some(true);
                    }
                }
            }
        }
        Some(
            patches
                .iter()
                .any(|t| t.active && t.wet && distance(t.key, key) <= 3),
        )
    }

    #[inline]
    pub(crate) fn called_begin_pass(&self) -> bool {
        self.traces
            .iter()
            .any(|op| matches!(op, TraceOp::ResetDisplaced))
    }

    pub(crate) fn record_reset_displaced(&mut self) {
        self.traces.push(TraceOp::ResetDisplaced);
    }

    pub(crate) fn record_book(
        &mut self,
        origin: Location,
        r: &Immersion,
        f: &oxel_hydro::Reaction,
        air: Option<f64>,
    ) {
        if let Some(wheel) = r.wheel {
            if let Some(air) = air {
                self.murk.push(MurkOp::Turned {
                    wheel,
                    origin,
                    immersion: Box::new(*r),
                    air,
                });
            }
            if f.rolled_m3 > 0. {
                self.murk.push(MurkOp::Rolled {
                    wheel,
                    air: f.rolled_m3,
                });
            }
        }
        self.traces.push(TraceOp::Book {
            impulse: f.impulse,
            displaced_m3: f.displaced_m3,
            drag_ns: f.drag_ns,
            entry_ns: f.entry_ns,
            tread_ns: f.tread_ns,
        });
    }

    pub(crate) fn record_contact(
        &mut self,
        c: &Contact,
        normal_proj: f64,
        tangent_mag: f64,
        is_wet: bool,
    ) {
        let is_wheel = c.wheel.is_some();
        self.traces.push(TraceOp::Contact {
            impulse: c.impulse,
            normal: c.normal,
            normal_proj,
            work: c.work,
            is_wheel,
            has_target: is_wheel && c.target_sinkage.is_some(),
            tangent_mag,
            is_wet,
        });
    }

    pub(crate) fn record_mobile(&mut self, impulse: [f64; 2]) {
        self.traces.push(TraceOp::Mobile(impulse));
    }

    pub(crate) fn record_dug(&mut self, volume: f64) {
        self.traces.push(TraceOp::Dug(volume));
    }

    pub(crate) fn record_cargo(&mut self, impulse: [f64; 3]) {
        self.traces.push(TraceOp::Cargo(impulse));
    }

    pub(crate) fn record_murk_cut(&mut self, wheel: usize, floats: [f64; 4]) {
        self.murk.push(MurkOp::Cut { wheel, floats });
    }

    pub(crate) fn record_breathe(
        &mut self,
        origin: Location,
        at: [f64; 3],
        velocity: [f64; 3],
        air_m3: f64,
        largest_m: f64,
    ) {
        self.murk.push(MurkOp::Breathe {
            origin,
            at,
            velocity,
            air_m3,
            largest_m,
        });
    }

    pub(crate) fn record_froth(&mut self, from: Location, to: Location, radius: f64, froth: Froth) {
        self.froths.push(FrothOp {
            from,
            to,
            radius,
            froth,
        });
    }

    pub(crate) fn record_imprint(
        &mut self,
        contact: Contact,
        wheel: Rolling,
        centre: Location,
        elapsed: f64,
        has_tread: bool,
    ) {
        self.imprints.push(ImprintOp {
            contact,
            wheel,
            centre,
            elapsed,
            has_tread,
        });
    }

    fn replay(self, bed: &mut Coupling, vehicle: &Vehicle) {
        for op in self.traces {
            match op {
                TraceOp::ResetDisplaced => {
                    bed.trace.displaced_m3 = 0.;
                }
                TraceOp::Book {
                    impulse,
                    displaced_m3,
                    drag_ns,
                    entry_ns,
                    tread_ns,
                } => {
                    let d = &mut bed.trace;
                    for (j, v) in d.immersion_impulse_ns.iter_mut().zip(impulse) {
                        *j += v;
                    }
                    if displaced_m3 > 0. {
                        d.immersed_contacts += 1;
                    }
                    d.displaced_m3 += displaced_m3;
                    d.drag_ns += drag_ns;
                    d.entry_ns += entry_ns;
                    d.water_drag_ns += drag_ns + tread_ns;
                    d.wet_ns += drag_ns + entry_ns;
                }
                TraceOp::Contact {
                    impulse,
                    normal,
                    normal_proj,
                    work,
                    is_wheel,
                    has_target,
                    tangent_mag,
                    is_wet,
                } => {
                    for k in 0..3 {
                        bed.trace.ground_impulse_ns[k] += impulse[k];
                        bed.trace.ground_normal_ns[k] += normal_proj * normal[k];
                    }
                    for j in 0..2 {
                        bed.trace.substrate_ns[j] += impulse[2 * j];
                    }
                    if is_wheel {
                        bed.trace.tyre_work_j += work;
                        bed.trace.dry_contacts += 1;
                        if has_target {
                            bed.trace.dry_ns += tangent_mag;
                            if is_wet {
                                bed.trace.wet_contacts += 1;
                            }
                        }
                    }
                }
                TraceOp::Mobile(impulse) => {
                    for j in 0..2 {
                        bed.trace.substrate_ns[j] -= impulse[j];
                        bed.trace.mobile_ns[j] += impulse[j];
                    }
                }
                TraceOp::Dug(volume) => {
                    bed.trace.dug_m3 += volume;
                }
                TraceOp::Cargo(impulse) => {
                    for (j, v) in bed.trace.cargo_impulse_ns.iter_mut().zip(impulse) {
                        *j += v;
                    }
                }
            }
        }
        for op in self.murk {
            match op {
                MurkOp::Turned {
                    wheel,
                    origin,
                    immersion,
                    air,
                } => bed.murk.turned(wheel, origin, &immersion, air),
                MurkOp::Rolled { wheel, air } => bed.murk.rolled(wheel, air),
                MurkOp::Cut { wheel, floats } => bed.murk.add_cut(wheel, floats),
                MurkOp::Breathe {
                    origin,
                    at,
                    velocity,
                    air_m3,
                    largest_m,
                } => bed.murk.breathe(origin, at, velocity, air_m3, largest_m),
            }
        }
        for op in self.froths {
            bed.foam.add(op.from, op.to, op.radius, op.froth);
        }
        for op in self.imprints {
            let tread = op.has_tread.then(|| {
                let idx = op
                    .contact
                    .wheel
                    .and_then(|w| w.checked_sub(vehicle.first))
                    .unwrap_or(0);
                vehicle.tread(idx)
            });
            bed.map
                .imprints
                .note(op.contact, op.wheel, op.centre, op.elapsed, tread);
        }
    }
}

/// Slice specification for one guest vehicle in a parallel wave.
pub(crate) struct WorkerSlice {
    pub(crate) origin: Location,
    pub(crate) guest_key: Key,
    pub(crate) gravity: f64,
    pub(crate) allow_nested: bool,
    /// Holder list matching exact serial state for this vehicle.
    pub(crate) holders: Vec<Holder>,
    /// `(bed_patch_index, writable)` for every tile included in the worker slice.
    pub(crate) tiles: Vec<(usize, bool)>,
}

/// Completed local worker output ready for atomic validation and commit.
pub(crate) struct VehicleAnswer {
    pub(crate) vehicle: Vehicle,
    worker: Coupling,
    tiles: Vec<(usize, bool)>,
    orig_contacted: Vec<bool>,
    leaf_map: Vec<(usize, bool)>,
    orig_leaf_count: usize,
    first: usize,
    wheel_count: usize,
}

/// Ordered side-effect replay buffered until all earlier vehicles have flushed.
pub(crate) struct PendingReplay {
    first: usize,
    called_begin_pass: bool,
    final_hull: usize,
    final_recent: Vec<usize>,
    debris: crate::debris::Debris,
    log: WaveLog,
}

impl PendingReplay {
    #[inline]
    pub(crate) fn called_begin_pass(&self) -> bool {
        self.called_begin_pass
    }

    #[inline]
    pub(crate) fn recent_tiles(&self) -> &[usize] {
        &self.final_recent
    }

    pub(crate) fn apply(self, bed: &mut Coupling, vehicle: &Vehicle) {
        if self.called_begin_pass {
            bed.hull = self.final_hull;
        } else {
            bed.hull += self.final_hull;
        }
        if self.called_begin_pass && bed.unheld == Some(false) {
            bed.fleet.release(&mut bed.map);
        }
        for bed_i in self.final_recent {
            let patch = &mut bed.map.patches[bed_i];
            patch.contacted = true;
            let key = patch.key;
            if let Some(unheld) = &mut bed.unheld {
                *unheld = false;
            }
            bed.fleet.contact(key, bed_i);
        }
        bed.debris
            .commit_worker(self.first, self.debris, &mut bed.trace);
        self.log.replay(bed, vehicle);
    }
}

/// Build a bounded local [`Coupling`], step a clone of `vehicle` on it, and
/// return the completed result (or `None` if it touched outside its slice).
pub(crate) fn step_on_worker(
    bed: &Coupling,
    slice: &WorkerSlice,
    vehicle: &Vehicle,
    controls: Controls,
    dt: f64,
) -> Option<VehicleAnswer> {
    if slice.tiles.is_empty() {
        return None;
    }
    let first = vehicle.first;
    let wheel_count = vehicle.wheels.len();

    let mut map = Atlas::new(bed.map.site.clone());
    map.serial = bed.map.serial;
    map.now = bed.map.now;
    map.driver = bed.map.driver;
    map.water = bed.map.water;
    map.split = bed.map.split;
    map.soil = bed.map.soil;
    map.replan = false;
    map.weave = 0;

    let mut orig_contacted = Vec::with_capacity(slice.tiles.len());
    map.patches.reserve(slice.tiles.len());
    for (local_i, &(bed_i, _writable)) in slice.tiles.iter().enumerate() {
        let patch = bed.map.patches[bed_i].clone();
        orig_contacted.push(patch.contacted);
        map.ids.insert(patch.key, local_i);
        map.patches.push(patch);
    }

    // Copy pre-existing leaves and retired reliefs belonging to slice tiles.
    let split = bed.map.split;
    let across = 1_i128 << split.0;
    let mut leaf_map = Vec::new();
    if !bed.map.leaves.is_empty() || !bed.map.reliefs.is_empty() {
        for &(bed_i, writable) in &slice.tiles {
            let host_key = bed.map.patches[bed_i].key;
            for dz in 0..across {
                for dx in 0..across {
                    let leaf_key = [(host_key[0] << split.0) + dx, (host_key[1] << split.0) + dz];
                    if let Some(&bed_leaf) = bed.map.leaf_ids.get(&leaf_key) {
                        let local_leaf = map.leaves.len();
                        map.leaf_ids.insert(leaf_key, local_leaf);
                        map.leaves.push(bed.map.leaves[bed_leaf].clone());
                        leaf_map.push((bed_leaf, writable));
                    }
                    if let Some(relief) = bed.map.reliefs.get(&leaf_key) {
                        map.reliefs.insert(leaf_key, relief.clone());
                    }
                }
            }
        }
    }
    let orig_leaf_count = map.leaves.len();

    // Copy floating-body displacement columns that lie in this slice.
    if !bed.map.floats.cells().is_empty() {
        let local_floats: Vec<Afloat> = bed
            .map
            .floats
            .cells()
            .iter()
            .copied()
            .filter(|a| map.ids.contains_key(&tile(a.cell)))
            .collect();
        if !local_floats.is_empty() {
            map.floats = Floats::new(local_floats, Floats::default()).0;
        }
    }

    map.kept = (bed.map.kept).within(|key| map.ids.contains_key(&key));

    // Copy holders matching exact serial state before any later out-of-order writers.
    map.holders = slice.holders.clone();
    map.prepare_roads(std::iter::once(slice.guest_key));
    map.select_road(Some(slice.guest_key));
    map.bound();

    // Snapshot active level-0 and wet status across the 11x11 window around
    // `guest_key` so `support_on_return` and `wet_around` match `bed.map`
    // without importing extra halo tiles or rolling back on open worlds.
    let mut active_level0 = 0_u128;
    let mut active_wet = 0_u128;
    for dz in -5..=5 {
        for dx in -5..=5 {
            let k = [slice.guest_key[0] + dx, slice.guest_key[1] + dz];
            if let Some(&bed_i) = bed.map.ids.get(&k) {
                let t = &bed.map.patches[bed_i];
                if t.active {
                    let bit = 1_u128 << (((dz + 5) * 11 + (dx + 5)) as u32);
                    if t.level == 0 {
                        active_level0 |= bit;
                    }
                    if t.wet {
                        active_wet |= bit;
                    }
                }
            }
        }
    }

    let mut worker = Coupling::new(map, slice.origin);
    worker.obstacles = bed.obstacles.clone();
    worker.gravity = slice.gravity;
    worker.marks = bed.marks;
    worker.soil = bed.soil;
    worker.trace.tick = bed.trace.tick;
    worker.trace.time = bed.trace.time;
    worker.debris = bed.debris.make_worker(first, wheel_count);
    worker.murk.params = bed.murk.params;
    worker.wind_sea = bed.wind_sea.clone();
    worker.guest = Some(slice.guest_key);
    let wave_log = WaveLog::new(
        slice.guest_key,
        active_level0,
        active_wet,
        slice.allow_nested,
    );
    worker.wet_near = wave_log
        .wet_near(slice.guest_key, &worker.map.patches)
        .unwrap_or(true);
    worker.wave_log = Some(wave_log);

    // Seed wheel memory for this vehicle's wheel range without copying other vehicles.
    let mem_end = (first + wheel_count).min(bed.memory.len());
    if mem_end > first {
        worker.memory.resize_with(mem_end, Default::default);
        worker.memory[first..mem_end].copy_from_slice(&bed.memory[first..mem_end]);
    }
    for (&k, &m) in bed.hulls.range([first, 0]..=[first, usize::MAX]) {
        worker.hulls.insert(k, m);
    }

    // Initialize local fleet tracking matching `bed.unheld`.
    worker.start_vehicles();

    let mut stepped = vehicle.clone();
    stepped.step(dt, controls, &mut worker);

    if worker.map.is_outside() {
        return None;
    }

    Some(VehicleAnswer {
        vehicle: stepped,
        worker,
        tiles: slice.tiles.clone(),
        orig_contacted,
        leaf_map,
        orig_leaf_count,
        first,
        wheel_count,
    })
}

/// Lightweight copy-on-write snapshot guarding tentative out-of-order ground
/// commits until every earlier vehicle in the batch is verified inside disjoint bounds.
pub(crate) struct OutOfOrderGuard {
    saved_patches: Vec<(usize, usize, crate::atlas::Patch)>,
    saved_leaves: Vec<(usize, crate::atlas::Patch)>,
    base_leaf_len: usize,
    base_weave: u64,
    base_replan: bool,
    base_holders: Vec<Holder>,
    base_memory: Vec<oxel_hydro::WheelMemory>,
    base_hulls: std::collections::BTreeMap<[usize; 2], oxel_hydro::WheelMemory>,
    base_new_leaf_owners: usize,
    base_new_holder_owners: usize,
}

impl OutOfOrderGuard {
    pub(crate) fn capture(
        bed: &Coupling,
        base_new_leaf_owners: usize,
        base_new_holder_owners: usize,
    ) -> Self {
        Self {
            saved_patches: Vec::new(),
            saved_leaves: Vec::new(),
            base_leaf_len: bed.map.leaves.len(),
            base_weave: bed.map.weave,
            base_replan: bed.map.replan,
            base_holders: bed.map.holders.clone(),
            base_memory: bed.memory.clone(),
            base_hulls: bed.hulls.clone(),
            base_new_leaf_owners,
            base_new_holder_owners,
        }
    }

    fn save_patch(&mut self, bed_i: usize, writer_idx: usize, patch: &crate::atlas::Patch) {
        if !self
            .saved_patches
            .iter()
            .any(|(k, w, _)| *k == bed_i && *w == writer_idx)
        {
            self.saved_patches.push((bed_i, writer_idx, patch.clone()));
        }
    }

    /// Snapshot of `bed_i` as seen before any out-of-order writer `w > viewer_idx`
    /// mutated it, or `None` if no writer after `viewer_idx` has modified `bed_i`.
    pub(crate) fn patch_before(
        &self,
        bed_i: usize,
        viewer_idx: usize,
    ) -> Option<&crate::atlas::Patch> {
        self.saved_patches
            .iter()
            .find(|(k, w, _)| *k == bed_i && *w > viewer_idx)
            .map(|(_, _, p)| p)
    }

    /// Pre-guard holder list before any out-of-order commits.
    pub(crate) fn base_holders(&self) -> &[Holder] {
        &self.base_holders
    }

    fn save_leaf(&mut self, bed_leaf: usize, leaf: &crate::atlas::Patch) {
        if bed_leaf < self.base_leaf_len && !self.saved_leaves.iter().any(|(k, _)| *k == bed_leaf) {
            self.saved_leaves.push((bed_leaf, leaf.clone()));
        }
    }

    pub(crate) fn rollback(self, bed: &mut Coupling) -> (usize, usize) {
        for (bed_i, _, patch) in self.saved_patches.into_iter().rev() {
            bed.map.patches[bed_i] = patch;
        }
        bed.map.leaves.truncate(self.base_leaf_len);
        for (bed_leaf, leaf) in self.saved_leaves.into_iter().rev() {
            bed.map.leaves[bed_leaf] = leaf;
        }
        bed.map.leaf_ids.clear();
        for (idx, leaf) in bed.map.leaves.iter().enumerate() {
            bed.map.leaf_ids.insert(leaf.key, idx);
        }
        bed.map.weave = self.base_weave;
        bed.map.replan = self.base_replan;
        bed.map.holders = self.base_holders;
        bed.memory = self.base_memory;
        bed.hulls = self.base_hulls;
        if bed.unheld.is_some() {
            bed.slots.clear();
            bed.slots.extend(
                bed.map
                    .holders
                    .iter()
                    .enumerate()
                    .map(|(i, h)| (h.first, i)),
            );
            let dry = bed.fleet.start(&bed.map);
            bed.unheld = Some(dry);
        }
        (self.base_new_leaf_owners, self.base_new_holder_owners)
    }
}

/// Validate that `answer` stayed inside its writable slice and commit its ground
/// mutations onto `bed`. Returns `None` without mutating `bed` on violation.
pub(crate) fn commit_ground(
    bed: &mut Coupling,
    mut answer: VehicleAnswer,
    vehicle_idx: usize,
    new_leaf_owners: &mut Vec<usize>,
    new_holder_owners: &mut Vec<usize>,
    mut guard: Option<&mut OutOfOrderGuard>,
) -> Option<(Vehicle, PendingReplay)> {
    if answer.worker.map.is_outside() {
        return None;
    }
    let called_begin_pass = answer
        .worker
        .wave_log
        .as_ref()
        .is_some_and(WaveLog::called_begin_pass);
    // Verify no read-only halo tile or read-only pre-existing leaf was mutated.
    for (local_i, &(bed_i, writable)) in answer.tiles.iter().enumerate() {
        if !writable
            && !answer.worker.map.patches[local_i].is_unchanged_from(&bed.map.patches[bed_i])
        {
            return None;
        }
    }
    for (local_i, &(bed_leaf, writable)) in answer.leaf_map.iter().enumerate() {
        if !writable
            && !answer.worker.map.leaves[local_i].is_unchanged_from(&bed.map.leaves[bed_leaf])
        {
            return None;
        }
    }
    // Verify any newly created leaf belongs to a writable host tile.
    let split = bed.map.split;
    for leaf in &answer.worker.map.leaves[answer.orig_leaf_count..] {
        let host_key = split.host(leaf.key);
        let &local_host = answer.worker.map.ids.get(&host_key)?;
        if !answer.tiles[local_host].1 {
            return None;
        }
    }

    let final_recent: Vec<usize> = if called_begin_pass {
        answer
            .worker
            .fleet
            .recent_tiles()
            .iter()
            .filter_map(|&local_i| match answer.tiles.get(local_i) {
                Some(&(bed_i, true)) => Some(bed_i),
                _ => None,
            })
            .collect()
    } else {
        Vec::new()
    };

    // Commit writable patches back into `bed.map`.
    let patches = std::mem::take(&mut answer.worker.map.patches);
    for (patch, (&(bed_i, writable), &was_contacted)) in patches
        .into_iter()
        .zip(answer.tiles.iter().zip(&answer.orig_contacted))
    {
        if !writable {
            continue;
        }
        if let Some(g) = guard.as_deref_mut() {
            g.save_patch(bed_i, vehicle_idx, &bed.map.patches[bed_i]);
        }
        let now_contacted = patch.contacted;
        let key = patch.key;
        bed.map.patches[bed_i] = patch;
        if !was_contacted && now_contacted {
            if let Some(unheld) = &mut bed.unheld {
                *unheld = false;
            }
            bed.fleet.track(key, bed_i);
        } else if was_contacted && !now_contacted {
            bed.fleet.forget(key);
        }
    }

    // Commit writable pre-existing leaves and append newly created leaves.
    let leaves = std::mem::take(&mut answer.worker.map.leaves);
    for (local_i, leaf) in leaves.into_iter().enumerate() {
        if local_i < answer.orig_leaf_count {
            let (bed_leaf, writable) = answer.leaf_map[local_i];
            if writable {
                if let Some(g) = guard.as_deref_mut() {
                    g.save_leaf(bed_leaf, &bed.map.leaves[bed_leaf]);
                }
                bed.map.leaves[bed_leaf] = leaf;
            }
        } else {
            let key = leaf.key;
            let bed_leaf = bed.map.leaves.len();
            bed.map.leaf_ids.insert(key, bed_leaf);
            bed.map.leaves.push(leaf);
            bed.map.weave += 1;
            new_leaf_owners.push(vehicle_idx);
        }
    }
    bed.map.replan |= answer.worker.map.replan;

    // Sync holder entry for this vehicle.
    if let Some(&holder) = answer
        .worker
        .map
        .holders
        .iter()
        .find(|h| h.first == answer.first)
    {
        sync_holder(bed, holder, vehicle_idx, new_holder_owners);
    }

    // Sync wheel memory and hull memory for this vehicle.
    let end = (answer.first + answer.wheel_count).min(answer.worker.memory.len());
    if end > answer.first {
        if bed.memory.len() < end {
            bed.memory.resize_with(end, Default::default);
        }
        bed.memory[answer.first..end].copy_from_slice(&answer.worker.memory[answer.first..end]);
    }
    bed.hulls.retain(|[party, _], _| *party != answer.first);
    for (k, m) in std::mem::take(&mut answer.worker.hulls) {
        if k[0] == answer.first {
            bed.hulls.insert(k, m);
        }
    }

    let log = answer
        .worker
        .wave_log
        .take()
        .unwrap_or_else(|| WaveLog::new([0, 0], 0, 0, false));
    Some((
        answer.vehicle,
        PendingReplay {
            first: answer.first,
            called_begin_pass,
            final_hull: answer.worker.hull,
            final_recent,
            debris: answer.worker.debris,
            log,
        },
    ))
}

fn sync_holder(
    bed: &mut Coupling,
    holder: Holder,
    vehicle_idx: usize,
    new_holder_owners: &mut Vec<usize>,
) {
    let slot = if bed.unheld.is_some() {
        let slot = *bed
            .slots
            .entry(holder.first)
            .or_insert(bed.map.holders.len());
        bed.fleet.moved(&bed.map, slot, tile(holder.at.cell));
        slot
    } else {
        bed.map
            .holders
            .iter()
            .position(|h| h.first == holder.first)
            .unwrap_or(bed.map.holders.len())
    };
    if let Some(known) = bed.map.holders.get_mut(slot) {
        *known = holder;
    } else {
        bed.map.holders.push(holder);
        new_holder_owners.push(vehicle_idx);
    }
}

/// Reorder newly created leaves from `base_leaf_len..` into exact serial vehicle order.
pub(crate) fn reorder_new_leaves(bed: &mut Coupling, base_leaf_len: usize, owners: &[usize]) {
    if owners.windows(2).all(|w| w[0] <= w[1]) {
        return;
    }
    let count = owners.len();
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|&i| owners[i]);
    let tail: Vec<_> = bed.map.leaves.drain(base_leaf_len..).collect();
    let mut slots: Vec<_> = tail.into_iter().map(Some).collect();
    for idx in order {
        if let Some(leaf) = slots[idx].take() {
            let pos = bed.map.leaves.len();
            bed.map.leaf_ids.insert(leaf.key, pos);
            bed.map.leaves.push(leaf);
        }
    }
}

/// Reorder newly added holders from `base_holder_len..` into exact serial vehicle order.
pub(crate) fn reorder_new_holders(bed: &mut Coupling, base_holder_len: usize, owners: &[usize]) {
    if owners.windows(2).all(|w| w[0] <= w[1]) {
        return;
    }
    let count = owners.len();
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|&i| owners[i]);
    let tail: Vec<_> = bed.map.holders.drain(base_holder_len..).collect();
    for idx in order {
        bed.map.holders.push(tail[idx]);
    }
    if bed.unheld.is_some() {
        bed.slots.clear();
        bed.slots.extend(
            bed.map
                .holders
                .iter()
                .enumerate()
                .map(|(i, h)| (h.first, i)),
        );
        let dry = bed.fleet.start(&bed.map);
        bed.unheld = Some(dry);
    }
}
