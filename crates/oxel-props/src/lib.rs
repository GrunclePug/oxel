//! Rocks, signs, benches and whatever else stands in a place. A map says what stands
//! where with [`Thing`]. Each is one body among all others, so
//! everything runs into it, from the moment that something comes near. What nothing comes
//! near costs the tick and the card nothing, so a map may have thousands.
//!
//! ```ignore
//! fn things() -> Vec<Thing> {
//!     let sign = Thing::new(&kinds::PARKING_SIGN, [14.9, -4.], FRAC_PI_2);
//!     let rocks = strewn(&ROCKS, 7, [[-80., -90.], [80., 0.]], |at| {
//!         (shore(at) < -4.).then_some(Strewn { stones: 3., largest: 2.5 })
//!     });
//!     std::iter::once(sign).chain(rocks).collect()
//! }
//! ```
mod contact;
pub mod frame;
pub mod kinds;
pub mod model;
#[cfg(test)]
mod sample;
pub mod splinter;
mod strewn;
#[cfg(test)]
mod tests;

pub use contact::{Side, sides};
pub use frame::marked;
pub use kinds::Kind;
pub use oxel_bodies::{Rod, Section, Stuff};
pub use oxel_ground::{Location, systems::Slot};
pub use strewn::{Strewn, strewn};

/// Credits for the models embedded in `assets/things/`.
pub const CREDIT: &str = include_str!("../assets/things/ATTRIBUTION.md");

use contact::Cut;
use glam::{DQuat, DVec3, dvec3};
use kinds::Hold;
use oxel_bodies::{Bodies, Pose, Solid};
use oxel_ground::{
    Domain,
    systems::{params, params::*},
};
use std::{
    collections::BTreeMap,
    f64::consts::TAU,
    sync::{Arc, LazyLock},
};

/// Switches for props and breaking structures. With [`Settings::OFF`] nothing is allocated,
/// no bodies are created, no ticks run, and nothing is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Whether props are placed and simulated at all.
    pub enabled: bool,
    /// Whether framed props (signs, posts, fences) break into rods and joints. When `false`,
    /// they stand as single rigid bodies with zero rod/joint overhead.
    pub breakable: bool,
}
impl Settings {
    pub const OFF: Self = Self {
        enabled: false,
        breakable: false,
    };
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            breakable: true,
        }
    }
}

/// One of them, as a map puts it down.
#[derive(Clone, Debug)]
pub struct Thing {
    pub kind: &'static Kind,
    /// Metres from the origin, along +X and +Z.
    pub at: [f64; 2],
    /// Radians from +Z towards +X.
    pub yaw: f64,
    /// Share of the slope of the ground that it leans with: 0 stands upright.
    pub follows: f64,
    /// How far its top leans over along +X and +Z beyond that, for each metre of height.
    pub lean: [f64; 2],
    pub scale: f64,
    /// Metres of its height that are below the ground.
    pub sunk: f64,
    /// Elevation of its foot, for one that is built on something else than the ground, and
    /// that nothing moves: a jetty.
    pub level: Option<f64>,
    pub hold: Hold,
}
impl Thing {
    /// Upright if it is built or has posts, and along the slope of the ground if it lies or
    /// stands on that.
    pub fn new(kind: &'static Kind, at: [f64; 2], yaw: f64) -> Self {
        let upright = matches!(kind.matter.hold, Hold::Built | Hold::Cast(_)) || kind.body().posts;
        Self {
            kind,
            at,
            yaw,
            follows: f64::from(u8::from(!upright)),
            lean: [0.; 2],
            scale: 1.,
            sunk: 0.,
            level: None,
            hold: kind.matter.hold,
        }
    }
    pub fn scaled(self, scale: f64) -> Self {
        Self { scale, ..self }
    }
    pub fn sunk(self, sunk: f64) -> Self {
        Self { sunk, ..self }
    }
    pub fn leaning(self, lean: [f64; 2]) -> Self {
        Self { lean, ..self }
    }
    pub fn at_level(self, level: f64) -> Self {
        Self {
            level: Some(level),
            ..self.locked()
        }
    }
    /// Held by its neighbours, like a block in the armour of a bank. Nothing moves it.
    pub fn locked(self) -> Self {
        Self {
            hold: Hold::Built,
            ..self
        }
    }
}

