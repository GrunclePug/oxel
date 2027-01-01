//! Everything the wheels, the truck and the tools put in the air. The saved
//! anchor stays with each cloud, even if the observer teleports between
//! launch and landing.
//!
//! Matter flies as single pieces, as populations of equal small ones that
//! share a path, or as haze too fine to fall. The ground or the water gets
//! a piece's mass at the moment it lands.
use crate::hull::{Crowd, Shell};
use crate::solid::{Met, PanelContact, Reactions, Sweep};
use crate::{
    Location, Particle,
    atlas::{Atlas, Key, local, tile},
    dynamics::FILM,
    ground::mineral,
    wind::{Breeze, Flow},
};
use oxel_vehicle::burn::blast::Reach;
use oxel_hydro::{Seam, Sheet, Spray, Wake};
use oxel_soil::{
    BreakupParams, Grain, Ground, TreadRelease, bearing_pressure_with, collide_all,
    crush_pressure_with,
};
use oxel_systems::math::{add, cross, dot, norm, scale, sub};
use std::collections::BTreeMap;
use std::f64::consts::PI;

mod blown;
mod film;
mod haze;
mod roost;
mod sight;
mod snow;
pub(crate) mod stuck;
#[cfg(test)]
mod tests;
mod water;
pub(crate) use blown::{GRAIN_M, LOOSE, Launch, fines};
pub use film::{WETS_M, Wet};
use haze::Haze;
pub use roost::RoostParams;
pub(crate) use roost::{DUST, dust_kg_per_m};
use snow::Flakes;
use water::{DropItem, Fall};

const G: f64 = 9.80665;
/// Pieces farther than this from the ground cannot touch it. A cell can be
/// this much higher than the surface drawn through its neighbours.
const CLEAR_M: f64 = 0.02;

/// Stones up to this radius in m find others as large as they are on gravel,
/// and do not roll there. They hop until they are slower than this in m/s. No
/// test gives the speed a hop keeps. Half along the ground and a third upward
/// leave them a few metres from where they came down.
const BED_STONE_M: f64 = 0.0125;
const HOPS_MPS: f64 = 2.5;
const HOP_KEEPS: [f64; 3] = [0.5, 0.3, 0.5];

/// Crumbs that have stayed on the truck and water that has stayed on a tyre for this long
/// run off it, and water on a floor finds a gap below a wall, s.
const RUNS_OFF: f64 = 1.;

/// Identity and age of a grain in flight. A new one starts `birth` seconds
/// into the running tick, while the others were already under way.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Tag {
    id: u32,
    age: f64,
    birth: f64,
    rides: Ride,
    free: Vacuum,
    /// Already shed from a coated body or turned away by a full wet cake; falls to ground.
    #[serde(skip)]
    spent: bool,
}
/// Launch scatter speed (m/s) and size band (0 lone, 1 coarse, 2 fine) for a cloud parcel.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct ParcelMeta {
    scatter_mps: f64,
    band: u8,
}
/// Seconds that something has spent on the truck. After a moment it falls through the
/// next gap, or a ford and every drive in snow would leave more of it there for ever.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Ride(f64);
impl Ride {
    /// One more step, that touched the truck or did not. True once it runs off.
    fn on(&mut self, hit: bool, dt: f64) -> bool {
        self.0 = (self.0 + if hit { dt } else { -dt }).max(0.);
        self.0 > RUNS_OFF
    }
}
/// How a lump leaves a wheel: not at once but over so many seconds, while the hub
/// goes on at so many m/s. Its pieces then let go one after the other in the same
/// place of the wheel. What leaves at one moment lies along the lump instead.
#[derive(Clone, Copy, Default)]
struct Leaves {
    over: f64,
    hub: [f64; 3],
}
impl Leaves {
    /// Of a piece that sits this far along the lump, as a share of its length: how
    /// much later than the middle it lets go, and how far the wheel has come by then.
    fn late(self, along: f64) -> (f64, [f64; 3]) {
        let by = -along * self.over;
        (by, scale(self.hub, by))
    }
}
/// The path without air since the launch or the last blow. What separates a
/// body from it is the work of drag.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Vacuum {
    at: [f64; 3],
    velocity: [f64; 3],
    /// Where the wind has carried the air by now that was around it at the start.
    air: [f64; 3],
}
impl Vacuum {
    fn new(at: [f64; 3], velocity: [f64; 3]) -> Self {
        Self {
            at,
            velocity,
            air: at,
        }
    }
    fn fall(&mut self, dt: f64, wind: [f64; 3]) {
        self.at = add(
            self.at,
            add(scale(self.velocity, dt), [0., -0.5 * G * dt * dt, 0.]),
        );
        self.velocity[1] -= G * dt;
        self.air = add(self.air, scale(wind, dt));
    }
    /// How far drag has held a body back that is here now. Until drag has done much, one
    /// that it slows k times as much is held back k times as far. But this path goes on
    /// for ever and powder stops after a metre, so nobody is held back farther than it
    /// has flown through the air.
    fn drift(&self, now: [f64; 3]) -> [f64; 3] {
        let held = sub(now, self.at);
        let way = norm(sub(now, self.air));
        scale(held, way / (way + norm(held)).max(f64::MIN_POSITIVE))
    }
    /// The same for a body that far beside it.
    fn beside(self, by: [f64; 3]) -> Self {
        Self {
            at: add(self.at, by),
            air: add(self.air, by),
            ..self
        }
    }
    /// The same for a part of a parcel that leaves its mean path.
    fn part(self, mean: &Spray, part: &Spray) -> Self {
        let velocity = add(self.velocity, sub(part.velocity, mean.velocity));
        Self {
            velocity,
            ..self.beside(sub(part.position, mean.position))
        }
    }
}
/// The air near the truck during one tick. Everything lands within some metres
/// of it, over which the wind hardly changes.
struct Air<'a> {
    breeze: Breeze,
    floor: f64,
    gusts: &'a [Reach],
}
impl<'a> Air<'a> {
    fn of(flow: &Flow, chart: Location, truck: &oxel_vehicle::Vehicle, gusts: &'a [Reach]) -> Self {
        let feet = truck
            .wheels
            .iter()
            .map(|w| w.position[1] - w.mount.tyre.radius);
        Self {
            breeze: flow.over(chart.translated(truck.position)),
            floor: chart.local[1] + feet.fold(f64::INFINITY, f64::min),
            gusts,
        }
    }
    /// At a point in m from `origin`, which has no height of its own.
    fn at(&self, origin: Location, point: [f64; 3]) -> [f64; 3] {
        let breeze = self.breeze.at(point[1] - self.floor);
        if self.gusts.is_empty() {
            return breeze;
        }
        add(breeze, gust(self.gusts, origin.translated(point)))
    }
}
/// What the jets of this tick add to the wind at a place.
fn gust(gusts: &[Reach], at: Location) -> [f64; 3] {
    gusts
        .iter()
        .fold([0.; 3], |sum, jet| add(sum, jet.wind(at)))
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Cloud {
    origin: Location,
    grains: Vec<Grain>,
    tags: Vec<Tag>,
    meta: Vec<ParcelMeta>,
    /// Where they are, once somebody has asked. None again when one comes or goes on.
    #[serde(skip)]
    around: Option<stuck::Around>,
}
/// The part of a population still above the surface its centre has reached.
/// Its mass is booked. What is left to see keeps falling and is hidden by
/// the ground or the water, one body after the other.
#[derive(serde::Serialize, serde::Deserialize)]
struct Tail {
    seen: Particle,
    left: f64,
}
/// A single piece on the ground that has its mass now. It lies there, moves
/// with the surface and is swallowed bit by bit.
#[derive(serde::Serialize, serde::Deserialize)]
struct Laid {
    seen: Particle,
    left: f64,
    bed: f64,
    /// Last revision state read for the tiles under this piece's footprint.
    #[serde(skip)]
    bed_state: Option<crate::atlas::HeightState>,
    /// Cached hard-ground resting centre height from exact rotated-corner support, m.
    #[serde(skip)]
    support_y: f64,
    /// Unpaved soil and snow thickness at `seen.position`, cached with `bed`, m.
    #[serde(skip)]
    loose_depth: f64,
    /// Drawn `(bottom, top)` vertical extent from the piece centre, m.
    #[serde(skip)]
    span: Option<(f64, f64)>,
    /// Horizontal footprint `[min_x, max_x, min_z, max_z]` of the rotated piece, m.
    #[serde(skip)]
    footprint: [f64; 4],
}
oxel_systems::params! {
    /// Budget for soil parcels kept in flight and resting on the ground.
    ///
    /// Below `taper`, wheel spray shatters unchanged. Above `taper` (or above
    /// `blast_taper` for explosions and fast impacts), new bursts pack into
    /// lone clods plus coarse and fine scatter clouds and merge nearby same-tick
    /// clouds while preserving full 3D velocity spread. Sustained driving holds
    /// near `steady`, while short blasts may use up to `burst` parcels so a
    /// one-second blast stays dense and below ~8 ms a tick.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SoilBudget {
        /// Flying soil parcels above which wheel spray coarsens into fewer parcels.
        pub taper: usize = 6_000, "soil taper count" [100.0..=50_000.0, "", 100.0];
        /// Flying soil parcels above which blasts pack into three size bands.
        pub blast_taper: usize = 2_000, "blast taper count" [100.0..=20_000.0, "", 100.0];
        /// Steady flying soil limit for sustained driving and wheel spray.
        pub steady: usize = 6_500, "steady soil parcels" [200.0..=50_000.0, "", 100.0];
        /// Transient flying soil ceiling for short blasts in their first second.
        pub burst: usize = 12_000, "blast soil parcels" [500.0..=100_000.0, "", 500.0];
        /// Seconds during which fresh ejecta keep priority over older tail parcels.
        pub fresh_s: f64 = 1.0, "fresh blast window" [0.2..=5.0, "s", 0.1];
        /// Diameter separating coarse crumb clouds from fine earth spray, m.
        pub coarse_m: f64 = 0.004, "coarse crumb split" [0.001..=0.02, "m", 0.001];
        /// Maximum resting clods kept visible on the ground after landing.
        pub laid: usize = 2_000, "resting clod count" [100.0..=20_000.0, "", 100.0];
        /// Crumb size when a soil clod bursts against a vehicle panel, m.
        pub burst_crumb_m: f64 = 0.003, "panel burst crumb size" [0.001..=0.02, "m", 0.001];
        /// Tangential friction coefficient when a bursting clod scrapes a panel.
        pub burst_friction: f64 = 0.5, "panel burst friction" [0.0..=1.0, "", 0.05];
        /// Velocity scatter share of normal impact speed when a clod bursts on a panel.
        pub burst_scatter: f64 = 0.25, "panel burst scatter" [0.0..=1.0, "", 0.05];
    }
}

/// Running mass-weighted sum for combining several shattered pieces into one
/// scatter cloud while preserving exact mass, momentum and 3D velocity spread.
#[derive(Default)]
struct Bundle {
    volumes: [f64; 4],
    mass: f64,
    volume: f64,
    position: [f64; 3],
    velocity: [f64; 3],
    vel_sq: f64,
    travel: [f64; 3],
    spin: [f64; 3],
    orientation: [f64; 4],
    moisture: f64,
    birth: f64,
    diameter: f64,
    strip: [f64; 3],
    arc: [f64; 3],
    min_scatter: f64,
}
impl Bundle {
    fn add(&mut self, g: &Grain, birth: f64, scatter_mps: f64) {
        let m = g.mass();
        let v = g.volume();
        if m <= 0. || v <= 0. {
            return;
        }
        if self.mass == 0. {
            self.orientation = g.orientation;
        }
        for (dst, vol) in self.volumes.iter_mut().zip(g.volumes) {
            *dst += vol;
        }
        for k in 0..3 {
            self.position[k] += m * g.position[k];
            self.velocity[k] += m * g.velocity[k];
            self.travel[k] += m * g.travel[k];
            self.spin[k] += m * g.spin[k];
        }
        let three = f64::from(3u8);
        self.vel_sq += m * (dot(g.velocity, g.velocity) + three * scatter_mps * scatter_mps);
        self.moisture += v * g.moisture;
        self.birth += m * birth;
        self.diameter += m * 2. * g.solid_radius();
        let s = g.source_strip_m();
        let a = g.source_arc_m();
        if norm(s) > norm(self.strip) {
            self.strip = s;
        }
        if norm(a) > norm(self.arc) {
            self.arc = a;
        }
        if scatter_mps > 0. {
            self.min_scatter = if self.min_scatter == 0. {
                scatter_mps
            } else {
                self.min_scatter.min(scatter_mps)
            };
        }
        self.mass += m;
        self.volume += v;
    }
    fn finish(self, default_strip: [f64; 3], default_arc: [f64; 3]) -> Option<(Grain, f64, f64)> {
        if self.mass <= 0. || self.volume <= 0. {
            return None;
        }
        let inv = 1. / self.mass;
        let vel = scale(self.velocity, inv);
        let mut out = Grain::new(scale(self.position, inv), vel, self.volumes);
        out.travel = scale(self.travel, inv);
        out.spin = scale(self.spin, inv);
        out.orientation = self.orientation;
        out.moisture = self.moisture / self.volume;
        let bulk = out.mass() / out.volume();
        let d = (self.diameter * inv).max(blown::GRAIN_M);
        let three = f64::from(3u8);
        let var = (self.vel_sq * inv - dot(vel, vel)).max(0.) / three;
        let scatter_mps = var.sqrt().max(self.min_scatter);
        let strip = if norm(self.strip) > 0. {
            self.strip
        } else {
            default_strip
        };
        let arc = if norm(self.arc) > 0. {
            self.arc
        } else {
            default_arc
        };
        out.crumble(d, bulk);
        out = out.over(strip, arc, scatter_mps);
        Some((out, self.birth * inv, scatter_mps))
    }
}

/// Extend orthogonal patch edges `(strip, arc)` so they span two merged parcels
/// separated by `dp` without collapsing into a narrow box.
fn span_patch(
    strip_a: [f64; 3],
    arc_a: [f64; 3],
    strip_b: [f64; 3],
    arc_b: [f64; 3],
    dp: [f64; 3],
) -> ([f64; 3], [f64; 3]) {
    let mut strip = if norm(strip_b) > norm(strip_a) {
        strip_b
    } else {
        strip_a
    };
    let mut arc = if norm(arc_b) > norm(arc_a) {
        arc_b
    } else {
        arc_a
    };
    let dist = norm(dp);
    if dist > norm(strip) {
        strip = dp;
        let s_len = dist.max(1e-9);
        let u = scale(strip, 1. / s_len);
        let a_len = norm(arc);
        if a_len > 0. && dot(arc, u).abs() > 0.5 * a_len {
            let axis = if u[1].abs() < 0.5 {
                [0., 1., 0.]
            } else {
                [1., 0., 0.]
            };
            let ortho = cross(u, axis);
            let o_len = norm(ortho).max(1e-9);
            arc = scale(ortho, a_len / o_len);
        }
    } else if dist > norm(arc) {
        let s_len = norm(strip).max(1e-9);
        let u = scale(strip, 1. / s_len);
        let perp = sub(dp, scale(u, dot(dp, u)));
        if norm(perp) > norm(arc) {
            arc = perp;
        }
    }
    (strip, arc)
}

