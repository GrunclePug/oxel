//! Topological wave scheduling for disjoint full-detail guest vehicles.
//!
//! Each wave solves mutually independent vehicles concurrently across all of
//! their substeps on bounded local worlds, preserving exact wheel order for
//! overlapping vehicles and replaying debris RNG, diagnostics, murk, foam,
//! imprints, new leaves and new holders in exact serial order.
use super::{Guest, Land, chart};
use crate::{
    CELL, Location,
    atlas::{Key, Patch, SIDE, TILE, add, tile},
    contact::{
        Coupling, Marks,
        wave::{
            OutOfOrderGuard, PendingReplay, WorkerSlice, commit_ground, reorder_new_holders,
            reorder_new_leaves, step_on_worker,
        },
    },
};
use oxel_systems::{
    ground::{self, Ground},
    math::{norm, rotate},
};
use oxel_vehicle::{Controls, Detail, Road, Vehicle};
use std::cell::Cell;

/// Exact micrometres per solver cell (`CELL = 9 / 64 m`).
const CELL_UM: i128 = 140_625;
/// Exact micrometres per tile (`16 * CELL`).
const TILE_UM: i128 = CELL_UM * SIDE as i128;
/// Maximum vehicles collected into one contiguous batch.
const MAX_BATCH: usize = 32;

oxel_systems::params! {
    /// Motion and eligibility envelope bounds used to size concurrent guest vehicle slices over `dt`.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) struct WaveEnvelope {
        /// Maximum acceleration bound (m/s^2) used to pad a vehicle's motion envelope over `dt`.
        pub max_accel_mps2: f64 = 25., "wave motion acceleration bound" [5.0..=100.0, "m/s²", 1.0];
        /// Snow depth (m) above which a tile is treated as snowy and excluded from dry wave slices,
        /// matching the 4 mm snow-cover threshold in `jets.rs` and `debris/roost.rs`.
        pub snow_cover_m: f64 = 0.004, "wave snow cover threshold" [0.0005..=0.05, "m", 0.0005];
        /// Half-width (m) of a rigid chassis contact patch (half of the 0.16 m chassis contact
        /// width in `oxel-vehicle`), added to soil-shove shoulder reach when a body point can hit ground.
        pub chassis_half_width_m: f64 = 0.08, "wave chassis contact half-width" [0.01..=0.5, "m", 0.01];
    }
}

/// World XZ rectangle in exact integer micrometres.
#[derive(Clone, Copy, Debug)]
struct Box2 {
    min_x: i128,
    max_x: i128,
    min_z: i128,
    max_z: i128,
}

impl Box2 {
    const EMPTY: Self = Self {
        min_x: i128::MAX,
        max_x: i128::MIN,
        min_z: i128::MAX,
        max_z: i128::MIN,
    };
    const ALL: Self = Self {
        min_x: i128::MIN,
        max_x: i128::MAX,
        min_z: i128::MIN,
        max_z: i128::MAX,
    };

    fn include(&mut self, at: Location, pad_m: f64) -> bool {
        self.include_xz(at, pad_m, pad_m)
    }

    fn include_xz(&mut self, at: Location, pad_x_m: f64, pad_z_m: f64) -> bool {
        let Some([x, z]) = xz_um(at) else {
            *self = Self::ALL;
            return false;
        };
        let (Some(px), Some(pz)) = (meters_um(pad_x_m), meters_um(pad_z_m)) else {
            *self = Self::ALL;
            return false;
        };
        self.min_x = self.min_x.min(x.saturating_sub(px));
        self.max_x = self.max_x.max(x.saturating_add(px));
        self.min_z = self.min_z.min(z.saturating_sub(pz));
        self.max_z = self.max_z.max(z.saturating_add(pz));
        true
    }

    fn include_tile(&mut self, k: Key) {
        let x0 = k[0].saturating_mul(TILE_UM);
        let x1 = x0.saturating_add(TILE_UM);
        let z0 = k[1].saturating_mul(TILE_UM);
        let z1 = z0.saturating_add(TILE_UM);
        self.min_x = self.min_x.min(x0);
        self.max_x = self.max_x.max(x1);
        self.min_z = self.min_z.min(z0);
        self.max_z = self.max_z.max(z1);
    }

    #[inline]
    fn expand_um(self, pad: i128) -> Self {
        Self {
            min_x: self.min_x.saturating_sub(pad),
            max_x: self.max_x.saturating_add(pad),
            min_z: self.min_z.saturating_sub(pad),
            max_z: self.max_z.saturating_add(pad),
        }
    }

    #[inline]
    fn is_empty(self) -> bool {
        self.min_x > self.max_x || self.min_z > self.max_z
    }

    #[inline]
    fn overlaps(self, other: Self) -> bool {
        self.min_x <= other.max_x
            && other.min_x <= self.max_x
            && self.min_z <= other.max_z
            && other.min_z <= self.max_z
    }

    fn contains_location(self, at: Location) -> bool {
        let Some([x, z]) = xz_um(at) else {
            return false;
        };
        x >= self.min_x && x <= self.max_x && z >= self.min_z && z <= self.max_z
    }

    fn tile_range(self) -> Option<[Key; 2]> {
        if self.is_empty() || self.min_x == i128::MIN || self.max_x == i128::MAX {
            return None;
        }
        let lo = [
            self.min_x.div_euclid(TILE_UM),
            self.min_z.div_euclid(TILE_UM),
        ];
        let hi = [
            self.max_x.div_euclid(TILE_UM),
            self.max_z.div_euclid(TILE_UM),
        ];
        // Guard against absurdly wide boxes.
        if hi[0] - lo[0] > 16 || hi[1] - lo[1] > 16 {
            return None;
        }
        Some([lo, hi])
    }
}

fn xz_um(at: Location) -> Option<[i128; 2]> {
    let lx = at.local[0] * 1e6;
    let lz = at.local[2] * 1e6;
    if !lx.is_finite() || !lz.is_finite() || lx.abs() > 1e15 || lz.abs() > 1e15 {
        return None;
    }
    Some([
        at.cell[0]
            .checked_mul(CELL_UM)?
            .checked_add(lx.round() as i128)?,
        at.cell[1]
            .checked_mul(CELL_UM)?
            .checked_add(lz.round() as i128)?,
    ])
}

fn meters_um(m: f64) -> Option<i128> {
    if !m.is_finite() || m < 0. || m > 1e9 {
        return None;
    }
    Some((m * 1e6).ceil() as i128)
}

/// Exact lower bound of `(p - b)^2 - (p - a)^2` over `p in [p_lo, p_hi]`,
/// `a in [a_lo, a_hi]`, `b in [b_lo, b_hi]`. Because `(p - b)^2 - (p - a)^2`
/// is affine in `p`, its minimum over `p` is attained at `p_lo` or `p_hi`.
fn axis_min_sq_diff(
    p_lo: i128,
    p_hi: i128,
    a_lo: i128,
    a_hi: i128,
    b_lo: i128,
    b_hi: i128,
) -> Option<i128> {
    let at = |p: i128| -> Option<i128> {
        let min_b = if p < b_lo {
            b_lo.checked_sub(p)?
        } else if p > b_hi {
            p.checked_sub(b_hi)?
        } else {
            0
        };
        let max_a = p
            .checked_sub(a_lo)?
            .checked_abs()?
            .max(p.checked_sub(a_hi)?.checked_abs()?);
        min_b
            .checked_mul(min_b)?
            .checked_sub(max_a.checked_mul(max_a)?)
    };
    Some(at(p_lo)?.min(at(p_hi)?))
}

/// True when every point `p` in `footprint` is strictly closer to every point
/// in `owner` than to any point in `rival`.
fn strictly_owned(owner: Box2, rival: Box2, footprint: Box2) -> bool {
    if footprint.is_empty() {
        return true;
    }
    let Some(dx) = axis_min_sq_diff(
        footprint.min_x,
        footprint.max_x,
        owner.min_x,
        owner.max_x,
        rival.min_x,
        rival.max_x,
    ) else {
        return false;
    };
    let Some(dz) = axis_min_sq_diff(
        footprint.min_z,
        footprint.max_z,
        owner.min_z,
        owner.max_z,
        rival.min_z,
        rival.max_z,
    ) else {
        return false;
    };
    dx.checked_add(dz).is_some_and(|sum| sum > 0)
}

/// Read-only road wrapper used while probing `Guest::undisturbed` ahead of an
/// uncommitted wave. Separates direct ground reads from `unchanged` watch checks
/// so waking guests never double-run `Parking::settle`.
struct ProbingRoad<'a> {
    bed: &'a Coupling,
    pending_boxes: &'a [Box2],
    read_clash: Cell<bool>,
    unchanged_clash: Cell<bool>,
}

impl ProbingRoad<'_> {
    fn check_read_box(&self, area: Box2) {
        if !self.read_clash.get() && self.pending_boxes.iter().any(|b| b.overlaps(area)) {
            self.read_clash.set(true);
        }
    }

    fn check_point(&self, x: f64, z: f64) {
        if self.read_clash.get() {
            return;
        }
        let mut area = Box2::EMPTY;
        area.include(self.bed.origin.translated([x, 0., z]), CELL);
        self.check_read_box(area);
    }
}