/// The ground around a thing, for its foot and for the dirt on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bed {
    /// Its normal, and how far the origin of the thing is below it, m.
    pub up: DVec3,
    pub deep: f64,
    /// What the loose soil is made of, and the share under asphalt.
    pub soil: [f64; 4],
    pub asphalt: f64,
    pub moisture: f64,
    /// Level of the water over the origin of the thing, m.
    pub water: Option<f64>,
}
impl Bed {
    /// Below a thing whose origin is at `at`.
    fn below(world: &Domain, at: Location) -> Self {
        let here = world.sample(at);
        let up = DVec3::from_array(here.normal);
        let high = here.height - at.local[1];
        Self {
            up,
            deep: up.y * high,
            soil: here.material,
            asphalt: here.asphalt,
            moisture: here.moisture,
            water: (here.water > 0.).then_some(high + here.water),
        }
    }
}
/// One that stands in a world.
#[derive(Clone, Copy, Debug)]
pub struct Stood {
    pub kind: &'static Kind,
    pub scale: f64,
    pub at: Location,
    pub turn: DQuat,
    pub bed: Bed,
    hold: Hold,
}
impl Stood {
    /// Where a thing lies on the ground as it is now, and the plane that cuts off what is
    /// below. That goes through the highest ground under it: nothing of the ground gets
    /// into its foot, and so nothing pushes it out.
    pub(crate) fn find(world: &Domain, thing: &Thing) -> (Self, Cut) {
        let [x, z] = thing.at;
        let middle = Location::new(x, 0., z);
        let wide = thing.kind.body().wide * thing.scale;
        let sample = world.sample(middle);
        let here = sample.height;
        // A cobble covers a few cells, and most stones are cobbles.
        const SMALL: f64 = 0.35;
        if wide < SMALL {
            return Self::on(world, thing, DVec3::from_array(sample.normal), here, 0.);
        }
        let high = |a: f64, b: f64| world.sample(Location::new(x + a, 0., z + b)).height;
        // Two rings and the middle. Their moments are the same both ways, so the plane
        // that fits best is a sum.
        const AROUND: u32 = 8;
        let ring = |far: f64| {
            (0..AROUND).map(move |k| {
                let (sin, cos) = (TAU * f64::from(k) / f64::from(AROUND)).sin_cos();
                [far * sin, far * cos]
            })
        };
        let spots = || ring(0.5 * wide).chain(ring(0.9 * wide));
        let posts: Vec<[f64; 3]> = spots().map(|[a, b]| [a, b, high(a, b)]).collect();
        let count = posts.len() as f64 + 1.;
        let mean = (posts.iter().map(|p| p[2]).sum::<f64>() + here) / count;
        let around: f64 = posts.iter().map(|p| p[0] * p[0]).sum();
        let slope = [0, 1].map(|k| posts.iter().map(|p| p[k] * p[2]).sum::<f64>() / around);
        let up = dvec3(-slope[0], 1., -slope[1]).normalize();
        let over = posts
            .iter()
            .map(|[a, b, h]| h - mean - slope[0] * a - slope[1] * b)
            .fold(here - mean, f64::max);
        Self::on(world, thing, up, mean, over)
    }
    /// On a plane at a height with this normal, over which the ground rises by `over`.
    fn on(world: &Domain, thing: &Thing, up: DVec3, mean: f64, over: f64) -> (Self, Cut) {
        let middle = Location::new(thing.at[0], 0., thing.at[1]);
        let lean = dvec3(thing.lean[0], 0., thing.lean[1]);
        let axis = (DVec3::Y.lerp(up, thing.follows) + lean).normalize();
        let turn = DQuat::from_rotation_arc(DVec3::Y, axis) * DQuat::from_rotation_y(thing.yaw);
        let from = thing.level.map_or_else(
            || dvec3(0., mean, 0.) - axis * thing.sunk,
            |level| dvec3(0., level, 0.),
        );
        let at = middle.translated(from.to_array());
        let deep = up.y * (mean - from.y) - up.dot(dvec3(from.x, 0., from.z));
        let bed = Bed {
            up,
            deep,
            ..Bed::below(world, at)
        };
        let cut = Cut {
            up: turn.inverse() * up,
            // No more than a third of what shows, or a cobble on a bump would be all foot.
            deep: deep + (up.y * over).min(0.33 * (thing.kind.body().high * thing.scale - deep)),
        };
        let own = Self {
            kind: thing.kind,
            scale: thing.scale,
            at,
            turn,
            bed,
            hold: thing.hold,
        };
        (own, cut)
    }
}