/// Merge same-tick parcel `src` into `dst`, keeping total mineral volumes, mass,
/// centre of mass, linear momentum, and 3D velocity scatter exact.
fn merge_grain(dst: &mut Grain, dst_scatter: f64, src: &Grain, src_scatter: f64) -> f64 {
    let (ma, mb) = (dst.mass(), src.mass());
    let (va, vb) = (dst.volume(), src.volume());
    if mb <= 0. || vb <= 0. {
        return dst_scatter;
    }
    if ma <= 0. || va <= 0. {
        *dst = *src;
        return src_scatter;
    }
    let crumbs = dst.solid_count() > 1. || src.solid_count() > 1.;
    let (strip_a, arc_a, r_a, v_a, p_a) = (
        dst.source_strip_m(),
        dst.source_arc_m(),
        dst.solid_radius(),
        dst.velocity,
        dst.position,
    );
    let m = ma + mb;
    let inv = 1. / m;
    let volumes = std::array::from_fn(|k| dst.volumes[k] + src.volumes[k]);
    let pos = std::array::from_fn(|k| (ma * p_a[k] + mb * src.position[k]) * inv);
    let vel = std::array::from_fn(|k| (ma * v_a[k] + mb * src.velocity[k]) * inv);
    let travel = std::array::from_fn(|k| (ma * dst.travel[k] + mb * src.travel[k]) * inv);
    let spin = std::array::from_fn(|k| (ma * dst.spin[k] + mb * src.spin[k]) * inv);
    let moisture = (va * dst.moisture + vb * src.moisture) / (va + vb);
    let orient = dst.orientation;
    let mut out = Grain::new(pos, vel, volumes);
    out.travel = travel;
    out.spin = spin;
    out.orientation = orient;
    out.moisture = moisture;
    let three = f64::from(3u8);
    let dv_a = sub(v_a, vel);
    let dv_b = sub(src.velocity, vel);
    let var = (ma * (dst_scatter * dst_scatter + dot(dv_a, dv_a) / three)
        + mb * (src_scatter * src_scatter + dot(dv_b, dv_b) / three))
        * inv;
    let scatter = var.sqrt().max(dst_scatter.min(src_scatter));
    if crumbs {
        let bulk = out.mass() / out.volume();
        let d = (2. * (ma * r_a + mb * src.solid_radius()) * inv).max(blown::GRAIN_M);
        let (strip, arc) = span_patch(
            strip_a,
            arc_a,
            src.source_strip_m(),
            src.source_arc_m(),
            sub(src.position, p_a),
        );
        out.crumble(d, bulk);
        out = out.over(strip, arc, scatter);
    }
    *dst = out;
    scatter
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Debris {
    #[cfg(test)]
    #[serde(skip)]
    sweeps: usize,
    pub budget: SoilBudget,
    pub roost: roost::RoostParams,
    pub soil: oxel_soil::SoilParams,
    flakes: Vec<Flakes>,
    pub emission_offset: f64,
    drops: Vec<DropItem>,
    falls: Vec<Fall>,
    clouds: Vec<Cloud>,
    /// Excess soil queued to lay directly onto the ground at the start of the next tick.
    grounding: Vec<(Location, Grain)>,
    /// Reusable scratch buffers for `Cloud::fly` to avoid per-frame allocations.
    #[serde(skip)]
    flown: Vec<Flown>,
    #[serde(skip)]
    sums: Vec<CloudBatch>,
    /// Last known focus point (vehicle position) for retiring distant tail parcels.
    focus: Location,
    /// Water on the truck.
    film: film::Film,
    /// Liquid shed by the pickup's panels in this step, already in flight.
    #[serde(skip)]
    pub(crate) runoff: crate::Discharge,
    pub(crate) haze: Haze,
    pub(crate) flow: Flow,
    /// The jets that blow during this tick.
    #[serde(skip)]
    pub(crate) gusts: Vec<Reach>,
    /// Of each vehicle, by the number of its first wheel.
    wakes: BTreeMap<usize, haze::Wake>,
    pub(crate) loan: crate::jet::Loan,
    tails: Vec<Tail>,
    laid: Vec<Laid>,
    /// What the wheels hold between two lumps, by their numbers.
    scoops: Vec<roost::Scoop>,
    #[serde(skip)]
    reactions: Vec<Reactions>,
    /// Where the body of the truck stood at the end of the last tick, and how.
    stood: Option<(Location, [f64; 4])>,
    pub(crate) others: crate::others::Others,
    pub particles: sight::Sight,
    /// All that went up so far.
    pub(crate) aloft: crate::Aloft,
    /// Lumps thrown so far, which numbers them.
    serial: u32,
    #[cfg(test)]
    #[serde(skip)]
    low_flights: usize,
    /// Base wheel index for a bounded wave worker's local `scoops` slice.
    #[serde(skip)]
    pub(crate) scoop_offset: usize,
    /// Deferred RNG-ordered debris emissions recorded during a parallel vehicle wave.
    #[serde(skip)]
    defer: Option<Vec<roost::DeferredDebris>>,
}

pub(crate) fn receiver(map: &mut Atlas, p: Location) -> (usize, usize) {
    let k = tile(p.cell);
    if let Some((t, i)) = map.index(p.cell)
        && map.patches[t].active
        && map.patches[t].level == 0
    {
        return (t, i);
    }
    let t = map.ensure(k, 0);
    map.replan = true;
    (t, map.patches[t].index(p.cell))
}

/// The same for what falls into water. A pool takes it in cells as wide as they
/// are, so that no drop makes a tile of the open lake fine.
fn pool(map: &mut Atlas, p: Location) -> (usize, usize) {
    let known = map.index(p.cell).filter(|&(t, _)| map.patches[t].active);
    if let Some((t, i)) = known.filter(|&(t, i)| map.patches[t].data[i].env.water.depth > FILM) {
        return (t, i);
    }
    let (t, i) = receiver(map, p);
    // A tile that nobody computed stays for a moment, for what comes next.
    if known.is_none() {
        map.patches[t].rouse();
    }
    (t, i)
}

/// Read through the exact residual surface during flight. Only a real
/// landing should allocate a disconnected patch or change its resolution.
fn landing(map: &mut Atlas, p: Location, foot: f64, water: bool) -> Option<(usize, usize)> {
    let surface =
        |c: &crate::ground::GroundCell| if water { c.env.head() } else { c.env.water.bed };
    if let Some((t, i)) = map.index(p.cell) {
        let tile = &map.patches[t];
        if tile.active && tile.level == 0 {
            return (foot <= surface(&tile.data[i])).then_some((t, i));
        }
    }
    (foot <= map.read(p.cell, surface)).then(|| {
        if water {
            pool(map, p)
        } else {
            receiver(map, p)
        }
    })
}

impl Tail {
    /// None when the population was too flat to leave anything behind.
    fn of(seen: Particle) -> Option<Self> {
        let half = |v: [f32; 3]| 0.5 * f64::from(v[1]).abs();
        let top = half(seen.strip) + half(seen.arc) + half(seen.fan) + 2. * f64::from(seen.scatter);
        let fall = (-seen.velocity[1]).max(0.);
        let left = 2. * top / (fall + (fall * fall + 2. * G * top).sqrt()).max(1e-9);
        (top > 0.01).then_some(Self { seen, left })
    }
    fn fall(&mut self, dt: f64) -> bool {
        self.left -= dt;
        let p = &mut self.seen;
        p.pace = single(p.velocity);
        p.position = p.position.translated(scale(p.velocity, dt));
        p.velocity[1] -= G * dt;
        p.age_s += dt as f32;
        self.left > 0.
    }
}

/// Thickness of unpaved soil and snow available for a landed piece to bed into, m.
fn loose_cover(map: &Atlas, p: Location) -> f64 {
    map.read(p.cell, |c| {
        (1. - c.asphalt).clamp(0., 1.) * (c.layer.depth() + c.env.snow_depth)
    })
}

/// Base bilinear quad and inclusive quad index span covering `p` plus `footprint`.
fn footprint_quads(p: Location, footprint: [f64; 4]) -> (Location, i128, i128, i128, i128) {
    let base = crate::atlas::lower(p);
    let [min_x, max_x, min_z, max_z] = footprint;
    let ix_min = ((base.local[0] + min_x) / crate::CELL).floor() as i128;
    let ix_max = ((base.local[0] + max_x) / crate::CELL).floor() as i128;
    let iz_min = ((base.local[2] + min_z) / crate::CELL).floor() as i128;
    let iz_max = ((base.local[2] + max_z) / crate::CELL).floor() as i128;
    (base, ix_min, ix_max, iz_min, iz_max)
}

/// Revision token covering every cell read by [`support_height`] for `p` and `footprint`.
fn footprint_state(
    map: &Atlas,
    p: Location,
    footprint: [f64; 4],
) -> Option<crate::atlas::HeightState> {
    let (base, ix_min, ix_max, iz_min, iz_max) = footprint_quads(p, footprint);
    let lo = [base.cell[0] + ix_min, base.cell[1] + iz_min];
    let hi = [base.cell[0] + ix_max + 1, base.cell[1] + iz_max + 1];
    map.height_state(lo, hi)
}

/// Maximum `h_v - y_tri` over all drawn triangles whose XZ projection covers grid vertex `(pu, pv)`.
fn support_at_grid_vertex(
    pu: f64,
    pv: f64,
    h_v: f64,
    uv_y: &[[f64; 3]; 42],
    faces: &[[u8; 3]; 80],
) -> f64 {
    let mut best = f64::NEG_INFINITY;
    for &[ia, ib, ic] in faces {
        let [au, av, ay] = uv_y[ia as usize];
        let [bu, bv, by] = uv_y[ib as usize];
        let [cu, cv, cy] = uv_y[ic as usize];
        if pu < au.min(bu).min(cu)
            || pu > au.max(bu).max(cu)
            || pv < av.min(bv).min(cv)
            || pv > av.max(bv).max(cv)
        {
            continue;
        }
        let det = (bu - au) * (cv - av) - (cu - au) * (bv - av);
        if det.abs() <= 1e-12 {
            continue;
        }
        let w1 = ((pu - au) * (cv - av) - (cu - au) * (pv - av)) / det;
        let w2 = ((bu - au) * (pv - av) - (pu - au) * (bv - av)) / det;
        let w0 = 1. - w1 - w2;
        if w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9 {
            best = best.max(h_v - (w0 * ay + w1 * by + w2 * cy));
        }
    }
    best
}

/// Cell-height stencil under a resting stone: inline 4x4 buffer in the common case,
/// bounded heap spill up to 16x16 cells for wide footprints, and direct atlas reads above
/// that without unbounded allocation.
enum BedCells<'a> {
    Inline([f64; 16]),
    Spill(Vec<f64>),
    Direct(&'a Atlas),
}

struct BedStencil<'a> {
    origin: [i128; 2],
    ix_min: i128,
    ix_max: i128,
    iz_min: i128,
    iz_max: i128,
    nx: usize,
    nz: usize,
    cells: BedCells<'a>,
}

impl<'a> BedStencil<'a> {
    const MAX_SPILL: usize = 256;

    fn load(
        map: &'a Atlas,
        origin: [i128; 2],
        ix_min: i128,
        ix_max: i128,
        iz_min: i128,
        iz_max: i128,
    ) -> Self {
        let nx = (ix_max - ix_min + 2) as usize;
        let nz = (iz_max - iz_min + 2) as usize;
        let cells = if nx <= 4 && nz <= 4 {
            let mut grid = [0_f64; 16];
            for kz in 0..nz {
                let cz = origin[1] + iz_min + kz as i128;
                for kx in 0..nx {
                    let cx = origin[0] + ix_min + kx as i128;
                    grid[kz * nx + kx] = map.read([cx, cz], |c| c.env.water.bed);
                }
            }
            BedCells::Inline(grid)
        } else if nx.saturating_mul(nz) <= Self::MAX_SPILL {
            let mut grid = vec![0_f64; nx * nz];
            for kz in 0..nz {
                let cz = origin[1] + iz_min + kz as i128;
                for kx in 0..nx {
                    let cx = origin[0] + ix_min + kx as i128;
                    grid[kz * nx + kx] = map.read([cx, cz], |c| c.env.water.bed);
                }
            }
            BedCells::Spill(grid)
        } else {
            BedCells::Direct(map)
        };
        Self {
            origin,
            ix_min,
            ix_max,
            iz_min,
            iz_max,
            nx,
            nz,
            cells,
        }
    }

    fn slice(&self) -> Option<&[f64]> {
        match &self.cells {
            BedCells::Inline(g) => Some(&g[..self.nx * self.nz]),
            BedCells::Spill(g) => Some(g),
            BedCells::Direct(_) => None,
        }
    }

    fn cell(&self, gx: i128, gz: i128) -> f64 {
        if let Some(grid) = self.slice() {
            let kx = (gx - self.ix_min) as usize;
            let kz = (gz - self.iz_min) as usize;
            return grid[kz * self.nx + kx];
        }
        let BedCells::Direct(map) = self.cells else {
            unreachable!()
        };
        map.read([self.origin[0] + gx, self.origin[1] + gz], |c| {
            c.env.water.bed
        })
    }

    fn quad(&self, qx: i128, qz: i128) -> [f64; 4] {
        let qx = qx.clamp(self.ix_min, self.ix_max);
        let qz = qz.clamp(self.iz_min, self.iz_max);
        if let Some(grid) = self.slice() {
            let kx = (qx - self.ix_min) as usize;
            let kz = (qz - self.iz_min) as usize;
            let r0 = kz * self.nx + kx;
            let r1 = r0 + self.nx;
            return [grid[r0], grid[r0 + 1], grid[r1], grid[r1 + 1]];
        }
        [
            self.cell(qx, qz),
            self.cell(qx + 1, qz),
            self.cell(qx, qz + 1),
            self.cell(qx + 1, qz + 1),
        ]
    }

    fn sample_uv(&self, u: f64, v: f64) -> f64 {
        let qx = (u.floor() as i128).clamp(self.ix_min, self.ix_max);
        let qz = (v.floor() as i128).clamp(self.iz_min, self.iz_max);
        let fx = (u - qx as f64).clamp(0., 1.);
        let fz = (v - qz as f64).clamp(0., 1.);
        let [h00, h10, h01, h11] = self.quad(qx, qz);
        (1. - fx) * (1. - fz) * h00 + fx * (1. - fz) * h10 + (1. - fx) * fz * h01 + fx * fz * h11
    }