impl Ground for ProbingRoad<'_> {
    fn gravity(&self) -> f64 {
        self.bed.gravity()
    }
    fn rut(&self, x: f64, z: f64) -> f64 {
        self.check_point(x, z);
        self.bed.rut(x, z)
    }
    fn height(&self, x: f64, z: f64) -> f64 {
        self.check_point(x, z);
        self.bed.height(x, z)
    }
    fn loaded(&self, x: f64, z: f64, pressure: f64, width: f64) -> f64 {
        self.check_point(x, z);
        self.bed.loaded(x, z, pressure, width)
    }
    fn sample(&self, x: f64, z: f64) -> ground::Surface {
        self.check_point(x, z);
        self.bed.sample(x, z)
    }
    fn strength(&self, x: f64, z: f64, pressure: f64, width: f64) -> Option<ground::Strength> {
        self.check_point(x, z);
        self.bed.strength(x, z, pressure, width)
    }
    fn wave(&self, x: f64, z: f64) -> ground::Wave {
        self.check_point(x, z);
        self.bed.wave(x, z)
    }
    fn wind_wave(&self, x: f64, z: f64) -> ground::Wave {
        self.check_point(x, z);
        self.bed.wind_wave(x, z)
    }
}

impl Road for ProbingRoad<'_> {
    fn obstacles(&self) -> Option<(Location, &dyn oxel_vehicle::rigid::Obstacles)> {
        self.bed.obstacles()
    }
    fn chassis(&self, x: f64, z: f64) -> ground::Surface {
        self.check_point(x, z);
        self.bed.chassis(x, z)
    }
    fn in_air(&self, hub: [f64; 3], reach: f64) -> bool {
        let mut area = Box2::EMPTY;
        area.include(self.bed.origin.translated(hub), reach + CELL);
        self.check_read_box(area);
        self.bed.in_air(hub, reach)
    }
    fn revision(&self) -> u64 {
        self.bed.revision()
    }
    fn unchanged(&self, v: &Vehicle, reach: f64, since: u64) -> bool {
        let ok = self.bed.unchanged(v, reach, since);
        if ok && !self.unchanged_clash.get() {
            let mut watched = Box2::EMPTY;
            watched.include(self.bed.origin.translated(v.position), reach + TILE);
            if self.pending_boxes.iter().any(|b| b.overlaps(watched)) {
                self.unchanged_clash.set(true);
            }
        }
        ok
    }
    fn gravel_d50(&self, x: f64, z: f64) -> f64 {
        self.check_point(x, z);
        self.bed.gravel_d50(x, z)
    }
    fn mineral_density(&self) -> [f64; 4] {
        self.bed.mineral_density()
    }
    fn loading(&self, x: f64, z: f64, pressure: f64, width: f64) -> f64 {
        self.check_point(x, z);
        self.bed.loading(x, z, pressure, width)
    }
    fn mineral_fractions(&self, x: f64, z: f64) -> Option<[f64; 4]> {
        self.check_point(x, z);
        self.bed.mineral_fractions(x, z)
    }
    fn bed(&self, x: f64, z: f64, width: f64) -> Option<oxel_vehicle::rigid::bed::Bed> {
        self.check_point(x, z);
        self.bed.bed(x, z, width)
    }
    fn coarse(
        &self,
        x: f64,
        z: f64,
        pressure: f64,
        width: f64,
    ) -> (
        ground::Surface,
        Option<oxel_vehicle::rigid::bed::Bed>,
        f64,
        f64,
    ) {
        self.check_point(x, z);
        self.bed.coarse(x, z, pressure, width)
    }
}

fn tile_has_snow(t: &Patch) -> bool {
    let snow_cover_m = WaveEnvelope::default().snow_cover_m;
    t.snow_active
        || t.data
            .iter()
            .any(|c| c.env.snow_depth > snow_cover_m || c.env.snow_swe > 0.)
}

fn gravity_at(bed: &Coupling, at: Location) -> f64 {
    match &bed.gravity_field {
        Some((field, now)) => field.down(at, *now),
        None => bed.gravity,
    }
}

fn eligible_vehicle(v: &Vehicle) -> bool {
    v.detail() == Detail::Full
        && v.build.rider.is_none()
        && v.carriage.is_none()
        && !v.wheels.is_empty()
}

/// Footprints and slice tile sets for one candidate vehicle in a wave.
struct VehicleBounds {
    first: usize,
    wheel_count: usize,
    origin: Location,
    guest_key: Key,
    gravity: f64,
    centre: Box2,
    write_box: Box2,
    wet_box: Box2,
    /// Holder list matching exact serial state for this vehicle.
    holders: Vec<crate::pressure::Holder>,
    /// Sorted list of `(bed_tile_index, writable)` for every tile in `R_tiles`.
    tiles: Vec<(usize, bool)>,
    /// Sorted list of writable `bed_tile_index`es for fast disjointness tests.
    writable: Vec<usize>,
    /// Sorted list of all `bed_tile_index`es in `R_tiles`.
    readable: Vec<usize>,
}

impl VehicleBounds {
    fn conflicts(&self, other: &Self) -> bool {
        // Overlapping wheel indices must never run concurrently.
        if self.first < other.first + other.wheel_count
            && other.first < self.first + self.wheel_count
        {
            return true;
        }
        // Neither vehicle may write any tile that the other reads or writes.
        if sorted_intersects(&self.writable, &other.readable)
            || sorted_intersects(&other.writable, &self.readable)
        {
            return true;
        }
        // Even a dry rival moves its holder in `turns()`. Every wet or
        // contacted tile of each vehicle must stay strictly closer to its own
        // centre than to the rival's centre across the whole tick.
        if !self.wet_box.is_empty() && !strictly_owned(self.centre, other.centre, self.wet_box) {
            return true;
        }
        if !other.wet_box.is_empty() && !strictly_owned(other.centre, self.centre, other.wet_box) {
            return true;
        }
        false
    }
}

fn sorted_intersects(a: &[usize], b: &[usize]) -> bool {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    false
}

struct BoundsContext<'a> {
    ooo: Option<&'a OutOfOrderState>,
    pending: &'a [Option<PendingReplay>],
    viewer_idx: usize,
}

impl<'a> BoundsContext<'a> {
    fn patch<'b>(&'b self, bed: &'b Coupling, bed_i: usize) -> &'b Patch {
        if let Some(ooo) = self.ooo
            && let Some(guard) = &ooo.guard
            && let Some(saved) = guard.patch_before(bed_i, self.viewer_idx)
        {
            return saved;
        }
        &bed.map.patches[bed_i]
    }

    fn is_pending_recent(&self, bed: &Coupling, bed_i: usize) -> bool {
        if bed.fleet.recent_tiles().contains(&bed_i) {
            return true;
        }
        self.pending[..self.viewer_idx]
            .iter()
            .flatten()
            .any(|r| r.called_begin_pass() && r.recent_tiles().contains(&bed_i))
    }

    fn holders(&self, bed: &Coupling) -> Vec<crate::pressure::Holder> {
        let Some(ooo) = self.ooo else {
            return bed.map.holders.clone();
        };
        let Some(guard) = &ooo.guard else {
            return bed.map.holders.clone();
        };
        let mut out = Vec::with_capacity(bed.map.holders.len());
        for &h in &bed.map.holders {
            let later_wrote = ooo
                .bounds
                .iter()
                .any(|(w, wb)| *w > self.viewer_idx && wb.first == h.first);
            if later_wrote {
                if let Some(&old) = guard.base_holders().iter().find(|bh| bh.first == h.first) {
                    out.push(old);
                }
            } else {
                out.push(h);
            }
        }
        out
    }
}