/// One that something has moved from where it stood.
#[derive(Clone, Copy, Debug)]
pub struct Moved {
    /// Its place in [`Seen::stood`].
    pub which: u32,
    pub at: Location,
    pub turn: DQuat,
    pub bed: Bed,
}
/// A rod of one that came apart, or what is left of it.
#[derive(Clone, Debug)]
pub struct Piece {
    /// The thing in [`Seen::stood`], and which rod of it.
    pub which: u32,
    pub member: u8,
    pub slot: Slot,
    pub rod: Arc<Rod>,
    /// Where all of the thing would be if it had gone along.
    pub at: Location,
    pub turn: DQuat,
    /// Level of the water over that, m.
    pub water: Option<f64>,
}
impl Piece {
    /// Whether another rod was part of this one, or is.
    pub fn had(&self, other: &Self) -> bool {
        let middle = 0.5 * (other.rod.span[0] + other.rod.span[1]);
        (self.which, self.member) == (other.which, other.member)
            && (self.rod.span[0]..self.rod.span[1]).contains(&middle)
    }
}
/// What frames see of them at a tick. As long as nothing moves, all of these are the
/// same lists.
#[derive(Clone)]
pub struct Seen {
    /// As they stood when the world began.
    pub stood: Arc<[Stood]>,
    /// In the order of `which`.
    pub moved: Arc<[Moved]>,
    /// The parts of those that broke or came loose. Nothing is where these stood.
    pub apart: Arc<[Piece]>,
}
impl Seen {
    /// The moment at `t` from the tick `self` to the tick `next`.
    pub fn towards(&self, next: &Self, t: f64) -> Self {
        let same = Arc::ptr_eq(&self.moved, &next.moved) && Arc::ptr_eq(&self.apart, &next.apart);
        if same || !Arc::ptr_eq(&self.stood, &next.stood) {
            return next.clone();
        }
        let part = |now: &Piece| {
            // One that has just broken off was where the whole rod was.
            let was = (self.apart.iter())
                .find(|p| p.slot == now.slot)
                .or_else(|| self.apart.iter().find(|p| p.had(now)));
            let stood = &self.stood[now.which as usize];
            let (at, turn) = was.map_or((stood.at, stood.turn), |p| (p.at, p.turn));
            let back = at.relative_to(now.at).map(|v| v * (1. - t));
            Piece {
                at: now.at.translated(back),
                turn: turn.slerp(now.turn, t),
                ..now.clone()
            }
        };
        let between = |now: &Moved| {
            let was = self.moved.binary_search_by_key(&now.which, |m| m.which);
            let (at, turn) = was.map_or_else(
                |_| {
                    let stood = &self.stood[now.which as usize];
                    (stood.at, stood.turn)
                },
                |i| (self.moved[i].at, self.moved[i].turn),
            );
            let back = at.relative_to(now.at).map(|v| v * (1. - t));
            Moved {
                at: now.at.translated(back),
                turn: turn.slerp(now.turn, t),
                ..*now
            }
        };
        Self {
            stood: next.stood.clone(),
            moved: next.moved.iter().map(between).collect(),
            apart: next.apart.iter().map(part).collect(),
        }
    }
}