    fn is_planar(&self) -> bool {
        let Some(grid) = self.slice() else {
            return false;
        };
        let (h00, dx, dz) = (grid[0], grid[1] - grid[0], grid[self.nx] - grid[0]);
        for kz in 0..self.nz {
            for kx in 0..self.nx {
                if (grid[kz * self.nx + kx] - (h00 + dx * kx as f64 + dz * kz as f64)).abs() > 1e-12
                {
                    return false;
                }
            }
        }
        true
    }
}

/// Centre bed height and exact hard-ground resting centre height for a rotated drawn mesh.
///
/// Shares one solver across all footprint widths: an inline 4x4 cell buffer in the common
/// case, a bounded spill up to 16x16 cells for wide footprints, and direct atlas reads above
/// that. Coplanar stencils (flat beds and planar slopes, including across seams) return after
/// checking the 42 corners; non-coplanar stencils stream each drawn edge across crossed
/// bilinear quads to catch grid-line crossings and concave twisted-quad arches, then check
/// cell-centre grid vertices lying under any drawn triangle.
fn support_height(
    map: &Atlas,
    p: Location,
    corners: &[glam::Vec3; 42],
    footprint: [f64; 4],
) -> (f64, f64) {
    let (base, ix_min, ix_max, iz_min, iz_max) = footprint_quads(p, footprint);
    let stencil = BedStencil::load(map, base.cell, ix_min, ix_max, iz_min, iz_max);
    let u0 = base.local[0] / crate::CELL;
    let v0 = base.local[2] / crate::CELL;
    let uv_y: [[f64; 3]; 42] = std::array::from_fn(|i| {
        let c = corners[i];
        [
            u0 + f64::from(c.x) / crate::CELL,
            v0 + f64::from(c.z) / crate::CELL,
            f64::from(c.y),
        ]
    });
    let bed = stencil.sample_uv(u0, v0);
    let mut support = f64::NEG_INFINITY;
    for &[u, v, y] in &uv_y {
        support = support.max(stencil.sample_uv(u, v) - y);
    }
    if stencil.is_planar() {
        return (bed, support);
    }
    let mesh = crate::stone::fine_mesh();
    // Stream each drawn edge across crossed bilinear quads to evaluate every grid-line
    // crossing and every concave-down twisted-quad interior arch for any footprint width.
    for &[ia, ib] in &mesh.edges {
        let [ua, va, ya] = uv_y[ia as usize];
        let [ub, vb, yb] = uv_y[ib as usize];
        let (du, dv, dy) = (ub - ua, vb - va, yb - ya);
        let step_x: i128 = if du > 1e-12 {
            1
        } else if du < -1e-12 {
            -1
        } else {
            0
        };
        let step_z: i128 = if dv > 1e-12 {
            1
        } else if dv < -1e-12 {
            -1
        } else {
            0
        };
        let mut qx = if step_x < 0 && ua == ua.floor() {
            ua as i128 - 1
        } else {
            ua.floor() as i128
        };
        let mut qz = if step_z < 0 && va == va.floor() {
            va as i128 - 1
        } else {
            va.floor() as i128
        };
        let mut t0 = 0.;
        loop {
            let next_x = match step_x {
                1 => (((qx + 1) as f64 - ua) / du).clamp(t0, 1.),
                -1 => ((qx as f64 - ua) / du).clamp(t0, 1.),
                _ => 1.,
            };
            let next_z = match step_z {
                1 => (((qz + 1) as f64 - va) / dv).clamp(t0, 1.),
                -1 => ((qz as f64 - va) / dv).clamp(t0, 1.),
                _ => 1.,
            };
            let t1 = next_x.min(next_z);
            let qx_c = qx.clamp(ix_min, ix_max);
            let qz_c = qz.clamp(iz_min, iz_max);
            let [h00, h10, h01, h11] = stencil.quad(qx_c, qz_c);
            let eval = |t: f64| {
                let fx = (ua + t * du - qx_c as f64).clamp(0., 1.);
                let fz = (va + t * dv - qz_c as f64).clamp(0., 1.);
                let h = (1. - fx) * (1. - fz) * h00
                    + fx * (1. - fz) * h10
                    + (1. - fx) * fz * h01
                    + fx * fz * h11;
                h - (ya + t * dy)
            };
            let p1 = eval(t1);
            support = support.max(p1);
            let dt_seg = t1 - t0;
            if dt_seg > 1e-12 && step_x != 0 && step_z != 0 {
                let twist = h00 - h10 - h01 + h11;
                let a = twist * du * dv * dt_seg * dt_seg;
                if a < -1e-12 {
                    let p0 = eval(t0);
                    let s_star = 0.5 - (p1 - p0) / (2. * a);
                    if (0. ..1.).contains(&s_star) {
                        support = support.max(eval(t0 + s_star * dt_seg));
                    }
                }
            }
            if t1 >= 1. {
                break;
            }
            if next_x <= next_z {
                qx += step_x;
            }
            if next_z <= next_x {
                qz += step_z;
            }
            t0 = t1;
        }
    }
    // Cell-centre grid vertices strictly inside the footprint under any drawn triangle.
    for gx in (ix_min + 1)..=ix_max {
        for gz in (iz_min + 1)..=iz_max {
            let h_v = stencil.cell(gx, gz);
            support = support.max(support_at_grid_vertex(
                gx as f64,
                gz as f64,
                h_v,
                &uv_y,
                &mesh.faces,
            ));
        }
    }
    (bed, support)
}

impl Laid {
    const LIES_S: f64 = 2.5;
    const SINKS_S: f64 = 1.5;
    /// Fall speed of a wet clod or a stone of 1 to 3 cm in water, and good
    /// enough for one that loses its footing.
    const DROPS_MPS: f64 = 1.;
    /// Share of a piece's drawn lower span that embeds into loose soil or snow.
    const EMBED_SHARE: f64 = 0.25;
    fn new(mut seen: Particle) -> Self {
        (seen.velocity, seen.angular_velocity) = ([0.; 3], [0.; 3]);
        // Neighbours that fell together do not go together.
        let part = f64::from(seen.id.wrapping_mul(0x9e37_79b9) >> 16) / 65536.;
        Self {
            seen,
            left: Self::SINKS_S + Self::LIES_S * (0.5 + part),
            bed: f64::NAN,
            bed_state: None,
            support_y: 0.,
            loose_depth: 0.,
            span: None,
            footprint: [0.; 4],
        }
    }
    fn lie(&mut self, map: &Atlas, dt: f64) {
        let before = self.left;
        self.left -= dt;
        let fresh = self.span.is_none();
        let mut corners_cache = None;
        let (bottom, top) = *self.span.get_or_insert_with(|| {
            let corners =
                crate::stone::corners(self.seen.id, self.seen.solid_radius, self.seen.orientation);
            let (span, footprint) = crate::stone::bounds(&corners);
            self.footprint = footprint;
            corners_cache = Some(corners);
            span
        });
        let p = &mut self.seen.position;
        let height = p.local[1];
        // Tyres, tools, weather and tracks may lower or tilt the ground under it.
        // Skip re-probing when every bilinear corner's live/retired revision state is unchanged.
        let probe = if self.bed.is_nan() || fresh {
            Some(footprint_state(map, *p, self.footprint))
        } else if (before * 8.).floor() != (self.left * 8.).floor() {
            let state = footprint_state(map, *p, self.footprint);
            (state.is_none() || self.bed_state != state).then_some(state)
        } else {
            None
        };
        if let Some(state) = probe {
            let corners = corners_cache.unwrap_or_else(|| {
                crate::stone::corners(self.seen.id, self.seen.solid_radius, self.seen.orientation)
            });
            let (bed, support_y) = support_height(map, *p, &corners, self.footprint);
            self.bed = bed;
            self.support_y = support_y;
            self.loose_depth = loose_cover(map, *p);
            self.bed_state = state;
        }
        let embed = (Self::EMBED_SHARE * bottom).min(self.loose_depth);
        let target = self.support_y - embed;
        if self.left >= Self::SINKS_S {
            let step = Self::DROPS_MPS * dt;
            p.local[1] += (target - p.local[1]).clamp(-step, step);
        } else {
            let over = (p.local[1] - target).max(0.);
            p.local[1] -= over.min(Self::DROPS_MPS * dt);
            let span = (top + (self.support_y - self.bed).max(bottom))
                .max(2. * f64::from(self.seen.solid_radius));
            p.local[1] -= span * dt / Self::SINKS_S;
        }
        self.seen.pace = [0., ((p.local[1] - height) / dt) as f32, 0.];
    }
}

fn single(v: [f64; 3]) -> [f32; 3] {
    v.map(|x| x as f32)
}

/// How the renderer sees a grain. The spread of a population comes from the
/// turning of the tyre along its arc, so both belong to the same coordinate.
fn picture(g: &Grain, position: Location, tag: Tag) -> Particle {
    let arc = add(g.source_arc_m(), scale(g.spread_m(), 12_f64.sqrt()));
    Particle {
        position,
        orientation: g.orientation,
        velocity: g.velocity,
        angular_velocity: g.spin,
        drift: single(tag.free.drift(g.position)),
        radius: g.radius() as f32,
        solid_radius: g.solid_radius() as f32,
        solid_count: g.solid_count() as f32,
        mineral_area: g.mineral_area().map(|s| s as f32),
        strip: single(g.source_strip_m()),
        arc: single(arc),
        scatter: g.scatter_m() as f32,
        moisture: g.moisture as f32,
        material: mineral(g.volumes),
        id: tag.id,
        age_s: tag.age as f32,
        ..Default::default()
    }
}

