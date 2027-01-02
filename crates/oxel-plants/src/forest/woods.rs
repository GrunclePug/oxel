//! All trees of a world and their turn in its ticks.
pub(super) mod saved;
mod wheels;
use super::{
    End, Found, Which,
    drawn::Edge,
    piece::{Canopy, Piece},
    saw::{Cutting, Pass, Sawing},
    site::{self, soil},
};
use crate::{
    around::{Around, Guest, Shape},
    grove::{Grove, Lush, Name, SIDE, Stem, Tile, leaning, tile_of},
    math::*,
    moving::{Cable, Link, Moving},
    soil::Ground,
    species::{Species, Tree},
    strength::{blows, stands_with},
};
use oxel_ground::{
    CELL, Land, Location,
    burn::blast::{Blast, Reach},
};
use oxel_systems::{
    Air, Body, Field, Giving, Keep, Look, Push, Slot, Span, Store, Tape, Time, params,
    params::unit,
    pieces::{Pieces, Seen, Solids},
};
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

/// Something that moves looks at what lies around it as often as this, s.
const TURN: f64 = 1. / 60.;
/// Slower than this a body wakes no tree, m/s.
const CREEPS: f64 = 0.05;
/// Longest step in which a body bends limbs, s.
const BENDS: f64 = 1. / 120.;
/// Trees this close to a body notice wind and changes of the ground, m.
const NEAR: f64 = 120.;
/// Steps of the round over all trees in a second, and the tiles that each looks at.
const ROUNDS: f64 = 60.;
const TILES: usize = 3;
/// Stems that get a look at their ground in one of them.
const LOOKS: usize = 8;
/// A gust wakes no further tree while this many are awake. The others wait for
/// their turn, those first that it has farthest beyond their strength.
const BLOWN: usize = 12;
/// Thinner ones bend out of the wind, m.
const LITHE: f64 = 0.05;
/// A gust wakes a tree at this share of the steady wind that fells it. One that
/// lasts for a sway or two bends a stem up to a half farther than a steady one.
const WAKES: f64 = 0.8;
/// So many classes of stems get their strength in one sixtieth of a second: before anybody
/// needs it, and while it storms. That is work of a fixed size, so no tick waits for
/// another thread, and what falls does not depend on the computer.
const SOLVES: [usize; 2] = [1, 2];
/// Stems that are told apart by class in that time.
const TELLS: usize = 48;
/// No wind below this fells a tree on Earth, m/s.
const CALM: f64 = 8.;
/// A wind that breaks twigs, m/s (Beaufort 8).
const STORMS: f64 = 17.;
/// Contacts that press the ground in one sixtieth of a second, unless they have waited too long.
/// What a tree gives the ground is the same whenever it does.
const PRESSES: usize = 4;
const ALL: usize = usize::MAX;
/// Loss of soil at the foot that wakes a tree, and rise of the ground water, m.
const DUG: f64 = 0.06;
const RISES: f64 = 0.1;
/// Ground water deeper than this is nothing to a tree, m.
const DRY: f64 = 2.;
/// Sleepers that look at their ground in one of them.
const STIRS: usize = 8;
/// A stand that nobody asked for is forgotten after this time, s.
const FORGETS: f64 = 20.;
/// So long after a wood has come its trees give way to bodies, s. Those that a world begins
/// with show up within a tick or two.
const COMES: f64 = 0.1;
/// Spread of the strength of green wood within a species (Wood Handbook 2010,
/// table 5-6: 16 % for the modulus of rupture).
const WOOD: f64 = 0.16;
/// Planted trees are named from here on in their tile.
const PLANTED: u32 = 1 << 20;
/// Share of standoff within which neighbouring nozzles join into one jet (as in `oxel-ground`).
const BLAST_APART: f64 = 0.25;
/// Ground roughness seen by a wall jet, m (as in `oxel-ground`).
const BLAST_ROUGH: f64 = 0.5 * 1e-3;
/// Least wall shear in Pa for jet reach.
const LEAST_BLAST: f64 = 0.5;

params! {
    /// How falling trees meet standing neighbours and fallen logs.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Meet {
        /// Turn off to skip tree-tree contact completely.
        pub enabled: bool = true, "trees meet trees";
        /// Slower than this a falling stem only brushes neighbours, m/s.
        pub brushes: f64 = 1., "wake speed" [0.1..=10., "m/s", 0.1];
        /// Share of limb length that gives way before a stem feels them.
        pub gives: f64 = 0.4, "limb yield" [0.0..=0.9, unit::PERCENT, 0.05];
        /// Farther than this from its axis no limb of a link reaches, m.
        pub reach: f64 = 8., "limb reach" [1.0..=20., "m", 0.5];
        /// Wood crushing modulus across the grain, Pa (Lundström 2009: 10 MPa).
        pub crushes: f64 = 1e7, "bark crush" [1e6..=5e7, "Pa", 1e6];
        /// Elastic recovery share of bark-on-bark contact.
        pub springs: f64 = 0.2, "bark spring" [0.05..=0.8, unit::PERCENT, 0.05];
        /// Friction of bark on bark.
        pub grip: f64 = 0.5, "bark grip" [0.1..=1.5, "", 0.05];
        /// Share of a sleeping tree's weight that changes nothing for it.
        pub wake_weight: f64 = 0.05, "wake weight" [0.01..=0.5, unit::PERCENT, 0.01];
        /// Share above what a sleeping tree bore before it wakes.
        pub wake_extra: f64 = 0.5, "wake extra" [0.1..=2., unit::PERCENT, 0.1];
    }
}
impl Meet {
    /// Turned off: costs nothing.
    pub fn off() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }
}

params! {
    /// How rocket and lander exhaust bends, breaks and strips trees and floor cover.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Exhaust {
        /// Turn off to skip rocket exhaust on trees and grass completely.
        pub enabled: bool = true, "exhaust on plants";
        /// Peak wall-jet speed at a tree that wakes it to bend, break or uproot, m/s.
        pub wake_wind: f64 = 12., "wake wind" [2.0..=40., "m/s", 1.];
        /// Wall-jet speed above which leaves and needles are torn off, m/s.
        pub strip_wind: f64 = 22., "strip wind" [5.0..=80., "m/s", 1.];
        /// Share of foliage stripped per second at double `strip_wind`.
        pub strip_rate: f64 = 0.25, "strip rate" [0.0..=5., "1/s", 0.1];
        /// Heat flux at which foliage scorches and strips at `strip_rate`, W/m².
        pub scorches: f64 = 1.5e4, "scorch heat" [5e3..=5e4, "W/m²", 1e3];
        /// Farthest from where a jet hits the ground that trees feel it, m.
        pub reach: f64 = 120., "blast reach" [10.0..=300., "m", 5.];
    }
}
impl Exhaust {
    /// Turned off: costs nothing.
    pub fn off() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }
}

params! {
    /// How strongly wood resists breaking and roots hold in the soil.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Hold {
        /// Stem and limb breaking strength over published green wood.
        pub wood: f64 = 1., "wood strength" [0.2..=3., "×", 0.05];
        /// Root anchorage strength over the fitted pulling law.
        pub roots: f64 = 1., "root grip" [0.2..=3., "×", 0.05];
    }
}

/// Summary of one ground-impinging jet for fast sway, floor and debris wind queries.
#[derive(Clone, Debug)]
pub struct BlastWave {
    /// Where the jet meets the ground.
    pub at: Location,
    /// Radial momentum-flux scale (`v * r`, m²/s) of the ground wall jet for floor shaders.
    pub speed: f64,
    /// Outer distance from `at` over which trees and floor cover feel the jet, m.
    pub reach: f64,
    /// Distance along the jet from nozzle to ground impact, m.
    away: f64,
    /// Total jet thrust feeding the radial outflow, N.
    force: f64,
    jet: Arc<Reach>,
}
impl BlastWave {
    /// Effective wind velocity at `place`, m/s. Combines the direct ground wall jet with its
    /// momentum-conserving canopy mixing layer so tall crowns feel hot buoyant outflow without
    /// exceeding the jet's radial momentum flux.
    pub fn wind_at(&self, place: Location) -> DVec3 {
        let [dx, dy, dz] = place.relative_to(self.at);
        let run = dx.hypot(dz);
        if self.speed <= 0. || run >= self.reach {
            return DVec3::ZERO;
        }
        let direct = DVec3::from_array(self.jet.wind(place));
        if run <= 0.1 || dy < -1. {
            return direct;
        }
        let ground = place.translated([0., -dy, 0.]);
        let delta = self.jet.sheet_thickness(ground);
        if delta <= 0. {
            return direct;
        }
        let core = DVec3::from_array(self.jet.wind(ground.translated([0., 0.25 * delta, 0.])));
        let radial = dvec3(core.x, 0., core.z);
        let depth = (0.25 * run + self.away).max(delta);
        let h = dy.max(0.) / depth;
        // ∫_0^∞ 2π r ρ (v_0 exp(-h²/2))² dz = π^(3/2) r ρ v_0² depth <= F.
        let flux_cap = (self.force / (PI * PI.sqrt() * run * depth * AIR)).sqrt();
        let peak = radial.length().min(flux_cap);
        let horizontal = radial.normalize_or_zero() * peak * (-0.5 * h * h).exp();
        dvec3(horizontal.x, direct.y, horizontal.z)
    }
    /// Convective heat flux into ambient-temperature foliage at `place`, W/m².
    pub fn heat_at(&self, place: Location) -> f64 {
        let [dx, dy, dz] = place.relative_to(self.at);
        let run = dx.hypot(dz);
        if self.speed <= 0. || run >= self.reach || dy < -1. {
            return 0.;
        }
        let ground = place.translated([0., -dy, 0.]);
        let delta = self.jet.sheet_thickness(ground);
        if delta <= 0. {
            return 0.;
        }
        let depth = (0.25 * run + self.away).max(delta);
        let h = dy.max(0.) / depth;
        self.jet.on(ground).heat(f64::from(300)).max(0.)
            * (delta / depth).min(1.)
            * (-0.5 * h * h).exp()
    }
    /// Wall-jet velocity at `at`, `above` m off the ground, m/s.
    pub fn wind(&self, at: Location, above: f64) -> DVec3 {
        let p = Location {
            local: [at.local[0], self.at.local[1] + above.max(0.01), at.local[2]],
            ..at
        };
        self.wind_at(p)
    }
}