/// Shared empty snapshot so disabled [`Things`] perform zero heap allocations.
static EMPTY_SEEN: LazyLock<Seen> = LazyLock::new(|| Seen {
    stood: Arc::new([]),
    moved: Arc::new([]),
    apart: Arc::new([]),
});

/// The body of one, and how far it has come out of its bed.
struct Held {
    /// While something is near enough to run into it.
    slot: Option<Slot>,
    cut: Cut,
    /// Metres of `cut` that it still has below the ground.
    left: f64,
    now: (Location, DQuat),
    /// Cyclic collision lane for modular bays whose rods overlap neighbours.
    lane: Option<u8>,
}
/// The rods of one that breaks.
#[derive(Default)]
struct Raised {
    slots: Vec<Slot>,
    /// Whether one of them has moved. Then all of them stay bodies for good.
    apart: bool,
}
/// Whatever moved less than this did not, m.
const STILL: f64 = 1e-5;
/// Nobody looks again before something has gone this far, m, or gained as much in m/s.
const STEP: f64 = 1.;
/// Side of the squares in which they are found, m.
const SQUARE: f64 = 16.;

params! {
    /// How things behave as bodies. All who look for what is solid look at every body, so
    /// thousands of them would be felt, and only those have one that something may run into.
    #[derive(Clone, Copy, Debug)]
    pub struct Rules {
        /// A thing has a body where less than this is free between it and something that may
        /// move.
        pub near: f64 = 3., "solid nearer than" [2.0..=100., "m"];
        /// And where that would be there within this time.
        pub ahead: f64 = 1., "time ahead" [0.1..=5., "s"];
        /// But from no farther than this.
        pub most: f64 = 50., "never solid beyond" [5.0..=200., "m"];
        /// It loses its body where so many times as far is free around it, if it sleeps.
        pub leaves: f64 = 1.4, "stays solid longer" [1.0..=4.];
        /// So many get a body in one tick, the nearest first.
        pub come: f64 = 3., "new ones in a tick" [1.0..=100.];
        /// Closer than this all of them do.
        pub close: f64 = 10., "all at once within" [0.0..=50., "m"];
        /// A stone that is pushed out of its bed rises by so much for each metre that it is
        /// beside it.
        pub climbs: f64 = 0.5, "climb out of the bed" [0.0..=2.];
        /// It does so once it is this share of its width away. One that only tilts stays.
        pub slack: f64 = 0.1, "play in the bed" [0.0..=1., unit::PERCENT];
        /// So small are the steps that nothing throws it up.
        pub rise: f64 = 0.012, "step of the climb" [0.002..=0.1, unit::MILLIMETRE];
        /// How much posts, rails and tubes bear before they break or fold, over what the
        /// tables say. It counts for those that nobody has come near yet.
        pub tough: f64 = 1., "strength of signs and fences" [0.1..=10.];
        /// The same for what ties them together: clamps and withies.
        pub grips: f64 = 1., "hold of clamps and withies" [0.1..=10.];
    }
}