impl Debris {
    pub(crate) fn number(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }
    /// That of the vehicle on which a wheel is.
    fn wake(&self, wheel: usize) -> haze::Wake {
        let last = self.wakes.range(..=wheel).next_back();
        last.map_or_else(haze::Wake::default, |(_, wake)| *wake)
    }
    pub fn shed_snow(&mut self, anchor: Location, r: oxel_vehicle::Cargo) {
        if let Some(log) = &mut self.defer {
            log.push(roost::DeferredDebris::ShedSnow {
                emission_offset: self.emission_offset,
                origin: anchor,
                cargo: r,
            });
            return;
        }
        self.shed_snow_from(anchor, r, Leaves::default());
    }
    fn shed_snow_from(&mut self, mut anchor: Location, mut r: oxel_vehicle::Cargo, leaves: Leaves) {
        r.point[1] += std::mem::take(&mut anchor.local[1]);
        let burst = self.wake(r.wheel).burst((r.wheel & 1) as u32);
        let r = self.grind(anchor, r, burst);
        let id = self.number();
        let before = self.flakes.len();
        Flakes::shatter(
            anchor,
            r,
            id,
            self.emission_offset,
            leaves,
            &self.soil,
            &mut self.flakes,
        );
        self.aloft.pieces += (self.flakes.len() - before) as u64;
    }
    pub fn airborne_snow(&self) -> f64 {
        let held = self.scoops.iter().map(roost::Scoop::snow_kg).sum::<f64>();
        0.001
            * (self.flakes.iter().map(|f| f.cargo.snow_kg).sum::<f64>()
                + self.haze.snow_kg()
                + held)
    }
    pub fn splash(&mut self, mut origin: Location, mut drop: Spray) -> bool {
        if let Some(log) = &mut self.defer {
            log.push(roost::DeferredDebris::Splash {
                emission_offset: self.emission_offset,
                origin,
                drop,
            });
            return true;
        }
        drop.position[1] += std::mem::take(&mut origin.local[1]);
        let id = self.number();
        if drop.drop_diameter() < haze::FINEST_DROP_M {
            self.haze.mist(origin, drop, id, self.emission_offset);
        } else {
            self.drops
                .push(DropItem::new(origin, drop, None, self.emission_offset, id));
        }
        true
    }
    /// Water that a tyre has parted and that is still joined.
    pub fn launch(&mut self, mut origin: Location, mut water: Spray, sheet: Sheet) {
        if let Some(log) = &mut self.defer {
            log.push(roost::DeferredDebris::Launch {
                emission_offset: self.emission_offset,
                origin,
                water,
                sheet,
            });
            return;
        }
        water.position[1] += std::mem::take(&mut origin.local[1]);
        let id = self.number();
        self.drops.push(DropItem::new(
            origin,
            water,
            Some(sheet),
            self.emission_offset,
            id,
        ));
    }
    /// The same for water that the deep only lends.
    pub fn lend(&mut self, origin: Location, water: Spray, sheet: Sheet) {
        self.launch(origin, water, sheet);
        if let Some(d) = self.drops.last_mut() {
            d.lent = true;
        }
    }
    /// Flying soil parcels across all clouds.
    pub fn soil_in_flight(&self) -> usize {
        self.clouds.iter().map(|c| c.grains.len()).sum()
    }
    pub(crate) fn has_spent_tags(&self) -> bool {
        self.clouds.iter().any(|c| c.tags.iter().any(|t| t.spent))
    }
    pub(crate) fn spent_tags(&self) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for (ci, cloud) in self.clouds.iter().enumerate() {
            for (gi, tag) in cloud.tags.iter().enumerate() {
                if tag.spent {
                    out.push((ci as u32, gi as u32));
                }
            }
        }
        out
    }
    pub(crate) fn restore_spent_tags(&mut self, spent: &[(u32, u32)]) -> std::io::Result<()> {
        for &(ci, gi) in spent {
            let Some(tag) = self
                .clouds
                .get_mut(ci as usize)
                .and_then(|c| c.tags.get_mut(gi as usize))
            else {
                return Err(crate::checkpoint::invalid("spent debris tag out of bounds"));
            };
            tag.spent = true;
        }
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn cloud_grains(&self) -> Vec<(Grain, bool)> {
        self.clouds
            .iter()
            .flat_map(|c| c.grains.iter().copied().zip(c.tags.iter().map(|t| t.spent)))
            .collect()
    }
    #[cfg(test)]
    pub(crate) fn serial_count(&self) -> u32 {
        self.serial
    }
    #[cfg(test)]
    pub(crate) fn advance_clouds_ballistic(&mut self, dt: f64) {
        for c in &mut self.clouds {
            c.around = None;
            for (g, t) in c.grains.iter_mut().zip(&mut c.tags) {
                for k in 0..3 {
                    g.position[k] += g.velocity[k] * dt;
                }
                t.age += dt;
            }
        }
    }
    /// Queue excess soil to be laid back onto the ground at the start of the next tick.
    fn ground(&mut self, mut anchor: Location, mut g: Grain) {
        if g.volume() <= 0. {
            return;
        }
        g.position[1] += std::mem::take(&mut anchor.local[1]);
        self.grounding.push((anchor, g));
    }
    /// Retire one aged or distant parcel to make room for fresh near-focus ejecta.
    fn retire_aged(&mut self) -> bool {
        let fresh = self.budget.fresh_s;
        let far_m = 2. * 10.;
        let mut best: Option<(usize, usize, f64)> = None;
        for (ci, c) in self.clouds.iter().enumerate() {
            let offset = c.origin.relative_to(self.focus);
            for (gi, (g, tag)) in c.grains.iter().zip(&c.tags).enumerate() {
                let d = norm(add(g.position, offset));
                if tag.age > fresh || d > far_m {
                    let score = tag.age + d / 10.;
                    if best.is_none_or(|(_, _, s)| score > s) {
                        best = Some((ci, gi, score));
                    }
                }
            }
        }
        let Some((ci, gi, _)) = best else {
            return false;
        };
        let c = &mut self.clouds[ci];
        let origin = c.origin;
        let g = c.grains.swap_remove(gi);
        c.tags.swap_remove(gi);
        c.meta.swap_remove(gi);
        self.ground(origin, g);
        true
    }
    /// Put one piece or one ready population in flight.
    pub fn throw(&mut self, anchor: Location, g: Grain) {
        self.throw_spent(anchor, g, false);
    }
    /// Put one piece in flight, marking whether it was already shed from a coated body.
    pub(crate) fn throw_spent(&mut self, anchor: Location, g: Grain, spent: bool) {
        self.throw_at_spent(anchor, g, self.emission_offset, spent);
    }
    /// The same `birth` seconds into the tick.
    #[cfg(test)]
    fn throw_at(&mut self, anchor: Location, g: Grain, birth: f64) {
        self.throw_at_spent(anchor, g, birth, false);
    }
    fn throw_at_spent(&mut self, anchor: Location, g: Grain, birth: f64, spent: bool) {
        let band = if g.solid_count() <= 1. {
            0
        } else if 2. * g.solid_radius() >= self.budget.coarse_m {
            1
        } else {
            2
        };
        self.throw_with_spent(
            anchor,
            g,
            birth,
            ParcelMeta {
                scatter_mps: 0.,
                band,
            },
            self.budget.burst.max(self.budget.steady),
            spent,
        );
    }
    /// Put one piece in flight with explicit scatter metadata and ceiling.
    fn throw_with(
        &mut self,
        anchor: Location,
        g: Grain,
        birth: f64,
        meta: ParcelMeta,
        limit: usize,
    ) {
        self.throw_with_spent(anchor, g, birth, meta, limit, false);
    }
    fn throw_with_spent(
        &mut self,
        mut anchor: Location,
        mut g: Grain,
        birth: f64,
        meta: ParcelMeta,
        limit: usize,
        spent: bool,
    ) {
        if self.soil_in_flight() >= limit && !self.retire_aged() {
            self.ground(anchor, g);
            return;
        }
        g.position[1] += std::mem::take(&mut anchor.local[1]);
        self.aloft.pieces += 1;
        let mut tag = Tag {
            id: self.number(),
            age: 0.,
            birth,
            rides: Ride::default(),
            free: Vacuum::new(g.position, g.velocity),
            spent,
        };
        if let Some(c) = self.clouds.iter_mut().find(|c| {
            c.origin
                .cell
                .iter()
                .zip(anchor.cell)
                .all(|(a, b)| a.abs_diff(b) < 4096)
        }) {
            let offset = anchor.relative_to(c.origin);
            g.position = add(g.position, offset);
            tag.free = Vacuum::new(g.position, g.velocity);
            c.around = None;
            c.grains.push(g);
            c.tags.push(tag);
            c.meta.push(meta);
        } else {
            self.clouds.push(Cloud {
                origin: anchor,
                grains: vec![g],
                tags: vec![tag],
                meta: vec![meta],
                around: None,
            });
        }
    }
    /// Put a piece in flight while near budget, merging with a recent same-tick
    /// neighbour of the same size band while preserving full 3D velocity scatter.
    fn throw_budgeted(
        &mut self,
        anchor: Location,
        g: Grain,
        birth: f64,
        meta: ParcelMeta,
        pressure: f64,
        limit: usize,
    ) {
        if g.volume() <= 0. {
            return;
        }
        let full = self.soil_in_flight() >= limit;
        if meta.band > 0 || full {
            let merge_r = if full {
                2.
            } else {
                0.25 + (1. - 0.25) * pressure
            };
            let mut probe = g;
            let mut norm_anchor = anchor;
            probe.position[1] += std::mem::take(&mut norm_anchor.local[1]);
            if let Some(c) = self.clouds.iter_mut().find(|c| {
                c.origin
                    .cell
                    .iter()
                    .zip(norm_anchor.cell)
                    .all(|(a, b)| a.abs_diff(b) < 4096)
            }) {
                let offset = norm_anchor.relative_to(c.origin);
                probe.position = add(probe.position, offset);
                let start = c.grains.len().saturating_sub(32);
                for k in (start..c.grains.len()).rev() {
                    if c.tags[k].age > 0. || c.tags[k].spent || c.meta[k].band != meta.band {
                        continue;
                    }
                    if norm(sub(c.grains[k].position, probe.position)) <= merge_r {
                        c.around = None;
                        let s = merge_grain(
                            &mut c.grains[k],
                            c.meta[k].scatter_mps,
                            &probe,
                            meta.scatter_mps,
                        );
                        c.meta[k].scatter_mps = s;
                        c.tags[k].free = Vacuum::new(c.grains[k].position, c.grains[k].velocity);
                        return;
                    }
                }
            }
        }
        self.throw_with(anchor, g, birth, meta, limit);
    }
    /// Break a lump that covered `area` m² of a tyre and throw every piece.
    /// What rode on rubber leaves with little random motion, by assumption.
    /// Spread of the speeds with which pieces of one lump leave the rubber.
    /// Each loses its grip at its own moment while the wheel turns on.
    const LETS_GO: f64 = 0.15;
    pub fn tear(&mut self, anchor: Location, lump: Grain, tread: TreadRelease, area: f64) {
        if let Some(log) = &mut self.defer {
            log.push(roost::DeferredDebris::Tear {
                emission_offset: self.emission_offset,
                origin: anchor,
                lump,
                tread,
                area,
            });
            return;
        }
        self.burst_mode(
            anchor,
            lump,
            tread,
            area,
            Self::LETS_GO,
            Leaves::default(),
            false,
        );
    }
    /// Build a lightweight per-vehicle debris state for a parallel wave worker.
    pub(crate) fn make_worker(&self, first: usize, wheel_count: usize) -> Self {
        let mut wakes = BTreeMap::new();
        if let Some(&wake) = self.wakes.get(&first) {
            wakes.insert(first, wake);
        }
        let end = (first + wheel_count).min(self.scoops.len());
        let scoops = if first < end {
            self.scoops[first..end].to_vec()
        } else {
            Vec::new()
        };
        Self {
            budget: self.budget,
            roost: self.roost,
            soil: self.soil,
            flow: self.flow,
            wakes,
            scoops,
            scoop_offset: first,
            defer: Some(Vec::new()),
            ..Self::default()
        }
    }
    /// Merge one worker's local scoops and replay its deferred emissions in wheel order.
    pub(crate) fn commit_worker(
        &mut self,
        first: usize,
        mut worker: Self,
        trace: &mut crate::Diagnostics,
    ) {
        if !worker.scoops.is_empty() {
            let need = first + worker.scoops.len();
            if self.scoops.len() < need {
                self.scoops.resize(need, roost::Scoop::default());
            }
            self.scoops[first..need].copy_from_slice(&worker.scoops);
        }
        if let Some(events) = worker.defer.take() {
            self.replay_deferred(events, trace);
        }
        if let Some(wake) = worker.wakes.remove(&first) {
            self.wakes.insert(first, wake);
        }
        self.emission_offset = worker.emission_offset;
    }
    fn burst(
        &mut self,
        anchor: Location,
        lump: Grain,
        tread: TreadRelease,
        area: f64,
        loose: f64,
        leaves: Leaves,
    ) {
        self.burst_mode(anchor, lump, tread, area, loose, leaves, false);
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument describes a distinct release property"
    )]
    fn burst_mode(
        &mut self,
        anchor: Location,
        lump: Grain,
        tread: TreadRelease,
        area: f64,
        loose: f64,
        leaves: Leaves,
        is_blast: bool,
    ) {
        let in_flight = self.soil_in_flight();
        let limit = if is_blast {
            self.budget.burst.max(self.budget.steady)
        } else {
            self.budget.steady
        };
        let taper = if is_blast {
            self.budget.blast_taper.min(limit)
        } else {
            self.budget.taper.min(limit)
        };
        let launch_scatter = loose * norm(lump.velocity);
        let seed = self.number();
        let pieces = lump.shatter_with(tread, area, loose, seed, &self.soil.breakup);
        if in_flight < taper {
            for mut g in pieces {
                let mut birth = self.emission_offset;
                if leaves.over > 0. && g.solid_count() <= 1. {
                    let along = dot(sub(g.position, lump.position), tread.tangent);
                    let spot = scale(tread.tangent, along);
                    let (by, hub) = leaves.late(along / tread.extent[0]);
                    g.position = add(sub(g.position, spot), hub);
                    g.velocity = sub(g.velocity, scale(cross(tread.axle, spot), tread.omega));
                    birth += by;
                }
                let crumbs = g.solid_count() > 1.;
                let band = if !crumbs {
                    0
                } else if 2. * g.solid_radius() >= self.budget.coarse_m {
                    1
                } else {
                    2
                };
                let sc = if crumbs { launch_scatter } else { 0. };
                self.throw_with(
                    anchor,
                    g,
                    birth,
                    ParcelMeta {
                        scatter_mps: sc,
                        band,
                    },
                    limit,
                );
            }
            return;
        }
        let span = limit.saturating_sub(taper).max(1) as f64;
        let pressure = (in_flight.saturating_sub(taper) as f64 / span).clamp(0., 1.);
        let default_strip = scale(tread.axle, tread.extent[1]);
        let default_arc = scale(tread.tangent, tread.extent[0]);
        let mut best_lone: Option<(Grain, f64)> = None;
        let (mut coarse, mut fine) = (Bundle::default(), Bundle::default());
        for mut g in pieces {
            let mut birth = self.emission_offset;
            let lone = g.solid_count() <= 1.;
            if leaves.over > 0. && lone {
                let along = dot(sub(g.position, lump.position), tread.tangent);
                let spot = scale(tread.tangent, along);
                let (by, hub) = leaves.late(along / tread.extent[0]);
                g.position = add(sub(g.position, spot), hub);
                g.velocity = sub(g.velocity, scale(cross(tread.axle, spot), tread.omega));
                birth += by;
            }
            if lone {
                if in_flight < limit {
                    match best_lone {
                        Some((prev, prev_birth)) if g.mass() > prev.mass() => {
                            coarse.add(&prev, prev_birth, launch_scatter);
                            best_lone = Some((g, birth));
                        }
                        None => best_lone = Some((g, birth)),
                        Some(_) => coarse.add(&g, birth, launch_scatter),
                    }
                } else {
                    coarse.add(&g, birth, launch_scatter);
                }
            } else if 2. * g.solid_radius() >= self.budget.coarse_m {
                coarse.add(&g, birth, launch_scatter);
            } else {
                fine.add(&g, birth, launch_scatter);
            }
        }
        if let Some((clod, birth)) = best_lone {
            self.throw_with(
                anchor,
                clod,
                birth,
                ParcelMeta {
                    scatter_mps: 0.,
                    band: 0,
                },
                limit,
            );
        }
        if let Some((cloud, birth, sc)) = coarse.finish(default_strip, default_arc) {
            self.throw_budgeted(
                anchor,
                cloud,
                birth,
                ParcelMeta {
                    scatter_mps: sc,
                    band: 1,
                },
                pressure,
                limit,
            );
        }
        if let Some((cloud, birth, sc)) = fine.finish(default_strip, default_arc) {
            self.throw_budgeted(
                anchor,
                cloud,
                birth,
                ParcelMeta {
                    scatter_mps: sc,
                    band: 2,
                },
                pressure,
                limit,
            );
        }
    }
    /// The same for a lump that comes loose all at once.
    pub fn blast(
        &mut self,
        anchor: Location,
        lump: Grain,
        tread: TreadRelease,
        area: f64,
        loose: f64,
    ) {
        self.burst_mode(anchor, lump, tread, area, loose, Leaves::default(), true);
    }
    pub fn step(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        chart: Location,
        truck: &mut oxel_vehicle::Vehicle,
        trace: &mut crate::Diagnostics,
        centre: Option<Location>,
    ) {
        self.runoff = crate::Discharge::default();
        self.film.begin();
        self.focus = centre.unwrap_or_else(|| chart.translated(truck.position));
        self.particles.begin();
        if !self.grounding.is_empty() {
            let mut grounding = std::mem::take(&mut self.grounding);
            for (origin, mut g) in grounding.drain(..) {
                let at = g.position;
                lay(&mut g, at, origin, map);
            }
            self.grounding = grounding;
        }
        let mut tails = std::mem::take(&mut self.tails);
        tails.retain_mut(|t| t.fall(dt));
        let mut laid = std::mem::take(&mut self.laid);
        // Hundreds of them look at ground that may be far from the finest tiles.
        crate::workers::each(&mut laid, 16, |_, p| p.lie(map, dt));
        laid.retain(|p| p.left > 0.);
        let gusts = std::mem::take(&mut self.gusts);
        let flying = !(self.flakes.is_empty()
            && self.drops.is_empty()
            && self.falls.is_empty()
            && self.film.is_empty()
            && self.clouds.is_empty());
        let before = self.stood;
        self.stood = centre.is_none().then_some((self.focus, truck.orientation));
        if !flying && self.haze.coast(dt, self.flow) {
            self.others.remember();
            self.finish(tails, laid);
            return;
        }
        #[cfg(test)]
        {
            self.sweeps += 1;
        }
        let (mut shell, sweep) = (
            Shell::new(truck, chart, dt).stood(before),
            Sweep::among(truck, self.others.around(chart, dt)),
        );
        if centre.is_some() {
            shell.omit();
        }
        let mut reactions = Reactions::default();
        let sky = haze::Weather {
            flow: self.flow,
            chart,
            truck,
            gusts: &gusts,
            shell: &shell,
            sweep: &sweep,
        };
        self.haze
            .step(map, dt, &sky, &mut reactions, &mut self.particles);
        if flying {
            let air = match centre {
                Some(at) => {
                    let (bed, water) = map.bed_and_water(at);
                    Air {
                        breeze: self.flow.over(at),
                        floor: bed + water,
                        gusts: &gusts,
                    }
                }
                None => Air::of(&self.flow, chart, truck, &gusts),
            };
            snow::fly(
                &mut self.flakes,
                map,
                dt,
                &air,
                &shell,
                &sweep,
                &mut reactions,
                &mut self.particles,
                &mut tails,
                &mut laid,
            );
            for (i, blow) in self.fly_water(map, dt, &air, &shell, &sweep, truck, trace, &mut tails)
            {
                reactions.give(i, blow);
            }
            let mut flown = std::mem::take(&mut self.flown);
            let mut sums = std::mem::take(&mut self.sums);
            let budget = self.budget;
            for cloud in &mut self.clouds {
                cloud.fly(
                    map,
                    dt,
                    &air,
                    &shell,
                    &sweep,
                    &budget,
                    &mut reactions,
                    trace,
                    &mut self.particles,
                    &mut tails,
                    &mut laid,
                    &mut flown,
                    &mut sums,
                    #[cfg(test)]
                    &mut self.low_flights,
                );
            }
            self.flown = flown;
            self.sums = sums;
            self.clouds.retain(|g| !g.grains.is_empty());
        }
        reactions.apply(truck, trace);
        self.others.book(&sweep.others, reactions);
        self.finish(tails, laid);
    }
    fn finish(&mut self, tails: Vec<Tail>, mut laid: Vec<Laid>) {
        let keep = self.budget.laid;
        if laid.len() > keep {
            laid.select_nth_unstable_by(keep, |a, b| b.left.total_cmp(&a.left));
            laid.truncate(keep);
        }
        self.particles.extend(
            tails
                .iter()
                .map(|t| t.seen)
                .chain(laid.iter().map(|p| p.seen)),
        );
        self.tails = tails;
        self.laid = laid;
        self.emission_offset = 0.;
        self.aloft.puffs = self.haze.formed;
    }
    /// A round cloud of dry dirt at rest, `sigma` metres wide.
    pub(crate) fn puff(&mut self, mut origin: Location, kg: f64, diameter: f64, sigma: f64) {
        let at = [0., std::mem::take(&mut origin.local[1]), 0.];
        let id = self.number();
        let minerals = [0., 0., kg / oxel_soil::BULK_DENSITY[2], 0.];
        self.haze.place(haze::Puff {
            sigma,
            diameter,
            minerals,
            ..haze::Puff::new(origin, at, [0.; 3], id)
        });
    }
    pub(crate) fn coat_pickup(&mut self, coat: &mut oxel_coat::Coat) {
        self.film.coat(coat);
    }
    pub(crate) fn wet(&self) -> &[film::Wet] {
        &self.film.patches
    }
    /// Water in the air and on the truck, less what lies in the books of the deep, m³.
    pub fn water(&self) -> f64 {
        self.drops
            .iter()
            .map(|d| d.spray.volume * d.copies())
            .chain(self.falls.iter().map(|f| f.spray.volume))
            .sum::<f64>()
            + self.film.water()
            + self.haze.water()
            - self.loan.out
    }
    pub fn minerals(&self) -> [f64; 4] {
        let mut sum = self.haze.minerals();
        for held in &self.scoops {
            for (dst, v) in sum.iter_mut().zip(held.soil()) {
                *dst += v;
            }
        }
        for (_, g) in &self.grounding {
            for (dst, v) in sum.iter_mut().zip(g.volumes) {
                *dst += v;
            }
        }
        for group in &self.clouds {
            for g in &group.grains {
                for (dst, v) in sum.iter_mut().zip(g.volumes) {
                    *dst += v;
                }
            }
        }
        let loads = self
            .drops
            .iter()
            .map(|d| (d.copies(), &d.spray.cargo))
            .chain(self.falls.iter().map(|f| (1., &f.spray.cargo)))
            .chain(self.film.cargo().map(|c| (1., c)));
        for (n, cargo) in loads {
            for (dst, a) in sum.iter_mut().zip(cargo[4..].as_chunks::<3>().0) {
                *dst += n * a.iter().sum::<f64>();
            }
        }
        sum
    }
}