/// What the trees meet in a tick.
pub struct Outside<'a, 'p> {
    pub land: &'a mut Land,
    pub air: &'a Field<Air>,
    pub gravity: &'a Field<[f64; 3]>,
    pub look: &'a Look<Body>,
    pub solids: &'a Solids,
    pub pushes: &'a mut Giving<'p, Push>,
    pub over: Span,
}
pub enum Order {
    Sever(Which, f64, DVec3),
    Work {
        which: Which,
        operator: u64,
        start: Option<Box<Sawing>>,
        pass: Option<Pass>,
        watts: f64,
    },
}
/// Shapes of a body, and how far they reach from its centre.
#[derive(Clone)]
pub struct Frame {
    wheeled: bool,
    shapes: Vec<Shape>,
    size: f64,
}
impl Frame {
    fn of(pieces: &Pieces) -> Option<Self> {
        let met = pieces.iter().filter(|p| p.meets.trunks);
        let shapes: Vec<Shape> = met.map(Shape::of).collect();
        let size = shapes.iter().map(|s| s.form.reach()).reduce(f64::max)?;
        let wheeled = pieces
            .iter()
            .any(|p| p.meets.bodies && p.gives == oxel_systems::pieces::Gives::TYRE);
        Some(Self {
            shapes,
            size,
            wheeled,
        })
    }
}
pub struct Rope {
    on: Which,
    height: f64,
    to: End,
    cable: Cable,
    /// Largest pull of the last tick and since it was tied, N. A jerk is over sooner
    /// than a tick, and sooner than whoever looks at it comes back.
    peaks: [f64; 2],
    /// Its length is measured when it is first seen.
    fresh: bool,
}
/// A stem that the woods have looked at.
struct Kept {
    stem: Stem,
    /// Elevation of its foot. NaN until somebody asks.
    foot: f64,
    /// When the ground was looked at last, and what had left by then.
    stamp: u64,
    gone: f64,
    /// Depth of the ground water by then, at most [`DRY`]. NaN as the foot.
    table: f64,
    /// Steady wind that fells it, m/s. NaN until somebody asks.
    falls: f64,
}
#[derive(Default)]
struct Stand {
    kept: Vec<Kept>,
    canopy: Canopy,
    /// When somebody asked for it, s.
    used: f64,
    /// All of its stems have been told how strong they are.
    known: bool,
    /// Last `Land::serial` at which this stand's ground was checked.
    checked: u64,
    /// `Land::serial` captured when the current multi-tick scan of this stand began.
    scan_serial: u64,
}
/// What the strength of a stem in the wind depends on, in coarse steps.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Class {
    kind: &'static str,
    /// Thickness, slenderness and depth of the soil in steps of a tenth, a tenth
    /// and a quarter.
    size: [i32; 3],
    /// Halves of [`Tree::open`].
    open: i32,
    dead: i32,
    /// Quarters of the four minerals, of moisture and of a metre down to the
    /// ground water, and tenths of a metre gone.
    soil: [i32; 7],
}
/// A piece that bodies may touch, by their place among the visitors.
struct Hit {
    slot: Slot,
    around: Around,
    near: Vec<usize>,
    ropes: Vec<Slot>,
    /// Its stem is about to be hit, and not only its limbs.
    hard: bool,
    /// How much of the turn it had behind it when it was settled last, s.
    since: f64,
}
/// Impulses collected while stepping colliding trees during a tick.
#[derive(Default)]
struct HitOut {
    pushed: BTreeMap<Slot, f64>,
    slept_gives: BTreeMap<Slot, Vec<(f64, [DVec3; 2])>>,
}
/// One disjoint contact island stepped on its own thread and at its own substep.
struct HitIsland {
    hits: Vec<Hit>,
    bodies: BTreeMap<Slot, (Moving, Location)>,
    visitor_indices: Vec<usize>,
    visitors: Vec<Visitor>,
    parts: usize,
    meet_enabled: bool,
    touched_pairs: Vec<(Slot, Slot)>,
    pushed: BTreeMap<Slot, f64>,
    other_gives: BTreeMap<Slot, Vec<(f64, [DVec3; 2])>>,
    stopped_part: Option<usize>,
}
impl HitIsland {
    fn step(&mut self, dt: f64) {
        let active_slots: BTreeSet<Slot> = self.bodies.keys().copied().collect();
        let step_dt = dt / self.parts as f64;
        let mut guests: Vec<Guest> = vec![];
        let mut gives: Vec<(Slot, f64, [DVec3; 2])> = vec![];
        for part in 1..=self.parts {
            self.touched_pairs.clear();
            for Hit {
                slot, around, near, ..
            } in &self.hits
            {
                let (body, origin) = self.bodies.get_mut(slot).expect("island slot");
                let origin = *origin;
                guests.clear();
                for &i in near {
                    let v = &mut self.visitors[i];
                    let shift = DVec3::from_array(v.origin.relative_to(origin));
                    let shapes = std::mem::take(&mut v.guest.shapes);
                    guests.push(Guest {
                        at: v.guest.at + shift,
                        shapes,
                        name: match v.of {
                            Some((other, _)) if other < *slot && active_slots.contains(&other) => {
                                v.guest.name | Guest::LIMBS
                            }
                            _ => v.guest.name,
                        },
                        ..v.guest.clone()
                    });
                }
                body.timed(step_dt, around, &mut guests, &mut [], |i, t, j| {
                    self.visitors[near[i]].later.push((t, j));
                });
                if self.meet_enabled {
                    let owner = |i: usize| self.visitors[near[i]].of.map(|of| of.0);
                    for other in body.touched(&guests).filter_map(owner) {
                        self.touched_pairs.push((*slot, other));
                    }
                }
                gives.clear();
                for (&i, guest) in near.iter().zip(guests.drain(..)) {
                    let v = &mut self.visitors[i];
                    let shift = DVec3::from_array(v.origin.relative_to(origin));
                    v.guest = Guest {
                        at: guest.at - shift,
                        name: v.guest.name,
                        ..guest
                    };
                    if let Some((other, mid)) = v.of {
                        let got = std::mem::take(&mut v.guest.got);
                        gives.push((other, mid, got));
                    }
                }
                for (other, mid, got) in gives.drain(..) {
                    *self.pushed.entry(other).or_default() += got[0].length();
                    if let Some((mate, _)) = self.bodies.get_mut(&other) {
                        mate.give(mid, got);
                    } else if got[0].length_squared() > 0. || got[1].length_squared() > 0. {
                        self.other_gives.entry(other).or_default().push((mid, got));
                    }
                }
            }
            for v in &mut self.visitors {
                if let Some((slot, mid)) = v.of {
                    if let Some((body, origin)) = self.bodies.get(&slot)
                        && let Some(link) = body
                            .links
                            .iter()
                            .find(|l| (l.from..=l.from + l.long).contains(&mid))
                    {
                        let [at, speed] = body.point(mid);
                        let shift = DVec3::from_array(origin.relative_to(v.origin));
                        v.guest.at = at + shift;
                        v.guest.turn = link.turn;
                        v.guest.speed = speed;
                        v.guest.spin = link.spin;
                    }
                    continue;
                }
                v.drift(step_dt);
            }
            if self.bodies.values().any(|(b, _)| b.gives()) {
                self.stopped_part = Some(part);
                return;
            }
        }
    }
}
/// Partition colliding hits into disjoint connected components by shared visitors and tree contacts.
fn split_hit_islands(hits: Vec<Hit>, visitors: &[Visitor]) -> Vec<Vec<Hit>> {
    let n = hits.len();
    if n <= 1 {
        return if n == 0 { vec![] } else { vec![hits] };
    }
    let mut parent: Vec<usize> = (0..n).collect();
    let find = |parent: &mut [usize], mut x: usize| {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    };
    let unite = |parent: &mut [usize], a: usize, b: usize| {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            parent[rb] = ra;
        }
    };
    let mut slot_to_hit: BTreeMap<Slot, usize> = BTreeMap::new();
    for (i, h) in hits.iter().enumerate() {
        slot_to_hit.insert(h.slot, i);
    }
    let mut vis_to_hit: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, h) in hits.iter().enumerate() {
        for &vi in &h.near {
            if let Some(&prev) = vis_to_hit.get(&vi) {
                unite(&mut parent, prev, i);
            } else {
                vis_to_hit.insert(vi, i);
            }
            if let Some((other_slot, _)) = visitors[vi].of
                && let Some(&j) = slot_to_hit.get(&other_slot)
            {
                unite(&mut parent, i, j);
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<Hit>> = BTreeMap::new();
    for (i, h) in hits.into_iter().enumerate() {
        let root = find(&mut parent, i);
        groups.entry(root).or_default().push(h);
    }
    groups.into_values().collect()
}
/// Upper bound on canopy-top wind speed across all unsampled gust phases of a surface-layer
/// log profile (`z0` in `[1e-5, 0.5]`, gusts height-invariant for `h >= 2 m`).
/// Returns `None` when the air field has no vertical shear (such as a uniform test wind),
/// and `Some(f64::INFINITY)` when shear does not match a bounded log profile.
fn surface_layer_bound(
    air: &Field<Air>,
    at: Location,
    top: f64,
    v_top: DVec3,
    t: Time,
) -> Option<f64> {
    let v_low = DVec3::from_array(air.at(at, 2., t).wind);
    let v_mid = DVec3::from_array(air.at(at, 10., t).wind);
    let dv1 = v_mid - v_low;
    let dv2 = v_top - v_mid;
    let d1 = dv1.length();
    let d2 = dv2.length();
    if d1 <= 1e-9 && d2 <= 1e-9 {
        return None;
    }
    if d1 <= 1e-9 || d2 <= 1e-9 || dv1.dot(dv2) < (1. - 1e-4) * d1 * d2 {
        return Some(f64::INFINITY);
    }
    let ratio = |z0: f64| ((top + z0) / (10. + z0)).ln() / ((10. + z0) / (2. + z0)).ln();
    let r = d2 / d1;
    let (mut lo, mut hi) = (1e-5, 0.5);
    if r < ratio(lo) - 1e-4 || r > ratio(hi) + 1e-4 {
        return Some(f64::INFINITY);
    }
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if ratio(mid) < r {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let z0 = 0.5 * (lo + hi);
    let mean_scale = d2 / ((top + z0) / (10. + z0)).ln();
    let mean_top = mean_scale * (top / z0).ln_1p();
    // Exact worst-case 8-wave gust amplitude in the surface-layer flow law:
    // u* = 0.4 * mean_scale, 8 * 0.4447 * max_a hypot(2.4 sin a, 1.9 sin(a + 1.7)) <= 3.461 * mean_scale.
    let gust_bound = (f64::from(3u8) + 0.5) * mean_scale;
    Some(mean_top + gust_bound)
}
/// A body for the time of a tick, in metres from `origin`.
struct Visitor {
    slot: Slot,
    origin: Location,
    guest: Guest,
    /// What it had got from trees by each moment, times how long that lasted.
    held: [DVec3; 2],
    /// Impulses after the start of this step, with their arrival times in seconds.
    later: Vec<(f64, [DVec3; 2])>,
    /// It is a link of another tree: of which piece, and the height of its middle on that, m.
    of: Option<(Slot, f64)>,
}
impl Visitor {
    fn drift(&mut self, dt: f64) {
        let g = &mut self.guest;
        let mut held = g.got.map(|j| dt * j);
        if self.later.is_empty() {
            g.drift(dt);
        } else {
            // Several pieces can hit this body in a different order from
            // the one we solved them in. Work back from its final twist.
            self.later.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut travel = dt * g.speed;
            let mut turn = DQuat::IDENTITY;
            let mut spin = g.spin;
            let mut until = dt;
            for (t, j) in self.later.drain(..) {
                let [v, w] = g.response(j);
                // Until t neither the motion nor the handoff includes j.
                travel -= t * v;
                for (sum, impulse) in held.iter_mut().zip(j) {
                    *sum -= t * impulse;
                }
                // Rotations about different axes must compose in order.
                turn *= DQuat::from_scaled_axis((until - t) * spin);
                spin -= w;
                until = t;
            }
            g.at += travel;
            g.turn = (turn * DQuat::from_scaled_axis(until * spin) * g.turn).normalize();
        }
        for (sum, impulse) in self.held.iter_mut().zip(held) {
            *sum += impulse;
        }
    }
    /// Impulse for the motion over this tick, then the total to keep.
    /// Opposite blows can cancel and still move the body between them.
    fn handoff(&self, dt: f64) -> Option<[Push; 2]> {
        let empty = [DVec3::ZERO; 2];
        if self.guest.got == empty && self.held == empty {
            return None;
        }
        let push = |[push, moment]: [DVec3; 2]| Push {
            axes: 0,
            six: six(push, moment),
        };
        Some([push(self.held.map(|sum| sum / dt)), push(self.guest.got)])
    }
}

#[derive(Default)]
pub struct Woods {
    grove: Option<Grove>,
    planted: BTreeMap<Tile, Vec<Stem>>,
    /// Trees that no longer stand as they grew.
    changed: BTreeSet<Name>,
    /// So long others have just come, s, and may have done so where somebody is.
    anew: f64,
    pub changes: BTreeMap<Tile, u64>,
    /// Fastest wind that a tree stood, where it was put to the test.
    stood: BTreeMap<Name, f64>,
    pub pieces: Store<Piece>,
    pub awake: BTreeSet<Slot>,
    /// Sleepers by the tile of their middle.
    asleep: BTreeMap<Tile, BTreeSet<Slot>>,
    frames: Seen<Frame>,
    starts: BTreeMap<Slot, wheels::Start>,
    wheels: Option<Arc<wheels::Wheels>>,
    ropes: Store<Rope>,
    pub borne: DVec3,
    pub orders: Vec<Order>,
    pub cutting: Vec<Cutting>,
    /// The plan can regenerate every other stem without a record.
    sawn: BTreeSet<Name>,
    saw_dirty: bool,
    pub watched: Option<Location>,
    stands: BTreeMap<Tile, Stand>,
    /// Steady wind that fells the trees of a class, m/s.
    falls: BTreeMap<Class, f64>,
    /// Trees that a gust has at more than they are sure to stand, as the round found them:
    /// the nearest tiles first, and on each the weakest.
    due: VecDeque<Name>,
    /// Tiles that still wait in this round, and how far the first one is through.
    round: Vec<Tile>,
    through: usize,
    /// All tiles around the bodies, the nearest first.
    around: Vec<Tile>,
    /// Tiles holding the bodies and watched point when the last idle round finished,
    /// and the queue of `(tile, chunk_row)` pairs polled while idle.
    checked_from: Vec<Tile>,
    idle_probe: Vec<(Tile, usize)>,
    /// Contacts that may still press the ground in this turn.
    presses: usize,
    /// The sleeper that looked last.
    stirred: Option<Slot>,
    /// How strongly the place pulled down when all this was worked out, m/s².
    gravity: f64,
    /// Time that has passed, and the part of it that the round has yet to use, s.
    time: f64,
    owes: f64,
    pub meet: Meet,
    pub exhaust: Exhaust,
    pub hold: Hold,
    blasts: BTreeMap<usize, Vec<BlastWave>>,
    next_blast_source: usize,
}
impl Keep for Woods {
    fn keep(&mut self, tape: &mut Tape) {
        tape.refuse("the trees of a Domain cannot be saved yet");
    }
}

impl Woods {
    /// Update wood strength and root grip and invalidate cached wind-wake thresholds.
    pub fn set_hold(&mut self, hold: Hold) {
        if self.hold == hold {
            return;
        }
        let wood_ratio = hold.wood / self.hold.wood.max(1e-6);
        let roots_changed = (hold.roots - self.hold.roots).abs() > 1e-9;
        self.hold = hold;
        let slots: Vec<Slot> = self.pieces.iter().map(|(slot, _)| slot).collect();
        for slot in slots {
            if let Some(piece) = self.pieces.get_mut(slot) {
                piece.body.tough *= wood_ratio;
                piece.body.scale_limbs(wood_ratio);
                if roots_changed {
                    piece.mark_roots_dirty();
                }
            }
        }
        self.falls.clear();
        self.stood.clear();
        for stand in self.stands.values_mut() {
            stand.known = false;
            for kept in &mut stand.kept {
                kept.falls = f64::NAN;
            }
        }
    }
    pub fn grow(&mut self, grove: Grove) {
        self.grove = Some(grove);
        self.anew = COMES;
        self.stands.clear();
        self.checked_from.clear();
        self.changes.values_mut().for_each(|c| *c += 1);
    }
    pub fn turn(&mut self, lush: Lush) {
        if let Some(grove) = self.grove.take() {
            self.grow(grove.turned(lush));
            // The tree of that name may be another one now.
            self.stood.clear();
        }
    }
    /// None of the trees that have just come stands in a body.
    fn give_way(&mut self, visitors: &[Visitor]) {
        for v in visitors {
            for tile in tiles(v.origin, v.guest.size + 1.) {
                self.ensure(tile);
                for kept in &self.stands[&tile].kept {
                    let [x, _, z] = kept.stem.at.relative_to(v.origin);
                    let near = x.hypot(z) < v.guest.size + 0.6 * kept.stem.tree.dbh + 0.2;
                    if near && self.changed.insert(kept.stem.name) {
                        *self.changes.entry(tile).or_default() += 1;
                    }
                }
            }
        }
    }
    pub fn plant(&mut self, tree: Tree, at: Location, yaw: f64) -> Name {
        let tile = tile_of(at);
        let there = self.planted.entry(tile).or_default();
        let place = PLANTED + there.len() as u32;
        let mut draw = Draw((tile[0] as u64) ^ (tile[1] as u64).rotate_left(32) ^ u64::from(place));
        draw.next();
        let name = Name { tile, place };
        let at = Location {
            local: [at.local[0], 0., at.local[2]],
            ..at
        };
        there.push(Stem {
            name,
            tree,
            at,
            yaw,
            leans: [0.; 2],
            seed: super::alike(draw.0, false),
        });
        self.stands.remove(&tile);
        self.checked_from.clear();
        *self.changes.entry(tile).or_default() += 1;
        name
    }
    fn grown(&self, tile: Tile) -> Vec<Stem> {
        let mut stems = self.grove.as_ref().map_or(vec![], |g| g.stand(tile));
        stems.extend(self.planted.get(&tile).into_iter().flatten());
        stems
    }
    pub fn standing(&self, tile: Tile) -> Vec<Stem> {
        let mut stems = match self.stands.get(&tile) {
            Some(s) => s.kept.iter().map(|k| k.stem).collect(),
            None => self.grown(tile),
        };
        stems.retain(|s| !self.changed.contains(&s.name));
        stems
    }
    fn ensure(&mut self, tile: Tile) {
        if !self.stands.contains_key(&tile) {
            let kept = |stem| Kept {
                stem,
                foot: f64::NAN,
                stamp: 0,
                gone: 0.,
                table: f64::NAN,
                falls: f64::NAN,
            };
            let kept: Vec<Kept> = self.grown(tile).into_iter().map(kept).collect();
            let area = (SIDE as f64 * CELL).powi(2);
            let canopy = Canopy::of(kept.iter().map(|k| &k.stem.tree), area);
            let stand = Stand {
                kept,
                canopy,
                used: 0.,
                known: false,
                checked: 0,
                scan_serial: 0,
            };
            self.stands.insert(tile, stand);
        }
        self.stands.get_mut(&tile).expect("a stand").used = self.time;
    }

    pub fn next_blast_source(&mut self) -> usize {
        let id = self.next_blast_source;
        self.next_blast_source += 1;
        id
    }
    pub fn set_blasts(&mut self, source: usize, waves: Vec<BlastWave>) {
        if waves.is_empty() {
            self.blasts.remove(&source);
        } else {
            self.blasts.insert(source, waves);
        }
    }
    pub fn blasts(&self) -> Vec<BlastWave> {
        if !self.exhaust.enabled {
            return Vec::new();
        }
        self.blasts.values().flatten().cloned().collect()
    }
    pub fn tick(&mut self, out: &mut Outside) {
        let dt = out.over.dt();
        self.time += dt;
        let mut visitors = self.visitors(out);
        self.weigh(&visitors, out);
        if self.anew > 0. {
            self.anew -= dt;
            self.give_way(&visitors);
        }
        self.cutting.clear();
        if !self.orders.is_empty() {
            self.obey(out.land, out.over);
        }
        self.bump(&visitors, out);
        self.starts = self.before_wheels(&visitors, dt);
        if self.exhaust.enabled && !self.blasts.is_empty() {
            self.blow_trees(out);
        }
        if self.meet.enabled && !self.awake.is_empty() {
            self.meet_trees(out);
        }
        if self.ropes.iter().next().is_some() {
            self.pull(&visitors, out.land, dt);
        }
        self.owes += dt;
        if self.owes > (1. - 1e-6) / ROUNDS {
            let windy = self.is_windy(&visitors, out);
            while self.owes > (1. - 1e-6) / ROUNDS {
                self.owes -= 1. / ROUNDS;
                if !self.due.is_empty() {
                    self.fell(out.land);
                }
                if !self.is_idle(&visitors, out.land, windy) {
                    (0..TILES).for_each(|_| self.go_round(&visitors, out, windy));
                }
                if windy {
                    self.learn(out);
                }
                if !self.asleep.is_empty() {
                    self.stir(out.land);
                }
            }
        }
        if !self.awake.is_empty() {
            let turns = (dt / TURN - 1e-6).ceil().max(1.);
            for _ in 0..turns as usize {
                self.presses = PRESSES;
                let bodies = visitors.len();
                if self.meet.enabled {
                    self.mingle(&mut visitors, dt / turns);
                }
                self.go(&mut visitors, dt / turns, out);
                visitors.truncate(bodies);
            }
        }
        self.offer(out);
        for v in &visitors {
            if let Some([mean, all]) = v.handoff(dt) {
                out.pushes.blow(v.slot, 0, mean, all, out.over);
            }
        }
        if !self.stands.is_empty() {
            let time = self.time;
            self.stands.retain(|_, s| s.used + FORGETS > time);
        }
    }
    /// Wind threshold below which no gust can fell a tree here, m/s.
    fn calm(&self) -> f64 {
        CALM * (STANDARD_GRAVITY / self.gravity).sqrt().min(1.)
    }
    /// Whether open wind around the bodies could reach `calm` at canopy top.
    fn is_windy(&self, visitors: &[Visitor], out: &Outside) -> bool {
        // Above every species' crown (<= 31.1 m) and within the surface wind layer (<= 40 m).
        let canopy_top = f64::from(36);
        // 60 m world lattice (half of NEAR): deduplicates overlapping checks across hundreds of
        // bodies (e.g. strewn stones) while keeping sample cost bounded.
        let step = (0.5 * NEAR / CELL).round() as i128;
        let reach = (NEAR / CELL).ceil() as i128;
        let calm = self.calm();
        let mut seen: BTreeSet<(u32, i128, i128)> = BTreeSet::new();
        let mut bounded: BTreeSet<u32> = BTreeSet::new();
        let mut high = |at: Location| {
            let [x0, z0] = at.cell.map(|c| (c - reach).div_euclid(step));
            let [x1, z1] = at.cell.map(|c| (c + reach).div_euclid(step));
            for gz in z0..=z1 {
                for gx in x0..=x1 {
                    if !seen.insert((at.chart, gx, gz)) {
                        continue;
                    }
                    let sample = Location {
                        chart: at.chart,
                        cell: [gx * step + step / 2, gz * step + step / 2],
                        local: [0., at.local[1], 0.],
                    };
                    let v_top = Canopy::default().wind(out.air, sample, canopy_top, out.over.from);
                    if bounded.insert(at.chart)
                        && surface_layer_bound(out.air, sample, canopy_top, v_top, out.over.from)
                            .is_some_and(|bound| bound > calm)
                    {
                        return true;
                    }
                    if v_top.length() > calm {
                        return true;
                    }
                }
            }
            false
        };
        if visitors.is_empty() {
            high(self.watched.unwrap_or(Location::ZERO))
        } else {
            visitors.iter().any(|v| high(v.origin)) || self.watched.is_some_and(high)
        }
    }
    /// True when the round finished, wind is calm, nobody sleeps, no body changed tiles,
    /// and neither the ground around bodies nor the probed chunk row changed since.
    fn is_idle(&mut self, visitors: &[Visitor], land: &Land, windy: bool) -> bool {
        if windy
            || !self.round.is_empty()
            || !self.asleep.is_empty()
            || self.checked_from.is_empty()
            || self.around.is_empty()
        {
            return false;
        }
        let mut now: Vec<Tile> = visitors
            .iter()
            .map(|v| tile_of(v.origin))
            .chain(self.watched.map(tile_of))
            .collect();
        now.sort_unstable();
        now.dedup();
        if now != self.checked_from {
            return false;
        }
        for at in visitors.iter().map(|v| v.origin).chain(self.watched) {
            let since = self.stands.get(&tile_of(at)).map_or(0, |s| s.checked);
            let [cx, cz] = at.cell.map(|c| c >> 4);
            if [
                (cx - 1, cz - 1),
                (cx + 1, cz - 1),
                (cx - 1, cz + 1),
                (cx + 1, cz + 1),
            ]
            .into_iter()
            .any(|(x, z)| land.stamp([x, z]) > since)
            {
                return false;
            }
        }
        if self.idle_probe.is_empty() {
            let rows = ((SIDE >> 4) / 2 + 1) as usize;
            self.idle_probe.extend(
                self.around
                    .iter()
                    .rev()
                    .flat_map(|&t| (0..rows).map(move |row| (t, row))),
            );
        }
        if let Some((tile, row)) = self.idle_probe.pop() {
            let since = self.stands.get(&tile).map_or(0, |s| s.checked);
            if tile_row_changed(land, tile, row, since) {
                return false;
            }
        }
        true
    }
    /// Ask the place for its gravity. Where it has changed nothing holds any more of what
    /// was worked out before, and whoever sleeps may lie or stand otherwise now.
    fn weigh(&mut self, visitors: &[Visitor], out: &Outside) {
        /// Less than this share is not worth the work: a plane climbs 3 km for it.
        const NOTHING: f64 = 1e-3;
        let here = visitors.first().map(|v| v.origin).or(self.watched);
        let now = out
            .gravity
            .down(here.unwrap_or(Location::ZERO), out.over.from);
        if (now - self.gravity).abs() < NOTHING * self.gravity {
            return;
        }
        let first = self.gravity == 0.;
        self.gravity = now;
        if first {
            return;
        }
        (self.round, self.through) = (vec![], 0);
        self.checked_from.clear();
        self.falls.clear();
        self.stood.clear();
        self.due.clear();
        for stand in self.stands.values_mut() {
            stand.known = false;
            stand.kept.iter_mut().for_each(|k| k.falls = f64::NAN);
        }
        let sleepers = std::mem::take(&mut self.asleep);
        sleepers.into_values().flatten().for_each(|slot| {
            self.pieces.get_mut(slot).expect("a sleeper").wake();
            self.awake.insert(slot);
        });
        for &slot in &self.awake {
            let piece = self.pieces.get_mut(slot).expect("it is up");
            piece.weighs(out.land, now, self.hold.roots);
        }
    }
    /// Bodies that trunks run into, where they are at the start of the tick.
    fn visitors(&mut self, out: &Outside) -> Vec<Visitor> {
        let look = out.look;
        self.frames
            .look(out.solids, |_, pieces, _| Frame::of(pieces));
        let active = !self.awake.is_empty() || self.ropes.iter().next().is_some() || self.anew > 0.;
        let one = |(slot, frame): (Slot, &Frame)| {
            let body = look.last(slot)?[0];
            let seen = look.at(slot, 0, out.over.from)?;
            // What others gave it and it does not show yet.
            let due = out.pushes.due(slot, 0, out.over.to).six;
            let twist: Six = if due == [0.; 6] {
                body.twist
            } else {
                let given = |row: &Six| row.iter().zip(due).map(|(m, j)| m * j).sum::<f64>();
                std::array::from_fn(|i| body.twist[i] + given(&body.mobility[i]))
            };
            let [speed, spin] = halves(&twist);
            let moves = speed.length() + frame.size * spin.length() >= CREEPS;
            let guest = Guest {
                name: u64::from(slot.index()) | if frame.wheeled { Guest::WHEELS } else { 0 },
                at: DVec3::ZERO,
                turn: DQuat::from_array(seen.turn),
                speed,
                spin,
                mobility: body.mobility,
                shapes: if active || moves {
                    frame.shapes.clone()
                } else {
                    Vec::new()
                },
                size: frame.size,
                got: [DVec3::ZERO; 2],
            };
            Some(Visitor {
                slot,
                origin: seen.at,
                guest,
                held: [DVec3::ZERO; 2],
                later: Vec::new(),
                of: None,
            })
        };
        self.frames.iter().filter_map(one).collect()
    }

    /// Make a body of a stem, with joints where something is about to hit it.
    fn rouse(&mut self, name: Name, land: &Land, hit: Option<f64>) -> Option<Slot> {
        if self.changed.contains(&name) {
            return None;
        }
        self.ensure(name.tile);
        let stand = self.stands.get_mut(&name.tile)?;
        let canopy = stand.canopy;
        let kept = stand.kept.iter_mut().find(|k| k.stem.name == name)?;
        let (stem, foot) = (kept.stem, kept.foot(land));
        let at = stem.at.translated([0., foot, 0.]);
        // A corner of the fine grid, so that no digits are lost.
        let origin = Location::at_cell(at.cell[0] & !63, at.cell[1] & !63);
        let from = DVec3::from_array(at.relative_to(origin));
        let roots = site::roots(land, &stem.tree, at, self.gravity, self.hold.roots);
        let mut body = match hit {
            Some(height) => Moving::struck(&stem.tree, from, roots, height),
            None => Moving::whole(&stem.tree, from, roots),
        };
        body.tough = Draw(stem.seed ^ 0xA0761D6478BD642F).factor(WOOD) * self.hold.wood;
        body.scale_limbs(self.hold.wood);
        let mut piece = Piece::new(&stem, body, origin);
        piece.stamp = land.serial();
        piece.canopy = canopy;
        self.changed.insert(name);
        *self.changes.entry(name.tile).or_default() += 1;
        let slot = self.pieces.add(piece);
        self.awake.insert(slot);
        Some(slot)
    }
    fn wake(&mut self, slot: Slot) {
        if let Some(piece) = self.pieces.get_mut(slot).filter(|p| p.asleep) {
            let tile = tile_of(piece.place(piece.middle().0));
            piece.wake();
            self.awake.insert(slot);
            if let Some(there) = self.asleep.get_mut(&tile) {
                there.remove(&slot);
                if there.is_empty() {
                    self.asleep.remove(&tile);
                }
            }
            if self.meet.enabled {
                // What leans on it may have to follow.
                let leans = |p: &(Slot, &Piece)| p.1.asleep && p.1.mates.contains(&slot);
                let on: Vec<Slot> = self.pieces.iter().filter(leans).map(|p| p.0).collect();
                on.into_iter().for_each(|slot| self.wake(slot));
            }
        }
    }
    /// A rooted piece keeps its original name after the first cut.
    pub(super) fn slot(&self, which: Which) -> Option<Slot> {
        match which {
            Which::Stem(name) => self
                .pieces
                .iter()
                .find_map(|(slot, p)| (p.name == name && p.body.plate.is_some()).then_some(slot)),
            Which::Piece(slot) => self.pieces.get(slot).map(|_| slot),
        }
    }
    /// The slot of a tree that shall move now.
    fn up(&mut self, which: Which, land: &Land) -> Option<Slot> {
        if let Which::Stem(name) = which
            && !self.changed.contains(&name)
        {
            return self.rouse(name, land, None);
        }
        let slot = self.slot(which)?;
        self.wake(slot);
        Some(slot)
    }
    fn obey(&mut self, land: &mut Land, over: Span) {
        let mut orders = std::mem::take(&mut self.orders);
        for order in orders.drain(..) {
            match order {
                Order::Work {
                    which,
                    operator,
                    start,
                    pass,
                    watts,
                } => {
                    let Some(slot) = self.up(which, land) else {
                        continue;
                    };
                    let piece = self.pieces.get_mut(slot).expect("it is up");
                    if piece.worked == Some(over.from) {
                        continue;
                    }
                    let Some(mut work) = piece.sawing.as_deref().or(start.as_deref()).copied()
                    else {
                        continue;
                    };
                    if piece.sawing.is_none() && !work.fits(&piece.grew()) {
                        continue;
                    }
                    let mut cutting = None;
                    if let Some(pass) = pass {
                        let pinched = piece
                            .body
                            .remaining_cut()
                            .is_some_and(|c| c.pinched(piece.body.opening()));
                        if pinched || work.needs_lift() {
                            continue;
                        }
                        let paid = work.feed(pass, watts, over.dt());
                        if paid <= 0. {
                            continue;
                        }
                        cutting = Some(work.cutting(
                            slot,
                            pass.chain(&piece.body.tree, &piece.bow),
                            paid,
                            over.dt(),
                        ));
                    } else {
                        let Some(cut) = &piece.body.remaining_cut() else {
                            continue;
                        };
                        let opened = piece.body.opening();
                        if !work.needs_lift() && !cut.pinched(opened) {
                            continue;
                        }
                        work.raise(cut, opened, watts * over.dt());
                    }
                    let section = work.section(&piece.body.tree, piece.body.tough);
                    if piece.body.saw(section) {
                        self.sawn.insert(piece.name);
                        self.saw_dirty = true;
                        self.cutting.extend(cutting);
                        work.operator = Some(operator);
                        **piece.sawing.get_or_insert_with(|| Box::new(work)) = work;
                        piece.worked = Some(over.from);
                        piece.next = None;
                    }
                }
                Order::Sever(which, height, falls) => {
                    let Some(slot) = self.up(which, land) else {
                        continue;
                    };
                    let piece = self.pieces.get_mut(slot).expect("it is up");
                    piece.next = None;
                    let thick = piece.body.tree.diameter(height);
                    self.borne += piece.hand(land, &mut { ALL });
                    if let Some(mut top) = piece.body.sever(height) {
                        // What the notch left: a hinge a fifth behind the middle.
                        top.stands = -0.1 * thick * falls;
                        self.part(slot, top, Edge::Sawn);
                    }
                }
            }
        }
        self.orders = orders;
    }
    /// Let the upper part of a piece go on by itself, in the slot that this returns.
    fn part(&mut self, slot: Slot, top: Moving, cut: Edge) -> Slot {
        let piece = self.pieces.get_mut(slot).expect("both parts were one");
        let high = top.span()[0];
        let top = piece.parted(slot, top, cut);
        let new = self.pieces.add(top);
        self.awake.insert(new);
        if let Some(start) = self.starts.get(&slot) {
            self.starts.insert(new, start.clone());
        }
        let ropes: Vec<Slot> = self.ropes.iter().map(|r| r.0).collect();
        for rope in ropes {
            let rope = self.ropes.get_mut(rope).expect("a rope");
            if rope.on == Which::Piece(slot) && rope.height > high {
                rope.on = Which::Piece(new);
            }
        }
        new
    }
    /// What lies around a piece where it is now.
    fn look(&mut self, slot: Slot, out: &mut Outside) -> Around {
        let piece = self.pieces.get(slot).expect("it is up");
        let under = piece.perch.and_then(|s| self.pieces.get(s));
        let perch = under.map(|under| {
            let end = *under.body.joints().last().expect("an end");
            let from = under.origin.relative_to(piece.origin);
            (
                end + DVec3::from_array(from),
                0.5 * under.body.tree.diameter(under.body.span()[1]),
            )
        });
        let piece = self.pieces.get_mut(slot).expect("it is up");
        let mut around = piece
            .look(out.land, out.air, out.over.from, perch)
            .under(self.gravity);
        if self.exhaust.enabled && !self.blasts.is_empty() {
            let piece = self.pieces.get(slot).expect("it is up");
            let joints = piece.body.joints();
            for (i, w) in joints.windows(2).enumerate() {
                let mut extra = DVec3::ZERO;
                for s in [0.25, 0.5, 1. - 0.25] {
                    let at = piece.place(w[0].lerp(w[1], s));
                    for wave in self.blasts.values().flatten() {
                        extra += wave.wind_at(at);
                    }
                }
                around.add_wind(i, extra / f64::from(3));
            }
        }
        around
    }

    /// Wake standing trees and sleepers hit by an active engine exhaust wall jet.
    fn blow_trees(&mut self, out: &Outside) {
        let waves: Vec<BlastWave> = self.blasts.values().flatten().cloned().collect();
        let wake = self.exhaust.wake_wind;
        let wall_growth = f64::from(9) / 100.;
        let mut hits: Vec<(f64, Name)> = Vec::new();
        let mut wake_sleepers: Vec<Slot> = Vec::new();
        for wave in &waves {
            for tile in tiles(wave.at, wave.reach) {
                self.ensure(tile);
                let stand = self.stands.get_mut(&tile).expect("a stand");
                for kept in &mut stand.kept {
                    let name = kept.stem.name;
                    if self.changed.contains(&name) {
                        continue;
                    }
                    let [dx, _, dz] = kept.stem.at.relative_to(wave.at);
                    let run = dx.hypot(dz);
                    if run >= wave.reach {
                        continue;
                    }
                    let foot = kept.foot(out.land);
                    let h = kept.stem.tree.height;
                    let peak_y = (0.25 * (wall_growth * run + 1.)).min(h);
                    let mut fast = 0.0f64;
                    for above in [peak_y, 0.25 * h, 0.5 * h] {
                        let p = kept.stem.at.translated([0., foot + above, 0.]);
                        fast = fast.max(wave.wind_at(p).length());
                    }
                    if fast >= wake {
                        hits.push((fast, name));
                    }
                }
                for &slot in self.asleep.get(&tile).into_iter().flatten() {
                    let piece = self.pieces.get(slot).expect("a sleeper");
                    let (mid, _) = piece.middle();
                    let at = piece.place(mid);
                    if wave.wind_at(at).length() >= wake {
                        wake_sleepers.push(slot);
                    }
                }
            }
        }
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, name) in hits {
            if self.awake.len() >= 2 * BLOWN {
                break;
            }
            if !self.changed.contains(&name) {
                self.rouse(name, out.land, None);
            }
        }
        for slot in wake_sleepers {
            if self.awake.len() >= 2 * BLOWN {
                break;
            }
            self.wake(slot);
        }
    }

    /// Wake what a body is about to touch.
    fn bump(&mut self, visitors: &[Visitor], out: &mut Outside) {
        let dt = out.over.dt();
        for v in visitors {
            let g = &v.guest;
            let fast = g.speed.length() + g.size * g.spin.length();
            if fast < CREEPS {
                continue;
            }
            // A thick stem may stand in the next tile.
            let ahead = fast * dt + 0.05;
            const LIMBS: f64 = 6.;
            let far = g.size + ahead + LIMBS;
            let mut hits: Vec<(Name, f64)> = vec![];
            for tile in tiles(v.origin, far) {
                self.ensure(tile);
                let stand = self.stands.get_mut(&tile).expect("a stand");
                for kept in &mut stand.kept {
                    let [x, _, z] = kept.stem.at.relative_to(v.origin);
                    let tree = &kept.stem.tree;
                    let reach = tree.frond_reach(tree.height);
                    let wide = (0.5 * tree.crown_width()).max(0.6 * tree.dbh).max(reach);
                    let near = x.hypot(z) < g.size + ahead + wide;
                    if !near || self.changed.contains(&kept.stem.name) {
                        continue;
                    }
                    let high = kept.stem.tree.height;
                    let foot = dvec3(x, kept.foot(out.land) - v.origin.local[1], z);
                    let top = foot + high * DVec3::Y;
                    // Its limbs begin at the foot of the crown.
                    let fork = high - kept.stem.tree.crown_length();
                    let thick = |z: f64| {
                        let limbs = if z > fork {
                            kept.stem.tree.crown_radius(z)
                        } else {
                            0.
                        };
                        limbs.max(0.5 * kept.stem.tree.diameter(z))
                    };
                    if let Some(s) = touches(g, foot, top, ahead, |s| thick(s * high)) {
                        hits.push((kept.stem.name, s * high));
                    } else if reach > 0.
                        && top.distance_squared(g.at) < (ahead + reach + g.size).powi(2)
                    {
                        hits.push((kept.stem.name, high));
                    }
                }
            }
            for (name, height) in hits {
                self.rouse(name, out.land, Some(height));
            }
            if self.asleep.is_empty() {
                continue;
            }
            let mut hits = vec![];
            for &slot in self.sleepers(v.origin, far) {
                let piece = self.pieces.get(slot).expect("a sleeper");
                let from = DVec3::from_array(piece.origin.relative_to(v.origin));
                let (middle, half) = piece.middle();
                if (middle + from).length() > half + far {
                    continue;
                }
                let ends = piece.body.joints();
                let hit = ends.windows(2).zip(&piece.body.links).any(|(w, l)| {
                    let limbs = l
                        .limbs
                        .longest()
                        .max(piece.body.tree.frond_reach(l.from + l.long));
                    let thick =
                        |s: f64| limbs.max(0.5 * piece.body.tree.diameter(l.from + s * l.long));
                    touches(g, w[0] + from, w[1] + from, ahead, thick).is_some()
                });
                if hit {
                    hits.push(slot);
                }
            }
            hits.into_iter().for_each(|slot| self.wake(slot));
        }
    }
    /// Sleepers are filed by their middle. Let either end reach into the search.
    fn sleepers(&self, at: Location, reach: f64) -> impl Iterator<Item = &Slot> {
        tiles(at, reach + 30.)
            .filter_map(|t| self.asleep.get(&t))
            .flatten()
    }
    /// Wake the trees that a falling one is about to hit.
    fn meet_trees(&mut self, out: &Outside) {
        let dt = out.over.dt();
        let law = self.meet;
        let mut hits: BTreeSet<Name> = BTreeSet::new();
        let falling: Vec<Slot> = self.awake.iter().copied().collect();
        for slot in falling {
            let piece = self.pieces.get(slot).expect("it is up");
            if piece.stands() || piece.body.energy()[0] < 0.5 * piece.body.mass() {
                continue;
            }
            let (middle, half) = piece.middle();
            let (at, own, origin) = (piece.place(middle), piece.name, piece.origin);
            let links: Vec<_> = piece
                .body
                .links
                .iter()
                .zip(piece.body.joints().windows(2))
                .map(|(l, ends)| {
                    let mid = l.from + 0.5 * l.long;
                    let fast = piece.body.point(mid)[1].length();
                    let limbs = (1. - law.gives) * l.limbs.longest();
                    (
                        ends[0],
                        ends[1],
                        limbs,
                        0.5 * piece.body.tree.diameter(mid),
                        fast,
                    )
                })
                .filter(|l| l.4 > law.brushes)
                .collect();
            if links.is_empty() {
                continue;
            }
            for tile in tiles(at, half + law.reach) {
                self.ensure(tile);
                let stand = self.stands.get_mut(&tile).expect("a stand");
                for kept in &mut stand.kept {
                    let name = kept.stem.name;
                    let [x, _, z] = kept.stem.at.relative_to(origin);
                    let tree = kept.stem.tree;
                    let far = (x - middle.x).hypot(z - middle.z);
                    let widest = 0.5 * tree.crown_width();
                    if name == own
                        || far > half + law.reach + widest
                        || self.changed.contains(&name)
                        || hits.contains(&name)
                    {
                        continue;
                    }
                    let foot = kept.foot(out.land) - origin.local[1];
                    let hit = links.iter().any(|&(a, b, limbs, thick, fast)| {
                        let way = (b - a).with_y(0.);
                        let to = dvec3(x, 0., z) - a.with_y(0.);
                        let s = (to.dot(way) / way.length_squared().max(1e-9)).clamp(0., 1.);
                        let up = a.lerp(b, s).y - foot;
                        if !(0.0..tree.height).contains(&up) {
                            return false;
                        }
                        let crown = (1. - law.gives) * tree.crown_radius(up);
                        let own = thick + 0.5 * tree.diameter(up);
                        (to - s * way).length() < own + limbs.max(crown) + 2. * fast * dt
                    });
                    if hit {
                        hits.insert(name);
                    }
                }
            }
        }
        for name in hits {
            if self.awake.len() < 2 * BLOWN {
                self.rouse(name, out.land, None);
            }
        }
    }
    /// Trees that are near each other become bodies to each other: a link of the one is a
    /// round bar to the other.
    fn mingle(&self, visitors: &mut Vec<Visitor>, dt: f64) {
        let law = self.meet;
        let tile_span = SIDE as f64 * CELL;
        let mut near: BTreeSet<Slot> = BTreeSet::new();
        for &slot in &self.awake {
            let piece = self.pieces.get(slot).expect("it is up");
            let (middle, half) = piece.middle();
            let here = piece.place(middle);
            let far = half + law.reach + piece.body.speed.length() * dt;
            let asleep = tiles(here, far + tile_span).filter_map(|t| self.asleep.get(&t));
            for &other in asleep.flatten().chain(&self.awake) {
                let mate = self.pieces.get(other).expect("a piece");
                if other == slot || mate.name == piece.name {
                    continue;
                }
                let (middle, half) = mate.middle();
                let from = DVec3::from_array(mate.place(middle).relative_to(here));
                if from.length() < far + half {
                    near.extend([slot, other]);
                }
            }
        }
        for slot in near {
            let piece = self.pieces.get(slot).expect("a piece");
            for l in &piece.body.links {
                let mid = l.from + 0.5 * l.long;
                let radius = 0.5 * piece.body.tree.diameter(mid);
                let bar = Piece::bar(0.5 * l.long, radius, law.crushes, law.springs, law.grip);
                let ease = l.mass.recip();
                let turns =
                    f64::from(12) / (l.mass * (l.long * l.long + f64::from(6) * radius * radius));
                let own = u64::from(slot.index()) << 16 | (100. * mid) as u64 & 0xffff;
                let mut v = Visitor {
                    slot,
                    origin: piece.origin,
                    guest: Guest {
                        name: Guest::TREE | own,
                        at: DVec3::ZERO,
                        turn: DQuat::IDENTITY,
                        speed: DVec3::ZERO,
                        spin: DVec3::ZERO,
                        mobility: std::array::from_fn(|i| {
                            let own = if i < 3 { ease } else { turns };
                            std::array::from_fn(|j| if i == j { own } else { 0. })
                        }),
                        shapes: vec![bar],
                        size: 0.5 * l.long + radius,
                        got: [DVec3::ZERO; 2],
                    },
                    held: [DVec3::ZERO; 2],
                    later: Vec::new(),
                    of: Some((slot, mid)),
                };
                self.follow(&mut v);
                visitors.push(v);
            }
        }
    }
    /// Put a link that others see where it is now. If its tree broke meanwhile it may belong to
    /// the other part.
    fn follow(&self, v: &mut Visitor) {
        let Some((slot, mid)) = v.of else { return };
        let holds = |p: &Piece| (p.body.span()[0]..=p.body.span()[1]).contains(&mid);
        let whole = self.pieces.get(slot).filter(|p| holds(p));
        let own = whole.map(|p| (slot, p)).or_else(|| {
            let name = self.pieces.get(slot)?.name;
            self.pieces.iter().find(|p| p.1.name == name && holds(p.1))
        });
        let Some((slot, piece)) = own else { return };
        let on = |l: &&Link| (l.from..=l.from + l.long).contains(&mid);
        let Some(link) = piece.body.links.iter().find(on) else {
            return;
        };
        let [at, speed] = piece.body.point(mid);
        let shift = DVec3::from_array(piece.origin.relative_to(v.origin));
        v.of = Some((slot, mid));
        v.guest.at = at + shift;
        v.guest.turn = link.turn;
        (v.guest.speed, v.guest.spin) = if piece.asleep {
            (DVec3::ZERO, DVec3::ZERO)
        } else {
            (speed, link.spin)
        };
    }

    /// Wake a tree that a gust may bring down.
    fn fell(&mut self, land: &Land) {
        // One after the other, as long as there is room. The others stay bent as far
        // as they bear until it is their turn.
        while self.awake.len() < BLOWN {
            let Some(name) = self.due.pop_front() else {
                break;
            };
            if let Some(slot) = self.rouse(name, land, None) {
                self.pieces.get_mut(slot).expect("it is up").blown = true;
                break;
            }
        }
    }
    /// Look at the stems around the bodies, some in each tick: has the ground at
    /// their foot changed, and does a gust come near to what they stand?
    fn go_round(&mut self, visitors: &[Visitor], out: &mut Outside, windy: bool) {
        if self.round.is_empty() {
            // Whoever is still due gets another look at the wind that blows then.
            self.due.clear();
            let from: Vec<Location> = visitors
                .iter()
                .map(|v| v.origin)
                .chain(self.watched)
                .collect();
            let all: BTreeSet<Tile> = from.iter().flat_map(|at| tiles(*at, NEAR)).collect();
            let far = |tile: &Tile| {
                let middle =
                    Location::at_cell(tile[0] * SIDE + SIDE / 2, tile[1] * SIDE + SIDE / 2);
                let one = |at: &Location| {
                    let [x, _, z] = middle.relative_to(*at);
                    x.hypot(z)
                };
                from.iter().map(one).fold(f64::INFINITY, f64::min)
            };
            let mut all: Vec<(f64, Tile)> = all.into_iter().map(|t| (far(&t), t)).collect();
            all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            self.round = all.into_iter().map(|t| t.1).collect();
            self.around.clear();
            self.around.extend(self.round.iter().rev());
            self.idle_probe.clear();
            self.through = 0;
            self.checked_from = from.iter().map(|at| tile_of(*at)).collect();
            self.checked_from.sort_unstable();
            self.checked_from.dedup();
        }
        let Some(&tile) = self.round.last() else {
            return;
        };
        let serial = out.land.serial();
        if self.through == 0 && !windy && self.asleep.get(&tile).is_none_or(BTreeSet::is_empty) {
            let since = self.stands.get(&tile).map_or(0, |s| s.checked);
            if since == serial || !tile_changed(out.land, tile, since) {
                if let Some(stand) = self.stands.get_mut(&tile) {
                    stand.checked = serial;
                    stand.used = self.time;
                }
                self.through = 0;
                self.round.pop();
                return;
            }
        }
        self.ensure(tile);
        let mut stand = std::mem::take(self.stands.get_mut(&tile).expect("a stand"));
        if self.through == 0 {
            stand.scan_serial = serial;
        }
        let mut looks = 0;
        let mut up = vec![];
        let mut felt: Vec<(f64, Name)> = vec![];
        let (air, now) = (out.air, out.over.from);
        let wind =
            |canopy: Canopy, at: Location, above: f64| canopy.wind(air, at, above, now).length();
        let middle = Location::at_cell(tile[0] * SIDE + SIDE / 2, tile[1] * SIDE + SIDE / 2);
        // Gusts are larger than a tile, so only trees that this could move by a
        // good margin ask for the wind in their own place.
        let most = if windy {
            1.4 * wind(Canopy::default(), middle, stand.canopy.top().max(10.))
        } else {
            0.
        };
        // Where trees weigh more, less wind does it.
        let calm = self.calm();
        let start = std::mem::take(&mut self.through);
        for (i, kept) in stand.kept.iter_mut().enumerate().skip(start) {
            let name = kept.stem.name;
            if self.changed.contains(&name) {
                continue;
            }
            let ground = kept.stem.at.cell.map(|c| c >> 4);
            let stamp = out.land.stamp(ground);
            let mut dug = false;
            if stamp > kept.stamp {
                looks += 1;
                dug = kept.look(out.land);
                stand.known &= !kept.falls.is_nan();
                kept.stamp = stamp;
            }
            if dug {
                up.push(name);
            } else if most > calm && kept.falls.is_finite() {
                let tries = self.stood.get(&name).copied().unwrap_or(0.);
                let wakes = (WAKES * kept.falls).max(1.02 * tries);
                let above = kept.stem.tree.height - 0.5 * kept.stem.tree.crown_length();
                if most * stand.canopy.lets(above) > wakes {
                    let over = wind(stand.canopy, kept.stem.at, above) / wakes;
                    if over > 1. {
                        felt.push((over, name));
                    }
                }
            }
            if looks >= LOOKS {
                self.through = i + 1;
                break;
            }
        }
        if self.through == 0 || self.through >= stand.kept.len() {
            stand.checked = stand.scan_serial;
            self.through = 0;
            self.round.pop();
        }
        *self.stands.get_mut(&tile).expect("a stand") = stand;
        felt.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.due.extend(felt.into_iter().map(|f| f.1));
        for name in up {
            self.rouse(name, out.land, None);
        }
        // Trees that stand crooked are bodies, and wind can try them again.
        let leans: Vec<Slot> = self
            .asleep
            .get(&tile)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let mut room = BLOWN.saturating_sub(self.awake.len());
        for slot in leans {
            let piece = self.pieces.get(slot).expect("a sleeper");
            let tree = &piece.body.tree;
            let [low, high] = piece.body.span();
            if low == 0. && high == tree.height && piece.stands() && room > 0 {
                let above = tree.height - 0.5 * tree.crown_length();
                let at = piece.place(piece.body.at);
                if most > piece.stood
                    && wind(piece.canopy, at, above) > (1.02 * piece.stood).max(calm)
                {
                    self.wake(slot);
                    room -= 1;
                }
            }
        }
    }
    /// Wind over open ground, 10 m up, at the nearest tile, m/s.
    fn blows(&self, out: &Outside) -> f64 {
        let Some(tile) = self.around.first() else {
            return 0.;
        };
        let middle = Location::at_cell(tile[0] * SIDE + SIDE / 2, tile[1] * SIDE + SIDE / 2);
        let wind = Canopy::default().wind(out.air, middle, 10., out.over.from);
        wind.length()
    }
    /// Whether all stems around have been told how much wind they stand.
    pub fn knows(&self) -> bool {
        let known = |t: &Tile| self.stands.get(t).is_some_and(|s| s.known);
        !self.around.is_empty() && self.around.iter().all(known)
    }
    /// Number of distinct stem classes whose wind-felling strength has been solved.
    pub fn learned(&self) -> usize {
        self.falls.len()
    }
    /// Number of forest tile stands currently generated and cached in memory.
    pub fn stands_count(&self) -> usize {
        self.stands.len()
    }
    /// Work out how much wind some of the stems stand that have not been told yet, the nearest
    /// tiles first.
    fn learn(&mut self, out: &Outside) {
        let new = |t: &&Tile| self.stands.get(*t).is_none_or(|s| !s.known);
        let Some(&tile) = self.around.iter().find(new) else {
            return;
        };
        self.ensure(tile);
        let most = SOLVES[usize::from(self.blows(out) > STORMS)];
        let (mut told, mut solved) = (0, 0);
        let stand = self.stands.get_mut(&tile).expect("a stand");
        // Thin ones bend out of the wind, and nothing fells them.
        for kept in stand.kept.iter_mut().filter(|k| k.falls.is_nan()) {
            if kept.stem.tree.dbh <= LITHE {
                kept.falls = f64::INFINITY;
                continue;
            }
            if told == TELLS {
                return;
            }
            told += 1;
            let (class, kind) = (kept.class(out.land), kept.stem.tree.kind);
            kept.falls = match self.falls.get(&class) {
                Some(falls) => *falls,
                None if solved < most => {
                    solved += 1;
                    *self
                        .falls
                        .entry(class)
                        .or_insert(class.falls(kind, self.gravity, self.hold))
                }
                None => return,
            };
        }
        stand.known = true;
    }
    /// Some of the sleepers look at the ground and the water around them.
    fn stir(&mut self, land: &Land) {
        let after = self.stirred.take();
        let all = self.pieces.iter().filter(|p| p.1.asleep);
        let next: Vec<Slot> = all
            .map(|p| p.0)
            .skip_while(|slot| after.is_some_and(|a| *slot <= a))
            .take(STIRS)
            .collect();
        self.stirred = next.last().copied();
        let mut stirs = |slot: &Slot| self.pieces.get_mut(*slot).is_some_and(|p| p.stirs(land));
        let up: Vec<Slot> = next.into_iter().filter(&mut stirs).collect();
        up.into_iter().for_each(|slot| self.wake(slot));
    }

    /// Move everything that is awake on by a time in which its surroundings stay
    /// as they are.
    fn go(&mut self, visitors: &mut [Visitor], dt: f64, out: &mut Outside) {
        let awake: Vec<Slot> = self.awake.iter().copied().collect();
        let mut hit: Vec<Hit> = vec![];
        let mut went: Vec<(Slot, Vec<Slot>)> = vec![];
        let mut lone: Vec<Slot> = vec![];
        let mut begin: Vec<(Slot, Moving, Around, f64)> = vec![];
        let visitor_meta: Vec<_> = visitors
            .iter()
            .map(|v| {
                let reach = v.guest.size + v.guest.speed.length() * dt + 0.1;
                (v.of, v.origin, v.guest.at, reach)
            })
            .collect();
        for slot in awake {
            let ropes = self
                .ropes
                .iter()
                .filter(|r| r.1.on == Which::Piece(slot) && !r.1.fresh);
            let ropes: Vec<Slot> = ropes.map(|r| r.0).collect();
            let ends = ropes.iter().filter_map(|r| match self.ropes.get(*r)?.to {
                End::Body(body, _) => visitors.iter().position(|v| v.slot == body),
                End::Place(_) => None,
            });
            let mut near: BTreeSet<usize> = ends.collect();
            let piece = self.pieces.get(slot).expect("it is up");
            let (piece_mid, piece_half) = piece.middle();
            let tree = &piece.body.tree;
            // The two ends bound the wood, not the leaves beside them.
            let crown = (0.5 * tree.crown_width()).max(tree.frond_reach(tree.height));
            let other =
                |of: (Slot, f64)| self.pieces.get(of.0).is_some_and(|p| p.name != piece.name);
            near.extend((0..visitors.len()).filter(|&i| {
                let (of, origin, at, reach) = visitor_meta[i];
                if !of.is_none_or(other) {
                    return false;
                }
                let from = DVec3::from_array(origin.relative_to(piece.origin)) + at;
                let bound = piece_half + reach + crown;
                if (from - piece_mid).length_squared() > bound * bound {
                    return false;
                }
                piece.body.nears(from, reach)
            }));
            // One that nothing holds or hits begins a step as long as it bears, of one
            // tick or several. Whatever meets it on the way finds it where it began.
            if near.is_empty() && ropes.is_empty() && piece.sawing.is_none() {
                if piece.next.is_none() {
                    let ticks = (piece.body.holds(false) / dt + 1e-6).floor().max(1.);
                    let long = if piece.owes > 0. {
                        piece.owes + dt
                    } else {
                        ticks * dt
                    };
                    let body = piece.body.clone();
                    begin.push((slot, body, self.look(slot, out), long));
                }
                lone.push(slot);
                continue;
            }
            let around = self.look(slot, out);
            let piece = self.pieces.get_mut(slot).expect("it is up");
            piece.next = None;
            if near.is_empty() {
                let mut cables = self.cables(slot, &ropes, &[], visitors);
                let piece = self.pieces.get_mut(slot).expect("it is up");
                piece
                    .body
                    .step(piece.owes + dt, &around, &mut [], &mut cables);
                self.wound(&ropes, cables);
                went.push((slot, ropes));
            } else {
                if piece.owes > 0. {
                    piece.body.step(piece.owes, &around, &mut [], &mut []);
                }
                if piece.body.tree.kind.palm > 0.
                    && near.iter().any(|&i| !visitors[i].guest.is_tree())
                {
                    let turn = leaning(piece.leans) * DQuat::from_rotation_y(piece.yaw);
                    piece.body.face_fronds(super::looks(piece.seed), turn);
                }
                let hard = piece.body.is_touched()
                    || near.iter().any(|&i| strikes(&visitors[i], piece, dt));
                hit.push(Hit {
                    hard,
                    slot,
                    around,
                    near: near.into_iter().collect(),
                    ropes,
                    since: 0.,
                });
            }
        }
        begin
            .par_iter_mut()
            .with_min_len(2)
            .for_each(|(_, body, around, long)| body.step(*long, around, &mut [], &mut []));
        for (slot, body, _, long) in begin {
            let piece = self.pieces.get_mut(slot).expect("it is up");
            piece.next = Some((Box::new(body), long));
        }
        for slot in lone {
            let piece = self.pieces.get_mut(slot).expect("it is up");
            if self.meet.enabled {
                piece.mates.clear();
            }
            let gone = piece.owes + dt;
            match piece.next.take_if(|next| gone > next.1 - 1e-9) {
                Some((body, long)) => {
                    piece.body = *body;
                    // Nothing is left unless ticks changed their length on the way.
                    let left = gone - long;
                    piece.owes = if left > 1e-9 { left } else { 0. };
                    self.settle(slot, false, long, out);
                }
                None => piece.owes = gone,
            }
        }
        // Split colliding trees into disjoint contact islands so independent groups step in
        // parallel and at their own finest substep.
        let mut hit_out = HitOut::default();
        let mut done_hits: Vec<Hit> = Vec::with_capacity(hit.len());
        let islands = split_hit_islands(hit, visitors);
        let mut parallel: Vec<HitIsland> = vec![];
        let mut serial: Vec<Vec<Hit>> = vec![];
        for group in islands {
            let has_ropes = group.iter().any(|h| !h.ropes.is_empty());
            if has_ropes {
                serial.push(group);
                continue;
            }
            let mut local_visitors_idx: Vec<usize> = vec![];
            let mut visitor_map: BTreeMap<usize, usize> = BTreeMap::new();
            for h in &group {
                for &idx in &h.near {
                    visitor_map.entry(idx).or_insert_with(|| {
                        let k = local_visitors_idx.len();
                        local_visitors_idx.push(idx);
                        k
                    });
                }
            }
            let mut local_visitors: Vec<Visitor> = Vec::with_capacity(local_visitors_idx.len());
            for &idx in &local_visitors_idx {
                local_visitors.push(std::mem::replace(
                    &mut visitors[idx],
                    Visitor {
                        slot: Slot::default(),
                        origin: Location::ZERO,
                        guest: Guest {
                            name: 0,
                            at: DVec3::ZERO,
                            turn: DQuat::IDENTITY,
                            speed: DVec3::ZERO,
                            spin: DVec3::ZERO,
                            mobility: [[0.; 6]; 6],
                            shapes: vec![],
                            size: 0.,
                            got: [DVec3::ZERO; 2],
                        },
                        held: [DVec3::ZERO; 2],
                        later: Vec::new(),
                        of: None,
                    },
                ));
            }
            let mut bodies: BTreeMap<Slot, (Moving, Location)> = BTreeMap::new();
            let mut finest = dt;
            for h in &group {
                let piece = self.pieces.get(h.slot).expect("it is up");
                finest = finest.min(piece.body.holds(h.hard).min(BENDS));
                bodies.insert(h.slot, (piece.body.clone(), piece.origin));
            }
            let local_hits: Vec<Hit> = group
                .into_iter()
                .map(|mut h| {
                    for idx in &mut h.near {
                        *idx = visitor_map[idx];
                    }
                    h
                })
                .collect();
            let parts = (dt / finest - 1e-6).ceil().max(1.) as usize;
            parallel.push(HitIsland {
                hits: local_hits,
                bodies,
                visitor_indices: local_visitors_idx,
                visitors: local_visitors,
                parts,
                meet_enabled: self.meet.enabled,
                touched_pairs: vec![],
                pushed: BTreeMap::new(),
                other_gives: BTreeMap::new(),
                stopped_part: None,
            });
        }
        parallel.par_iter_mut().for_each(|island| island.step(dt));
        for mut island in parallel {
            for (&orig_idx, v) in island.visitor_indices.iter().zip(island.visitors) {
                visitors[orig_idx] = v;
            }
            for (slot, (body, _)) in island.bodies {
                if let Some(piece) = self.pieces.get_mut(slot) {
                    piece.body = body;
                    if self.meet.enabled {
                        piece.mates.clear();
                    }
                }
            }
            if self.meet.enabled {
                for (a, b) in island.touched_pairs {
                    for (one, mate) in [(a, b), (b, a)] {
                        if let Some(piece) = self.pieces.get_mut(one)
                            && !piece.mates.contains(&mate)
                        {
                            piece.mates.push(mate);
                        }
                    }
                }
            }
            for (slot, imp) in island.pushed {
                *hit_out.pushed.entry(slot).or_default() += imp;
            }
            for (slot, list) in island.other_gives {
                if let Some(mate) = self.pieces.get_mut(slot) {
                    if mate.asleep {
                        hit_out.slept_gives.entry(slot).or_default().extend(list);
                    } else {
                        for (mid, got) in list {
                            mate.body.give(mid, got);
                        }
                    }
                }
            }
            // Remap hit.near back to global visitor indices.
            for h in &mut island.hits {
                for idx in &mut h.near {
                    *idx = island.visitor_indices[*idx];
                }
            }
            if let Some(part) = island.stopped_part {
                let parts = island.parts;
                self.tear(&mut island.hits, part as f64 * dt / parts as f64, out);
                self.step_hits(
                    &mut island.hits,
                    visitors,
                    dt,
                    (part + 1)..=parts,
                    &mut hit_out,
                    out,
                );
            }
            done_hits.extend(island.hits);
        }
        for mut group in serial {
            let holds = |h: &Hit| {
                let body = &self.pieces.get(h.slot).expect("it is up").body;
                body.holds(h.hard).min(BENDS)
            };
            let finest = group.iter().map(holds).fold(dt, f64::min);
            let parts = (dt / finest - 1e-6).ceil().max(1.) as usize;
            self.step_hits(&mut group, visitors, dt, 1..=parts, &mut hit_out, out);
            done_hits.extend(group);
        }
        if self.meet.enabled {
            self.lean(&hit_out.pushed, &mut hit_out.slept_gives, dt);
        }
        for (slot, ropes) in went {
            self.settle_after(slot, &ropes, dt, out);
        }
        // Nothing but a rounding is left where one broke at the very end.
        for h in done_hits.into_iter().filter(|h| h.since < (1. - 1e-6) * dt) {
            self.settle_after(h.slot, &h.ropes, dt - h.since, out);
        }
    }
    fn step_hits(
        &mut self,
        hit: &mut Vec<Hit>,
        visitors: &mut [Visitor],
        dt: f64,
        range: std::ops::RangeInclusive<usize>,
        hit_out: &mut HitOut,
        out: &mut Outside,
    ) {
        let parts = *range.end();
        let mut used_visitors: Vec<usize> = vec![];
        for h in hit.iter() {
            for &idx in &h.near {
                if !used_visitors.contains(&idx) {
                    used_visitors.push(idx);
                }
            }
        }
        let step_dt = dt / parts as f64;
        for part in range {
            let active_slots: BTreeSet<Slot> = hit.iter().map(|h| h.slot).collect();
            let mut touched_pairs: Vec<(Slot, Slot)> = vec![];
            if self.meet.enabled {
                for h in hit.iter() {
                    if let Some(piece) = self.pieces.get_mut(h.slot) {
                        piece.mates.clear();
                    }
                }
            }
            for Hit {
                slot,
                around,
                near,
                ropes,
                ..
            } in hit.iter()
            {
                let mut cables = self.cables(*slot, ropes, near, visitors);
                let piece = self.pieces.get_mut(*slot).expect("it is up");
                let shift = |v: &Visitor| DVec3::from_array(v.origin.relative_to(piece.origin));
                let lend = |&i: &usize| {
                    let v = &mut visitors[i];
                    let shapes = std::mem::take(&mut v.guest.shapes);
                    Guest {
                        at: v.guest.at + shift(v),
                        shapes,
                        name: match v.of {
                            Some((other, _)) if other < *slot && active_slots.contains(&other) => {
                                v.guest.name | Guest::LIMBS
                            }
                            _ => v.guest.name,
                        },
                        ..v.guest.clone()
                    }
                };
                let mut guests: Vec<Guest> = near.iter().map(lend).collect();
                piece
                    .body
                    .timed(step_dt, around, &mut guests, &mut cables, |i, t, j| {
                        visitors[near[i]].later.push((t, j));
                    });
                if self.meet.enabled {
                    let owner = |i: usize| visitors[near[i]].of.map(|of| of.0);
                    for other in piece.body.touched(&guests).filter_map(owner) {
                        touched_pairs.push((*slot, other));
                    }
                }
                let mut gives: Vec<(Slot, f64, [DVec3; 2])> = vec![];
                for (&i, guest) in near.iter().zip(guests) {
                    let v = &mut visitors[i];
                    v.guest = Guest {
                        at: guest.at - shift(v),
                        name: v.guest.name,
                        ..guest
                    };
                    if let Some((other, mid)) = v.of {
                        let got = std::mem::take(&mut v.guest.got);
                        gives.push((other, mid, got));
                    }
                }
                for (other, mid, got) in gives {
                    *hit_out.pushed.entry(other).or_default() += got[0].length();
                    if let Some(mate) = self.pieces.get_mut(other) {
                        if mate.asleep {
                            if got[0].length_squared() > 0. || got[1].length_squared() > 0. {
                                hit_out
                                    .slept_gives
                                    .entry(other)
                                    .or_default()
                                    .push((mid, got));
                            }
                        } else {
                            mate.body.give(mid, got);
                        }
                    }
                }
                self.wound(ropes, cables);
            }
            if self.meet.enabled {
                for (a, b) in touched_pairs {
                    for (one, mate) in [(a, b), (b, a)] {
                        if let Some(piece) = self.pieces.get_mut(one)
                            && !piece.mates.contains(&mate)
                        {
                            piece.mates.push(mate);
                        }
                    }
                }
            }
            for &idx in &used_visitors {
                let v = &mut visitors[idx];
                if v.of.is_some() {
                    self.follow(v);
                    continue;
                }
                v.drift(step_dt);
            }
            self.tear(hit, part as f64 * step_dt, out);
        }
    }
    /// Note how hard trees push each other. One that sleeps wakes under more than it slept
    /// under, keeping the blow's full impulse and moment.
    fn lean(
        &mut self,
        pushed: &BTreeMap<Slot, f64>,
        slept_gives: &mut BTreeMap<Slot, Vec<(f64, [DVec3; 2])>>,
        dt: f64,
    ) {
        let law = self.meet;
        for &slot in &self.awake {
            let push = pushed.get(&slot).map_or(0., |j| j / dt);
            self.pieces.get_mut(slot).expect("it is up").bears = push;
        }
        let gravity = self.gravity;
        let wakes = |(slot, j): (&Slot, &f64)| {
            let piece = self.pieces.get(*slot).filter(|p| p.asleep)?;
            let bears =
                law.wake_weight * piece.body.mass() * gravity + (1. + law.wake_extra) * piece.bears;
            (j / dt > bears).then_some(*slot)
        };
        let up: Vec<Slot> = pushed.iter().filter_map(wakes).collect();
        for slot in up {
            self.wake(slot);
            if let Some(impulses) = slept_gives.remove(&slot)
                && let Some(piece) = self.pieces.get_mut(slot)
            {
                for (mid, got) in impulses {
                    piece.body.give(mid, got);
                }
            }
        }
    }
    /// Break what a body has bent too far in the step that has just ended, `now` into
    /// the turn. A stem that held on to the end of the turn would stop a fast body the
    /// better the longer the turn is.
    fn tear(&mut self, hit: &mut Vec<Hit>, now: f64, out: &mut Outside) {
        for i in 0..hit.len() {
            let slot = hit[i].slot;
            if !self.pieces.get(slot).expect("it is up").body.gives() {
                continue;
            }
            let ropes = std::mem::take(&mut hit[i].ropes);
            let top = self.settle_after(slot, &ropes, now - hit[i].since, out);
            hit[i].since = now;
            let Some(top) = top else {
                // It has a joint more now.
                hit[i].ropes = ropes;
                hit[i].around = self.look(slot, out);
                continue;
            };
            let above = |r: &Slot| {
                self.ropes
                    .get(*r)
                    .is_some_and(|r| r.on == Which::Piece(top))
            };
            let (above, below) = ropes.into_iter().partition(above);
            hit[i].ropes = below;
            hit[i].around = self.look(slot, out);
            hit.push(Hit {
                hard: true,
                slot: top,
                around: self.look(top, out),
                near: hit[i].near.clone(),
                ropes: above,
                since: now,
            });
        }
    }
    /// The same as `settle` for a piece that went on by `dt` and by what it owed.
    fn settle_after(
        &mut self,
        slot: Slot,
        ropes: &[Slot],
        dt: f64,
        out: &mut Outside,
    ) -> Option<Slot> {
        let pulls = |r: &Slot| self.ropes.get(*r).is_some_and(|r| r.cable.pull > 0.);
        let taut = ropes.iter().any(pulls);
        let piece = self.pieces.get_mut(slot).expect("it is up");
        let took = dt + std::mem::take(&mut piece.owes);
        self.settle(slot, taut, took, out)
    }
    /// The cables on a piece, in its own metres, and their guests by where they
    /// are in `near`.
    fn cables(&self, on: Slot, ropes: &[Slot], near: &[usize], visitors: &[Visitor]) -> Vec<Cable> {
        let origin = self.pieces.get(on).expect("it is up").origin;
        let one = |r: &Slot| {
            let rope = self.ropes.get(*r).expect("a rope");
            let (to, guest) = match rope.to {
                End::Place(at) => (at.relative_to(origin), None),
                End::Body(body, own) => (own, near.iter().position(|&i| visitors[i].slot == body)),
            };
            Cable {
                to: DVec3::from_array(to),
                guest,
                ..rope.cable
            }
        };
        ropes.iter().map(one).collect()
    }
    fn wound(&mut self, ropes: &[Slot], cables: Vec<Cable>) {
        for (r, cable) in ropes.iter().zip(cables) {
            let rope = self.ropes.get_mut(*r).expect("a rope");
            rope.peaks = rope.peaks.map(|p| p.max(cable.pull));
            rope.cable = cable;
        }
    }
    /// After a piece moved by `dt`: give loads back, break, dig, and fall asleep.
    /// Returns its upper part if it broke.
    fn settle(&mut self, slot: Slot, taut: bool, dt: f64, out: &mut Outside) -> Option<Slot> {
        let mut blasted = false;
        if self.exhaust.enabled && !self.blasts.is_empty() {
            let law = self.exhaust;
            let piece = self.pieces.get_mut(slot).expect("it is up");
            let joints = piece.body.joints();
            let origin = piece.origin;
            for (l, w) in piece.body.links.iter_mut().zip(joints.windows(2)) {
                let mid = origin.translated((0.5 * (w[0] + w[1])).to_array());
                let mut wind = DVec3::ZERO;
                let mut heat = 0.0f64;
                for wave in self.blasts.values().flatten() {
                    wind += wave.wind_at(mid);
                    heat += wave.heat_at(mid);
                }
                let speed = wind.length();
                if speed >= law.wake_wind {
                    blasted = true;
                }
                if l.leaves > 0. && l.limbs.widest > 0. {
                    let wind_strip = ((speed - law.strip_wind) / law.strip_wind.max(1.)).max(0.);
                    let heat_strip = ((heat - law.scorches) / law.scorches.max(1.)).max(0.);
                    let drop = (wind_strip + heat_strip) * law.strip_rate * dt;
                    if drop > 0. {
                        l.leaves = (l.leaves - drop).max(0.);
                    }
                }
            }
        }
        let piece = self.pieces.get_mut(slot).expect("it is up");
        if !self.saw_dirty && self.sawn.contains(&piece.name) {
            // A cancelled kerf keeps bending in the wind. Its opening,
            // the crown velocity and a lifting plate all belong to the save.
            self.saw_dirty = true;
        }
        piece.due += dt;
        // The ground gets a blow at once, and the load of what lies there in
        // larger portions.
        let fast = piece.body.energy()[0] > 0.5 * piece.body.mass();
        if piece.body.gives() {
            self.borne += piece.hand(out.land, &mut { ALL });
        } else if fast || piece.due > 0.09 {
            self.borne += piece.hand(out.land, &mut self.presses);
        }
        piece.carry(out.land, dt);
        let held = taut || blasted || piece.body.is_held();
        if piece.body.gives() {
            let place = piece.draw.next();
            piece.tears = piece.body.torn().unwrap_or(piece.tears);
            let sawn = piece.body.sawn;
            if let Some(top) = piece.body.snap(place) {
                let edge =
                    if sawn.is_some_and(|c| !c.split && (top.span()[0] - c.height).abs() < 1e-5) {
                        Edge::Sawn
                    } else {
                        Edge::Torn
                    };
                return Some(self.part(slot, top, edge));
            }
        }
        // Water carries some of them far away.
        if piece.body.at.with_y(0.).length() > 500. {
            let at = piece.place(piece.body.at);
            let origin = Location::at_cell(at.cell[0] & !63, at.cell[1] & !63);
            piece
                .body
                .shift(DVec3::from_array(origin.relative_to(piece.origin)));
            piece.origin = origin;
        }
        piece.regrow(out.land, dt, self.hold.roots);
        if !piece.rest(dt, held) {
            return None;
        }
        self.borne += piece.hand(out.land, &mut { ALL });
        piece.fill(out.land);
        let [low, high] = piece.body.span();
        let whole = low == 0. && high == piece.body.tree.height;
        // As a stem it could not hold what leans on it.
        let whole =
            whole && (!self.meet.enabled || !self.pieces.iter().any(|p| p.1.mates.contains(&slot)));
        let piece = self.pieces.get_mut(slot).expect("it is up");
        let stripped = piece.body.links.iter().any(|l| l.leaves < 1. - 0.01);
        self.awake.remove(&slot);
        if whole && piece.sawing.is_none() && piece.body.is_sound() && !stripped {
            let (name, stood) = (piece.name, piece.stood);
            if stood > 0. {
                let most = self.stood.entry(name).or_default();
                *most = most.max(stood);
            }
            self.changed.remove(&name);
            *self.changes.entry(name.tile).or_default() += 1;
            self.pieces.remove(slot);
            return None;
        }
        piece.sleep(out.land);
        let tile = tile_of(piece.place(piece.middle().0));
        self.asleep.entry(tile).or_default().insert(slot);
        None
    }
}

impl Kept {
    fn foot(&mut self, land: &Land) -> f64 {
        if self.foot.is_nan() {
            self.foot = soil(&land.virgin(self.stem.at));
        }
        self.foot
    }
    fn table(&mut self, land: &Land) -> f64 {
        if self.table.is_nan() {
            self.table = site::home(land, self.stem.at, STANDARD_GRAVITY)
                .table()
                .clamp(0., DRY);
        }
        self.table
    }
    /// Look at the ground around the foot. True where more of it has gone since
    /// the last time, or water has come.
    fn look(&mut self, land: &Land) -> bool {
        let tree = &self.stem.tree;
        let r = 1.6 * tree.dbh.powf(0.77);
        let ways = [[0., 0.], [r, 0.], [-r, 0.], [0., r], [0., -r]];
        let gone = ways.map(|[x, z]| {
            let at = self.stem.at.translated([x, 0., z]);
            soil(&land.virgin(at)) - soil(&land.glance(at))
        });
        let most = gone.into_iter().fold(0., f64::max);
        let table = site::now(land, self.stem.at, STANDARD_GRAVITY)
            .table()
            .clamp(0., DRY);
        let was = self.table(land);
        let news = most > self.gone + DUG || table < was - RISES;
        if news || most < self.gone - DUG || table > was + RISES {
            (self.gone, self.table, self.falls) = (most, table, f64::NAN);
        }
        news
    }
    fn class(&mut self, land: &Land) -> Class {
        let table = self.table(land);
        let step = |v: f64, by: f64| (v.max(1e-6).ln() / by).floor() as i32;
        let tree = &self.stem.tree;
        let home = site::home(land, self.stem.at, STANDARD_GRAVITY);
        let is = land.soil_at(self.stem.at);
        let parts = home.now.layer.fractions();
        let quarter = |v: f64| (4. * v).round() as i32;
        let [a, b, c, d] = parts.map(quarter);
        Class {
            kind: tree.kind.name,
            size: [
                step(tree.dbh, 0.1),
                step(tree.height / tree.dbh, 0.1),
                step(home.rootable, 0.25),
            ],
            open: (2. * tree.open).round() as i32,
            dead: (tree.dead / 5.).ceil() as i32,
            // Roots drink from the soil below its skin.
            soil: [
                a,
                b,
                c,
                d,
                quarter(is.damp),
                quarter(table),
                (10. * self.gone).round() as i32,
            ],
        }
    }
}
impl Class {
    /// Wind that fells a tree of this class, of the thinnest that belong to it.
    fn falls(&self, kind: &'static Species, gravity: f64, hold: Hold) -> f64 {
        let [dbh, slim, deep] = self.size.map(f64::from);
        let dbh = (0.1 * dbh).exp();
        let mut tree = Tree::new(kind, dbh, dbh * (0.1 * slim).exp());
        tree.open = 0.5 * f64::from(self.open);
        tree = if self.dead > 0 {
            tree.died(5. * f64::from(self.dead))
        } else {
            tree
        };
        let [a, b, c, d, moist, table, gone] = self.soil.map(f64::from);
        let sum = (a + b + c + d).max(1.);
        let depth = (0.25 * deep).exp();
        let parts = [a, b, c, d].map(|v| v / sum);
        let mut ground = Ground::new(parts, depth, 0.25 * moist)
            .under(gravity)
            .without(0.1 * gone);
        if table < 4. * DRY {
            ground = ground.wet_below(0.25 * table);
        }
        blows(
            &tree,
            stands_with(&tree, &ground, hold.wood, hold.roots).force,
        )
    }
}
/// How far along a jet the ground or water begins, out to `range` m.
fn blast_meets(land: &Land, blast: &Blast, range: f64) -> Option<f64> {
    let from = blast.from;
    let gap = |s: f64| {
        let p = from.translated(blast.way.map(|v| v * s));
        let g = land.glance(p);
        p.local[1] - g.height - g.water.max(0.)
    };
    let (mut before, mut s) = (0., 0.);
    for _ in 0..200 {
        let g = gap(s);
        if g < 0.01 {
            for _ in 0..8 {
                let half = 0.5 * (before + s);
                if gap(half) > 0. {
                    before = half;
                } else {
                    s = half;
                }
            }
            return Some(s);
        }
        before = s;
        s += (g / (0.25 - blast.way[1]).max(0.1)).max(0.1);
        if s > range {
            return None;
        }
    }
    None
}
/// Build wall-jet waves from active blasts of one craft for trees, grass and debris.
pub(super) fn build_blasts(
    jets: &[Blast],
    air: &Air,
    land: &Land,
    max_reach: f64,
) -> Vec<BlastWave> {
    if max_reach <= 0. {
        return Vec::new();
    }
    let range = |b: &Blast| 2. * b.plume.force.max(0.).sqrt();
    let first = jets
        .iter()
        .filter(|j| j.plume.force > 0.)
        .filter_map(|b| blast_meets(land, b, range(b)))
        .fold(f64::INFINITY, f64::min);
    if !first.is_finite() {
        return Vec::new();
    }
    let apart = BLAST_APART * first;
    let wall_growth = f64::from(9) / 100.;
    let calm_edge = f64::from(6);
    Blast::join(jets, apart)
        .into_iter()
        .filter_map(|b| {
            let away = blast_meets(land, &b, range(&b))?;
            let hit = b.from.translated(b.way.map(|v| v * away));
            let raw_up = DVec3::from_array(land.glance(hit).normal).normalize_or(DVec3::Y);
            let reach =
                Reach::new(&b, away, air, BLAST_ROUGH, LEAST_BLAST).over(raw_up.to_array(), 0.);
            if reach.radius() <= 0. {
                return None;
            }
            let side = raw_up.any_orthonormal_vector();
            let mut speed = 0.0f64;
            for r in [2., f64::from(5), 10., f64::from(20)] {
                if r > max_reach {
                    continue;
                }
                let above = 0.25 * (wall_growth * r + 0.01 * away);
                let sample = hit.translated((r * side + above * raw_up).to_array());
                let w = DVec3::from_array(reach.wind(sample));
                let horiz = (w - w.dot(raw_up) * raw_up).length();
                speed = speed.max(horiz * r);
            }
            if speed <= 0. {
                return None;
            }
            let outer = reach.radius().max(speed / calm_edge).min(max_reach);
            Some(BlastWave {
                at: hit,
                speed,
                reach: outer,
                away,
                force: b.plume.force,
                jet: Arc::new(reach),
            })
        })
        .collect()
}

/// Whether one 2-chunk-tall row of ground chunks under or bordering a plant tile changed.
fn tile_row_changed(land: &Land, tile: Tile, row: usize, since: u64) -> bool {
    let chunks = SIDE >> 4;
    let [x0, z0] = tile.map(|t| t * chunks);
    let z = z0 - 1 + 2 * row as i128;
    let mut x = x0 - 1;
    while x < x0 + chunks {
        if land.stamp([x, z]) > since {
            return true;
        }
        x += 2;
    }
    false
}
/// Whether any ground chunk under or bordering a plant tile changed after `since`.
fn tile_changed(land: &Land, tile: Tile, since: u64) -> bool {
    let rows = ((SIDE >> 4) / 2 + 1) as usize;
    (0..rows).any(|row| tile_row_changed(land, tile, row, since))
}
/// Tiles within so many metres.
pub(super) fn tiles(at: Location, far: f64) -> impl Iterator<Item = Tile> {
    let reach = (far / CELL).ceil() as i128;
    let [x, z] = at
        .cell
        .map(|c| [(c - reach).div_euclid(SIDE), (c + reach).div_euclid(SIDE)]);
    (z[0]..=z[1]).flat_map(move |z| (x[0]..=x[1]).map(move |x| [x, z]))
}
/// The share of the way from `a` to `b` that is nearest to the origin.
fn nearest(a: DVec3, b: DVec3) -> f64 {
    (-a.dot(b - a) / (b - a).length_squared()).clamp(0., 1.)
}
/// Whether a body and the stem of a piece meet within a time.
fn strikes(v: &Visitor, piece: &Piece, dt: f64) -> bool {
    let (g, body) = (&v.guest, &piece.body);
    let mut foot = body.at - DVec3::from_array(v.origin.relative_to(piece.origin));
    let mut speed = body.speed;
    body.links.iter().any(|l| {
        let way = l.long * l.axis();
        let top = foot + way;
        let past = |at: DVec3, v: DVec3| (v - g.speed(at)).length();
        let fast = past(foot, speed).max(past(top, speed + l.spin.cross(way)));
        let thick = |s: f64| {
            (0.5 * body.tree.diameter(l.from + s * l.long))
                .max(body.tree.frond_reach(l.from + l.long))
        };
        let near = touches(g, foot, top, fast * dt + 0.05, thick).is_some();
        (foot, speed) = (top, speed + l.spin.cross(way));
        near
    })
}
/// Where on its way from `a` to `b` a stem comes within `ahead` of a body, at the lower edge of
/// what comes at it: over that it bends, as its foot stays behind.
fn touches(g: &Guest, a: DVec3, b: DVec3, ahead: f64, thick: impl Fn(f64) -> f64) -> Option<f64> {
    let near = |shape: &Shape| {
        let (s, _, _, gap) = shape.near(g, a, b);
        (gap < thick(s) + ahead).then_some((gap, s, *shape))
    };
    let first = |a: (f64, f64, Shape), b: (f64, f64, Shape)| if b.0 < a.0 { b } else { a };
    let (_, s, shape) = g.shapes.iter().filter_map(near).reduce(first)?;
    Some(shape.lowest(g, a, b, s))
}

/// Cables.
impl Woods {
    /// A steel cable of 14 mm: 11 MN over its length.
    const STIFF: f64 = 1.1e7;
    pub fn tie(&mut self, on: Which, height: f64, to: End) -> Slot {
        let cable = Cable {
            on: height,
            to: DVec3::ZERO,
            guest: None,
            long: 0.,
            stiff: 0.,
            winds: 0.,
            most: 1.5e5,
            pull: 0.,
        };
        self.ropes.add(Rope {
            on,
            height,
            to,
            cable,
            peaks: [0.; 2],
            fresh: true,
        })
    }
    pub fn wind(&mut self, rope: Slot, speed: f64, most: f64) {
        if let Some(rope) = self.ropes.get_mut(rope) {
            (rope.cable.winds, rope.cable.most) = (speed, most);
        }
    }
    pub fn untie(&mut self, rope: Slot) {
        self.ropes.remove(rope);
    }
    /// Both ends of a cable.
    fn ends(
        &self,
        rope: &Rope,
        body: impl Fn(Slot) -> Option<(Location, DQuat)>,
    ) -> Option<[Location; 2]> {
        let on = match rope.on {
            Which::Piece(slot) => {
                let piece = self.pieces.get(slot)?;
                piece.place(piece.body.point(rope.height)[0])
            }
            Which::Stem(name) => {
                let stand = self.stands.get(&name.tile)?;
                let kept = stand.kept.iter().find(|k| k.stem.name == name)?;
                kept.stem.at.translated([0., kept.foot + rope.height, 0.])
            }
        };
        let to = match rope.to {
            End::Place(at) => at,
            End::Body(slot, own) => {
                let (at, turn) = body(slot)?;
                at.translated((turn * DVec3::from_array(own)).to_array())
            }
        };
        Some([on, to])
    }
    pub fn cable(&self, rope: Slot, look: &Look<Body>) -> Option<([f64; 2], [Location; 2])> {
        let rope = self.ropes.get(rope)?;
        let body = |slot| {
            look.last(slot)
                .map(|b| (b[0].at, DQuat::from_array(b[0].turn)))
        };
        Some((rope.peaks, self.ends(rope, body)?))
    }
    /// Wake trees whose cable is taut.
    fn pull(&mut self, visitors: &[Visitor], land: &Land, dt: f64) {
        let all: Vec<Slot> = self.ropes.iter().map(|r| r.0).collect();
        for slot in all {
            self.ropes.get_mut(slot).expect("a rope").peaks[0] = 0.;
            if let Some(&Rope {
                on: Which::Stem(name),
                ..
            }) = self.ropes.get(slot)
            {
                if self.changed.contains(&name) {
                    // Whatever holds that height now.
                    let high = self.ropes.get(slot).expect("a rope").height;
                    let holds = |p: &(Slot, &Piece)| {
                        let [low, top] = p.1.body.span();
                        p.1.name == name && low <= high && high <= top
                    };
                    let on = self.pieces.iter().find(holds).map(|p| p.0);
                    if let Some(on) = on {
                        self.ropes.get_mut(slot).expect("a rope").on = Which::Piece(on);
                    }
                } else {
                    self.ensure(name.tile);
                    let stand = self.stands.get_mut(&name.tile).expect("a stand");
                    if let Some(k) = stand.kept.iter_mut().find(|k| k.stem.name == name) {
                        k.foot(land);
                    }
                }
            }
            let rope = self.ropes.get(slot).expect("a rope");
            let body = |slot| {
                let v = visitors.iter().find(|v| v.slot == slot)?;
                Some((v.origin, v.guest.turn))
            };
            let Some([a, b]) = self.ends(rope, body) else {
                self.ropes.remove(slot);
                continue;
            };
            let far = DVec3::from_array(b.relative_to(a)).length();
            let rope = self.ropes.get_mut(slot).expect("a rope");
            if rope.fresh {
                rope.fresh = false;
                rope.cable.long = far;
                rope.cable.stiff = Self::STIFF / far.max(1.);
            }
            let (on, taut) = (
                rope.on,
                far > rope.cable.long - 0.01 && rope.cable.winds >= 0.,
            );
            if (taut && rope.cable.winds > 0.) || far > rope.cable.long + 1e-3 {
                if let Some(up) = self.up(on, land) {
                    self.ropes.get_mut(slot).expect("a rope").on = Which::Piece(up);
                }
            } else {
                rope.cable.pull = 0.;
                rope.cable.long = (rope.cable.long - rope.cable.winds * dt).max(0.);
            }
        }
    }
    /// The nearest bark to a place.
    pub fn find(
        &self,
        at: Location,
        reach: f64,
        height: &dyn Fn(Location) -> f64,
    ) -> Option<Found> {
        let mut found: Option<Found> = None;
        let mut offer = |one: Found| {
            if one.gap < found.map_or(reach, |f| f.gap) {
                found = Some(one);
            }
        };
        for tile in tiles(at, reach + 1.) {
            for stem in self.standing(tile) {
                let [x, _, z] = stem.at.relative_to(at);
                if x.hypot(z) > reach + stem.tree.dbh {
                    continue;
                }
                let foot = dvec3(x, height(stem.at) - at.local[1], z);
                let top = foot + leaning(stem.leans) * (stem.tree.height * DVec3::Y);
                let s = nearest(foot, top);
                let z = s * stem.tree.height;
                let gap = foot.lerp(top, s).length() - 0.5 * stem.tree.diameter(z);
                let which = Which::Stem(stem.name);
                offer(Found {
                    which,
                    tree: stem.tree,
                    height: z,
                    gap,
                });
            }
        }
        for (slot, piece) in self.pieces.iter() {
            let from = DVec3::from_array(piece.origin.relative_to(at));
            // As it is drawn while it stands, see `Drawn::lay`.
            let leans = match piece.body.lean() < 0.3 {
                true => leaning(piece.leans),
                false => DQuat::IDENTITY,
            };
            let joints = piece.body.joints();
            for (w, l) in joints.windows(2).zip(&piece.body.links) {
                let aside = |z: f64| l.turn * (leans * (z * DVec3::Y) - z * DVec3::Y);
                let a = w[0] + from + aside(l.from);
                let b = w[1] + from + aside(l.from + l.long);
                let s = nearest(a, b);
                let height = l.from + s * l.long;
                let gap = a.lerp(b, s).length() - 0.5 * piece.body.tree.diameter(height);
                offer(Found {
                    which: Which::Piece(slot),
                    tree: piece.body.tree,
                    height,
                    gap,
                });
            }
        }
        found
    }
}

#[cfg(test)]
mod tests;