/// Compute tight writable and readable tile sets for `vehicle` over `dt`.
/// Returns `None` if any required tile is missing, inactive, coarse, or snowy.
fn compute_bounds(
    bed: &Coupling,
    ctx: &BoundsContext<'_>,
    origin: Location,
    guest_key: Key,
    at: Location,
    vehicle: &Vehicle,
    dt: f64,
) -> Option<VehicleBounds> {
    if vehicle.first == 0 {
        return None;
    }
    let Marks { shoulder, .. } = bed.marks;
    let vx = vehicle.velocity[0].abs();
    let vz = vehicle.velocity[2].abs();
    let omega = norm(vehicle.angular_velocity);
    let env = WaveEnvelope::default();
    let max_accel = env.max_accel_mps2;
    let travel_x = vx * dt + 0.5 * max_accel * dt * dt;
    let travel_z = vz * dt + 0.5 * max_accel * dt * dt;

    let holders = ctx.holders(bed);

    let mut centre = Box2::EMPTY;
    if !centre.include_xz(at, travel_x, travel_z) {
        return None;
    }
    let old_holder = holders.iter().find(|h| h.first == vehicle.first);
    if let Some(h) = old_holder
        && !centre.include(h.at, 0.)
    {
        return None;
    }

    let mut write_box = Box2::EMPTY;
    let mut read_box = Box2::EMPTY;
    let mut water_box = Box2::EMPTY;
    let mut chassis_reach = 0.0_f64;
    for w in &vehicle.wheels {
        let r = w.mount.tyre.radius;
        let arm = norm([
            w.position[0] - vehicle.position[0],
            w.position[1] - vehicle.position[1],
            w.position[2] - vehicle.position[2],
        ]);
        chassis_reach = chassis_reach.max(arm + r);
        let spin_pad = omega * arm * dt;
        let wheel_pad = 0.5 * w.width.max(w.length) + shoulder.max(2. * r) + spin_pad + CELL;
        let wade_pad = r + 0.5 * w.width.max(w.length) + spin_pad + CELL;
        let w_at = origin.translated(w.position);
        if !write_box.include_xz(w_at, wheel_pad + travel_x, wheel_pad + travel_z)
            || !water_box.include_xz(w_at, wade_pad + travel_x, wade_pad + travel_z)
        {
            return None;
        }
        // Account for chassis corners / hull parts near each wheel mount.
        let mount_world = rotate(vehicle.orientation, w.mount.at);
        let mount_pad = r + omega * norm(mount_world) * dt + CELL;
        let mount_at = origin.translated([
            vehicle.position[0] + mount_world[0],
            0.,
            vehicle.position[2] + mount_world[2],
        ]);
        if !write_box.include_xz(mount_at, mount_pad + travel_x, mount_pad + travel_z)
            || !water_box.include_xz(mount_at, mount_pad + travel_x, mount_pad + travel_z)
        {
            return None;
        }
    }
    let body = &vehicle.build.body;
    let vy = vehicle.velocity[1].abs();
    if body.points.is_empty() && body.floats.is_empty() {
        let pad = chassis_reach + shoulder + CELL;
        if !write_box.include_xz(at, pad + travel_x, pad + travel_z)
            || !water_box.include_xz(
                at,
                chassis_reach + travel_x + CELL,
                chassis_reach + travel_z + CELL,
            )
        {
            return None;
        }
    } else {
        // Every chassis point queries `Road::chassis` (read-only). Only points
        // low enough to touch ground during `dt` can invoke `press_print` and
        // shove soil up to `0.08 + shoulder + CELL`.
        for &pt in &body.points {
            let world = rotate(vehicle.orientation, pt);
            let spin_pad = omega * norm(world) * dt;
            let p_at = origin.translated([
                vehicle.position[0] + world[0],
                0.,
                vehicle.position[2] + world[2],
            ]);
            if !read_box.include_xz(
                p_at,
                spin_pad + travel_x + 2. * CELL,
                spin_pad + travel_z + 2. * CELL,
            ) {
                return None;
            }
            let p_y = vehicle.position[1] + world[1];
            let fall_y = (vy * dt + spin_pad) + 0.5 * max_accel * dt * dt + 0.25;
            if p_y <= bed.map.height(p_at) + fall_y {
                let pad = env.chassis_half_width_m + shoulder + spin_pad + CELL;
                if !write_box.include_xz(p_at, pad + travel_x, pad + travel_z) {
                    return None;
                }
            }
        }
        for fl in &body.floats {
            let world = rotate(vehicle.orientation, fl.at);
            let pad = fl.radius + 0.5 * fl.width + omega * norm(world) * dt + CELL;
            let p_at = origin.translated([
                vehicle.position[0] + world[0],
                0.,
                vehicle.position[2] + world[2],
            ]);
            if !write_box.include_xz(p_at, pad + travel_x, pad + travel_z)
                || !water_box.include_xz(p_at, pad + travel_x, pad + travel_z)
            {
                return None;
            }
        }
    }
    for pt in [body.pipe, body.intake] {
        let world = rotate(vehicle.orientation, pt);
        let pad = omega * norm(world) * dt + 2. * CELL;
        let p_at = origin.translated([
            vehicle.position[0] + world[0],
            0.,
            vehicle.position[2] + world[2],
        ]);
        if !read_box.include_xz(p_at, pad + travel_x, pad + travel_z)
            || !water_box.include_xz(p_at, pad + travel_x, pad + travel_z)
        {
            return None;
        }
    }

    let expanded = write_box.expand_um(2 * CELL_UM);
    read_box = if read_box.is_empty() {
        expanded
    } else {
        Box2 {
            min_x: read_box.min_x.min(expanded.min_x),
            max_x: read_box.max_x.max(expanded.max_x),
            min_z: read_box.min_z.min(expanded.min_z),
            max_z: read_box.max_z.max(expanded.max_z),
        }
    };

    let [w_lo, w_hi] = write_box.tile_range()?;
    let [r_lo, r_hi] = read_box.tile_range()?;

    let mut write_keys: Vec<Key> = Vec::new();
    for tz in w_lo[1]..=w_hi[1] {
        for tx in w_lo[0]..=w_hi[0] {
            write_keys.push([tx, tz]);
        }
    }

    // Include any contacted tile within `REACH = 3` of every tile `centre`
    // covers (previous holder, current tile, and any tile crossed during `dt`)
    // that this vehicle could possibly own.
    let [c_lo, c_hi] = centre.tile_range()?;
    for tz in (c_lo[1] - 3)..=(c_hi[1] + 3) {
        for tx in (c_lo[0] - 3)..=(c_hi[0] + 3) {
            let k = [tx, tz];
            let Some(&bed_i) = bed.map.ids.get(&k) else {
                continue;
            };
            let patch = ctx.patch(bed, bed_i);
            if !patch.contacted {
                continue;
            }
            let mut tbox = Box2::EMPTY;
            tbox.include_tile(k);
            let strictly_other = holders.iter().any(|h| {
                if h.first == vehicle.first {
                    return false;
                }
                let mut hbox = Box2::EMPTY;
                hbox.include(h.at, 0.) && strictly_owned(hbox, centre, tbox)
            });
            if !strictly_other {
                write_keys.push(k);
            } else {
                let has_displaced = patch
                    .data
                    .iter()
                    .any(|c| c.env.displacement != 0. || c.env.previous_displacement != 0.);
                if !has_displaced && !ctx.is_pending_recent(bed, bed_i) {
                    return None;
                }
            }
        }
    }
    write_keys.sort_unstable();
    write_keys.dedup();

    let mut read_keys: Vec<Key> = Vec::new();
    for tz in r_lo[1]..=r_hi[1] {
        for tx in r_lo[0]..=r_hi[0] {
            read_keys.push([tx, tz]);
        }
    }
    // Already-contacted writable tiles need the cardinal neighbour across any
    // border edge that holds displaced water so `pressure::footprint` can read
    // across the seam. Newly displaced cells are already covered by `r_lo..=r_hi`.
    for &k in &write_keys {
        read_keys.push(k);
        if let Some(&i) = bed.map.ids.get(&k) {
            let patch = ctx.patch(bed, i);
            if patch.contacted && patch.level == 0 {
                let data = &patch.data;
                let has_x0 = (0..SIDE).any(|z| data[z * SIDE].env.displacement != 0.);
                let has_x1 = (0..SIDE).any(|z| data[z * SIDE + SIDE - 1].env.displacement != 0.);
                let has_z0 = (0..SIDE).any(|x| data[x].env.displacement != 0.);
                let has_z1 = (0..SIDE).any(|x| data[(SIDE - 1) * SIDE + x].env.displacement != 0.);
                if has_x0 {
                    read_keys.push(add(k, -1, 0));
                }
                if has_x1 {
                    read_keys.push(add(k, 1, 0));
                }
                if has_z0 {
                    read_keys.push(add(k, 0, -1));
                }
                if has_z1 {
                    read_keys.push(add(k, 0, 1));
                }
            }
        }
    }
    read_keys.sort_unstable();
    read_keys.dedup();

    // The vehicle's own tile must be active, level 0, and snow-free.
    let &home_i = bed.map.ids.get(&guest_key)?;
    let home_patch = ctx.patch(bed, home_i);
    if !home_patch.active || home_patch.level != 0 || tile_has_snow(home_patch) {
        return None;
    }

    let wet_near = bed.wet_around(guest_key);
    let mut tiles = Vec::with_capacity(read_keys.len());
    let mut writable = Vec::with_capacity(write_keys.len());
    let mut readable = Vec::with_capacity(read_keys.len());
    let mut wet_box = if wet_near { water_box } else { Box2::EMPTY };

    // Omit unloaded, coarse, inactive, or snowy fringe tiles from the worker
    // slice instead of rejecting upfront: if the vehicle ever touches one,
    // `worker.map.outside` triggers a clean rollback to serial.
    for k in read_keys {
        let Some(&bed_i) = bed.map.ids.get(&k) else {
            continue;
        };
        let patch = ctx.patch(bed, bed_i);
        if !patch.active || patch.level != 0 || tile_has_snow(patch) {
            if patch.contacted {
                return None;
            }
            continue;
        }
        let is_write = write_keys.binary_search(&k).is_ok();
        tiles.push((bed_i, is_write));
        readable.push(bed_i);
        if is_write {
            writable.push(bed_i);
            if patch.contacted {
                for (i, c) in patch.data.iter().enumerate() {
                    if c.env.displacement != 0. || c.env.previous_displacement != 0. {
                        wet_box.include(patch.point(i), CELL);
                    }
                }
            } else if patch.wet {
                wet_box = if wet_box.is_empty() {
                    water_box
                } else {
                    Box2 {
                        min_x: wet_box.min_x.min(water_box.min_x),
                        max_x: wet_box.max_x.max(water_box.max_x),
                        min_z: wet_box.min_z.min(water_box.min_z),
                        max_z: wet_box.max_z.max(water_box.max_z),
                    }
                };
            }
        }
    }
    tiles.sort_unstable_by_key(|&(bed_i, _)| bed_i);
    writable.sort_unstable();
    readable.sort_unstable();

    Some(VehicleBounds {
        first: vehicle.first,
        wheel_count: vehicle.wheels.len(),
        origin,
        guest_key,
        gravity: gravity_at(bed, at),
        centre,
        write_box,
        wet_box,
        holders,
        tiles,
        writable,
        readable,
    })
}