#[derive(Clone, Copy)]
struct Mover {
    slot: Slot,
    at: Location,
    /// How far it goes from there, m, and how fast, m/s.
    size: f64,
    speed: f64,
}
impl Mover {
    /// So close a thing that reaches this far from its own middle needs a body, m.
    fn needs(&self, reach: f64, rules: &Rules) -> f64 {
        (self.size + reach + rules.near + rules.ahead * self.speed).min(rules.most)
    }
}
/// The things of a world, on its thread.
pub struct Things {
    pub rules: Tuned<Rules>,
    settings: Settings,
    bodies: Option<Bodies>,
    seen: Seen,
    held: Vec<Held>,
    /// Those with a body.
    which: BTreeMap<Slot, u32>,
    /// Those that are made of rods, while they have bodies.
    raised: BTreeMap<u32, Raised>,
    /// When the rods last moved.
    stirs: u64,
    /// All, by the square that they lie in.
    squares: BTreeMap<[i64; 2], Vec<u32>>,
    moved: Vec<Moved>,
    /// What may run into them, where it was when somebody looked, and where it is.
    looked: Vec<Mover>,
    movers: Vec<Mover>,
    /// Those that wait for a body.
    waits: bool,
    /// Lists that are empty between two ticks, kept for their room.
    awake: Vec<Slot>,
    coming: Vec<(f64, u32)>,
}
impl Default for Things {
    fn default() -> Self {
        Self {
            rules: Tuned::new(Rules::default()),
            settings: Settings::default(),
            bodies: None,
            seen: EMPTY_SEEN.clone(),
            held: vec![],
            which: BTreeMap::new(),
            raised: BTreeMap::new(),
            stirs: 0,
            squares: BTreeMap::new(),
            moved: vec![],
            looked: vec![],
            movers: vec![],
            waits: false,
            awake: vec![],
            coming: vec![],
        }
    }
}
fn square(at: Location) -> [i64; 2] {
    let [x, _, z] = at.relative_to(Location::ZERO);
    [x, z].map(|v| (v / SQUARE).floor() as i64)
}
fn away(a: Location, b: Location) -> f64 {
    DVec3::from_array(a.relative_to(b)).length()
}
impl Stood {
    fn solid(&self, cut: Cut) -> Solid {
        self.kind.solid(self.scale, self.hold, cut)
    }
    /// How far it goes from its origin, m.
    fn reach(&self) -> f64 {
        self.kind.body().reach * self.scale
    }
}
impl Things {
    /// Put them all on the ground as it is now.
    pub fn lay(world: &Domain, bodies: &Bodies, all: &[Thing]) -> Self {
        Self::lay_with(world, bodies, all, Settings::default())
    }
    /// The same with explicit [`Settings`]. With [`Settings::OFF`] nothing is allocated and no
    /// bodies or ticks run.
    pub fn lay_with(world: &Domain, bodies: &Bodies, all: &[Thing], settings: Settings) -> Self {
        if !settings.enabled {
            return Self {
                settings,
                ..Self::default()
            };
        }
        let (mut stood, mut held) = (Vec::with_capacity(all.len()), Vec::with_capacity(all.len()));
        let mut squares = BTreeMap::<_, Vec<u32>>::new();
        for (i, thing) in (0..).zip(all) {
            let (own, cut) = Stood::find(world, thing);
            if settings.breakable {
                // Now, and not in the tick in which somebody comes near.
                own.built();
            }
            squares.entry(square(own.at)).or_default().push(i);
            held.push(Held {
                slot: None,
                cut,
                left: cut.deep.max(0.),
                now: (own.at, own.turn),
                lane: None,
            });
            stood.push(own);
        }
        // Assign cyclic lanes (0..3) relative to each modular row's origin so adjacent bays
        // never tie-break to the same lane across world-coordinate half-integer boundaries.
        if settings.breakable {
            let mut rows: Vec<(&'static str, DVec3, DVec3, f64, f64)> = Vec::new();
            for (own, h) in stood.iter().zip(&mut held) {
                let Some(pitch) = own.built().and_then(|b| b.frame.pitch) else {
                    continue;
                };
                let step = pitch * own.scale;
                let axis = own.turn * DVec3::X;
                let pos = DVec3::from_array(own.at.relative_to(Location::ZERO));
                let along = pos.dot(axis);
                let origin = rows
                    .iter()
                    .find_map(|&(name, r_axis, r_pos, r_step, r_along)| {
                        if name != own.kind.name || (r_step - step).abs() > 1e-3 {
                            return None;
                        }
                        let align = r_axis.dot(axis);
                        if 1. - align.abs() > 1e-2 {
                            return None;
                        }
                        let delta = pos - r_pos;
                        let perp = (delta - r_axis * delta.dot(r_axis)).length();
                        (perp < 0.5 * step).then_some((r_axis, r_along))
                    });
                let (ref_axis, ref_along) = match origin {
                    Some(found) => found,
                    None => {
                        rows.push((own.kind.name, axis, pos, step, along));
                        (axis, along)
                    }
                };
                let idx = ((pos.dot(ref_axis) - ref_along) / step).round() as i64;
                h.lane = Some(idx.rem_euclid(3) as u8);
            }
        }
        Self {
            settings,
            bodies: Some(bodies.clone()),
            seen: Seen {
                stood: stood.into(),
                moved: EMPTY_SEEN.moved.clone(),
                apart: EMPTY_SEEN.apart.clone(),
            },
            held,
            squares,
            ..Self::default()
        }
    }
    pub fn seen(&self) -> Seen {
        self.seen.clone()
    }
    /// Before a tick: give a body to those that something comes close to, and take it from
    /// those that are alone again.
    pub fn gather(&mut self, world: &mut Domain) {
        let Some(bodies) = self.bodies.clone().filter(|_| !self.held.is_empty()) else {
            return;
        };
        let rules = *self.rules;
        self.movers.clear();
        let ports = world.ports();
        let (look, solids) = (
            world.graph().look(&ports.bodies),
            world.graph().look(&ports.pieces),
        );
        for (slot, pieces) in solids.iter() {
            // One of these counts while it is on its way. What is built never is.
            let own = self.which.get(&slot).map(|w| &self.seen.stood[*w as usize]);
            let stays = |stood: &Stood| stood.hold == Hold::Built || !self.awake.contains(&slot);
            if own.is_some_and(stays) {
                continue;
            }
            let Some(body) = look.last(slot).map(|b| b[0]) else {
                continue;
            };
            let size = own.map_or_else(
                || {
                    let far = pieces
                        .iter()
                        .map(|p| DVec3::from_array(p.at).length() + p.shape.reach());
                    far.fold(0., f64::max)
                },
                |stood| stood.reach(),
            );
            let [x, y, z, ..] = body.twist;
            self.movers.push(Mover {
                slot,
                at: body.at,
                size,
                speed: dvec3(x, y, z).length(),
            });
        }
        drop((look, solids));
        let same = self.movers.len() == self.looked.len()
            && (self.movers.iter().zip(&self.looked)).all(|(now, was)| {
                now.slot == was.slot && away(now.at, was.at) < STEP && now.speed < was.speed + STEP
            });
        if same && !self.waits {
            return;
        }
        std::mem::swap(&mut self.movers, &mut self.looked);
        self.leave(world, &bodies);

        let stood = &self.seen.stood;
        self.coming.clear();
        let far = (rules.most / SQUARE).ceil() as i64;
        for mover in &self.looked {
            let [i, k] = square(mover.at);
            for row in i - far..=i + far {
                for (_, some) in self.squares.range([row, k - far]..=[row, k + far]) {
                    for &which in some {
                        let held = &self.held[which as usize];
                        let gap = away(held.now.0, mover.at);
                        let reach = stood[which as usize].reach();
                        if held.slot.is_none() && gap < mover.needs(reach, &rules) {
                            // A long one is as near as its end.
                            self.coming.push((gap - reach, which));
                        }
                    }
                }
            }
        }
        self.coming
            .sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let now = (self.coming.iter().enumerate())
            .take_while(|(i, (gap, _))| (*i as f64) < rules.come || *gap < rules.close)
            .count();
        self.waits = now < self.coming.len();
        for &(_, which) in &self.coming[..now] {
            let held = &mut self.held[which as usize];
            // Two movers may be near it.
            if held.slot.is_some() {
                continue;
            }
            let stood = &stood[which as usize];
            if self.settings.breakable
                && let Some(built) = stood.built()
            {
                let slots = built.raise(world, &bodies, (which, stood, held.lane), &rules);
                held.slot = slots.first().copied();
                self.which.extend(slots.iter().map(|slot| (*slot, which)));
                let apart = false;
                self.raised.insert(which, Raised { slots, apart });
                continue;
            }
            let solid = stood.solid(held.cut());
            let fixed = stood.hold == Hold::Built;
            let slot = bodies.lay(world, solid, held.pose(), fixed);
            held.slot = Some(slot);
            self.which.insert(slot, which);
        }
    }
    /// Take the bodies of those that sleep with nothing around them.
    fn leave(&mut self, world: &mut Domain, bodies: &Bodies) {
        let (held, looked, stood) = (&mut self.held, &self.looked, &self.seen.stood);
        let (rules, squares) = (*self.rules, &mut self.squares);
        self.raised.retain(|which, raised| {
            let own = &mut held[*which as usize];
            let reach = stood[*which as usize].reach();
            let near = |m: &Mover| away(m.at, own.now.0) <= rules.leaves * m.needs(reach, &rules);
            let stays = raised.apart
                || looked.iter().any(near)
                || !raised.slots.iter().all(|slot| bodies.rests(world, *slot));
            if !stays {
                own.slot = None;
                for slot in &raised.slots {
                    bodies.put_away(world, *slot);
                }
            }
            stays
        });
        let raised = &self.raised;
        let breakable = self.settings.breakable;
        self.which.retain(|slot, which| {
            if breakable && stood[*which as usize].built().is_some() {
                return raised.contains_key(which);
            }
            let own = &mut held[*which as usize];
            let reach = stood[*which as usize].reach();
            let alone = looked
                .iter()
                .all(|m| away(m.at, own.now.0) > rules.leaves * m.needs(reach, &rules));
            if !alone || !bodies.rests(world, *slot) {
                return true;
            }
            bodies.put_away(world, *slot);
            own.slot = None;
            false
        });
        squares.retain(|_, some| !some.is_empty());
    }
    /// After a tick: see where those are that something moved.
    pub fn follow(&mut self, world: &mut Domain) {
        let Some(bodies) = &self.bodies else { return };
        self.awake.clear();
        bodies.moved(world, &mut self.awake);
        let (rules, mut changed) = (*self.rules, false);
        for slot in &mut self.awake {
            let Some(&which) = self.which.get(slot) else {
                continue;
            };
            let Some(Pose { at, turn }) = bodies.pose(world, *slot) else {
                continue;
            };
            let mut now = (at, DQuat::from_array(turn));
            let stood = &self.seen.stood[which as usize];
            if self.raised.contains_key(&which) {
                continue;
            }
            let held = &mut self.held[which as usize];
            let reach = stood.kind.body().reach * stood.scale;
            let way =
                |was: (Location, DQuat)| away(now.0, was.0) + reach * was.1.angle_between(now.1);
            let was = held.now.0;
            if way(held.now) < STILL {
                continue;
            }
            changed = true;
            // What is held in the ground does not climb out of it.
            let [x, _, z] = at.relative_to(stood.at);
            let wide = 2. * stood.kind.body().wide * stood.scale;
            let rise = rules.climbs * (x.hypot(z) - rules.slack * wide).max(0.);
            let left = (held.cut.deep - rise).max(0.);
            let climbs = stood.hold == Hold::Loose
                && held.left > 0.
                && held.left - left >= rules.rise.min(held.left);
            if climbs {
                // Its foot stays where it was, now lower on the stone. So all of it is higher,
                // and as long as it has speed that pays for it.
                let lift = rules.rise.min(held.left - left);
                held.left -= lift;
                now.0 = at.translated((now.1 * held.cut.up * lift).to_array());
                let [x, y, z, a, b, c] = bodies.state(world, *slot).expect("it has a pose").twist;
                let fast = x.hypot(z);
                let pull = {
                    let graph = world.graph();
                    (graph.look(&world.ports().gravity)).down(at, graph.now())
                };
                let slows = (1. - 2. * pull * lift / fast.powi(2).max(1e-9))
                    .max(0.)
                    .sqrt();
                held.now = now;
                bodies.remove(world, *slot);
                self.which.remove(slot);
                let solid = stood.solid(held.cut());
                *slot = bodies.throw(
                    world,
                    solid,
                    held.pose(),
                    [x * slows, y, z * slows],
                    [a, b, c],
                );
                held.slot = Some(*slot);
                self.which.insert(*slot, which);
            }
            let (from, to) = (square(was), square(now.0));
            if from != to {
                if let Some(some) = self.squares.get_mut(&from) {
                    some.retain(|w| *w != which);
                }
                self.squares.entry(to).or_default().push(which);
            }
            held.now = now;
            let moved = Moved {
                which,
                at: now.0,
                turn: now.1,
                bed: Bed::below(world, now.0),
            };
            match self.moved.binary_search_by_key(&which, |m| m.which) {
                Ok(i) => self.moved[i] = moved,
                Err(i) => self.moved.insert(i, moved),
            }
        }
        if changed {
            self.seen.moved = self.moved.as_slice().into();
        }
        self.part(world);
    }
    /// See where the rods are of those that came apart.
    fn part(&mut self, world: &Domain) {
        let Some(bodies) = self.bodies.as_ref().filter(|_| !self.raised.is_empty()) else {
            return;
        };
        let stirs = bodies.stirs(world);
        if std::mem::replace(&mut self.stirs, stirs) == stirs {
            return;
        }
        let mut all = vec![];
        for (slot, rod) in bodies.rods(world) {
            let Some((which, member)) = marked(rod.mark) else {
                continue;
            };
            if self.which.get(&slot).is_some_and(|&owner| owner != which) {
                continue;
            }
            let (Some(stood), Some(raised)) = (
                self.seen.stood.get(which as usize),
                self.raised.get_mut(&which),
            ) else {
                continue;
            };
            let (Some(built), Some(pose)) = (stood.built(), bodies.pose(world, slot)) else {
                continue;
            };
            if usize::from(member) >= built.frame.members.len() {
                continue;
            }
            let (at, turn) = built.whole(usize::from(member), stood.scale, &pose);
            let way = away(at, stood.at) + stood.reach() * turn.angle_between(stood.turn);
            raised.apart |= way > STILL || rod.torn != [false; 2];
            // What broke off in this tick.
            if self.which.insert(slot, which).is_none() {
                raised.slots.push(slot);
            }
            let here = world.sample(at);
            all.push(Piece {
                which,
                member,
                slot,
                rod,
                at,
                turn,
                water: (here.water > 0.).then(|| here.height - at.local[1] + here.water),
            });
        }
        all.retain(|p| self.raised[&p.which].apart);
        all.sort_by_key(|p| (p.which, p.member, p.slot));
        if !all.is_empty() {
            self.seen.apart = all.into();
        }
    }
    /// The body of one of them, while it has one.
    #[cfg(test)]
    pub fn slot(&self, which: usize) -> Option<Slot> {
        self.held[which].slot
    }
    /// Where one is, and how many have a body.
    #[cfg(test)]
    pub fn place(&self, which: usize) -> Location {
        self.held[which].now.0
    }
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.which.len()
    }
}
impl Held {
    fn cut(&self) -> Cut {
        Cut {
            deep: self.cut.deep.min(self.left),
            ..self.cut
        }
    }
    fn pose(&self) -> Pose {
        Pose {
            at: self.now.0,
            turn: self.now.1.to_array(),
        }
    }
}