impl Cloud {
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    fn fly(
        &mut self,
        map: &mut Atlas,
        dt: f64,
        air: &Air,
        shell: &Shell,
        sweep: &Sweep,
        budget: &SoilBudget,
        reactions: &mut Reactions,
        trace: &mut crate::Diagnostics,
        particles: &mut Vec<Particle>,
        tails: &mut Vec<Tail>,
        laid: &mut Vec<Laid>,
        flown: &mut Vec<Flown>,
        sums: &mut Vec<CloudBatch>,
        #[cfg(test)] low_flights: &mut usize,
    ) {
        let origin = self.origin;
        // Old grains coexist at t=0. Newly emitted sectors are still
        // attached to their lugs then. Integrate just the time since
        // their actual substep midpoint and meet the others at t=dt.
        let old = self.tags.iter().take_while(|t| t.age > 0.).count();
        // Where each piece was, before those that met move each other apart.
        flown.clear();
        flown.extend(
            self.tags
                .iter()
                .zip(&self.grains)
                .enumerate()
                .map(|(at, (t, g))| Flown {
                    at,
                    from: g.position,
                    dt: (dt - t.birth).max(0.),
                    wind: [0.; 3],
                    flight: None,
                }),
        );
        self.around = None;
        collide_all(&mut self.grains[..old]);
        // Pieces still in the air afterwards touch nothing but the truck and
        // can go side by side. The others change the ground one by one.
        const BATCH: usize = 64;
        let batches = flown.len().div_ceil(BATCH);
        sums.clear();
        sums.resize_with(batches, CloudBatch::default);
        let breakup = map.soil.breakup;
        let (grains, ground) = (&self.grains, &*map);
        crate::workers::ranges(flown, BATCH, sums, |part| {
            let mut out = CloudBatch::default();
            for f in part {
                let mut way = Way {
                    origin,
                    dt: f.dt,
                    air,
                    shell,
                    sweep,
                    budget,
                    breakup: &breakup,
                    reactions: &mut out.reactions,
                    drag: &mut out.drag,
                    struck: false,
                    aside: [0.; 3],
                };
                let (flight, wind, low_hit) = way.flight(&grains[f.at], ground);
                if let Some(hit) = low_hit {
                    out.low_hits.push((f.at, hit));
                }
                f.wind = wind;
                f.flight = Some(flight);
            }
            out
        });
        let mut low_hits = Vec::new();
        for mut b in sums.drain(..) {
            reactions.merge(b.reactions);
            trace.solid_air_ns = add(trace.solid_air_ns, b.drag);
            low_hits.append(&mut b.low_hits);
        }
        let mut low_hit_iter = low_hits.into_iter().peekable();
        let mut kept = 0;
        let start = particles.len();
        for f in flown.drain(..) {
            let (mut grain, mut tag) = (self.grains[f.at], self.tags[f.at]);
            let (tick, dt) = (dt, f.dt);
            tag.birth = 0.;
            tag.age += dt.max(f64::MIN_POSITIVE);
            let previous = grain.position;
            let wind = if f.from == previous {
                f.wind
            } else {
                air.at(origin, f.from)
            };
            tag.free.fall(dt, wind);
            let crumbs = grain.solid_count() > 1.;
            let (mut landed, struck, aside) = match f.flight.expect("every batch flew") {
                Flight::Clear(next, struck, aside) => {
                    grain = next;
                    (false, struck, aside)
                }
                Flight::CrumbsLow {
                    next,
                    struck,
                    aside,
                    drag,
                    check_land,
                } => {
                    grain = next;
                    trace.solid_air_ns = add(trace.solid_air_ns, drag);
                    if let Some((_, hit)) = low_hit_iter.next_if(|(at, _)| *at == f.at) {
                        reactions.merge(hit);
                    }
                    let landed = if check_land {
                        let foot = grain.position[1] - grain.solid_radius();
                        if landing(map, origin.translated(grain.position), foot, true).is_some() {
                            blown::strew(&mut grain, previous, origin, map);
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    (landed, struck, aside)
                }
                Flight::Low(next, drag) => {
                    #[cfg(test)]
                    {
                        *low_flights += 1;
                    }
                    let mut way = Way {
                        origin,
                        dt,
                        air,
                        shell,
                        sweep,
                        budget,
                        breakup: &breakup,
                        reactions,
                        drag: &mut trace.solid_air_ns,
                        struck: false,
                        aside: [0.; 3],
                    };
                    (
                        if crumbs {
                            way.crumbs(&mut grain, next, drag, map)
                        } else {
                            way.piece(&mut grain, next, drag, map)
                        },
                        way.struck,
                        way.aside,
                    )
                }
            };
            tag.free = if struck {
                Vacuum::new(grain.position, grain.velocity)
            } else {
                tag.free.beside(aside)
            };
            if crumbs && tag.rides.on(struck, dt) && !landed {
                blown::strew(&mut grain, f.from, origin, map);
                landed = true;
            }
            // One that is older than the tick has come farther than in it.
            let pace = single(scale(sub(grain.position, f.from), 1. / tick.max(dt)));
            if landed {
                let position = origin.translated(grain.position);
                if crumbs {
                    tails.extend(Tail::of(Particle {
                        pace,
                        ..picture(&grain, position, tag)
                    }));
                } else if map.read(position.cell, |c| {
                    c.env.snow_depth <= 0. && c.env.water.depth <= 0.01
                }) {
                    laid.push(Laid::new(Particle {
                        pace,
                        ..picture(&grain, position, tag)
                    }));
                }
                continue;
            }
            particles.push(Particle {
                pace,
                ..Default::default()
            });
            (self.grains[kept], self.tags[kept], self.meta[kept]) = (grain, tag, self.meta[f.at]);
            kept += 1;
        }
        // A landing has to see earlier landings. The pieces still in
        // flight need only their own final state to draw their paths.
        crate::workers::each(&mut particles[start..], BATCH, |i, seen| {
            let g = &self.grains[i];
            *seen = Particle {
                pace: seen.pace,
                ..picture(g, origin.translated(g.position), self.tags[i])
            };
        });
        self.grains.truncate(kept);
        self.tags.truncate(kept);
        self.meta.truncate(kept);
    }
}

#[derive(Default)]
struct CloudBatch {
    reactions: Reactions,
    drag: [f64; 3],
    /// Panel reactions of parallelized low crumbs, merged in exact grain order during the serial pass.
    low_hits: Vec<(usize, Reactions)>,
}

/// High flights have already contributed their impulses in batch order.
/// Low flights keep the free trajectory and its drag until the serial pass
/// knows whether the previous landings have put water or ground in the way.
enum Flight {
    Clear(Grain, bool, [f64; 3]),
    /// Low crumbs already struck and confined in parallel; drag, panel reaction and ground landing
    /// are applied in exact serial grain order.
    CrumbsLow {
        next: Grain,
        struck: bool,
        aside: [f64; 3],
        drag: [f64; 3],
        check_land: bool,
    },
    Low(Grain, [f64; 3]),
}

struct Flown {
    at: usize,
    from: [f64; 3],
    dt: f64,
    wind: [f64; 3],
    flight: Option<Flight>,
}

/// One tick of flight among the truck and the ground.
struct Way<'a> {
    origin: Location,
    dt: f64,
    air: &'a Air<'a>,
    shell: &'a Shell,
    sweep: &'a Sweep,
    budget: &'a SoilBudget,
    breakup: &'a BreakupParams,
    reactions: &'a mut Reactions,
    /// Impulse given to the air.
    drag: &'a mut [f64; 3],
    /// The truck has stopped the piece.
    struck: bool,
    /// How far the middle of a crowd has moved because the truck cut it short.
    aside: [f64; 3],
}

impl Way<'_> {
    /// Fly past everything through air that moves. Drag knows only the speed
    /// against the air. Returns the impulse on it and the local wind vector.
    fn glide(&self, grain: &mut Grain) -> ([f64; 3], [f64; 3]) {
        let wind = self.air.at(self.origin, grain.position);
        let way = scale(wind, self.dt);
        grain.velocity = sub(grain.velocity, wind);
        let drag = grain.fly(self.dt);
        grain.velocity = add(grain.velocity, wind);
        grain.position = add(grain.position, way);
        grain.travel = add(grain.travel, way);
        (drag, wind)
    }
    fn flight(&mut self, grain: &Grain, map: &Atlas) -> (Flight, [f64; 3], Option<Reactions>) {
        let mut next = *grain;
        let (air, wind) = self.glide(&mut next);
        let origin = self.origin;
        let clear = |g: &Grain| {
            let (height, water) = map.bed_and_water(origin.translated(g.position));
            let foot = height + water + g.solid_radius();
            // One that comes up through water has more than air in its way.
            g.position[1] > foot + CLEAR_M && (water <= 0. || grain.position[1] > foot)
        };
        if grain.solid_count() > 1. {
            // Crumbs ascending through water must roll serially; all other low crumbs run panel
            // strike and confinement in parallel while preserving serial per-grain drag, reaction
            // and landing order (multi-surface strikes on one grain merge via Reactions::merge,
            // matching Flight::Clear).
            let was_clear = clear(&next);
            if was_clear {
                let before = self.reactions.clone();
                let hit = self.strike(&mut next, grain.position);
                if !hit || clear(&next) {
                    *self.drag = add(*self.drag, air);
                    self.confine(&mut next);
                    return (Flight::Clear(next, self.struck, self.aside), wind, None);
                }
                // Panel knocked the crumb below CLEAR_M: roll back batch reaction and run the low
                // crumb path with serial reaction/drag ordering.
                *self.reactions = before;
                self.struck = false;
                next = *grain;
                self.glide(&mut next);
            }
            let ascending_in_water = grain.velocity[1] > 0. && {
                let (height, water) = map.bed_and_water(origin.translated(grain.position));
                water > 0. && grain.position[1] - grain.solid_radius() < height + water + CLEAR_M
            };
            if ascending_in_water {
                return (Flight::Low(next, air), wind, None);
            }
            let mut local_reactions = Reactions::default();
            let mut local_drag = [0.; 3];
            let mut low = Way {
                origin: self.origin,
                dt: self.dt,
                air: self.air,
                shell: self.shell,
                sweep: self.sweep,
                budget: self.budget,
                breakup: self.breakup,
                reactions: &mut local_reactions,
                drag: &mut local_drag,
                struck: false,
                aside: [0.; 3],
            };
            let hit = low.strike(&mut next, grain.position);
            low.confine(&mut next);
            let (struck, aside) = (low.struck, low.aside);
            let low_hit = hit.then_some(local_reactions);
            return (
                Flight::CrumbsLow {
                    next,
                    struck,
                    aside,
                    drag: air,
                    check_land: next.velocity[1].partial_cmp(&0.)
                        != Some(std::cmp::Ordering::Greater),
                },
                wind,
                low_hit,
            );
        }
        if !clear(&next) {
            return (Flight::Low(next, air), wind, None);
        }
        let before = self.reactions.clone();
        if self.strike(&mut next, grain.position) && !clear(&next) {
            *self.reactions = before;
            // Rarely a panel has put the grain back near the ground.
            // Recreate the unstruck flight before testing the bed in order.
            next = *grain;
            self.glide(&mut next);
            return (Flight::Low(next, air), wind, None);
        }
        *self.drag = add(*self.drag, air);
        self.confine(&mut next);
        (Flight::Clear(next, self.struck, self.aside), wind, None)
    }
    /// Keep a population on its side of the truck's panels.
    fn confine(&mut self, grain: &mut Grain) {
        if grain.solid_count() <= 1. {
            return;
        }
        let (sides, scatter) = grain.patch();
        let mut crowd = Crowd { sides, scatter };
        if let Some(by) = self.shell.confine(self.origin, grain.position, &mut crowd) {
            // Between a wheel and its house there is only that much room.
            let to = add(grain.position, by);
            if !self.sweep.presses(self.shell, self.origin, to) {
                grain.position = to;
                grain.travel = add(grain.travel, by);
            }
            grain.squeeze(crowd.sides, crowd.scatter);
            self.aside = by;
        }
    }
    fn strike(&mut self, grain: &mut Grain, previous: [f64; 3]) -> bool {
        let free = grain.position;
        let (mass, radius) = (grain.mass(), grain.solid_radius());
        // Of a crowd the crumbs that bounce meet those that still come. So it comes to
        // lie, and its `Ride` counts on.
        let bounce = if grain.solid_count() > 1. {
            0.
        } else {
            grain.panel_restitution()
        };
        let (budget, breakup) = (self.budget, self.breakup);
        let mut position = grain.position;
        let mut velocity = grain.velocity;
        let hit = self.sweep.constrain_with_panel(
            self.shell,
            self.origin,
            previous,
            &mut position,
            &mut velocity,
            mass,
            radius,
            bounce,
            self.dt,
            self.reactions,
            |_, _| false,
            |contact, vel| {
                // A clod that hits sheet metal harder than it is strong bursts into
                // crumbs and scrapes along the panel. Hard stones stay whole.
                grain.velocity = *vel;
                let rubs = burst_on(grain, contact, budget, breakup);
                *vel = grain.velocity;
                rubs
            },
        );
        if hit {
            grain.position = position;
            grain.velocity = velocity;
            grain.travel = add(grain.travel, sub(grain.position, free));
            self.struck = true;
        }
        hit
    }
    /// Small crumbs stop where they strike. They are finer than the ground is
    /// rough, so what a stone would bounce and roll is lost between the grains.
    fn crumbs(&mut self, grain: &mut Grain, next: Grain, drag: [f64; 3], map: &mut Atlas) -> bool {
        let previous = grain.position;
        if grain.velocity[1] > 0. {
            let (height, water) = map.bed_and_water(self.origin.translated(previous));
            if water > 0. && previous[1] - grain.solid_radius() < height + water {
                return self.roll(grain, map);
            }
        }
        *grain = next;
        *self.drag = add(*self.drag, drag);
        self.strike(grain, previous);
        self.confine(grain);
        if grain.velocity[1] > 0. {
            return false;
        }
        let foot = grain.position[1] - grain.solid_radius();
        if landing(map, self.origin.translated(grain.position), foot, true).is_none() {
            return false;
        }
        blown::strew(grain, previous, self.origin, map);
        true
    }
    /// A stone or a clod at the ground. Soft ground keeps a stone that comes
    /// in hard enough and any clod, whose corners do not roll on it. Hard
    /// ground flattens a clod or throws it back. Water takes everything.
    fn piece(&mut self, grain: &mut Grain, next: Grain, air: [f64; 3], map: &mut Atlas) -> bool {
        let previous = grain.position;
        let r = grain.solid_radius();
        let s = map.sample(self.origin.translated(next.position));
        let blow =
            0.5 * grain.mass() / grain.volume() * next.velocity.iter().map(|v| v * v).sum::<f64>();
        let own = crush_pressure_with(grain.volumes, grain.moisture, self.breakup);
        let bed = if s.snow > r || s.water > r {
            0.
        } else if s.overburden < r {
            f64::INFINITY
        } else {
            bearing_pressure_with(s.material, s.moisture, 2. * r, self.breakup)
        };
        if s.material[0] > 0.3
            && s.overburden > 2. * r
            && s.water < r
            && s.snow < r
            && r <= BED_STONE_M
        {
            *grain = next;
            *self.drag = add(*self.drag, air);
            return !self.strike(grain, previous) && self.hop(grain, previous, s.height, map);
        }
        let clod = own.is_finite() && bed.is_finite();
        if next.velocity[1] < 0. && (clod || blow > bed.min(own)) {
            *grain = next;
            *self.drag = add(*self.drag, air);
            if !self.strike(grain, previous) {
                lay(grain, previous, self.origin, map);
                return true;
            }
            return false;
        }
        self.roll(grain, map)
    }
    /// Come down on a bed of stones, and leave it again if fast enough.
    fn hop(&mut self, grain: &mut Grain, previous: [f64; 3], bed: f64, map: &mut Atlas) -> bool {
        let foot = grain.position[1] - grain.solid_radius();
        if foot > bed || grain.velocity[1] > 0. {
            return false;
        }
        let speed = grain.velocity.iter().map(|v| v * v).sum::<f64>().sqrt();
        if speed < HOPS_MPS {
            lay(grain, previous, self.origin, map);
            return true;
        }
        grain.position[1] += bed - foot;
        grain.velocity[1] = -grain.velocity[1].min(-0.2 * speed);
        for (v, k) in grain.velocity.iter_mut().zip(HOP_KEEPS) {
            *v *= k;
        }
        false
    }
    /// Bounce and roll until it lies still, or make way through water.
    fn roll(&mut self, grain: &mut Grain, map: &mut Atlas) -> bool {
        let (origin, dt) = (self.origin, self.dt);
        let previous = grain.position;
        let [x, y, z] = grain.position;
        let at = origin.translated([x + dt * grain.velocity[0], y, z + dt * grain.velocity[2]]);
        let s = map.sample(at);
        let g = Ground {
            height: s.height,
            normal: s.normal,
            moisture: s.moisture,
            water_depth: s.water,
            water_velocity: s.flow,
            soil_depth: s.overburden,
        };
        // All intervals of this contact use one receiving column.
        // Resolve it lazily on the first wet interval, keeping the
        // exact constrained impulse and update order for every kick.
        let (mut contact, mut pushed) = (None, 0.);
        let (mut done, air) = grain.step_atmosphere(g, dt, |impulse| {
            let (t, i, area) = *contact.get_or_insert_with(|| {
                let (t, i) = pool(map, at);
                (t, i, map.patches[t].area())
            });
            let given = map.patches[t].data[i].env.add_impulse(area, impulse);
            pushed += given[0].hypot(given[1]);
            given
        });
        if let Some((t, i, _)) = contact {
            map.replan |= map.patches[t].take_in(map.serial, i, 0., 0., pushed / 1000.);
        }
        *self.drag = add(*self.drag, air);
        if self.strike(grain, previous) {
            grain.rest_time = 0.;
            done = false;
        }
        if done {
            settle(grain, origin.translated(grain.position), map);
        }
        done
    }
}