/// Step one awake non-vehicle guest serially after `undisturbed()` returned `false`
/// and `vehicle()` returned `None`.
fn step_awake_drive_serial<G: Guest + ?Sized>(
    land: &mut Land,
    guest: &mut G,
    first: Option<usize>,
    dt: f64,
) {
    let at = guest.at();
    land.0.map.select_road(first.map(|_| tile(at.cell)));
    land.on_road(at, |road, origin| {
        road.end_vehicles();
        guest.drive(road, origin, dt);
    });
}

/// Step one borrowed vehicle serially directly on `&mut land`, preserving `on_road` framing.
fn step_vehicle_serial(
    land: &mut Land,
    origin: Location,
    guest_key: Key,
    at: Location,
    vehicle: &mut Vehicle,
    controls: Controls,
    dt: f64,
) {
    land.0.map.select_road(Some(guest_key));
    let bed = &mut land.0;
    let home = (bed.origin, bed.elapsed, bed.wet_near, bed.guest, bed.party);
    let gravity = bed.gravity;
    if let Some((field, now)) = &bed.gravity_field {
        bed.gravity = field.down(at, *now);
    }
    (bed.origin, bed.elapsed) = (origin, 0.);
    (bed.wet_near, bed.guest) = (bed.wet_around(guest_key), Some(guest_key));
    bed.start_vehicles();
    vehicle.step(dt, controls, bed);
    bed.gravity = gravity;
    (bed.origin, bed.elapsed, bed.wet_near, bed.guest, bed.party) = home;
}

struct BatchEntry<'a> {
    vehicle: &'a mut Vehicle,
    origin: Location,
    guest_key: Key,
    at: Location,
    controls: Controls,
}

/// Visit all guests in `order`, stepping disjoint full-detail guest vehicles
/// concurrently in topological waves while matching serial wheel order bit for bit.
pub(super) fn visit_guests<G: Guest + ?Sized>(
    land: &mut Land,
    order: &[(Option<usize>, usize)],
    guests: &mut [&mut G],
    dt: f64,
    serial: bool,
    guest_steps: &mut usize,
    #[cfg(test)] widest_wave: &mut usize,
) {
    let loose = land.0.obstacles.as_ref().is_some_and(|o| o.moves());
    let can_parallel =
        !serial && !loose && order.len() > 1 && land.0.swell.is_empty() && workers_available();

    if !can_parallel {
        for &(first, i) in order {
            let guest = &mut *guests[i];
            let at = guest.at();
            land.0.map.select_road(first.map(|_| tile(at.cell)));
            land.on_road(at, |road, origin| {
                if !guest.undisturbed(road, origin) {
                    if let Some((vehicle, controls)) = guest.vehicle(origin) {
                        debug_assert!(first.is_none_or(|n| n == vehicle.first));
                        assert!(vehicle.first >= 4, "guest wheels start at four");
                        road.start_vehicles();
                        vehicle.step(dt, controls, road);
                    } else {
                        road.end_vehicles();
                        guest.drive(road, origin, dt);
                    }
                    *guest_steps += 1;
                }
            });
        }
        return;
    }

    let mut pos = 0;
    while pos < order.len() {
        let (first, guest_idx) = order[pos];
        if first.is_none() {
            let guest = &mut *guests[guest_idx];
            let at = guest.at();
            land.0.map.select_road(None);
            land.on_road(at, |road, origin| {
                if !guest.undisturbed(road, origin) {
                    if let Some((vehicle, controls)) = guest.vehicle(origin) {
                        assert!(vehicle.first >= 4, "guest wheels start at four");
                        road.start_vehicles();
                        vehicle.step(dt, controls, road);
                    } else {
                        road.end_vehicles();
                        guest.drive(road, origin, dt);
                    }
                    *guest_steps += 1;
                }
            });
            pos += 1;
            continue;
        }

        // Collect a contiguous run of eligible full-detail vehicles, calling
        // `undisturbed()` and `vehicle()` at most once per guest and stopping
        // before any guest whose supports overlap an uncommitted earlier vehicle.
        let mut scan = pos;
        let trailing_drive: Option<(Option<usize>, usize)> = {
            let mut slots: Vec<Option<&mut G>> =
                guests.iter_mut().map(|g| Some(&mut **g)).collect();
            let mut batch: Vec<BatchEntry<'_>> = Vec::new();
            let mut pending_boxes: Vec<Box2> = Vec::new();
            let mut trailing_vehicle: Option<BatchEntry<'_>> = None;
            let mut trailing_drive: Option<(Option<usize>, usize)> = None;

            while scan < order.len() && batch.len() < MAX_BATCH {
                let (cand_first, cand_idx) = order[scan];
                if cand_first.is_none() {
                    break;
                }
                let Some(guest) = slots[cand_idx].as_deref_mut() else {
                    break;
                };
                let at = guest.at();
                if !pending_boxes.is_empty() {
                    let mut support_box = Box2::EMPTY;
                    let mut support_count = 0usize;
                    let _ = support_box.include(at, CELL);
                    guest.supports(&mut |p| {
                        support_count += 1;
                        let _ = support_box.include(p, CELL);
                    });
                    if support_count == 0 || pending_boxes.iter().any(|b| b.overlaps(support_box)) {
                        break;
                    }
                }
                let origin = chart(at);
                let guest_key = tile(at.cell);
                land.0.map.select_road(Some(guest_key));

                let (asleep, read_clash, unchanged_clash) = {
                    let bed = &mut land.0;
                    let home = (bed.origin, bed.elapsed, bed.wet_near, bed.guest, bed.party);
                    let gravity = bed.gravity;
                    if let Some((field, now)) = &bed.gravity_field {
                        bed.gravity = field.down(at, *now);
                    }
                    (bed.origin, bed.elapsed) = (origin, 0.);
                    (bed.wet_near, bed.guest) = (bed.wet_around(guest_key), Some(guest_key));
                    let probe = ProbingRoad {
                        bed,
                        pending_boxes: &pending_boxes,
                        read_clash: Cell::new(false),
                        unchanged_clash: Cell::new(false),
                    };
                    let asleep = guest.undisturbed(&probe, origin);
                    let read_clash = probe.read_clash.get();
                    let unchanged_clash = probe.unchanged_clash.get();
                    bed.gravity = gravity;
                    (bed.origin, bed.elapsed, bed.wet_near, bed.guest, bed.party) = home;
                    (asleep, read_clash, unchanged_clash)
                };

                if read_clash || (asleep && unchanged_clash) {
                    // An earlier uncommitted vehicle may alter ground this guest
                    // queried: stop before it so it runs after the batch commits.
                    break;
                }

                if asleep {
                    let _ = slots[cand_idx].take();
                    scan += 1;
                    continue;
                }

                // Awake guest: borrow its vehicle once for the entire batch.
                let Some(guest) = slots[cand_idx].take() else {
                    break;
                };
                if let Some((v, controls)) = guest.vehicle(origin) {
                    debug_assert!(cand_first.is_none_or(|n| n == v.first));
                    assert!(v.first >= 4, "guest wheels start at four");
                    let bounds = eligible_vehicle(v)
                        .then(|| {
                            land.0.start_vehicles();
                            let ctx = BoundsContext {
                                ooo: None,
                                pending: &[],
                                viewer_idx: 0,
                            };
                            (!land.0.fleet.has_far())
                                .then(|| {
                                    compute_bounds(&land.0, &ctx, origin, guest_key, at, v, dt)
                                })
                                .flatten()
                        })
                        .flatten();
                    if let Some(bounds) = bounds {
                        pending_boxes.push(bounds.write_box);
                        let mut begin_pass_box = Box2::EMPTY;
                        for &bed_i in &bounds.writable {
                            let patch = &land.0.map.patches[bed_i];
                            if !patch.contacted {
                                continue;
                            }
                            for (cell_i, c) in patch.data.iter().enumerate() {
                                if c.env.displacement == 0. && c.env.previous_displacement == 0. {
                                    continue;
                                }
                                let pt = patch.point(cell_i);
                                let mut pbox = Box2::EMPTY;
                                if !pbox.include(pt, 0.) {
                                    let _ = begin_pass_box.include(pt, CELL);
                                    continue;
                                }
                                // Holders of later/unbatched guests have not moved yet when `v`
                                // runs in serial order, so cells strictly closer to one of them
                                // cannot be mutated by `v`'s `begin_pass`.
                                let owned_by_fixed_other = land.0.map.holders.iter().any(|h| {
                                    if h.first == v.first
                                        || batch.iter().any(|b| b.vehicle.first == h.first)
                                    {
                                        return false;
                                    }
                                    let mut hbox = Box2::EMPTY;
                                    hbox.include(h.at, 0.)
                                        && strictly_owned(hbox, bounds.centre, pbox)
                                });
                                if !owned_by_fixed_other {
                                    let _ = begin_pass_box.include(pt, CELL);
                                }
                            }
                        }
                        if !begin_pass_box.is_empty() {
                            pending_boxes.push(begin_pass_box);
                        }
                        batch.push(BatchEntry {
                            vehicle: v,
                            origin,
                            guest_key,
                            at,
                            controls,
                        });
                        scan += 1;
                    } else {
                        trailing_vehicle = Some(BatchEntry {
                            vehicle: v,
                            origin,
                            guest_key,
                            at,
                            controls,
                        });
                        scan += 1;
                        break;
                    }
                } else {
                    // This guest already ran `undisturbed()` -> `false` and
                    // `vehicle()` -> `None`; call `drive()` serially right after `batch`.
                    trailing_drive = Some((cand_first, cand_idx));
                    scan += 1;
                    break;
                }
            }

            if !batch.is_empty() {
                run_batch(
                    land,
                    &mut batch,
                    dt,
                    #[cfg(test)]
                    widest_wave,
                );
                *guest_steps += batch.len();
            }
            if let Some(t) = trailing_vehicle {
                step_vehicle_serial(land, t.origin, t.guest_key, t.at, t.vehicle, t.controls, dt);
                *guest_steps += 1;
            }
            trailing_drive
        };

        if let Some((t_first, t_idx)) = trailing_drive {
            step_awake_drive_serial(land, &mut *guests[t_idx], t_first, dt);
            *guest_steps += 1;
        }
        pos = scan;
    }
}