/// Hand a resting piece to the ground under it.
fn settle(grain: &mut Grain, at: Location, map: &mut Atlas) {
    receiver(map, at);
    let Some(crate::atlas::leaf::Spot { sheet, cell: i }) = map.open(at) else {
        unreachable!("a receiver is there")
    };
    let serial = map.serial;
    let tile = map.sheet_mut(sheet);
    let area = tile.area();
    let delta = tile.point(i).relative_to(at);
    grain.travel[0] += delta[0];
    grain.travel[2] += delta[2];
    let (before, ran) = (tile.data[i].layer.depth(), tile.rubble_speed(i));
    tile.data[i].layer.settle(grain, area);
    tile.data[i].sync();
    tile.touch_cell(serial, i);
    tile.awake = 2.;
    tile.disturb(i);
    tile.heap(i, tile.data[i].layer.depth() - before);
    // It gives its momentum to the whole column. A trace of rubble that lay there
    // can't have all of it and run off at a thousand kilometres a second.
    tile.slow_rubble(i, ran.max(1.));
    map.close(sheet);
    map.replan = true;
}

/// A clod that strikes a rigid panel with normal velocity change `contact.blow`.
/// Hit harder than it is strong, it bursts into crumbs which spread and scrape
/// along the panel. Returns the tangential friction impulse imparted to the panel.
fn burst_on(
    grain: &mut Grain,
    contact: PanelContact,
    budget: &SoilBudget,
    breakup: &BreakupParams,
) -> [f64; 3] {
    let blow = contact.blow;
    let volume = grain.volume();
    let density = if volume > 0. {
        grain.mass() / volume
    } else {
        0.
    };
    let holds = crush_pressure_with(grain.volumes, grain.moisture, breakup);
    let whole = grain.solid_count() <= 1. && 2. * grain.solid_radius() > budget.burst_crumb_m;
    if !whole || blow <= 0. || 0.5 * density * blow * blow <= holds {
        return [0.; 3];
    }
    let past = sub(grain.velocity, contact.velocity);
    let along = sub(past, scale(contact.normal, dot(past, contact.normal)));
    let slows = scale(
        along,
        (budget.burst_friction * blow / norm(along).max(f64::MIN_POSITIVE)).min(1.),
    );
    grain.velocity = sub(grain.velocity, slows);
    let rubs = scale(slows, grain.mass());
    grain.crumble(budget.burst_crumb_m, density);
    *grain = grain.over([0.; 3], [0.; 3], budget.burst_scatter * blow);
    rubs
}

/// Stop where the path from `previous` met the surface.
fn lay(grain: &mut Grain, previous: [f64; 3], origin: Location, map: &mut Atlas) {
    let radius = grain.solid_radius();
    let foot = grain.position[1] - radius;
    let head = map.read(origin.translated(grain.position).cell, |c| c.env.head());
    let drop = previous[1] - grain.position[1];
    let back = if drop > 0. {
        ((head - foot) / drop).clamp(0., 1.)
    } else {
        0.
    };
    let step = scale(sub(previous, grain.position), back);
    grain.position = add(grain.position, step);
    grain.travel = add(grain.travel, step);
    let at = origin.translated(grain.position);
    let (t, i) = pool(map, at);
    let tile = &mut map.patches[t];
    let area = tile.area();
    let cell = &mut tile.data[i];
    let depth = cell.env.water.depth;
    let suspended = depth > 0.004 && radius < 0.001;
    if depth > radius.max(0.004) {
        // What stops in water leaves its momentum there, and grains of sand
        // and finer stay in it.
        let given = cell.env.add_impulse(
            area,
            [grain.velocity[0], grain.velocity[2]].map(|v| v * grain.mass()),
        );
        if suspended {
            for (k, v) in grain.volumes.into_iter().enumerate() {
                cell.env.suspend(k, v / area);
            }
        }
        let silt = if suspended {
            grain.volumes.iter().sum()
        } else {
            0.
        };
        map.replan |= tile.take_in(map.serial, i, 0., silt, given[0].hypot(given[1]) / 1000.);
    }
    if !suspended {
        let mut rest = *grain;
        rest.velocity = [0.; 3];
        settle(&mut rest, at, map);
        grain.travel = rest.travel;
    }
}

#[cfg(test)]
mod burst_tests {
    use super::*;

    /// A clod of dirt bursts on sheet metal and slides on slower, giving the metal
    /// what it lost. A slow one stays whole, and so does a stone.
    #[test]
    fn a_clod_bursts_on_a_panel_and_a_stone_does_not() {
        let budget = SoilBudget::default();
        let hit = |volumes: [f64; 4], speed: f64| {
            let mut g = Grain::new([0.; 3], [0., speed, 0.], volumes);
            g.moisture = 0.12;
            let mass = g.mass();
            let rubs = burst_on(
                &mut g,
                PanelContact {
                    normal: [0., 0., -1.],
                    velocity: [0.; 3],
                    blow: speed,
                },
                &budget,
                &BreakupParams::default(),
            );
            assert!((g.mass() - mass).abs() < 1e-12);
            assert!((mass * (speed - g.velocity[1]) - rubs[1]).abs() < 1e-9);
            (g.solid_count(), g.velocity[1] / speed)
        };
        let (clod, stone) = ([0., 0., 4e-6, 0.], [4e-6, 0., 0., 0.]);
        let (pieces, keeps) = hit(clod, 12.);
        assert!(
            pieces > 100. && (keeps - 0.5).abs() < 1e-9,
            "{pieces} {keeps}"
        );
        assert_eq!(hit(clod, 0.5), (1., 1.));
        assert_eq!(hit(stone, 12.), (1., 1.));
    }
}

#[cfg(test)]
mod windscreen_tests {
    use crate::Controls;
    use crate::divide::Scenario;
    use oxel_hydro::Spray;

    #[test]
    fn unbroken_windscreen_stops_a_packet() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let p = w.truck.position;
        // A glancing jet aimed at the windscreen from just above the hood.
        let s = Spray {
            position: [p[0], p[1] + 0.73, p[2] + 0.90],
            velocity: [0., 0., -32.],
            volume: 1.0e-5,
            diameter: 0.003,
            ..Default::default()
        };
        assert!(w.bed.debris.splash(w.bed.origin, s));
        w.step(1. / 60., Controls::default());
        // All of it runs down in front of the glass.
        let on: Vec<_> = w.bed.debris.film.sides().collect();
        let [(face, volume)] = on[..] else {
            panic!("{on:?}")
        };
        assert!((volume - s.volume).abs() < 1e-9, "{volume} m3");
        assert!(
            face.axis() == 2 && face.up && (0.59..0.6).contains(&face.end(2, true)),
            "jet entered the cabin, it is on {face:?}"
        );
        assert!(!w.particles().iter().any(|p| p.water));
    }
}

#[cfg(test)]
mod address_tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{CELL, site::Site};

    #[test]
    fn a_cached_but_inactive_receiver_is_promoted_by_a_real_impact_only() {
        let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let p = Location::new(0.2, 0., -8.);
        map.activate(Location::at_cell(1 << 90, -(1 << 90)), p);
        let key = tile(p.cell);
        for water in [false, true] {
            assert!(!map.patches[map.ids[&key]].active);
            assert!(landing(&mut map, p, 5., water).is_none());
            assert!(!map.patches[map.ids[&key]].active);
        }
        let (t, _) = landing(&mut map, p, 0., true).unwrap();
        assert!(map.patches[t].active && map.replan);
    }

    #[test]
    fn first_impact_uses_a_fine_slot_even_after_a_remote_departure() {
        let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        let key = [-((1_i128 << 92) + 17), 1_i128 << 104];
        let p = Location::at_cell(key[0] * 16 + 3, key[1] * 16 + 15);
        for start in [None, Some(2), Some(3)] {
            if let Some(level) = start {
                map.ensure(key, level);
            }
            map.replan = false;
            let (t, i) = receiver(&mut map, p);
            assert_eq!(map.patches[t].area(), CELL * CELL);
            assert_eq!(i, 243);
            assert!(map.replan);
        }
    }
}