fn workers_available() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::workers::pool().is_some()
    }
    #[cfg(target_arch = "wasm32")]
    {
        false
    }
}

#[derive(Default)]
struct OutOfOrderState {
    guard: Option<OutOfOrderGuard>,
    vehicles: Vec<(usize, Vehicle)>,
    bounds: Vec<(usize, VehicleBounds)>,
    max_committed: usize,
}

impl OutOfOrderState {
    #[inline]
    fn active(&self) -> bool {
        self.guard.is_some()
    }

    fn clear(&mut self) {
        self.guard = None;
        self.vehicles.clear();
        self.bounds.clear();
        self.max_committed = 0;
    }

    fn conflicts_later(&self, idx: usize, cand: &VehicleBounds) -> bool {
        self.bounds
            .iter()
            .any(|(j, jb)| *j > idx && cand.conflicts(jb))
    }

    fn rollback(
        &mut self,
        land: &mut Land,
        batch: &mut [BatchEntry<'_>],
        done: &mut [bool],
        pending: &mut [Option<PendingReplay>],
        owners: (&mut Vec<usize>, &mut Vec<usize>),
    ) {
        if let Some(guard) = self.guard.take() {
            let (leaf_len, holder_len) = guard.rollback(&mut land.0);
            owners.0.truncate(leaf_len);
            owners.1.truncate(holder_len);
            for (idx, orig) in self.vehicles.drain(..).rev() {
                *batch[idx].vehicle = orig;
                done[idx] = false;
                pending[idx] = None;
            }
            self.bounds.clear();
            self.max_committed = 0;
        }
    }
}

fn run_batch(
    land: &mut Land,
    batch: &mut [BatchEntry<'_>],
    dt: f64,
    #[cfg(test)] widest_wave: &mut usize,
) {
    let m = batch.len();
    if m == 1 {
        let e = &mut batch[0];
        step_vehicle_serial(land, e.origin, e.guest_key, e.at, e.vehicle, e.controls, dt);
        return;
    }

    land.0.start_vehicles();
    if land.0.fleet.has_far() {
        for e in batch {
            step_vehicle_serial(land, e.origin, e.guest_key, e.at, e.vehicle, e.controls, dt);
        }
        return;
    }

    let base_leaf_len = land.0.map.leaves.len();
    let base_holder_len = land.0.map.holders.len();
    let mut new_leaf_owners: Vec<usize> = Vec::new();
    let mut new_holder_owners: Vec<usize> = Vec::new();

    let mut done = vec![false; m];
    let mut force_serial = vec![false; m];
    let mut pending: Vec<Option<PendingReplay>> = (0..m).map(|_| None).collect();
    let mut next_flush = 0;
    let mut ooo = OutOfOrderState::default();

    let flush_prefix = |land: &mut Land,
                        batch: &[BatchEntry<'_>],
                        pending: &mut [Option<PendingReplay>],
                        done: &[bool],
                        next_flush: &mut usize| {
        while *next_flush < m && done[*next_flush] {
            if let Some(replay) = pending[*next_flush].take() {
                replay.apply(&mut land.0, batch[*next_flush].vehicle);
            }
            *next_flush += 1;
        }
    };

    while next_flush < m {
        if ooo.active() {
            let first_undone = (next_flush..m).find(|&i| !done[i]).unwrap_or(m);
            if first_undone > ooo.max_committed {
                // Every earlier vehicle is verified disjoint from all out-of-order commits.
                ooo.clear();
                flush_prefix(land, batch, &mut pending, &done, &mut next_flush);
            }
        } else {
            flush_prefix(land, batch, &mut pending, &done, &mut next_flush);
        }
        if next_flush >= m {
            break;
        }

        let head = (next_flush..m).find(|&i| !done[i]).unwrap_or(m);
        if head >= m {
            break;
        }

        if force_serial[head] || land.0.fleet.has_far() {
            if ooo.active() {
                ooo.rollback(
                    land,
                    batch,
                    &mut done,
                    &mut pending,
                    (&mut new_leaf_owners, &mut new_holder_owners),
                );
                force_serial[next_flush] = true;
                continue;
            }
            let i = next_flush;
            let leaves_before = land.0.map.leaves.len();
            let holders_before = land.0.map.holders.len();
            let e = &mut batch[i];
            step_vehicle_serial(land, e.origin, e.guest_key, e.at, e.vehicle, e.controls, dt);
            for _ in leaves_before..land.0.map.leaves.len() {
                new_leaf_owners.push(i);
            }
            for _ in holders_before..land.0.map.holders.len() {
                new_holder_owners.push(i);
            }
            done[i] = true;
            next_flush += 1;
            continue;
        }

        // Compute bounds for all remaining unfinished vehicles against current ground.
        let mut bounds_table: Vec<Option<VehicleBounds>> = (0..m).map(|_| None).collect();
        for i in head..m {
            if done[i] || force_serial[i] {
                continue;
            }
            let e = &batch[i];
            let ctx = BoundsContext {
                ooo: ooo.active().then_some(&ooo),
                pending: &pending,
                viewer_idx: i,
            };
            let b = eligible_vehicle(e.vehicle)
                .then(|| compute_bounds(&land.0, &ctx, e.origin, e.guest_key, e.at, e.vehicle, dt))
                .flatten()
                .filter(|cand| !ooo.conflicts_later(i, cand));
            if b.is_none() {
                if !ooo.active() {
                    force_serial[i] = true;
                }
            } else {
                bounds_table[i] = b;
            }
        }

        if ooo.active() && bounds_table[head].is_none() {
            ooo.rollback(
                land,
                batch,
                &mut done,
                &mut pending,
                (&mut new_leaf_owners, &mut new_holder_owners),
            );
            force_serial[next_flush] = true;
            continue;
        }

        // Topological wave selection: a vehicle joins the wave iff it conflicts
        // with neither any vehicle already in the wave nor any earlier deferred
        // vehicle (preserving exact dependency order in wheel order).
        let mut wave: Vec<usize> = Vec::new();
        let mut blocked: Vec<usize> = Vec::new();
        for i in head..m {
            if done[i] {
                continue;
            }
            let Some(cand) = &bounds_table[i] else {
                blocked.push(i);
                continue;
            };
            let clashes_wave = wave.iter().any(|&w| {
                bounds_table[w]
                    .as_ref()
                    .is_none_or(|other| cand.conflicts(other))
            });
            let clashes_blocked = blocked.iter().any(|&b| {
                bounds_table[b]
                    .as_ref()
                    .is_none_or(|other| cand.conflicts(other))
            });
            if !clashes_wave && !clashes_blocked {
                wave.push(i);
            } else {
                blocked.push(i);
            }
        }

        // When out-of-order commits are active, even a single-vehicle wave for
        // `head` runs through `step_on_worker` + `commit_ground` to prove it
        // stayed inside disjoint bounds; otherwise roll back to pre-wave state.
        let need_bound_check = ooo.active() && wave.len() == 1 && wave[0] == head;
        if wave.len() <= 1 && !need_bound_check {
            if ooo.active() {
                ooo.rollback(
                    land,
                    batch,
                    &mut done,
                    &mut pending,
                    (&mut new_leaf_owners, &mut new_holder_owners),
                );
            }
            force_serial[next_flush] = true;
            continue;
        }

        let allow_nested = wave.len() < 4;
        let mut jobs: Vec<(
            usize,
            VehicleBounds,
            WorkerSlice,
            Vehicle,
            Controls,
            Option<crate::contact::wave::VehicleAnswer>,
        )> = Vec::with_capacity(wave.len());
        for &i in &wave {
            let e = &batch[i];
            let Some(b) = bounds_table[i].take() else {
                if !ooo.active() {
                    force_serial[i] = true;
                }
                continue;
            };
            let slice = WorkerSlice {
                origin: b.origin,
                guest_key: b.guest_key,
                gravity: b.gravity,
                allow_nested,
                holders: b.holders.clone(),
                tiles: b.tiles.clone(),
            };
            jobs.push((i, b, slice, e.vehicle.clone(), e.controls, None));
        }

        if jobs.is_empty() || (jobs.len() == 1 && !need_bound_check) {
            if ooo.active() {
                ooo.rollback(
                    land,
                    batch,
                    &mut done,
                    &mut pending,
                    (&mut new_leaf_owners, &mut new_holder_owners),
                );
            }
            force_serial[next_flush] = true;
            continue;
        }

        if jobs.len() == 1 {
            let (_, _, slice, vehicle, controls, out) = &mut jobs[0];
            *out = step_on_worker(&land.0, slice, vehicle, *controls, dt);
        } else {
            let bed = &land.0;
            crate::workers::inside(|| {
                crate::workers::each(&mut jobs, 1, |_, (_, _, slice, vehicle, controls, out)| {
                    *out = step_on_worker(bed, slice, vehicle, *controls, dt);
                });
            });
        }

        #[cfg(test)]
        let mut committed = 0usize;
        let mut tripped_ooo = false;
        for (i, b, _, _, _, out) in jobs {
            let in_order = i == next_flush && !ooo.active();
            let valid_answer = out.filter(|ans| {
                b.centre
                    .contains_location(b.origin.translated(ans.vehicle.position))
            });
            if !in_order && !ooo.active() && valid_answer.is_some() {
                ooo.guard = Some(OutOfOrderGuard::capture(
                    &land.0,
                    new_leaf_owners.len(),
                    new_holder_owners.len(),
                ));
            }
            let guard_ref = if in_order { None } else { ooo.guard.as_mut() };
            if let Some(answer) = valid_answer
                && let Some((stepped, replay)) = commit_ground(
                    &mut land.0,
                    answer,
                    i,
                    &mut new_leaf_owners,
                    &mut new_holder_owners,
                    guard_ref,
                )
            {
                if !in_order {
                    ooo.vehicles.push((i, batch[i].vehicle.clone()));
                    ooo.bounds.push((i, b));
                    ooo.max_committed = ooo.max_committed.max(i);
                }
                *batch[i].vehicle = stepped;
                done[i] = true;
                pending[i] = Some(replay);
                if in_order {
                    flush_prefix(land, batch, &mut pending, &done, &mut next_flush);
                }
                #[cfg(test)]
                {
                    committed += 1;
                }
            } else {
                // Stop committing this wave at the first failure so no later
                // vehicle modifies the world before the failed vehicle retries
                // serially in wheel order.
                if ooo.active() && !ooo.vehicles.is_empty() && i <= ooo.max_committed {
                    tripped_ooo = true;
                } else {
                    if ooo.vehicles.is_empty() {
                        ooo.clear();
                    }
                    force_serial[i] = true;
                }
                break;
            }
        }
        if tripped_ooo {
            ooo.rollback(
                land,
                batch,
                &mut done,
                &mut pending,
                (&mut new_leaf_owners, &mut new_holder_owners),
            );
            force_serial[next_flush] = true;
            continue;
        }
        #[cfg(test)]
        {
            *widest_wave = (*widest_wave).max(committed);
        }
    }

    flush_prefix(land, batch, &mut pending, &done, &mut next_flush);
    reorder_new_leaves(&mut land.0, base_leaf_len, &new_leaf_owners);
    reorder_new_holders(&mut land.0, base_holder_len, &new_holder_owners);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Domain, Material, TestBed};

    #[derive(Clone)]
    struct Driver(Location, Vehicle, Controls);

    impl Guest for Driver {
        fn first_wheel(&self) -> Option<usize> {
            Some(self.1.first)
        }
        fn at(&self) -> Location {
            self.0.translated(self.1.position)
        }
        fn supports(&self, hold: &mut dyn FnMut(Location)) {
            for wheel in &self.1.wheels {
                hold(self.0.translated(wheel.position));
            }
        }
        fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
            unreachable!()
        }
        fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, Controls)> {
            self.1.translate(self.0.relative_to(origin));
            self.0 = origin;
            Some((&mut self.1, self.2))
        }
    }

    #[test]
    fn disjoint_single_substep_mud_and_wet_match_serial_checkpoint() {
        for water in [0., 0.12] {
            let bed = TestBed {
                material: Material::Mud,
                depth: 0.4,
                moisture: 0.85,
                water,
                ..Default::default()
            };
            let (mut wave, mut serial) = (Domain::new_empty(bed), Domain::new_empty(bed));
            serial.tick.serial = true;
            let mut a: [_; 4] = std::array::from_fn(|i| {
                Driver(
                    Location::new(0., 0., 12. * i as f64),
                    Vehicle {
                        first: 4 + 4 * i,
                        velocity: [0., 0., 2.],
                        ..Vehicle::default()
                    },
                    Controls {
                        throttle: 0.7,
                        ..Controls::default()
                    },
                )
            });
            let mut b = a.clone();
            let mut widest = 0;
            for _ in 0..8 {
                let mut ga = a.each_mut().map(|d| d as &mut (dyn Guest + Send));
                let mut gb = b.each_mut().map(|d| d as &mut (dyn Guest + Send));
                wave.step_among(1. / 240., Default::default(), None, &mut ga);
                serial.step_among(1. / 240., Default::default(), None, &mut gb);
                widest = widest.max(wave.tick.widest);
                for (x, y) in a.iter().zip(&b) {
                    assert_eq!(x.at(), y.at(), "water={water}");
                    assert!(x.1 == y.1, "water={water} wheel {}", x.1.first);
                }
            }
            assert!(
                wave.checkpoint().unwrap() == serial.checkpoint().unwrap(),
                "checkpoint diverged for water={water}"
            );
            #[cfg(not(target_arch = "wasm32"))]
            if crate::workers::pool().is_some() {
                assert_eq!(widest, 4, "water={water}");
            }
        }
    }

    #[test]
    fn mixed_three_wet_vehicles_match_serial_checkpoint() {
        let bed = TestBed {
            material: Material::Mud,
            depth: 0.35,
            moisture: 0.85,
            water: 0.14,
            ..Default::default()
        };
        let (mut wave, mut serial) = (Domain::new_empty(bed), Domain::new_empty(bed));
        serial.tick.serial = true;
        // Vehicles 0 and 1 share a wet tile; vehicle 2 is disjoint in another row.
        let mut a = [
            Driver(
                Location::new(-1.0, 0., 0.),
                Vehicle {
                    first: 4,
                    velocity: [0., 0., 1.8],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.7,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(1.0, 0., 0.),
                Vehicle {
                    first: 8,
                    velocity: [0., 0., -0.8],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: -0.4,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(0., 0., 14.),
                Vehicle {
                    first: 12,
                    velocity: [0., 0., 2.2],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.6,
                    ..Controls::default()
                },
            ),
        ];
        let mut b = a.clone();
        let mut widest = 0;
        for step in 0..10 {
            let dt = 1. / [60., 144., 30.][step % 3];
            let mut ga = a.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let mut gb = b.each_mut().map(|d| d as &mut (dyn Guest + Send));
            wave.step_among(dt, Default::default(), None, &mut ga);
            serial.step_among(dt, Default::default(), None, &mut gb);
            widest = widest.max(wave.tick.widest);
            for (idx, (x, y)) in a.iter().zip(&b).enumerate() {
                assert_eq!(x.at(), y.at(), "step {step} idx {idx}");
                assert!(x.1 == y.1, "step {step} wheel {}", x.1.first);
            }
            assert!(
                wave.checkpoint().unwrap() == serial.checkpoint().unwrap(),
                "checkpoint diverged after step {step}"
            );
        }
        assert!(wave.checkpoint().unwrap() == serial.checkpoint().unwrap());
        #[cfg(not(target_arch = "wasm32"))]
        if crate::workers::pool().is_some() {
            assert_eq!(widest, 2);
        }
    }

    #[test]
    fn wet_disjoint_eight_drivers_multi_rate_match_serial_checkpoint() {
        let bed = TestBed {
            material: Material::Mud,
            depth: 0.8,
            moisture: 0.85,
            water: 0.12,
            ..Default::default()
        };
        let (mut wave, mut serial) = (Domain::new_empty(bed), Domain::new_empty(bed));
        serial.tick.serial = true;
        let mut a: [_; 8] = std::array::from_fn(|i| {
            let x = if i % 2 == 0 { -1.8 } else { 1.8 };
            Driver(
                Location::new(x, 0., 24. + (i / 2) as f64 * 8.),
                Vehicle {
                    first: 4 + 4 * i,
                    velocity: [0., 0., 2.],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.65,
                    ..Controls::default()
                },
            )
        });
        let mut b = a.clone();
        let mut widest = 0;
        for i in 0..12 {
            let dt = 1. / [60., 144., 30.][i % 3];
            let mut ga = a.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let mut gb = b.each_mut().map(|d| d as &mut (dyn Guest + Send));
            wave.step_among(dt, Default::default(), None, &mut ga);
            serial.step_among(dt, Default::default(), None, &mut gb);
            widest = widest.max(wave.tick.widest);
            for (x, y) in a.iter().zip(&b) {
                assert_eq!(x.at(), y.at());
                assert!(x.1 == y.1, "tick {i} wheel {}", x.1.first);
            }
        }
        assert!(wave.checkpoint().unwrap() == serial.checkpoint().unwrap());
        #[cfg(not(target_arch = "wasm32"))]
        if crate::workers::pool().is_some() {
            assert!(widest >= 4, "expected wave width >= 4, got {widest}");
        }
    }

    #[test]
    fn sleeper_and_settling_guest_keep_serial_wake_and_no_double_probe() {
        #[derive(Clone)]
        struct Probed {
            driver: Driver,
            reach: f64,
            since: Option<u64>,
            probes: usize,
            woken_tick: Option<usize>,
            settling: bool,
        }
        impl Guest for Probed {
            fn first_wheel(&self) -> Option<usize> {
                self.driver.first_wheel()
            }
            fn at(&self) -> Location {
                self.driver.at()
            }
            fn undisturbed(&mut self, road: &dyn Road, origin: Location) -> bool {
                self.probes += 1;
                if self.settling {
                    let _ = road.sample(0., 0.);
                    return false;
                }
                if let Some(since) = self.since {
                    let _ = road.sample(0., 0.);
                    let mut v = self.driver.1.clone();
                    v.translate(self.driver.0.relative_to(origin));
                    if road.unchanged(&v, self.reach, since) {
                        return true;
                    }
                    self.since = None;
                }
                false
            }
            fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
                unreachable!()
            }
            fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, Controls)> {
                self.driver.vehicle(origin)
            }
        }

        let bed = TestBed {
            material: Material::Mud,
            depth: 0.4,
            moisture: 0.85,
            ..Default::default()
        };
        let (mut wave, mut serial) = (Domain::new_empty(bed), Domain::new_empty(bed));
        serial.tick.serial = true;

        let make = || {
            [
                // Driver 0 drives near sleeper 1's watched reach.
                Probed {
                    driver: Driver(
                        Location::new(0., 0., 0.),
                        Vehicle {
                            first: 4,
                            velocity: [0., 0., 2.],
                            ..Vehicle::default()
                        },
                        Controls {
                            throttle: 0.65,
                            ..Controls::default()
                        },
                    ),
                    reach: 3.,
                    since: None,
                    probes: 0,
                    woken_tick: None,
                    settling: false,
                },
                // Sleeper 1 sits 8 m away with a 10 m reach covering driver 0.
                Probed {
                    driver: Driver(
                        Location::new(8., 0., 0.),
                        Vehicle {
                            first: 8,
                            ..Vehicle::default()
                        },
                        Controls {
                            brake: true,
                            ..Controls::default()
                        },
                    ),
                    reach: 10.,
                    since: Some(1),
                    probes: 0,
                    woken_tick: None,
                    settling: false,
                },
                // Settling guest 2 samples ground and stays awake; must never be double-probed.
                Probed {
                    driver: Driver(
                        Location::new(0., 0., 20.),
                        Vehicle {
                            first: 12,
                            ..Vehicle::default()
                        },
                        Controls {
                            brake: true,
                            ..Controls::default()
                        },
                    ),
                    reach: 3.,
                    since: None,
                    probes: 0,
                    woken_tick: None,
                    settling: true,
                },
            ]
        };

        let (mut a, mut b) = (make(), make());
        for tick in 0..4 {
            let mut ga = a.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let mut gb = b.each_mut().map(|d| d as &mut (dyn Guest + Send));
            wave.step_among(1. / 60., Default::default(), None, &mut ga);
            serial.step_among(1. / 60., Default::default(), None, &mut gb);
            for (x, y) in a.iter_mut().zip(b.iter_mut()) {
                if x.since.is_none() && x.woken_tick.is_none() {
                    x.woken_tick = Some(tick);
                }
                if y.since.is_none() && y.woken_tick.is_none() {
                    y.woken_tick = Some(tick);
                }
                assert_eq!(x.woken_tick, y.woken_tick);
                assert_eq!(x.driver.at(), y.driver.at());
                assert!(x.driver.1 == y.driver.1);
            }
            assert_eq!(a[2].probes, b[2].probes, "settling guest double-probed");
        }
        assert!(wave.checkpoint().unwrap() == serial.checkpoint().unwrap());
    }