#[cfg(test)]
mod solid_tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{Controls, Medium, TyreKind};
    use oxel_systems::math::*;
    use oxel_vehicle::rigid::HULL_BOXES;

    fn inside(p: Vec3) -> f64 {
        HULL_BOXES
            .iter()
            .map(|[a, b]| {
                (0..3)
                    .map(|j| (p[j] - a[j]).min(b[j] - p[j]))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0., f64::max)
    }
    fn strike(wheel: bool) {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let hub = w.truck.wheels[1].position;
        let p = w.truck.position;
        let (start, v) = if wheel {
            (add(hub, [0.42, 0.22, 0.]), [-28., 0., 0.])
        } else {
            (add(p, [0., 0.73, 0.90]), [0., 0., -32.])
        };
        let g = Grain::new(start, v, [0., 0.00002, 0., 0.]);
        w.bed.debris.throw(w.bed.origin, g);
        let (p0, _) = w.truck.momenta();
        let bed = &mut w.bed;
        bed.debris.step(
            &mut bed.map,
            1. / 60.,
            bed.origin,
            &mut w.truck,
            &mut bed.trace,
            None,
        );
        let particle = &bed.debris.particles[0];
        let endpoint = particle.position.relative_to(bed.origin);
        let offset = if wheel {
            endpoint[0] - hub[0]
        } else {
            endpoint[2] - p[2]
        };
        assert!(
            offset > if wheel { 0.16 } else { 0.59 },
            "endpoint = {endpoint:?} v = {:?}",
            particle.velocity
        );
        assert_eq!(bed.trace.solid_hits, 1);
        assert_eq!(bed.trace.wheel_hits, u64::from(wheel));
        let j = bed.trace.solid_impulse_ns;
        assert_eq!(
            bed.trace.body_solid_impulse_ns,
            if wheel { [0.; 3] } else { j }
        );
        assert!(norm(j) > 0.1);
        assert!(norm(sub(sub(w.truck.momenta().0, p0), j)) < 1e-8);
        let k = if wheel { 0 } else { 2 };
        assert!(
            ((v[k] - particle.velocity[k]) * g.mass() - j[k] - bed.trace.solid_air_ns[k]).abs()
                < 1e-9
        );
        assert_eq!(bed.debris.minerals(), g.volumes);
    }
    #[test]
    fn windscreen_blocks_a_fast_solid() {
        strike(false)
    }
    #[test]
    fn steered_hub_receives_solid_momentum() {
        strike(true)
    }

    #[test]
    fn simultaneous_wheel_strikes_leave_body_solid_impulse_unchanged() {
        let stone = |at, v| Grain::new(at, v, [0., 0.00002, 0., 0.]);
        let run = |with_body: bool, wheel_shot: Option<(usize, Vec3, Vec3)>| {
            let mut w = crate::divide::open(Scenario::Rollover, 42);
            if with_body {
                w.bed.debris.throw(
                    w.bed.origin,
                    stone(add(w.truck.position, [0., 0.73, 0.90]), [0., 0., -32.]),
                );
            }
            if let Some((idx, offset, vel)) = wheel_shot {
                w.bed.debris.throw(
                    w.bed.origin,
                    stone(add(w.truck.wheels[idx].position, offset), vel),
                );
            }
            let p0 = w.truck.momenta().0;
            let b = &mut w.bed;
            b.debris.step(
                &mut b.map,
                1. / 60.,
                b.origin,
                &mut w.truck,
                &mut b.trace,
                None,
            );
            (b.trace, sub(w.truck.momenta().0, p0))
        };
        let (base, base_dp) = run(true, None);
        assert_eq!((base.solid_hits, base.wheel_hits), (1, 0));
        assert_eq!(base.body_solid_impulse_ns, base.solid_impulse_ns);
        assert!(
            norm(base.body_solid_impulse_ns) > 0.1
                && norm(sub(base_dp, base.solid_impulse_ns)) < 1e-8
        );
        // Simultaneous wheel stones from opposite lateral and fore-aft directions,
        // aimed below the front bumper and rear arch sill so they strike the tyre cleanly.
        for shot in [
            (1, [0.42, 0.22, 0.], [-28., 0., 0.]),
            (0, [-0.42, 0.22, 0.], [28., 0., 0.]),
            (1, [0., -0.20, 0.50], [0., 0., -28.]),
            (3, [0., -0.20, -0.50], [0., 0., 28.]),
        ] {
            let (wo, wdp) = run(false, Some(shot));
            assert_eq!(
                (wo.solid_hits, wo.wheel_hits, wo.body_solid_impulse_ns),
                (1, 1, [0.; 3])
            );
            assert!(norm(wo.solid_impulse_ns) > 0.1 && norm(sub(wdp, wo.solid_impulse_ns)) < 1e-8);
            let (both, bdp) = run(true, Some(shot));
            assert_eq!((both.solid_hits, both.wheel_hits), (2, 1));
            assert_eq!(both.body_solid_impulse_ns, base.body_solid_impulse_ns);
            assert!(
                norm(sub(
                    both.solid_impulse_ns,
                    add(base.solid_impulse_ns, wo.solid_impulse_ns)
                )) < 1e-12
            );
            assert!(norm(sub(bdp, both.solid_impulse_ns)) < 1e-8);
        }
    }

    #[test]
    fn an_off_axis_panel_strike_only_deflects_the_intercepted_water() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let body = w.truck.position;
        let s = Spray {
            position: add(body, [0.64, 0.83, 0.704]),
            velocity: [0., -10., 0.],
            volume: 1.2e-5,
            diameter: 0.002,
            spray_spread: [0., 0.157, 0.],
            spray_velocity_spread: [0., 0.6, 0.],
            spray_arc: [0., 0.02, 0.],
            ..Default::default()
        };
        let mut free = s;
        free.step(1. / 60.);
        let [lower, upper] = free.flight_nodes();
        assert!(free.position[1] - body[1] > 0.60 && inside(sub(lower.position, body)) > 0.03);
        let p0 = w.truck.momenta().0;
        let b = &mut w.bed;
        assert!(b.debris.splash(b.origin, s));
        b.debris.step(
            &mut b.map,
            1. / 60.,
            b.origin,
            &mut w.truck,
            &mut b.trace,
            None,
        );
        assert_eq!(b.trace.spray_hits, 1);
        assert!((b.debris.water() + b.debris.haze.vapour_m3 - s.volume).abs() < 1e-16);
        // One path has ended on the door, and the other flies on.
        let on: Vec<_> = b.debris.film.sides().collect();
        let [(face, volume)] = on[..] else {
            panic!("{on:?}")
        };
        assert!((volume - lower.volume).abs() < 1e-10);
        assert!(
            face.axis() == 1 && face.up && face.end(1, true) == 0.60,
            "{face:?}"
        );
        let [miss] = &b.debris.particles[..] else {
            panic!("both paths have ended")
        };
        assert!(norm(sub(miss.position.relative_to(b.origin), upper.position)) < 1e-10);
        assert!(norm(sub(miss.velocity, upper.velocity)) < 1e-10);
        // The film has its weight on it from the first tick.
        let kg = lower.volume * oxel_hydro::WATER_DENSITY;
        let j = scale(sub(lower.velocity, [0., G / 60., 0.]), kg);
        let given = b.trace.spray_impulse_ns;
        // It keeps what little the wind gives it.
        assert!(
            norm(sub(given, j)) < 1e-4 * norm(j),
            "{given:?} N s and not {j:?}"
        );
        assert!(norm(sub(sub(w.truck.momenta().0, p0), given)) < 1e-9);
    }

    #[test]
    fn first_water_landing_leaves_the_other_path_in_flight() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let p = Location::new(0.07, 0., -19.7);
        let b = &mut w.bed;
        let old = b.map.full(p.cell).env;
        let mut s = Spray {
            position: [0., old.head() + 0.075, 0.],
            velocity: [0., -1., 0.],
            volume: 1.2e-5,
            diameter: 0.002,
            spray_spread: [0., 0.07, 0.],
            ..Default::default()
        };
        s.cargo[4] = 1.2e-7;
        assert!(b.debris.splash(p, s));
        for k in 0..12 {
            b.debris.step(
                &mut b.map,
                1. / 60.,
                b.origin,
                &mut w.truck,
                &mut b.trace,
                None,
            );
            let bed = b.map.full(p.cell).env.water;
            let landed = (bed.depth - old.water.depth) * crate::CELL.powi(2);
            let mineral = (bed.cargo[4] - old.water.cargo[4]) * crate::CELL.powi(2);
            assert!((b.debris.water() + landed - s.volume).abs() < 1e-14);
            assert!((b.debris.minerals()[0] + mineral - s.cargo[4]).abs() < 1e-15);
            if k == 0 {
                // The lowest drops of the first path are down, the highest still on their way.
                let [half, falling] = [s.volume * 0.5, b.debris.water() - s.volume * 0.5];
                assert_eq!((b.debris.drops.len(), b.debris.falls.len()), (1, 1));
                assert_eq!(b.debris.drops[0].spray.volume, half);
                assert!(
                    0. < falling && falling < half,
                    "{falling} m³ of {half} are falling"
                );
            }
        }
        assert_eq!(b.debris.water(), 0.);
    }

    #[test]
    fn sidewall_stops_a_jet_and_desaturates_its_normal_spread() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let hub = w.truck.wheels[1].position;
        let s = Spray {
            position: add(hub, [0.44, 0.17, 0.]),
            velocity: [-27., 0., 0.],
            volume: 1.2e-5,
            diameter: 0.002,
            spray_spread: [0.014, 0., 0.],
            spray_velocity_spread: [1.2, 0., 0.],
            spray_arc: [0.002, 0., 0.],
            ..Default::default()
        };
        let mut free = s;
        free.step(1. / 60.);
        assert!(free.position[0] - hub[0] < 0.12);
        let p0 = w.truck.momenta().0;
        let bed = &mut w.bed;
        assert!(bed.debris.splash(bed.origin, s));
        bed.debris.step(
            &mut bed.map,
            1. / 60.,
            bed.origin,
            &mut w.truck,
            &mut bed.trace,
            None,
        );
        let axis = rotate(w.truck.wheels[1].orientation, [1., 0., 0.]);
        let [a, b] = &bed.debris.particles[..] else {
            panic!("expected two paths")
        };
        for p in [a, b] {
            let local = p.position.relative_to(bed.origin);
            let (dist, normal) = oxel_vehicle::rigid::tyre_distance(axis, sub(local, hub));
            assert!(
                dist >= s.drop_diameter() * 0.5 - 1e-8,
                "inside wheel by {} m",
                -dist
            );
            for span in [p.fan, p.arc, p.strip] {
                assert!(
                    dot(span.map(f64::from), normal).abs() < 1e-4,
                    "{span:?} along {normal:?}"
                );
            }
        }
        assert_eq!(bed.trace.spray_hits, 2);
        let mean = scale(add(a.velocity, b.velocity), 0.5);
        let expected = scale(
            sub(free.velocity, mean),
            s.volume * oxel_hydro::WATER_DENSITY,
        );
        assert!(expected[0] < -0.1);
        assert!(norm(sub(bed.trace.spray_impulse_ns, expected)) < 1e-12);
        assert!(norm(sub(sub(w.truck.momenta().0, p0), expected)) < 1e-9);
        assert_eq!(bed.debris.water(), s.volume);
    }

    /// Drives off with this much pedal, turns and brakes. Stones that were in a tyre
    /// over all that flew, one count for each tick, and how deep the deepest was, m.
    fn stones_in_tyres(pedal: f64) -> ([usize; 2], f64) {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let mut deep = [0.0_f64; 2];
        let mut count = [0; 2];
        let mut checked = [0; 2];
        let mut worst = [0; 2];
        let mut rubber = [0; 2];
        let mut depth = [0.0_f64; 2];
        let mut at = [0; 2];
        let mut path_count = 0;
        let mut path_hits = 0;
        let mut path_max = 0_f64;
        for tick in 0..360 {
            w.step(
                1. / 60.,
                Controls {
                    tyre: TyreKind::OffRoad,
                    throttle: if tick < 165 {
                        pedal
                    } else if tick < 195 {
                        0.4
                    } else {
                        0.
                    },
                    steer: if (165..195).contains(&tick) { 0.2 } else { 0. },
                    brake: tick >= 195,
                    ..Default::default()
                },
            );
            let sweep = Sweep::new(&w.truck);
            // Haze goes round the body, and what has landed is below it.
            let airborne = w
                .particles()
                .iter()
                .filter(|p| p.within == Medium::Air)
                .count();
            let flying = airborne - w.bed.debris.tails.len() - w.bed.debris.laid.len();
            for p in w.particles()[..flying].iter().filter(|p| !p.haze) {
                let rel = p.position.relative_to(w.bed.origin);
                if p.water {
                    let local = inverse(w.truck.orientation, sub(rel, w.truck.position));
                    let gap = inside(local).max(-sweep.tyre_gap(rel));
                    path_count += 1;
                    path_hits += usize::from(gap > 1e-8);
                    path_max = path_max.max(gap);
                }
                let k = usize::from(p.water);
                checked[k] += 1;
                let penetration = -sweep.tyre_gap(rel);
                if penetration > depth[k] {
                    depth[k] = penetration;
                    at[k] = tick + 1;
                }
                // A stone that touches the ground is pinched under a tyre that digs, by
                // less than its own width.
                let wide = 2. * f64::from(p.radius);
                let lies = || {
                    rel[1] - oxel_systems::ground::Ground::sample(&w.bed, rel[0], rel[2]).height
                        < 0.6 * wide
                };
                rubber[k] += usize::from(
                    penetration
                        > if p.water {
                            1e-8
                        } else if lies() {
                            wide
                        } else {
                            2e-3
                        },
                );
                let dist = inside(inverse(w.truck.orientation, sub(rel, w.truck.position)));
                if dist > deep[k] {
                    deep[k] = dist;
                    worst[k] = tick + 1;
                }
                count[k] += usize::from(dist > 1e-8);
            }
        }
        let d = w.diagnostics();
        eprintln!("swept water paths {path_count}, inside {path_hits}, max {path_max} m");
        assert_eq!(path_hits, 0);
        eprintln!(
            "field solid/water points {checked:?} inside {count:?}, deepest {deep:?} at {worst:?}, hits {} (wheel {}) and {}",
            d.solid_hits, d.wheel_hits, d.spray_hits
        );
        assert!(checked.iter().all(|&n| n > 0));
        assert_eq!(count, [0, 0]);
        eprintln!("inside wheels {rubber:?} deepest {depth:?} at {at:?}");
        assert_eq!(rubber[1], 0);
        assert!(d.is_finite());
        ([rubber[0], checked[0]], depth[0])
    }
    #[test]
    fn full_field_trajectory_respects_union() {
        use rayon::prelude::*;
        let starts: Vec<_> = (0..8)
            .into_par_iter()
            .map(|i| stones_in_tyres(1. - 0.005 * f64::from(i)))
            .collect();
        let [inside, flew] = [0, 1].map(|k| starts.iter().map(|(n, _)| n[k]).sum::<usize>());
        let deepest = starts.iter().map(|s| s.1).fold(0., f64::max);
        eprintln!("{inside} of {flew} stones in a tyre, {deepest} m deep");
        // Ideally none are inside a tyre; a tiny fraction (up to 25 mm deep) still
        // occur across starts, and which ones they are changes with the last bit of a law.
        // It is 0.7 in 100,000 over 64 starts, so about 6 in these. Chance alone gives up to 15.
        assert!(inside * 50_000 <= flew, "{starts:?}");
        assert!(deepest < 0.03, "{starts:?}");
    }

    #[test]
    fn soil_budget_coarsens_with_scatter_and_conserves_mass() {
        let mut w = crate::Domain::new_box(
            |_: [f64; 2]| crate::Column {
                soil: [0.06, 0.1, 0.84, 0.],
                moisture: 0.12,
                ..Default::default()
            },
            [[-6., -6.], [6., 6.]],
        );
        w.bed.debris.budget = SoilBudget {
            taper: 40,
            blast_taper: 40,
            steady: 80,
            burst: 80,
            fresh_s: 1.0,
            coarse_m: 0.004,
            laid: 20,
            ..SoilBudget::default()
        };
        let at = Location::new(0., 0., 0.);
        let start = w.inventory();
        let tread = TreadRelease {
            omega: 10.,
            radius: 0.4,
            extent: [0.14; 2],
            axle: [1., 0., 0.],
            tangent: [0., 1., 0.],
            stress_pa: 0.,
        };
        let lump_v = [0.0002, 0.0003, 0.0008, 0.];
        let mut injected = [0.; 4];
        // Below taper: ordinary fine shatter.
        for k in 0..2 {
            let mut g = Grain::new([0.3 * f64::from(k), 0.5, 0.], [0., 4., 1.], lump_v);
            g.moisture = 0.12;
            for (dst, v) in injected.iter_mut().zip(lump_v) {
                *dst += v;
            }
            w.bed.debris.blast(at, g, tread, 0.02, 0.25);
        }
        let low_count = w.bed.debris.soil_in_flight();
        assert!(
            low_count > 4,
            "expected normal shatter below taper: {low_count}"
        );
        let low_mean_vol: f64 = w
            .bed
            .debris
            .clouds
            .iter()
            .flat_map(|c| &c.grains)
            .map(Grain::volume)
            .sum::<f64>()
            / low_count as f64;

        // Near budget: parcels coarsen and merge, keeping positive 3D scatter speed.
        for k in 0..80 {
            let mut g = Grain::new(
                [0.05 * f64::from(k % 8), 0.5, 0.05 * f64::from(k / 8 % 8)],
                [0., 4., 1.],
                lump_v,
            );
            g.moisture = 0.12;
            for (dst, v) in injected.iter_mut().zip(lump_v) {
                *dst += v;
            }
            w.bed.debris.blast(at, g, tread, 0.02, 0.25);
            assert!(
                w.bed.debris.soil_in_flight() <= w.bed.debris.budget.burst,
                "exceeded burst budget: {}",
                w.bed.debris.soil_in_flight()
            );
        }
        let high_count = w.bed.debris.soil_in_flight();
        let high_mean_vol: f64 = w
            .bed
            .debris
            .clouds
            .iter()
            .flat_map(|c| &c.grains)
            .map(Grain::volume)
            .sum::<f64>()
            / high_count as f64;
        assert!(
            high_mean_vol > 2. * low_mean_vol,
            "near budget parcels should be larger: {high_mean_vol:e} vs {low_mean_vol:e}"
        );
        // Every coarsened crumb cloud keeps a nonzero launch scatter speed (no rods).
        let mut crumb_clouds = 0;
        for c in &w.bed.debris.clouds {
            for (g, meta) in c.grains.iter().zip(&c.meta) {
                if g.solid_count() > 1. {
                    crumb_clouds += 1;
                    assert!(
                        meta.scatter_mps > 0.5,
                        "merged crumb cloud lost scatter speed: {}",
                        meta.scatter_mps
                    );
                }
            }
        }
        assert!(crumb_clouds > 0, "expected crumb clouds in flight");

        // After 10 ticks of flight, every airborne crumb cloud has expanded isotropically.
        for _ in 0..10 {
            w.step_empty(1. / 60., at);
        }
        let mut expanded = 0;
        for p in w.particles() {
            if p.within == crate::Medium::Air && p.solid_count > 1. && !p.haze && !p.water {
                expanded += 1;
                assert!(
                    p.scatter > 0.05,
                    "crumb cloud did not expand in flight (scatter={})",
                    p.scatter
                );
            }
        }
        assert!(
            expanded > 0,
            "expected airborne crumb clouds after 10 ticks"
        );

        // Now push far enough apart that excess beyond budget must ground.
        for k in 0..120 {
            let mut g = Grain::new(
                [
                    1.5 * f64::from(k % 6) - 3.,
                    0.5,
                    1.5 * f64::from(k / 6 % 4) - 2.,
                ],
                [0., 4., 1.],
                lump_v,
            );
            g.moisture = 0.12;
            for (dst, v) in injected.iter_mut().zip(lump_v) {
                *dst += v;
            }
            w.bed.debris.blast(at, g, tread, 0.02, 0.25);
            assert!(w.bed.debris.soil_in_flight() <= w.bed.debris.budget.burst);
        }
        for _ in 0..120 {
            w.step_empty(1. / 60., at);
            assert!(w.bed.debris.soil_in_flight() <= w.bed.debris.budget.burst);
            assert!(w.bed.debris.laid.len() <= w.bed.debris.budget.laid);
        }
        assert!(w.bed.debris.grounding.is_empty());
        let after = w.inventory();
        for j in 0..4 {
            assert!(
                (after.minerals_m3[j] - start.minerals_m3[j] - injected[j]).abs() < 1e-10,
                "mineral {j}: got {} expected {}",
                after.minerals_m3[j] - start.minerals_m3[j],
                injected[j]
            );
        }
        assert!((after.water_equivalent_m3() - start.water_equivalent_m3()).abs() < 1e-10);
    }

    #[test]
    fn heavy_blast_respects_default_budget_and_conserves_mass() {
        let mut w = crate::Domain::new_box(
            |_: [f64; 2]| crate::Column {
                soil: [0.06, 0.1, 0.84, 0.],
                moisture: 0.12,
                ..Default::default()
            },
            [[-5., -5.], [5., 5.]],
        );
        let at = Location::new(0., 0., 0.);
        let start = w.inventory();
        let blast = crate::Brush {
            tool: crate::Tool::Blast,
            radius: 1.8,
            strength: 3.,
            ..Default::default()
        };
        let mut peak_flight = 0;
        let mut peak_laid = 0;
        for _ in 0..24 {
            w.brush(at, blast, 1. / 60.);
            w.step_empty(1. / 60., at);
            peak_flight = peak_flight.max(w.bed.debris.soil_in_flight());
            peak_laid = peak_laid.max(w.bed.debris.laid.len());
        }
        assert!(
            peak_flight <= w.bed.debris.budget.burst,
            "peak flight {peak_flight} > {}",
            w.bed.debris.budget.burst
        );
        assert!(
            peak_laid <= w.bed.debris.budget.laid,
            "peak laid {peak_laid} > {}",
            w.bed.debris.budget.laid
        );
        // After stepping 10 more ticks, blast clouds must have both lone clods and expanded spray.
        for _ in 0..10 {
            w.step_empty(1. / 60., at);
        }
        let mut lones = 0;
        let mut clouds = 0;
        let mut max_scatter = 0_f32;
        for p in w.particles() {
            if p.within == crate::Medium::Air && p.solid_radius > 0. && !p.haze && !p.water {
                if p.solid_count <= 1. {
                    lones += 1;
                } else {
                    clouds += 1;
                    max_scatter = max_scatter.max(p.scatter);
                    assert!(
                        p.scatter > 1e-3,
                        "blast crumb cloud stayed collapsed (scatter={})",
                        p.scatter
                    );
                    if norm(p.velocity) > 2. {
                        assert!(
                            p.scatter > 0.08,
                            "fast blast crumb cloud stayed narrow (scatter={}, v={:?})",
                            p.scatter,
                            p.velocity
                        );
                    }
                }
            }
        }
        assert!(lones > 50, "expected lone clods in blast: {lones}");
        assert!(
            clouds > 50,
            "expected fine/coarse scatter clouds in blast: {clouds}"
        );
        assert!(
            max_scatter > 0.3,
            "expected broad blast cloud expansion, max_scatter={max_scatter}"
        );
        let after = w.inventory();
        for j in 0..4 {
            assert!(
                (after.minerals_m3[j] - start.minerals_m3[j]).abs() < 1e-9,
                "mineral {j} drifted by {}",
                after.minerals_m3[j] - start.minerals_m3[j]
            );
        }
        assert!(
            (after.water_equivalent_m3() - start.water_equivalent_m3()).abs() < 1e-9,
            "water drifted by {}",
            after.water_equivalent_m3() - start.water_equivalent_m3()
        );
    }

    #[test]
    fn laid_clod_skips_ground_probes_when_retired_or_unchanged() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering::Relaxed},
        };

        struct Counted(Arc<AtomicUsize>);
        impl crate::Geology for Counted {
            fn column(&self, _cell: [i128; 2]) -> crate::Column {
                crate::Column {
                    soil: [0., 0.5, 0., 0.],
                    ..Default::default()
                }
            }
            fn ground(&self, cell: [i128; 2], air_c: f64) -> (crate::GroundCell, f64) {
                self.0.fetch_add(1, Relaxed);
                (self.column(cell).cell(air_c), 0.05)
            }
        }

        let calls = Arc::new(AtomicUsize::new(0));
        let mut w = crate::Domain::new_empty(Counted(calls.clone()));
        let here = Location::new(0.5, 0., 0.5);
        w.step_empty(1. / 60., here);
        let mut clod = Laid::new(Particle {
            position: Location::new(0.5, 0.2, 0.5),
            solid_radius: 0.02,
            ..Default::default()
        });
        clod.lie(&w.bed.map, 1. / 60.);
        assert!(clod.bed_state.is_some());
        w.bed.debris.laid.push(clod);

        // Unchanged active fine tile: multiple 1/8 s probe windows must not call Geology::ground.
        w.bed.map.site.forget();
        let before_steady = calls.load(Relaxed);
        for _ in 0..20 {
            w.step_empty(1. / 60., here);
        }
        assert_eq!(
            calls.load(Relaxed),
            before_steady,
            "unchanged live tile re-probed geology"
        );
        let steady_y = w.bed.debris.laid[0].seen.position.local[1];

        // Excavate under the clod: edits/stamp advance, so Laid::lie detects the lower bed and drops.
        let lower_at = Location::new(0.5, 0., 0.5);
        let (t, _) = w.bed.map.index(lower_at.cell).expect("live fine tile");
        w.bed.map.serial += 1;
        let serial = w.bed.map.serial;
        for cell in &mut *w.bed.map.patches[t].data {
            cell.layer.soil[1] = (cell.layer.soil[1] - 0.15).max(0.);
            cell.sync();
        }
        w.bed.map.patches[t].touch(serial);
        for _ in 0..16 {
            w.step_empty(1. / 60., here);
        }
        let dropped_y = w.bed.debris.laid[0].seen.position.local[1];
        assert!(
            dropped_y < steady_y - 0.04,
            "clod failed to follow excavated bed: {dropped_y} vs {steady_y}"
        );

        // Move far away so the tile retires; first probe after retirement caches the retired state,
        // and all subsequent 1/8 s windows while retired must not re-probe geology.
        let far = Location::new(400., 0., 0.);
        for _ in 0..12 {
            w.step_empty(1. / 60., far);
        }
        assert!(
            w.bed.map.index(lower_at.cell).is_none(),
            "expected tile at clod to have retired"
        );
        w.bed.map.site.forget();
        let before_retired = calls.load(Relaxed);
        for _ in 0..30 {
            w.step_empty(1. / 60., far);
        }
        assert_eq!(
            calls.load(Relaxed),
            before_retired,
            "retired clod probed geology {} times",
            calls.load(Relaxed) - before_retired
        );

        // Return to the tile and apply a dormant track before re-waking: state changes on
        // retirement -> re-wake, so Laid::lie detects the updated bed height.
        w.bed.map.serial += 1;
        w.bed.map.track(
            lower_at.cell,
            crate::archive::Track {
                rut: 0.08,
                ..Default::default()
            },
        );
        for _ in 0..16 {
            w.step_empty(1. / 60., here);
        }
        assert!(w.bed.map.index(lower_at.cell).is_some());
        assert_eq!(
            w.bed.debris.laid[0].bed_state,
            footprint_state(&w.bed.map, lower_at, w.bed.debris.laid[0].footprint)
        );
    }

    #[test]
    fn ascending_dry_crumbs_stay_clear_of_serial_low_path() {
        let mut w = crate::Domain::new_box(
            |_: [f64; 2]| crate::Column {
                soil: [0., 0.4, 0.4, 0.],
                moisture: 0.1,
                ..Default::default()
            },
            [[-4., -4.], [4., 4.]],
        );
        let at = Location::new(0., 0., 0.);
        let volumes = [0., 2e-5, 4e-5, 0.];
        for k in 0..16 {
            let mut g = Grain::new(
                [0.05 * f64::from(k % 4), 0.04, 0.05 * f64::from(k / 4)],
                [0.4, 2.5, 0.2],
                volumes,
            );
            g.moisture = 0.1;
            let bulk = g.mass() / g.volume();
            g.crumble(0.004, bulk);
            assert!(g.solid_count() > 1., "expected crumb population");
            w.bed.debris.throw(at, g);
        }
        let start = w.inventory();

        // First 3 ticks: crumbs are ascending below CLEAR_M over dry soil, so serial low path
        // must never be entered.
        w.bed.debris.low_flights = 0;
        for _ in 0..3 {
            w.step_empty(1. / 60., at);
        }
        assert_eq!(
            w.bed.debris.low_flights, 0,
            "ascending dry crumbs fell back to serial low path"
        );

        // Let every crumb land and check exact mass conservation.
        for _ in 0..90 {
            w.step_empty(1. / 60., at);
        }
        assert_eq!(w.bed.debris.soil_in_flight(), 0);
        assert_eq!(
            w.bed.debris.low_flights, 0,
            "dry crumbs used serial low path on landing"
        );
        let after = w.inventory();
        for j in 0..4 {
            assert!(
                (after.minerals_m3[j] - start.minerals_m3[j]).abs() < 1e-10,
                "mineral {j} drifted"
            );
        }
        assert!(
            (after.water_equivalent_m3() - start.water_equivalent_m3()).abs() < 1e-10,
            "water drifted"
        );
    }
}