    #[test]
    fn dry_sand_creating_new_leaves_out_of_wave_order_matches_serial() {
        let bed = TestBed {
            material: Material::Sand,
            depth: 0.5,
            moisture: 0.05,
            ..Default::default()
        };
        let (mut wave, mut serial) = (Domain::new_empty(bed), Domain::new_empty(bed));
        serial.tick.serial = true;
        // 0 and 1 overlap (so 1 runs in wave 2), while 2 is disjoint (runs in wave 1).
        let mut a = [
            Driver(
                Location::new(-1.0, 0., 0.),
                Vehicle {
                    first: 4,
                    velocity: [0., 0., 2.],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.7,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(1.0, 0., 0.),
                Vehicle {
                    first: 8,
                    velocity: [0., 0., 2.],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.7,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(0., 0., 14.),
                Vehicle {
                    first: 12,
                    velocity: [0., 0., 2.],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.7,
                    ..Controls::default()
                },
            ),
        ];
        let mut b = a.clone();
        for _ in 0..4 {
            let mut ga = a.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let mut gb = b.each_mut().map(|d| d as &mut (dyn Guest + Send));
            wave.step_among(1. / 60., Default::default(), None, &mut ga);
            serial.step_among(1. / 60., Default::default(), None, &mut gb);
            for (x, y) in a.iter().zip(&b) {
                assert_eq!(x.at(), y.at());
                assert!(x.1 == y.1);
            }
        }
        assert!(!wave.bed.map.leaves.is_empty());
        assert!(wave.checkpoint().unwrap() == serial.checkpoint().unwrap());
    }

    #[test]
    fn empty_water_borrow_and_snow_border_match_serial_checkpoint() {
        let bed = TestBed {
            material: Material::Mud,
            depth: 0.6,
            moisture: 0.85,
            water: 0.002,
            ..Default::default()
        };
        let (mut wave, mut serial) = (Domain::new_empty(bed), Domain::new_empty(bed));
        serial.tick.serial = true;
        // Place a snowy tile adjacent to truck 0's lane so `powder_from` probes
        // a border where snow exists while truck 1 runs over shallow water.
        for world in [&mut wave, &mut serial] {
            let k = world.bed.map.ensure([-1, 0], 0);
            for c in &mut world.bed.map.patches[k].data {
                c.env.snow_depth = 0.06;
                c.env.snow_swe = 0.015;
                c.sync();
            }
            world.bed.map.patches[k].snow_active = true;
        }
        // Place truck 0 on snow-free tile `[0, 0]` right beside snowy tile
        // `[-1, 0]` so it enters `step_on_worker`, probes `powder_from` across
        // the snow border, and falls back cleanly while truck 1 runs over
        // shallow water.
        let mut a = [
            Driver(
                Location::new(1.1, 0., 2.0),
                Vehicle {
                    first: 4,
                    velocity: [0., 0., 4.],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.6,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(1.1, 0., 18.0),
                Vehicle {
                    first: 8,
                    velocity: [0., 0., 1.5],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.4,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(1.1, 0., 34.0),
                Vehicle {
                    first: 12,
                    velocity: [0., 0., 1.5],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.4,
                    ..Controls::default()
                },
            ),
        ];
        let mut b = a.clone();
        let mut widest = 0;
        for step in 0..4 {
            let mut ga = a.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let mut gb = b.each_mut().map(|d| d as &mut (dyn Guest + Send));
            wave.step_among(1. / 60., Default::default(), None, &mut ga);
            serial.step_among(1. / 60., Default::default(), None, &mut gb);
            widest = widest.max(wave.tick.widest);
            for (x, y) in a.iter().zip(&b) {
                assert_eq!(x.at(), y.at(), "step {step}");
                assert!(x.1 == y.1, "step {step}");
            }
            assert!(
                wave.checkpoint().unwrap() == serial.checkpoint().unwrap(),
                "checkpoint diverged at step {step}"
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        if crate::workers::pool().is_some() {
            assert_eq!(widest, 2);
        }
    }

    #[test]
    fn guest_callbacks_match_serial_counts_and_rut_visibility() {
        #[derive(Clone)]
        struct Watched {
            origin: Location,
            vehicle: Vehicle,
            lends: usize,
            probes: usize,
            asleep: bool,
            watch: Vec<Location>,
            readings: Vec<f64>,
        }
        impl Watched {
            fn new(first: usize, z: f64) -> Self {
                Self {
                    origin: Location::new(0., 0., z),
                    vehicle: Vehicle {
                        first,
                        velocity: [0., 0., 2.],
                        ..Vehicle::default()
                    },
                    lends: 0,
                    probes: 0,
                    asleep: false,
                    watch: Vec::new(),
                    readings: Vec::new(),
                }
            }
        }
        impl Guest for Watched {
            fn first_wheel(&self) -> Option<usize> {
                Some(self.vehicle.first)
            }
            fn at(&self) -> Location {
                self.origin.translated(self.vehicle.position)
            }
            fn supports(&self, hold: &mut dyn FnMut(Location)) {
                for w in &self.vehicle.wheels {
                    hold(self.origin.translated(w.position));
                }
            }
            fn undisturbed(&mut self, road: &dyn Road, origin: Location) -> bool {
                self.probes += 1;
                for p in &self.watch {
                    let [x, _, z] = p.relative_to(origin);
                    self.readings.push(road.sample(x, z).height);
                    self.readings.push(road.rut(x, z));
                }
                self.asleep
            }
            fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
                unreachable!()
            }
            fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, Controls)> {
                self.lends += 1;
                self.vehicle.translate(self.origin.relative_to(origin));
                self.origin = origin;
                Some((
                    &mut self.vehicle,
                    Controls {
                        throttle: 0.65,
                        ..Default::default()
                    },
                ))
            }
        }
        let bed = TestBed {
            material: Material::Mud,
            depth: 0.4,
            moisture: 0.85,
            ..Default::default()
        };
        let run_pair = |mut a: Watched, mut b: Watched, serial: bool| {
            let mut world = Domain::new_empty(bed);
            world.tick.serial = serial;
            world.step_among(1. / 60., Default::default(), None, &mut [&mut a, &mut b]);
            (a, b, world.tick.widest)
        };

        // 1. Disjoint vehicles each lend once (`[1, 1]`).
        let (sa, sb, _) = run_pair(Watched::new(4, 24.), Watched::new(8, 36.), true);
        let (wa, wb, widest) = run_pair(Watched::new(4, 24.), Watched::new(8, 36.), false);
        assert_eq!([wa.lends, wb.lends], [sa.lends, sb.lends]);
        assert_eq!([wa.lends, wb.lends], [1, 1]);
        #[cfg(not(target_arch = "wasm32"))]
        if crate::workers::pool().is_some() {
            assert_eq!(widest, 2);
        }

        // 2. Overlapping later awake guest reads earlier vehicle's committed ruts.
        let mut a2 = Watched::new(4, 24.);
        a2.vehicle.translate([0., -0.12, 0.]);
        let mut b2 = Watched::new(8, 25.);
        b2.watch = a2
            .vehicle
            .wheels
            .iter()
            .map(|w| a2.origin.translated(w.position))
            .collect();
        let (_, sb2, _) = run_pair(a2.clone(), b2.clone(), true);
        let (_, wb2, _) = run_pair(a2, b2, false);
        assert_eq!(wb2.readings, sb2.readings);
        assert_eq!(wb2.probes, 1);

        // 3. Overlapping sleeping guest probes once after earlier vehicle commits.
        let a3 = Watched::new(4, 24.);
        let mut b3 = Watched::new(8, 25.);
        b3.asleep = true;
        b3.watch = a3
            .vehicle
            .wheels
            .iter()
            .map(|w| a3.origin.translated(w.position))
            .collect();
        let (_, sb3, _) = run_pair(a3.clone(), b3.clone(), true);
        let (_, wb3, _) = run_pair(a3, b3, false);
        assert_eq!(wb3.probes, sb3.probes);
        assert_eq!(wb3.probes, 1);
        assert_eq!(wb3.readings, sb3.readings);
    }

    #[test]
    fn multi_wave_out_of_order_leaf_rollback_matches_serial() {
        let bed = TestBed {
            material: Material::Sand,
            depth: 0.4,
            moisture: 0.0,
            ..Default::default()
        };
        let (mut wave, mut serial) = (Domain::new_empty(bed), Domain::new_empty(bed));
        serial.tick.serial = true;
        // Space vehicles so adjacent pairs clear `write_box` (entering one batch)
        // while sharing host tiles: Wave 1 runs `[0, 3]` and Wave 2 runs `[1, 4]`.
        let mut a = [
            Driver(
                Location::new(0., 0., 0.),
                Vehicle {
                    first: 4,
                    velocity: [0., 0., 2.5],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.8,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(0., 0., 4.2),
                Vehicle {
                    first: 8,
                    velocity: [0., 0., 2.5],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.8,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(0., 0., 8.4),
                Vehicle {
                    first: 12,
                    velocity: [0., 0., 2.5],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.8,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(0., 0., 24.),
                Vehicle {
                    first: 16,
                    velocity: [0., 0., 2.5],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.8,
                    ..Controls::default()
                },
            ),
            Driver(
                Location::new(0., 0., 28.2),
                Vehicle {
                    first: 20,
                    velocity: [0., 0., 2.5],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.8,
                    ..Controls::default()
                },
            ),
        ];
        let mut b = a.clone();
        let mut widest = 0;
        for tick in 0..4 {
            let mut ga = a.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let mut gb = b.each_mut().map(|d| d as &mut (dyn Guest + Send));
            wave.step_among(1. / 60., Default::default(), None, &mut ga);
            serial.step_among(1. / 60., Default::default(), None, &mut gb);
            widest = widest.max(wave.tick.widest);
            for (x, y) in a.iter().zip(&b) {
                assert_eq!(x.at(), y.at(), "tick {tick}");
                assert!(x.1 == y.1, "tick {tick} wheel {}", x.1.first);
            }
        }
        assert!(wave.checkpoint().unwrap() == serial.checkpoint().unwrap());
        #[cfg(not(target_arch = "wasm32"))]
        if crate::workers::pool().is_some() {
            assert!(
                widest >= 2,
                "expected parallel wave width >= 2, got {widest}"
            );
        }

        // Directly verify `OutOfOrderGuard::rollback` after Wave 1 appends new
        // sand leaves and Wave 2 mutates those newly appended leaves in place.
        let mut guarded = Domain::new_empty(bed);
        let at = Location::new(0., 0., 6.);
        let mut truck = Vehicle {
            first: 16,
            velocity: [0., 0., 2.5],
            ..Vehicle::default()
        };
        let controls = Controls {
            throttle: 0.8,
            ..Controls::default()
        };
        // Plan active level-0 sand tiles around the origin (covering `z = 6`)
        // without creating leaves at `z = 6`, so pass 0 appends new leaves and
        // pass 1 edits them.
        let mut seed_guest = Driver(
            Location::new(0., 0., 0.),
            Vehicle {
                first: 4,
                ..Vehicle::default()
            },
            Controls::default(),
        );
        guarded.step_among(1. / 240., Default::default(), None, &mut [&mut seed_guest]);
        let before = guarded.checkpoint().unwrap();
        let base_leaf_len = guarded.bed.map.leaves.len();
        guarded.bed.start_vehicles();
        let mut guard = OutOfOrderGuard::capture(&guarded.bed, 0, 0);
        let mut leaf_owners = Vec::new();
        let mut holder_owners = Vec::new();
        let origin = chart(at);
        let guest_key = tile(at.cell);
        for pass in 0..2 {
            let cur_at = origin.translated(truck.position);
            let ctx = BoundsContext {
                ooo: None,
                pending: &[],
                viewer_idx: 0,
            };
            let bnds = compute_bounds(
                &guarded.bed,
                &ctx,
                origin,
                guest_key,
                cur_at,
                &truck,
                1. / 60.,
            )
            .expect("sand truck bounds");
            let slice = WorkerSlice {
                origin: bnds.origin,
                guest_key: bnds.guest_key,
                gravity: bnds.gravity,
                allow_nested: false,
                holders: bnds.holders,
                tiles: bnds.tiles,
            };
            let ans = step_on_worker(&guarded.bed, &slice, &truck, controls, 1. / 60.)
                .expect("worker step");
            let (stepped, _) = commit_ground(
                &mut guarded.bed,
                ans,
                pass,
                &mut leaf_owners,
                &mut holder_owners,
                Some(&mut guard),
            )
            .expect("guarded commit");
            truck = stepped;
            if pass == 0 {
                assert!(
                    guarded.bed.map.leaves.len() > base_leaf_len,
                    "first pass should append new sand leaves"
                );
            }
        }
        guard.rollback(&mut guarded.bed);
        guarded.bed.end_vehicles();
        assert_eq!(guarded.bed.map.leaves.len(), base_leaf_len);
        assert_eq!(guarded.bed.map.leaf_ids.len(), base_leaf_len);
        assert!(guarded.checkpoint().unwrap() == before);
    }

    #[test]
    fn paired_wet_columns_straddling_tile_seam_keep_four_wide_waves() {
        // Two columns at x = -24.3 and x = -20.7 straddling the tile boundary x = -22.5,
        // spaced 8 m apart along Z (matching Grounds mud traffic). Both columns share
        // contacted tiles across the seam, yet each column of 4 must stay 4-wide parallel
        // on every tick without spurious pending_boxes breaks or out-of-order rollbacks.
        let bed = TestBed {
            material: Material::Mud,
            depth: 0.4,
            moisture: 0.85,
            water: 0.08,
            ..Default::default()
        };
        let (mut wave, mut serial) = (Domain::new_empty(bed), Domain::new_empty(bed));
        serial.tick.serial = true;
        let seam = -22.5;
        let mut a: [_; 8] = std::array::from_fn(|i| {
            let x = if i % 2 == 0 { seam - 1.8 } else { seam + 1.8 };
            let z = 24. + 8. * (i / 2) as f64;
            Driver(
                Location::new(x, 0., z),
                Vehicle {
                    first: 4 + 4 * i,
                    velocity: [0., 0., 1.8],
                    ..Vehicle::default()
                },
                Controls {
                    throttle: 0.65,
                    ..Controls::default()
                },
            )
        });
        let mut b = a.clone();
        let mut last_widest = 0;
        for step in 0..12 {
            let mut ga = a.each_mut().map(|d| d as &mut (dyn Guest + Send));
            let mut gb = b.each_mut().map(|d| d as &mut (dyn Guest + Send));
            wave.step_among(1. / 60., Default::default(), None, &mut ga);
            serial.step_among(1. / 60., Default::default(), None, &mut gb);
            if step >= 4 {
                last_widest = wave.tick.widest;
                #[cfg(not(target_arch = "wasm32"))]
                if crate::workers::pool().is_some() {
                    assert_eq!(
                        last_widest, 4,
                        "tick {step} dropped below 4-wide waves on paired wet columns"
                    );
                }
            }
            for (x, y) in a.iter().zip(&b) {
                assert_eq!(x.at(), y.at(), "step={step} wheel {}", x.1.first);
                assert!(x.1 == y.1, "step={step} wheel {}", x.1.first);
            }
        }
        assert!(
            wave.checkpoint().unwrap() == serial.checkpoint().unwrap(),
            "paired wet columns checkpoint diverged (last_widest={last_widest})"
        );
    }
}
