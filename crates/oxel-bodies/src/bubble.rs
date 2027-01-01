//! Bodies that can meet, in one world of the engine, in metres from an origin
//! that is never far.
use crate::{
    dig::{Dig, Pit},
    floor::{self, Floor, Key, Plate},
    grip::Hands,
    guest::Guest,
    press::{self, Bed, Gone, Hold, Patch, Touch, alike},
    seat::{Cell, Held, Rect, Seat, middle, up},
    snap::{self, Born},
    solid,
    water::{Basin, Cuts, Motion, Raft},
    yard::{Entries, Entry, Tie, place},
};
use oxel_ground::{Land, Location, Waves};
use oxel_systems::math::*;
use oxel_systems::{
    Air, Body, Field, GRAVITY, Look, Push, Quat, Six, Slot, Span, Store, Taking, Vec3, Writing,
    pieces::Seen,
};
use rapier3d_f64::prelude as engine;
use std::{
    collections::BTreeMap,
    f64::consts::{PI, TAU},
    sync::Arc,
};

/// The bounds of nothing.
const NOWHERE: [[f64; 2]; 2] = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
/// Ground that moved less than this under a sleeper does not wake it, m.
const STIR: f64 = 1e-3;
/// How far a blow throws a part of a rod within a tick, m.
const THROWN: f64 = 1.;
/// The longest step of the engine, s. With one round of the solver for each, a
/// tower of eight crates stands on this one and leans on twice as much.
const STEP: f64 = 1. / 240.;

/// What a bubble needs from the world for a step.
pub(crate) struct Outside<'a, 'p> {
    pub blocks: &'a mut crate::obstacles::Blocks,
    pub land: &'a mut Land,
    pub impacts: Option<&'a mut crate::impact::Impacts>,
    /// What the water did to the bodies since their last step, see [`Land::waves`].
    pub waves: &'a Waves,
    pub friction: &'a crate::friction::Friction,
    pub motion: &'a crate::tuning::Motion,
    pub look: &'a mut Writing<'p, Look<Body>>,
    pub gravity: &'a Field<Vec3>,
    pub air: &'a Field<Air>,
    pub over: Span,
}
/// Water level and wake margins for a sleeper sitting in or on water.
struct WaterWatch {
    /// Displaced cells and their surface level when the body fell asleep.
    cells: Vec<(Cell, f64)>,
    /// Unique tiles holding `cells`.
    tiles: Vec<Key>,
    rise: f64,
    drift: f64,
}
/// The ground under a sleeper, and the water around one that swims.
struct Under {
    /// Ground spots under the sleeper's middle and corners, and their bilinear fine bed height.
    bed: [(Location, Option<f64>); 5],
    /// Ground serial when the sleeper was watched, used to spot edits made before first fine read.
    since: u64,
    /// Lowest point of the sleeping body, m above the world origin. Used to ignore small
    /// ground changes far beneath a suspended rail while still waking it if ground rises up.
    low: f64,
    water: Option<WaterWatch>,
    /// Of one that is dry: the cells under its middle and its corners, and how high the
    /// water has to rise in each to wake it.
    dry: Option<[(Cell, f64); 5]>,
}
/// Sleepers over one tile, and the last fine (`level == 0`) change of it that they know.
struct Watch {
    stamp: Option<u64>,
    /// Representative in-tile cell used to check whether the tile is resident at `level == 0`.
    sample: Cell,
    sleepers: Vec<Slot>,
}
pub(crate) struct Bubble {
    pub origin: Location,
    pub world: engine::PhysicsWorld,
    pub before: crate::impact::Before,
    /// In the order of their slots.
    pub members: Vec<Slot>,
    pub(crate) floor: Floor,
    watch: BTreeMap<Key, Watch>,
    /// What lay under each sleeper when it fell asleep.
    beds: BTreeMap<Slot, Under>,
    /// Number of watched sleepers currently holding water (`Under::water.is_some()`).
    wet_sleepers: usize,
    /// Land all bodies, from the lowest to the highest corner in m.
    bounds: [[f64; 2]; 2],
    /// The same of those that others move and that come close to each other here in
    /// this tick. With them a bubble needs no bodies of its own.
    guests: [[f64; 2]; 2],
    awake: Vec<Slot>,
    pub touches: Vec<(Slot, Touch)>,
    pub basin: Basin,
    /// Whether something displaces other water than in the last tick.
    pub stirred: bool,
    /// Whether a rod moved in this tick.
    pub waves: bool,
    /// Sleepers that came from another bubble and do not listen here yet.
    strangers: Vec<Slot>,
    /// Those that stand for good and have no place in the water yet, see [`moor`](Self::moor),
    /// with the tiles that they wait for in full detail.
    unmoored: Vec<Berth>,
    awaited: Vec<Key>,
    /// What broke off in this tick.
    pub born: Vec<Born>,
    /// Mobile bodies gathered for the wheels nearby, and boxes of fixed ones worked out for them.
    #[cfg(test)]
    gathered: [std::sync::atomic::AtomicUsize; 2],
}

impl Bubble {
    pub fn new(near: Location) -> Self {
        let mut world = engine::PhysicsWorld::new();
        world.gravity = engine::Vector::ZERO;
        let rules = &mut world.integration_parameters;
        // Four short steps with one round each cost and hold as much as a tick
        // with four rounds, and the ground answers in between.
        rules.num_solver_iterations = 1;
        // One push against sliding and one against turning for all points of a plane.
        // With one for each point the corners of a crate push against each other,
        // and it slides as if a twelfth of the friction were missing.
        rules.friction_model = engine::FrictionModel::Simplified;
        rules.normalized_max_linear_velocity = f64::MAX;
        Self::with_solver(
            Location::at_cell(near.cell[0] & !15, near.cell[1] & !15),
            world,
        )
    }

    // Rapier omits the query dispatcher from a serialized narrow phase.
    pub(crate) fn with_solver(origin: Location, mut world: engine::PhysicsWorld) -> Self {
        world.narrow_phase.set_query_dispatcher(floor::Ground {
            tolerance: world.integration_parameters.allowed_linear_error(),
        });
        Self {
            origin,
            world,
            members: vec![],
            before: Default::default(),
            floor: Floor::default(),
            watch: BTreeMap::new(),
            beds: BTreeMap::new(),
            wet_sleepers: 0,
            bounds: NOWHERE,
            guests: NOWHERE,
            awake: vec![],
            touches: vec![],
            basin: Basin::default(),
            stirred: false,
            waves: false,
            strangers: vec![],
            unmoored: vec![],
            awaited: vec![],
            born: vec![],
            #[cfg(test)]
            gathered: Default::default(),
        }
    }
    /// All that it holds.
    fn land(&self) -> [[f64; 2]; 2] {
        both(self.bounds, self.guests)
    }
    pub fn is_near(&self, at: Location, far: f64) -> bool {
        let [x, _, z] = at.relative_to(self.origin);
        let [low, high] = self.land();
        x > low[0] - far && z > low[1] - far && x < high[0] + far && z < high[1] + far
    }
    pub fn touches(&self, other: &Self, near: f64) -> bool {
        let [x, _, z] = other.origin.relative_to(self.origin);
        let ([a, b], [c, d]) = (self.land(), other.land());
        c[0] + x < b[0] + near
            && d[0] + x > a[0] - near
            && c[1] + z < b[1] + near
            && d[1] + z > a[1] - near
    }
    /// Nobody meets here until somebody says so again.
    pub fn clear(&mut self) {
        self.guests = NOWHERE;
    }
    /// One that somebody else moves meets another one here, and reaches this far.
    pub fn expect(&mut self, at: Location, size: f64) {
        let [x, y, z] = at.relative_to(self.origin);
        self.guests = reach(
            reach(self.guests, [x - size, y, z - size]),
            [x + size, y, z + size],
        );
    }
    /// Those of a bubble that becomes part of this one.
    pub fn expect_all(&mut self, other: &Self) {
        let [x, _, z] = other.origin.relative_to(self.origin);
        self.guests = both(self.guests, other.guests.map(|[a, b]| [a + x, b + z]));
    }
    /// Whether it has nothing in it and nobody comes.
    pub fn is_idle(&self) -> bool {
        self.members.is_empty() && self.guests == NOWHERE
    }
    /// Expand `bounds` by the collider AABBs of `handle` (or its centre if none).
    fn body_bounds(
        &self,
        mut bounds: [[f64; 2]; 2],
        handle: engine::RigidBodyHandle,
    ) -> [[f64; 2]; 2] {
        let body = &self.world.bodies[handle];
        if body.colliders().is_empty() {
            return reach(bounds, body.translation().to_array());
        }
        let body_pose = *body.position();
        for &c in body.colliders() {
            let collider = &self.world.colliders[c];
            let pose = body_pose
                * *collider
                    .position_wrt_parent()
                    .unwrap_or(&engine::Pose::IDENTITY);
            let aabb = collider.shape().compute_aabb(&pose);
            bounds = reach(reach(bounds, aabb.mins.to_array()), aabb.maxs.to_array());
        }
        bounds
    }
    /// Land its bodies anew.
    pub fn measure(&mut self, entries: &Entries) {
        self.bounds = self.members.iter().fold(NOWHERE, |bounds, &m| {
            let handle = entries.get(m).expect("every member has an entry").handle;
            self.body_bounds(bounds, handle)
        });
    }
    pub fn place_of(&self, entry: &Entry) -> Location {
        place(
            self.world.bodies[entry.handle].translation().to_array(),
            self.origin,
        )
    }
    /// Bodies beyond a gap that no other one is in, more than twice as wide as the
    /// distance at which two bubbles become one.
    pub fn apart(&self, entries: &Entries, near: f64) -> Vec<Slot> {
        for idx in [0, 1] {
            let mut all: Vec<_> = self
                .members
                .iter()
                .map(|&m| {
                    let handle = entries.get(m).expect("every member has an entry").handle;
                    let [lo, hi] = self.body_bounds(NOWHERE, handle);
                    (lo[idx], hi[idx], m)
                })
                .collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
            let mut high = f64::NEG_INFINITY;
            for i in 0..all.len().saturating_sub(1) {
                high = high.max(all[i].1);
                if all[i + 1].0 - high > 2. * near {
                    // The fewer of both sides.
                    let (low, rest) = all.split_at(i + 1);
                    let mut apart: Vec<Slot> = if low.len() < rest.len() { low } else { rest }
                        .iter()
                        .map(|a| a.2)
                        .collect();
                    apart.sort_unstable();
                    return apart;
                }
            }
        }
        vec![]
    }
    /// Give a body to the engine, in the state that others see.
    pub fn take_in(&mut self, slot: Slot, entry: &mut Entry, state: &Body, asleep: bool) {
        self.embody(slot, entry, state, asleep);
        self.register(slot, entry, asleep);
    }

    pub(crate) fn register(&mut self, slot: Slot, entry: &Entry, asleep: bool) {
        self.before.enter(entry.handle, slot);
        self.bounds = self.body_bounds(self.bounds, entry.handle);
        self.basin.take(&entry.swim.holds);
        let place = self.members.partition_point(|m| *m < slot);
        self.members.insert(place, slot);
        if asleep {
            self.strangers.push(slot);
        }
        if entry.fixed
            && entry.swim.holds.is_empty()
            && let Some(all) = self.body_aabb(&self.world.bodies[entry.handle])
        {
            self.unmoored.push(Berth::new(slot, self.origin, all));
        }
    }
    /// The body itself, in the engine alone.
    pub fn embody(&mut self, slot: Slot, entry: &mut Entry, state: &Body, asleep: bool) {
        let at = state.at.relative_to(self.origin);
        let v = |a: &[f64]| engine::Vector::new(a[0], a[1], a[2]);
        let weight = entry.solver_weight();
        let at = solid::origin(at, state.turn, weight.local_com.to_array());
        let led = engine::RigidBodyType::KinematicVelocityBased;
        let body = engine::RigidBodyBuilder::new(if entry.led.is_some() {
            led
        } else {
            engine::RigidBodyType::Dynamic
        })
        .pose(solid::pose(at, state.turn))
        .linvel(v(&state.twist[..3]))
        .angvel(v(&state.twist[3..]))
        .additional_mass_properties(weight)
        .user_data(u128::from(slot.index()))
        // Small parts can cross their own thickness before the next floor contact.
        .soft_ccd_prediction(
            if entry
                .solid
                .parts
                .iter()
                .filter(|p| p.touches)
                .all(|p| norm(sub(p.at, entry.com())) + p.shape.reach() < oxel_ground::CELL)
            {
                oxel_ground::CELL
            } else {
                0.
            },
        )
        .sleeping(asleep)
        .build();
        entry.handle = self.world.insert_body(body);
        solid::clothe(&mut self.world, entry);
        if asleep {
            snap::pull(entry);
        } else {
            snap::root(&mut self.world, self.origin, entry);
        }
    }
    /// Take it out of the engine, with all that is there for it alone.
    pub fn strip(&mut self, entry: &Entry) {
        self.world.remove_body(entry.handle);
        if let Some(root) = entry.root() {
            self.world.remove_body(root.socket);
        }
        for part in [
            entry.pit.map(|p| p.collider),
            entry.plate.map(|p| p.collider),
        ]
        .into_iter()
        .flatten()
        {
            self.world.remove_collider(part);
        }
    }
    pub fn let_go(&mut self, slot: Slot, entry: &Entry) {
        self.strip(entry);
        self.basin.give(&entry.swim.holds);
        self.members.retain(|m| *m != slot);
        self.strangers.retain(|m| *m != slot);
        self.unmoored.retain(|m| m.slot != slot);
        self.forget(slot);
    }
    pub fn wake(&mut self) {
        for (_, body) in self.world.bodies.iter_mut() {
            body.wake_up(true);
        }
    }
    fn forget(&mut self, slot: Slot) {
        if let Some(under) = self.beds.remove(&slot) {
            if under.water.is_some() {
                self.wet_sleepers -= 1;
            }
            self.watch
                .values_mut()
                .for_each(|w| w.sleepers.retain(|s| *s != slot));
        }
    }
    /// A body as everybody sees it. `h` is the time over which it falls.
    pub fn show(&self, entry: &Entry, h: f64) -> Body {
        let body = &self.world.bodies[entry.handle];
        let turn = body.rotation().to_array();
        let (v, w) = (body.linvel().to_array(), body.angvel().to_array());
        let mut mobility = [[0.; 6]; 6];
        let heavy = entry.drags;
        let axes = [X, Y, Z].map(|a| {
            rotate(
                turn,
                entry
                    .weight
                    .principal_inertia_local_frame
                    .mul_vec3(engine::Vector::from_array(a))
                    .to_array(),
            )
        });
        let ease = entry.weight.inv_principal_inertia.to_array();
        for r in (0..3).filter(|_| entry.led.is_none()) {
            mobility[r][r] = 1. / (entry.weight.mass() + heavy[r]);
            for s in 0..3 {
                let own: f64 = (0..3).map(|k| axes[k][r] * axes[k][s] * ease[k]).sum();
                // The water about an axis is about as much as an entry of its own.
                mobility[r + 3][s + 3] = own / (1. + (own.abs() * heavy[r + 3].min(heavy[s + 3])));
            }
        }
        let [x, y, z] = if body.is_sleeping() || entry.led.is_some() {
            [0.; 3]
        } else {
            scale(entry.fall, h)
        };
        Body {
            at: place(body.center_of_mass().to_array(), self.origin),
            turn,
            twist: [v[0], v[1], v[2], w[0], w[1], w[2]],
            mobility,
            free: [x, y, z, 0., 0., 0.],
        }
    }
    /// Whether nothing that stands here for good still waits for its tiles.
    pub fn has_all(&self) -> bool {
        self.awaited.is_empty()
    }
    /// Tiles that must stay at full detail.
    pub fn holds(&self, tiles: &mut Vec<Key>) {
        for body in self.awake_bodies() {
            let [x, _, z] = body.translation().to_array();
            tiles.push(self.origin.translated([x, 0., z]).cell.map(|c| c >> 4));
        }
        tiles.extend_from_slice(&self.basin.afar);
        tiles.extend_from_slice(&self.awaited);
        // Wider cells know nothing of what a sleeper displaces, and the water would
        // fall into the hole.
        if self.wet_sleepers > 0 {
            for under in self.beds.values() {
                if let Some(w) = &under.water {
                    tiles.extend_from_slice(&w.tiles);
                }
            }
        }
    }
    /// Those that were awake in the last tick.
    pub fn moved(&self) -> impl Iterator<Item = Slot> {
        self.awake.iter().copied()
    }
    fn awake_bodies(&self) -> impl Iterator<Item = &engine::RigidBody> {
        self.world.active_bodies().map(|(_, body)| body)
    }

    pub fn step(
        &mut self,
        name: u32,
        entries: &mut Entries,
        (guests, ties, grips): (&mut Seen<Guest>, &mut Store<Tie>, &mut Grips),
        out: &mut Outside,
        holds: &mut [Hold],
    ) {
        // Whoever waits for a tile in this tick says so again.
        self.basin.afar.clear();
        let dt = out.over.dt();
        let mut visits = Vec::new();
        let mut wheels = Vec::new();
        let mut pairs = crate::collision::Pairs::default();
        for (slot, guest) in guests.iter_mut() {
            let far = out
                .motion
                .guest_close
                .max(guest.size + out.motion.guest_margin);
            let state = out
                .look
                .last(slot)
                .map(|b| &b[0])
                .filter(|b| self.is_near(b.at, far));
            if guest.wheeled
                && let Some(body) = state
            {
                let [x, y, z, ..] = body.twist;
                // Allow suspension travel beyond the stand-in and sweep the
                // broad phase over the whole tick, including sleeping guests.
                let reach = guest.size + out.motion.guest_margin + dt * norm([x, y, z]);
                wheels.push((body.at.relative_to(self.origin), reach));
            }
            // A wide guest may also reach a bubble without what it holds.
            let grips_here = grips
                .get(&slot)
                .and_then(|held| entries.get(held.grip.body))
                .is_some_and(|e| e.bubble == name);
            if guest.enter(name, &mut self.world, self.origin, (state, grips_here), dt) {
                let handle = guest.stand(name).expect("it entered this bubble");
                self.before.enter(handle, slot);
                visits.push((slot, handle, grips_here));
            }
            // Use the same solved impulse at both ends of a guest pair.
            // A joint also transmits forces outside the contact manifolds,
            // so its owner still needs the full change in motion.
            if !grips_here
                && let Some(handle) = guest.stand(name)
                && let Some(body) = state
            {
                pairs.enter(handle, slot, body.at);
            }
        }
        let mut mobile_starts = Vec::new();
        let mut fixed_members = Vec::new();
        if !wheels.is_empty() {
            for &member in &self.members {
                let entry = entries.get(member).expect("every member has an entry");
                let body = &self.world.bodies[entry.handle];
                if crate::obstacles::fixed(body) {
                    fixed_members.push(member);
                    for &handle in body.colliders() {
                        out.blocks
                            .take_fixed(self.origin, &self.world.colliders[handle], &wheels);
                    }
                } else if entry.frail.is_none() {
                    let near = body.colliders().iter().any(|&handle| {
                        let aabb = self.world.colliders[handle].compute_aabb();
                        let middle = aabb.center();
                        let half = aabb.half_extents().to_array();
                        let pad = dt * body.linvel().length();
                        wheels.iter().any(|(p, r)| {
                            (0..3).all(|i| (middle[i] - p[i]).abs() <= half[i] + r + pad)
                        })
                    });
                    if near {
                        mobile_starts.push((member, *body.position()));
                    }
                }
            }
        }
        for (holder, held) in grips.iter_mut() {
            let entry = entries.get(held.grip.body).filter(|e| e.bubble == name);
            let stand = guests.get(*holder).and_then(|g| g.stand(name));
            if let Some(ends) = stand.zip(entry) {
                held.close(name, &mut self.world, ends, out.motion);
            } else if held.home() == Some(name) {
                held.open(&mut self.world);
            }
        }
        for slot in std::mem::take(&mut self.strangers) {
            if let Some(entry) = entries.get_mut(slot).filter(|e| {
                self.world
                    .bodies
                    .get(e.handle)
                    .is_some_and(|b| b.is_sleeping())
            }) {
                entry.slept.get_or_insert(out.over.from);
                // Keep entry.woke_load intact across snapshot restores and bubble transfers.
                let pull = out.gravity.down(self.place_of(entry), out.over.from);
                self.watch(slot, entry, out.land, out.motion, pull);
            }
        }
        self.listen(entries, out.land, out.motion);
        if entries.have_rods() {
            let own = (self.members.iter()).filter_map(|m| Some(entries.get(*m)?.handle));
            let own = own.filter(|h| !self.world.bodies[*h].is_sleeping());
            let come = visits.iter().map(|&(_, handle, _)| handle);
            let all: Vec<_> = own.chain(come).collect();
            all.into_iter()
                .for_each(|body| self.warn(entries, body, dt, out.motion.touch));
        }
        self.waves = false;
        self.stirred = false;
        self.moor(entries, out, dt);
        let mut awake: Vec<Slot> = std::mem::take(&mut self.awake);
        awake.clear();
        awake.extend(
            self.members
                .iter()
                .filter(|m| !self.body(entries, **m).is_sleeping()),
        );
        if awake.is_empty() && visits.is_empty() {
            if !mobile_starts.is_empty() {
                self.collect_mobile(name, entries, &mobile_starts, &fixed_members, out);
            }
            self.awake = awake;
            return;
        }
        let mut acts: Vec<Act> = Vec::with_capacity(awake.len());
        self.basin.motion = *out.motion;
        self.basin.begin(
            self.members
                .iter()
                .map(|m| &entries.get(*m).expect("every member has an entry").swim),
            out.waves,
        );
        for &slot in &awake {
            self.forget(slot);
            let entry = entries.get_mut(slot).expect("every member has an entry");
            // Decay surface wetness across the time the body spent asleep.
            if let Some(since) = entry.slept.take()
                && out.friction.enabled
                && entry.solid.surface.is_some()
                && entry.solid.wet > 0.
                && out.friction.drying > 0.
            {
                let elapsed = (out.over.from.seconds() - since.seconds()).max(0.);
                entry.solid.wet *= (-elapsed / out.friction.drying).exp();
            }
            let body = &self.world.bodies[entry.handle];
            let now = Motion::of(body);
            if entry.lain {
                entry.lain = false;
                let fall = out
                    .gravity
                    .at(place(now.at, self.origin), 0., out.over.from);
                let weight = entry.weight.mass() * norm(fall);
                entry.foot.seat = Seat::old(
                    &entry.bases,
                    weight,
                    self.origin,
                    out.land,
                    now.turn,
                    body.translation().to_array(),
                );
            }
            if entry.frail.is_some() {
                self.waves = true;
                snap::stand(entry, &mut self.world, self.origin, out.land, out.motion);
            }
            holds[slot.index() as usize] = if entry.ploughs || entry.root().is_some() {
                Hold {
                    clear: true,
                    ..Hold::default()
                }
            } else {
                let bounce = bounce(entry, now, self.origin, out.land, dt);
                if bounce == 0. {
                    dig(
                        entry,
                        &mut self.world,
                        now,
                        self.origin,
                        out.land,
                        dt,
                        out.motion,
                    );
                }
                let gone = gone(
                    entry,
                    &mut self.world,
                    self.origin,
                    out.land,
                    0.1 * out.motion.touch,
                );
                Hold {
                    bounce,
                    gone,
                    ..stand(
                        entry,
                        &mut self.world,
                        slot,
                        self.origin,
                        out.land,
                        dt,
                        out.motion.touch,
                    )
                }
            };
            entry.fall = out
                .gravity
                .at(place(now.at, self.origin), 0., out.over.from);
            // The ground bears one that ploughs a tick later, for as long as the last tick
            // was. So its weight comes with that, or it would sink in after a short one.
            let last = std::mem::replace(&mut entry.over, dt);
            let late = if entry.ploughs && last > 0. {
                last / dt
            } else {
                1.
            };
            let mut force = std::mem::take(&mut entry.given).map(|j| j / dt);
            let weight = scale(entry.fall, entry.weight.mass() * late);
            (0..3).for_each(|k| force[k] += weight[k]);
            let swims = !entry.swim.holds.is_empty();
            let pull = out.gravity.down(place(now.at, self.origin), out.over.from);
            self.basin.pull = pull;
            let bounds = self.body_aabb(&self.world.bodies[entry.handle]);
            let raft = self.basin.enter(
                out.land,
                self.origin,
                (&entry.solid, entry.frame),
                &entry.cuts,
                &mut entry.swim,
                (now, bounds),
                dt,
            );
            self.stirred |= swims || raft.is_some();
            let floating = raft.is_some()
                && !(entry.foot.seat.is_some()
                    && entry.foot.bears > 0.1 * entry.weight.mass() * pull);
            let [mut slow, mut long] = if floating {
                [out.motion.water_sleep_speed, out.motion.water_sleep_time]
            } else {
                [out.motion.sleep_speed, out.motion.sleep_time]
            };
            if floating {
                // Where it pulls less all swings take longer.
                let longer = (GRAVITY / pull).sqrt();
                (slow, long) = (slow / longer, long * longer);
            }
            // The engine takes every turn for one across the longest way. A pole that rolls
            // by a hair would never sleep.
            if let Some(frail) = &entry.frail {
                let [half, thick] = frail.rod.reach();
                if goes(now, [half, thick]) < slow {
                    slow *= half / thick;
                }
            }
            let sleep = self.world.bodies[entry.handle].activation_mut();
            // The engine compares half of the speed.
            (sleep.normalized_linear_threshold, sleep.time_until_sleep) = (0.5 * slow, long);
            let dry = 1. - raft.as_ref().map_or(0., Raft::sunk);
            if out.friction.enabled && entry.solid.surface.is_some() {
                if dry < 1. {
                    entry.solid.wet = 1.;
                } else if entry.solid.wet > 0. {
                    entry.solid.wet *= (-dt / out.friction.drying).exp();
                }
            }
            let drag = fly(entry, now, self.origin, out, dt);
            (0..3).for_each(|k| force[k] += dry * drag[k]);
            acts.push(Act {
                slot,
                force,
                raft,
                stands: entry.stands,
                heavy: heavy(entry, now.turn),
                was: now.twist,
                took: force,
                breaks: None,
            });
        }
        self.lay(
            entries,
            &awake,
            holds,
            out.land,
            dt,
            out.motion.floor_change,
        );
        let parts = (dt / STEP - 1e-9).ceil().max(1.);
        let h = dt / parts;
        self.world.integration_parameters.dt = h;
        self.touches.clear();
        let creases = snap::creases(ties, &self.members);
        let strung = snap::strung(ties, &self.members, entries);
        let (mut loads, mut pulls) = (Vec::new(), Vec::new());
        for step in 0..parts as usize {
            if out.impacts.is_some() {
                self.before.begin();
                // On insertion the engine has yet to see the new bodies. After the
                // first step it also knows whom a blow woke during this tick.
                if step == 0 {
                    for &(_, handle, _) in &visits {
                        self.before.moving(handle, &self.world.bodies[handle]);
                    }
                    for &slot in &awake {
                        let entry = entries.get(slot).expect("every member has an entry");
                        self.before
                            .moving(entry.handle, &self.world.bodies[entry.handle]);
                    }
                } else {
                    for (handle, body) in self.world.active_bodies() {
                        self.before.moving(handle, body);
                    }
                    for born in &self.born {
                        // The new stump has not joined the active list yet.
                        let handle = entries.get(born.from).expect("the lower part stays").handle;
                        self.before.moving(handle, &self.world.bodies[handle]);
                    }
                }
            }
            for born in &self.born {
                let body = &mut self.world.bodies[born.entry.handle];
                body.reset_forces(false);
                body.add_force(engine::Vector::from_array(born.force), false);
            }
            for act in &mut acts {
                let entry = entries
                    .get_mut(act.slot)
                    .expect("every member has an entry");
                let body = &mut self.world.bodies[entry.handle];
                let now = Motion::of(body);
                let mut force = act.force;
                if let Some(raft) = &mut act.raft {
                    let mass = entry.weight.mass() + entry.drags[1];
                    let water = raft.press(&mut self.basin, now, &entry.drag, h, mass, act.force);
                    (0..6).for_each(|k| force[k] += water[k]);
                    force = raft.share(&mut self.basin, force, act.stands, act.heavy, h);
                }
                // What it takes to roll on soft ground.
                let spin = norm([now.twist[3], now.twist[4], now.twist[5]]);
                let holds =
                    entry.foot.roll.max(out.motion.rolling) * entry.round * act.stands[1].max(0.);
                if holds > 0. && spin > 0. {
                    let least = act.heavy[3].min(act.heavy[4]).min(act.heavy[5]);
                    (3..6).for_each(|k| {
                        force[k] -= now.twist[k] / spin * holds.min(spin * least / h)
                    });
                }
                if let (Some(dig), Some(cuts)) = (&mut entry.dig, entry.cuts.get()) {
                    let ground = dig.press(out.land, self.origin, cuts, now, force, act.heavy, h);
                    (0..6).for_each(|k| force[k] += ground[k]);
                }
                (act.was, act.took) = (now.twist, force);
                act.stands = std::array::from_fn(|k| now.twist[k] + force[k] * h / act.heavy[k]);
                let [x, y, z, a, b, c] = force;
                body.reset_forces(false);
                body.reset_torques(false);
                body.add_force(engine::Vector::new(x, y, z), false);
                body.add_torque(engine::Vector::new(a, b, c), false);
            }
            let hooks = press::Holds {
                holds,
                entries,
                law: out.friction,
                land: out.land,
                origin: self.origin,
                air: out.air,
                time: out.over.from,
            };
            pairs.before(&self.world, self.origin);
            self.world.step_with_events(&hooks, &());
            // The solver kicks before drifting through this part.
            pairs.collect(&self.world, self.origin, dt, (parts - step as f64) / parts);
            if let Some(hits) = &mut out.impacts {
                self.before
                    .report(&self.world, self.origin, entries, guests, hits);
            }
            // A stand-in can push its owner only through a grip or contact.
            // Even free flight rounds its pose, which looks like a tiny blow.
            // Remember a hit even if they part before the tick ends.
            for (_, handle, touched) in &mut visits {
                if !*touched {
                    *touched = self.world.bodies[*handle].colliders().iter().any(|c| {
                        self.world
                            .contact_pairs_with(*c)
                            .any(|p| p.has_any_active_contact())
                    });
                }
            }
            let moves = |slot| {
                let i = acts.binary_search_by_key(&slot, |a| a.slot).ok()?;
                Some((acts[i].was, acts[i].took))
            };
            let all = (&*entries, &self.world);
            snap::share(
                (&mut *ties, &strung),
                all,
                moves,
                [h, out.motion.touch],
                &mut pulls,
            );
            for act in &mut acts {
                let entry = entries
                    .get_mut(act.slot)
                    .expect("every member has an entry");
                // What the engine made of it beyond the forces is what bore it.
                let now = Motion::of(&self.world.bodies[entry.handle]);
                act.stands =
                    std::array::from_fn(|k| (now.twist[k] - act.stands[k]) * act.heavy[k] / h);
                if entry.frail.is_none() {
                    continue;
                }
                snap::yields(entry, &mut self.world);
                if snap::falls(entry, &self.world, out.motion) {
                    snap::stand(entry, &mut self.world, self.origin, out.land, out.motion);
                    holds[act.slot.index() as usize] = Hold {
                        grip: entry.foot.grip,
                        ..Hold::default()
                    };
                }
                let step = (&act.was, &act.took, h);
                let held = pulls.iter().filter(|p| p.0 == act.slot).map(|p| p.1);
                let breaks = snap::breaks(entry, &self.world, step, held, &mut loads, out.motion);
                act.breaks = act.breaks.or(breaks);
            }
            // Retire overloaded rod ties after bending has seen their impulse for this step.
            for &tie in &strung {
                let Some(tie) = ties.get(tie) else { continue };
                let Some(joint) = self.world.impulse_joints.get(tie.handle) else {
                    continue;
                };
                let stretched = tie.joint.engine.locked_axes.is_empty()
                    && tie.joint.strength[0].is_finite()
                    && {
                        let p1 = self.world.bodies[joint.body1()].position()
                            * joint.data.local_frame1.translation;
                        let p2 = self.world.bodies[joint.body2()].position()
                            * joint.data.local_frame2.translation;
                        (p2 - p1).length() > 2. * out.motion.touch
                    };
                if stretched
                    || tie
                        .pull
                        .is_some_and(|[_, most]| most > tie.joint.strength[0])
                {
                    self.world.remove_impulse_joint(tie.handle);
                }
            }
            self.feel(entries, &awake, out.motion.touch);
            // Only once all have felt what touched them in this step. The water knows the
            // whole of one that swims until the tick ends.
            for act in acts.iter_mut().filter(|a| a.raft.is_none()) {
                let Some(at) = act.breaks.take() else {
                    continue;
                };
                let entry = entries
                    .get_mut(act.slot)
                    .expect("every member has an entry");
                let now = Motion::of(&self.world.bodies[entry.handle]);
                let hold = &mut holds[act.slot.index() as usize];
                if let Some(born) = self.snap(act.slot, entry, at, hold, ties, out.motion) {
                    let weight = scale(entry.fall, entry.weight.mass());
                    act.force = [weight[0], weight[1], weight[2], 0., 0., 0.];
                    act.stands = [0.; 6];
                    act.heavy = heavy(entry, now.turn);
                    self.born.push(born);
                }
            }
            // Those of this tick too, or the last fibres would swing a part round their end
            // for as long as the tick is.
            for &tie in &creases {
                if let Some(Tie {
                    handle,
                    joint,
                    crease: Some(crease),
                    ..
                }) = ties.get_mut(tie)
                {
                    snap::folds((*handle, joint, crease), &mut self.world);
                }
            }
            for born in &mut self.born {
                if let Some((handle, joint, crease)) = &mut born.hangs {
                    snap::folds((*handle, joint, crease), &mut self.world);
                }
            }
        }
        pairs.deliver(guests);
        for (slot, handle, touched) in visits {
            if pairs.struck(handle) {
                continue;
            }
            if !touched {
                continue;
            }
            guests
                .get_mut(slot)
                .expect("no guest leaves during a step")
                .feel(name, &self.world, dt);
        }
        for act in &mut acts {
            let entry = entries
                .get_mut(act.slot)
                .expect("every member has an entry");
            settle(
                entry,
                &mut self.world,
                act.slot,
                self.origin,
                out.land,
                dt,
                out.motion,
            );
            entry.stands = act.stands;
            entry.drags = act.raft.as_ref().map_or([0.; 6], |r| r.drags);
            if let Some(raft) = &mut act.raft {
                let now = Motion::of(&self.world.bodies[entry.handle]);
                raft.displace(&mut self.basin, now);
                let dry = entry.swim.holds.is_empty();
                raft.rest(&mut entry.swim);
                if dry
                    && let Some(hits) = &mut out.impacts
                    && let Some(level) = entry.swim.level
                {
                    let at = place([now.at[0], level, now.at[2]], self.origin);
                    hits.splash(act.slot, entry, at, -act.was[1]);
                }
            }
        }
        self.basin.leave(out.land);
        self.press(entries, &awake, out, dt);
        for act in &acts {
            if let Some(at) = act.breaks {
                let entry = entries
                    .get_mut(act.slot)
                    .expect("every member has an entry");
                let born = self.snap(act.slot, entry, at, &mut Hold::default(), ties, out.motion);
                self.born.extend(born);
            }
        }
        // Some may have been woken by a blow.
        for &slot in &self.members {
            let entry = entries.get(slot).expect("every member has an entry");
            let asleep = self.world.bodies[entry.handle].is_sleeping();
            if asleep && awake.binary_search(&slot).is_err() {
                continue;
            }
            let state = self.show(entry, dt);
            if asleep {
                let entry = entries.get_mut(slot).expect("every member has an entry");
                entry.over = 0.;
                // The water keeps what it still had.
                let [x, _, z, ..] = out.look.last(slot).map_or([0.; 6], |b| b[0].twist);
                let all: f64 = entry.swim.holds.iter().map(|h| h.1).sum();
                for (cell, depth) in &entry.swim.holds {
                    let part = entry.weight.mass() * depth / all;
                    out.land.stir(*cell, [part * x, part * z]);
                }
                out.look.set(
                    slot,
                    vec![Body {
                        twist: [0.; 6],
                        ..state
                    }],
                );
            } else if let Some((_, now)) = out.look.step(slot, out.over) {
                now[0] = state;
            }
        }
        for &slot in &awake {
            let entry = entries.get_mut(slot).expect("every member has an entry");
            if self.world.bodies[entry.handle].is_sleeping() {
                entry.slept.get_or_insert(out.over.to);
                entry.woke_load = entry.load();
                let pull = out.gravity.down(self.place_of(entry), out.over.to);
                self.watch(slot, entry, out.land, out.motion, pull);
            }
        }
        if !mobile_starts.is_empty() {
            self.collect_mobile(name, entries, &mobile_starts, &fixed_members, out);
        }
        self.awake = awake;
    }
    /// Gather nearby mobile bodies with their active and resting support normals.
    fn collect_mobile(
        &self,
        name: u32,
        entries: &Entries,
        mobiles: &[(Slot, engine::Pose)],
        fixed_members: &[Slot],
        out: &mut Outside,
    ) {
        use rapier3d_f64::parry::query::details::contact_support_map_support_map;
        const MARGIN: f64 = 0.015;
        let push_normal = |list: &mut Vec<Vec3>, n: Vec3| {
            let u = unit_or(n, [0.; 3]);
            if dot(u, u) > 0.5 && !list.iter().any(|q| dot(*q, u) > 0.999) {
                list.push(u);
            }
        };
        // A quay has hundreds of corners, and each part of each mobile body asks for its box.
        let fixed: Vec<_> = fixed_members
            .iter()
            .flat_map(|&slot| self.body(entries, slot).colliders())
            .map(|&handle| {
                #[cfg(test)]
                self.gathered[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let c = &self.world.colliders[handle];
                (c, c.compute_aabb())
            })
            .collect();
        for &(slot, pos0) in mobiles {
            #[cfg(test)]
            self.gathered[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let entry = entries.get(slot).expect("every member has an entry");
            let body = &self.world.bodies[entry.handle];
            let mut supports = Vec::new();
            let mut low_y = f64::INFINITY;
            for &handle in body.colliders() {
                let c = &self.world.colliders[handle];
                let aabb = c.compute_aabb();
                low_y = low_y.min(aabb.mins.y);
                for pair in self.world.contact_pairs_with(handle) {
                    if !pair.has_any_active_contact() {
                        continue;
                    }
                    let other_col = if pair.collider1 == handle {
                        pair.collider2
                    } else {
                        pair.collider1
                    };
                    let other = &self.world.colliders[other_col];
                    if other.collision_groups().memberships == crate::guest::THEIRS {
                        continue;
                    }
                    let immobile = other
                        .parent()
                        .is_none_or(|h| crate::obstacles::fixed(&self.world.bodies[h]));
                    if !immobile {
                        continue;
                    }
                    let sign = if pair.collider2 == handle { 1. } else { -1. };
                    for m in pair.manifolds() {
                        if !m.data.solver_contacts.is_empty()
                            || m.points.iter().any(|p| p.dist <= MARGIN)
                        {
                            push_normal(&mut supports, scale(m.data.normal.to_array(), sign));
                        }
                    }
                }
                // Sleeping bodies skip floor/fixed narrow-phase pairs. Probe resting
                // supports geometrically so pinched or grounded blocks still bear load.
                let Some(mc) = c.shape().as_support_map() else {
                    continue;
                };
                for &(fc, fa) in &fixed {
                    if aabb.mins.x > fa.maxs.x + MARGIN
                        || aabb.maxs.x < fa.mins.x - MARGIN
                        || aabb.mins.y > fa.maxs.y + MARGIN
                        || aabb.maxs.y < fa.mins.y - MARGIN
                        || aabb.mins.z > fa.maxs.z + MARGIN
                        || aabb.maxs.z < fa.mins.z - MARGIN
                    {
                        continue;
                    }
                    let Some(fshape) = fc.shape().as_support_map() else {
                        continue;
                    };
                    let rel = c.position().inverse() * *fc.position();
                    if let Some(contact) = contact_support_map_support_map(&rel, mc, fshape, MARGIN)
                    {
                        let into = c.position().rotation * (-contact.normal1);
                        push_normal(&mut supports, into.to_array());
                    }
                }
            }
            if low_y.is_finite() {
                let at = place(body.center_of_mass().to_array(), self.origin);
                let bed = out.land.sample(at);
                if low_y + self.origin.local[1] <= bed.height + MARGIN {
                    push_normal(&mut supports, bed.normal);
                }
            }
            out.blocks.take_mobile(
                name,
                self.origin,
                slot,
                entry,
                body,
                &self.world.colliders,
                pos0,
                supports,
            );
        }
    }
    /// Apply wheel-solver impulses delivered during the vehicle turn of this tick.
    pub fn apply_wheel_push(
        &mut self,
        entries: &mut Entries,
        pushed: crate::obstacles::Pushed,
        dt: f64,
    ) -> Option<Body> {
        let entry = entries.get_mut(pushed.slot)?;
        // Its handle belongs to the bubble it is in now.
        if entry.bubble != pushed.bubble {
            return None;
        }
        self.forget(pushed.slot);
        entry.slept = None;
        let body = &mut self.world.bodies[entry.handle];
        body.wake_up(true);
        let local_com = entry.solver_weight().local_com;
        let cur = *body.position();
        let next_rot = (pushed.delta_rot * cur.rotation).normalize();
        let next_com = body.center_of_mass() + engine::Vector::from_array(pushed.delta_p);
        let next = engine::Pose::from_parts(next_com - next_rot * local_com, next_rot);
        body.set_position(next, true);
        body.set_linvel(
            body.linvel() + engine::Vector::from_array(pushed.delta_v),
            true,
        );
        body.set_angvel(
            body.angvel() + engine::Vector::from_array(pushed.delta_w),
            true,
        );
        self.world
            .bodies
            .propagate_modified_body_positions_to_colliders(&mut self.world.colliders);
        self.bounds = self.body_bounds(self.bounds, entry.handle);
        if !self.awake.contains(&pushed.slot) {
            self.awake.push(pushed.slot);
        }
        Some(self.show(entry, dt))
    }
    /// Use the solver's shapes, including any convex hulls it already built.
    /// A newly attached collider may not have followed its parent yet.
    fn body_aabb(&self, body: &engine::RigidBody) -> Option<engine::Aabb> {
        let own = body.colliders().iter().filter_map(|c| {
            let collider = &self.world.colliders[*c];
            let pose = body.position() * collider.position_wrt_parent()?;
            Some(collider.shape().compute_aabb(&pose))
        });
        own.reduce(|a, b| engine::BoundingVolume::merged(&a, &b))
    }
    /// Wakes the rods that a body can reach in this tick. Who wakes from a blow only feels it
    /// in the next one, and until then would neither bend nor break.
    fn warn(&mut self, entries: &Entries, by: engine::RigidBodyHandle, dt: f64, touch: f64) {
        let body = &self.world.bodies[by];
        let (linvel, angvel) = (body.linvel(), body.angvel());
        if linvel.length_squared() < 1e-6 && angvel.length_squared() < 1e-6 {
            return;
        }
        let Some(mut all) = self.body_aabb(body) else {
            return;
        };
        let by_pos = body.center_of_mass();
        let speed = if let Some(entry) = self
            .members
            .iter()
            .find(|m| m.index() == body.user_data as u32)
            .and_then(|m| entries.get(*m))
            && let Some(frail) = &entry.frail
        {
            goes(Motion::of(body), frail.rod.reach())
        } else {
            let reach = (all.center() - by_pos).length() + all.half_extents().length();
            linvel.length() + angvel.length() * reach
        };
        if speed < 0.5 {
            return;
        }
        let swing = (speed - linvel.length()).max(0.) * dt;
        let goes = linvel * dt;
        let pad = swing + touch;
        all.mins += goes.min(engine::Vector::ZERO) - engine::Vector::splat(pad);
        all.maxs += goes.max(engine::Vector::ZERO) + engine::Vector::splat(pad);
        let max_dist = speed * dt + touch;
        let by_colliders: Vec<_> = body
            .colliders()
            .iter()
            .filter_map(|c| {
                let col = &self.world.colliders[*c];
                let pose = body.position() * col.position_wrt_parent()?;
                Some((pose, col.shared_shape().clone(), col.collision_groups()))
            })
            .collect();
        let near: Vec<_> = (self.world)
            .intersect_aabb_conservative(all, engine::QueryFilter::only_dynamic())
            .filter_map(|(ch, collider)| {
                let handle = collider.parent()?;
                if !self.world.bodies[handle].is_sleeping() {
                    return None;
                }
                Some((handle, ch))
            })
            .collect();
        let mut wake = Vec::new();
        for (handle, ch) in near {
            if wake.contains(&handle) {
                continue;
            }
            let index = self.world.bodies[handle].user_data as u32;
            let member = self.members.iter().find(|m| m.index() == index);
            let entry = member.and_then(|m| entries.get(*m));
            if !entry.is_some_and(|e| e.handle == handle && e.frail.is_some()) {
                continue;
            }
            let target = &self.world.colliders[ch];
            let target_groups = target.collision_groups();
            let close = by_colliders.iter().any(|(pose, shape, groups)| {
                if !groups.test(target_groups) {
                    return false;
                }
                let Ok(pts) = rapier3d_f64::parry::query::closest_points(
                    pose,
                    shape.as_ref(),
                    target.position(),
                    target.shape(),
                    max_dist,
                ) else {
                    return false;
                };
                match pts {
                    rapier3d_f64::parry::query::ClosestPoints::Intersecting => true,
                    rapier3d_f64::parry::query::ClosestPoints::WithinMargin(p1, p2) => {
                        let gap = p2 - p1;
                        let dist = gap.length();
                        if dist < 1e-4 {
                            return true;
                        }
                        let v_at = linvel + angvel.cross(p1 - by_pos);
                        let toward = v_at.dot(gap / dist);
                        toward > 0. && dist <= toward * dt + touch
                    }
                    rapier3d_f64::parry::query::ClosestPoints::Disjoint => false,
                }
            });
            if close {
                wake.push(handle);
            }
        }
        for handle in wake {
            self.world.wake_up(handle, true);
        }
    }
    /// Those whose ground and water it listens to.
    #[cfg(test)]
    pub fn watches(&self) -> impl Iterator<Item = Slot> {
        let sleepers = self.watch.values().flat_map(|w| w.sleepers.iter().copied());
        self.beds.keys().copied().chain(sleepers)
    }
    fn body(&self, entries: &Entries, slot: Slot) -> &engine::RigidBody {
        &self.world.bodies[entries.get(slot).expect("every member has an entry").handle]
    }
    /// The cells that a member at rest in the water fills, and up to which elevation, m.
    pub fn tops<'a>(&self, entry: &'a Entry, land: &Land) -> &'a [(Cell, f64)] {
        entry.tops.get_or_init(|| {
            let now = Motion::of(&self.world.bodies[entry.handle]);
            let cuts = entry
                .cuts
                .get_or_init(|| Arc::new(Cuts::new(&entry.solid, entry.frame)));
            let places = cuts.placed(crate::water::upright(now.turn).0, now);
            let high = self.origin.local[1];
            let level = entry.swim.level.unwrap_or(0.);
            let bed = |cell| land.bed(cell) - high;
            let mut tops = crate::water::tops(&places, now, self.origin, level, bed);
            tops.iter_mut().for_each(|top| top.1 += high);
            tops
        })
    }
    /// What others gave.
    pub fn receive(&mut self, entries: &mut Entries, pushes: &mut Taking<Push>, over: Span) {
        for &slot in &self.members {
            let mut sum = Push::default();
            pushes.take(slot, over, |_, more| {
                sum = oxel_systems::Linear::plus(sum, more)
            });
            if sum.six == [0.; 6] {
                continue;
            }
            let entry = entries.get_mut(slot).expect("every member has an entry");
            entry.given = sum.six;
            // The ground pushes one that ploughs in every tick, also when it only holds it.
            if !entry.ploughs || self.world.bodies[entry.handle].is_sleeping() {
                self.world.wake_up(entry.handle, true);
            }
        }
    }
    /// Ground under all that moves.
    fn lay(
        &mut self,
        entries: &Entries,
        awake: &[Slot],
        holds: &[Hold],
        land: &mut Land,
        dt: f64,
        tol: f64,
    ) {
        let had = self.floor.len();
        for &slot in awake {
            let Some((mut low, mut high)) = self.extent(entries, slot, dt) else {
                continue;
            };
            // What stands on its plate alone or ploughs does not need them. What breaks off
            // a rod may, as far as a blow throws it in this tick.
            let breaks = entries.get(slot).is_some_and(|e| e.frail.is_some());
            if breaks {
                low = low.map(|x| x - THROWN);
                high = high.map(|x| x + THROWN);
            }
            let bare = breaks || !holds[slot.index() as usize].clear;
            let who = crate::guest::slot_group(slot.index());
            let seat = holds[slot.index() as usize].seat.as_ref();
            for tile in
                floor::tiles(self.origin, [low[0], low[2]], [high[0], high[2]]).filter(|_| bare)
            {
                self.floor.lay(
                    &mut self.world,
                    self.origin,
                    land,
                    tile,
                    (low, high, tol, seat),
                    who,
                );
            }
            self.bounds = reach(reach(self.bounds, low), high);
        }
        // Only what is laid makes it larger, and who rests lays nothing. To measure all bodies in
        // each step cost more than a millisecond in a world with many walls.
        if self.floor.len() > had.max(64) {
            let mut used = Vec::new();
            for &slot in &self.members {
                let Some((low, high)) = self.extent(entries, slot, dt) else {
                    continue;
                };
                used.extend(floor::tiles(
                    self.origin,
                    [low[0], low[2]],
                    [high[0], high[2]],
                ));
            }
            used.sort_unstable();
            if self.floor.len() > 2 * used.len() {
                self.floor
                    .sweep(&mut self.world, |k| used.binary_search(k).is_ok());
            }
        }
    }
    /// Lowest and highest corner of a body over the next step, with a margin.
    fn extent(&self, entries: &Entries, slot: Slot, dt: f64) -> Option<(Vec3, Vec3)> {
        let body = self.body(entries, slot);
        let boxes = body
            .colliders()
            .iter()
            .map(|c| self.world.colliders[*c].compute_aabb());
        let all = boxes.reduce(|a, b| engine::BoundingVolume::merged(&a, &b))?;
        let margin = sweep_margin(body, &all, dt).map(|m| m + 0.05);
        let low = [0, 1, 2].map(|k| all.mins[k] - margin[k]);
        let high = [0, 1, 2].map(|k| all.maxs[k] + margin[k]);
        Some((low, high))
    }
    /// What the ground carried in the last step of the engine.
    fn feel(&mut self, entries: &Entries, awake: &[Slot], touch: f64) {
        let mut touches = std::mem::take(&mut self.touches);
        for &slot in awake {
            let body = self.body(entries, slot);
            if body.is_sleeping() {
                continue;
            }
            // Only the ground belongs to nobody.
            let ground = |parent: Option<engine::RigidBodyHandle>| parent.is_none();
            self::touches(&self.world, body, touch, ground, |touch| {
                touches.push((slot, touch))
            });
        }
        self.touches = touches;
    }
    /// Book all of it. The ground gives way once in a tick.
    fn press(&mut self, entries: &mut Entries, awake: &[Slot], out: &mut Outside, dt: f64) {
        let land = &mut *out.land;
        let mut touches = std::mem::take(&mut self.touches);
        touches.sort_by_key(|t| t.0);
        let mut all = &mut touches[..];
        for &slot in awake {
            let entry = entries.get_mut(slot).expect("every member has an entry");
            // Those that a blow woke since have to wait for their next tick.
            let skip = all.partition_point(|t| t.0 < slot);
            let count = all.partition_point(|t| t.0 <= slot);
            let (body, later) = all.split_at_mut(count);
            all = later;
            let mut rest = &mut body[skip..];
            let body = &self.world.bodies[entry.handle];
            let (centre, turn) = (body.translation().to_array(), body.rotation().to_array());
            // Contact arms start at the centre of mass, feet at the frame origin.
            let com = body.center_of_mass().to_array();
            rest.iter_mut().for_each(|t| t.1.at = add(t.1.at, com));
            // Carry the film from the point that bore most, even after lifting off.
            if out.friction.enabled
                && entry.solid.surface.is_some()
                && let Some((_, touch)) = rest.iter().max_by(|a, b| {
                    dot(a.1.impulse, a.1.normal).total_cmp(&dot(b.1.impulse, b.1.normal))
                })
                && dot(touch.impulse, touch.normal) > 0.
            {
                let at = place(touch.at, self.origin);
                let (_, wet, _) = out.friction.at(land, at, || {
                    out.air.at(at, 0., out.over.from).temperature
                        - oxel_systems::params::unit::celsius(0.)
                });
                entry.solid.wet = entry.solid.wet.max(wet);
            }
            // What the ground has felt of late, over what it bears now.
            let now = rest
                .iter()
                .map(|t| dot(t.1.impulse, t.1.normal))
                .sum::<f64>()
                / dt;
            if !body.is_sleeping() {
                let felt = out.motion.load_span;
                entry.foot.bears += (now - entry.foot.bears) * (dt / felt).min(1.);
            }
            let felt = if now > 0. { entry.foot.bears / now } else { 1. };
            let gave = if now > 0. {
                std::mem::take(&mut entry.foot.gave)
            } else {
                0.
            };
            let mut bed = Bed {
                origin: self.origin,
                land,
                felt,
                most: gave + 0.5 * norm(entry.fall) * dt.max(out.motion.load_span) * dt,
            };
            let base = entry
                .foot
                .seat
                .as_ref()
                .map(|s| s.base)
                .or_else(|| lies(entry, turn, centre, rest));
            if let Some(base) = base {
                let feet = entry.bases[base].feet(turn, centre);
                let mut seat = entry
                    .foot
                    .seat
                    .take()
                    .unwrap_or_else(|| Seat::new(base, &feet));
                rest.sort_by_key(|t| !on(&feet[0], &t.1));
                let count = rest.partition_point(|t| on(&feet[0], &t.1));
                let (flat, others) = rest.split_at_mut(count);
                let sunk = seat.press(&mut bed, &feet, flat, &mut entry.foot, dt);
                seat.idle = if sunk.is_some() { 0. } else { seat.idle + dt };
                seat.sink(sunk.unwrap_or(0.), self.origin, bed.land, &feet);
                entry.foot.seat = Some(seat).filter(|s| s.idle < LINGER);
                rest = others;
            }
            // Points on tiles side by side share a plane too.
            while let Some(&(_, Touch { normal, .. })) = rest.first() {
                let count = alike(rest, out.motion.plane_cos);
                let (same, others) = rest.split_at_mut(count);
                let plane: Vec<Touch> = same.iter().map(|t| t.1).collect();
                let sum = plane.iter().fold([0.; 3], |sum, t| {
                    add(sum, scale(t.normal, dot(t.impulse, t.normal)))
                });
                if let Some(patch) = Patch::new(&plane, unit_or(sum, normal), dt) {
                    bed.sharp(&patch, entry.round, &mut entry.foot);
                }
                rest = others;
            }
        }
        touches.clear();
        self.touches = touches;
    }
    /// Remember the ground under a body that falls asleep.
    fn watch(
        &mut self,
        slot: Slot,
        entry: &Entry,
        land: &Land,
        m: &crate::tuning::Motion,
        pull: f64,
    ) {
        // The ground does not bear what is led. A wall in a lake would wake with all that
        // leans on it whenever the water moves the mud at its foot.
        if entry.led.is_some() {
            return;
        }
        let body = &self.world.bodies[entry.handle];
        let boxes = body
            .colliders()
            .iter()
            .map(|c| self.world.colliders[*c].compute_aabb());
        let Some(all) = boxes.reduce(|a, b| engine::BoundingVolume::merged(&a, &b)) else {
            return;
        };
        let (low, high) = (all.mins, all.maxs);
        let at = body.center_of_mass().to_array();
        let cell = place(at, self.origin).cell;
        let swims = !entry.swim.holds.is_empty();
        let water = if swims {
            let cells: Vec<(Cell, f64)> = entry
                .swim
                .holds
                .iter()
                .filter_map(|&(c, _)| Some((c, surface(land, c)?)))
                .collect();
            (!cells.is_empty()).then(|| {
                let mut tiles: Vec<Key> = cells.iter().map(|&(c, _)| c.map(|k| k >> 4)).collect();
                tiles.sort_unstable();
                tiles.dedup();
                let max_was = cells
                    .iter()
                    .map(|&(_, was)| was)
                    .fold(f64::NEG_INFINITY, f64::max);
                let bears = entry.foot.bears;
                let (rise, drift) = if bears > 0. && entry.foot.seat.is_some() {
                    let g = norm(entry.fall);
                    let pull = if g > 0. { g } else { pull }.max(1e-3);
                    let aabb_area = (high.x - low.x) * (high.z - low.z);
                    // Upper bound on horizontal cross-section at any water height, without
                    // AABB yaw inflation: sum of each collider's oriented box projection.
                    let obb_area: f64 = body
                        .colliders()
                        .iter()
                        .map(|c| {
                            let col = &self.world.colliders[*c];
                            let [dx, dy, dz] =
                                col.shape().compute_local_aabb().extents().to_array();
                            let up = col.position().rotation.inverse() * engine::Vector::Y;
                            dy * dz * up.x.abs() + dx * dz * up.y.abs() + dx * dy * up.z.abs()
                        })
                        .sum();
                    let area = obb_area.min(aabb_area).max(1e-4);
                    // Wake well before rising buoyancy lifts a seated body off the bed.
                    let rise =
                        (0.5 * bears / (crate::water::DENSE * pull * area)).max(m.wake_swell);
                    let span = (high.x - low.x).max(high.z - low.z).max(m.bed_close);
                    let top_water = entry
                        .swim
                        .level
                        .map_or(max_was, |l| max_was.max(l + self.origin.local[1]));
                    let depth =
                        (top_water + rise - (low.y + self.origin.local[1])).max(m.bed_close);
                    let grip = entry
                        .foot
                        .grip
                        .min(if entry.solid.surface.is_some() {
                            0.1
                        } else {
                            entry.solid.friction
                        })
                        .max(0.);
                    let drift = (0.25 * grip * bears / (crate::water::DENSE * span * depth))
                        .sqrt()
                        .max(m.wake_drift);
                    (rise, drift)
                } else {
                    (m.wake_swell, m.wake_drift)
                };
                WaterWatch {
                    cells,
                    tiles,
                    rise,
                    drift,
                }
            })
        } else {
            None
        };
        let low_at = |[x, z]: [f64; 2]| place([x, low.y, z], self.origin);
        let spots = spots(low, high);
        let dry = (!swims).then(|| {
            spots.map(|spot| {
                let at = low_at(spot);
                // A puddle beside it is there already.
                let now = flood(land, at.cell, m.water_film).unwrap_or(f64::NEG_INFINITY);
                (at.cell, m.wake_swell + at.local[1].max(now))
            })
        });
        let ground = spots.map(|spot| {
            let at = low_at(spot);
            (at, bed_at(land, at))
        });
        let water_tiles: Vec<(Key, Cell)> = water
            .as_ref()
            .map(|w| {
                w.tiles
                    .iter()
                    .map(|&tile| {
                        let sample = w
                            .cells
                            .iter()
                            .map(|&(c, _)| c)
                            .find(|c| c.map(|k| k >> 4) == tile)
                            .expect("each water tile comes from a displaced cell");
                        (tile, sample)
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.forget(slot);
        if water.is_some() {
            self.wet_sleepers += 1;
        }
        self.beds.insert(
            slot,
            Under {
                bed: ground,
                since: land.serial(),
                low: low.y + self.origin.local[1],
                water,
                dry,
            },
        );
        let tile_sample =
            |tile: Key| [0, 1].map(|k| cell[k].clamp(tile[k] << 4, (tile[k] << 4) + 15));
        let edge = 0.2;
        let (first, last) = ([low.x - edge, low.z - edge], [high.x + edge, high.z + edge]);
        for tile in floor::tiles(self.origin, first, last) {
            let sample = tile_sample(tile);
            let watch = self.watch.entry(tile).or_insert_with(|| Watch {
                stamp: land.pool(sample).map(|_| land.stamp(tile)),
                sample,
                sleepers: Vec::new(),
            });
            watch.sleepers.push(slot);
        }
        for (tile, sample) in water_tiles {
            let watch = self.watch.entry(tile).or_insert_with(|| Watch {
                stamp: land.pool(sample).map(|_| land.stamp(tile)),
                sample,
                sleepers: Vec::new(),
            });
            if !watch.sleepers.contains(&slot) {
                watch.sleepers.push(slot);
            }
        }
    }
    /// What stands there for good takes its place in the water as soon as there is some. It
    /// sleeps from the start, so nothing else would ever ask for it, and the lake would run
    /// through a quay until somebody bumps into that.
    fn moor(&mut self, entries: &mut Entries, out: &mut Outside, dt: f64) {
        self.awaited.clear();
        let mut left = std::mem::take(&mut self.unmoored);
        let mut begun = false;
        left.retain_mut(|berth| {
            let entry = entries.get_mut(berth.slot);
            let entry = entry.expect("every member has an entry");
            if !entry.fixed {
                return false;
            }
            if entry.swim.known() {
                if !berth.floods(out.land, out.motion.water_film, &mut self.awaited) {
                    return true;
                }
            } else {
                // Wider cells and previews do not know which of their water is in its place.
                let tiles = || berth.tiles.iter().map(|s| s.tile);
                if tiles().any(|t| out.land.wet_afar(t) || out.land.previews(t)) {
                    self.awaited.extend(tiles());
                    return true;
                }
                if !tiles().any(|t| out.land.wet(t)) {
                    // It stands dry. From here on water has to come to it, and it waits for no
                    // tile any more. Else a film there that dries in full detail alone would
                    // refine and widen its tile for ever.
                    if tiles().all(|t| out.land.pool(t.map(|k| k << 4)).is_some()) {
                        entry.swim.met();
                    }
                    return true;
                }
            }
            let body = &self.world.bodies[entry.handle];
            let Some(all) = self.body_aabb(body) else {
                return false;
            };
            if !std::mem::replace(&mut begun, true) {
                self.basin.motion = *out.motion;
                let all = self.members.iter();
                let all = all.map(|m| &entries.get(*m).expect("every member has an entry").swim);
                self.basin.begin(all, out.waves);
            }
            let entry = entries.get_mut(berth.slot);
            let entry = entry.expect("every member has an entry");
            let now = Motion::of(body);
            let raft = self.basin.enter(
                out.land,
                self.origin,
                (&entry.solid, entry.frame),
                &entry.cuts,
                &mut entry.swim,
                (now, Some(all)),
                dt,
            );
            if let Some(mut raft) = raft {
                raft.displace(&mut self.basin, now);
                raft.rest(&mut entry.swim);
            }
            entry.swim.met();
            self.stirred |= !entry.swim.holds.is_empty();
            entry.swim.holds.is_empty()
        });
        self.unmoored = left;
    }
    /// Wake those whose ground or water has changed.
    fn listen(&mut self, entries: &mut Entries, land: &Land, m: &crate::tuning::Motion) {
        let mut stirred = Vec::new();
        let mut wet_check = Vec::new();
        let mut swept = Vec::new();
        let swells = land.swells();
        let check_dryout = self.wet_sleepers > 0;
        self.watch.retain(|tile, watch| {
            if land.pool(watch.sample).is_some() {
                let now = land.stamp(*tile);
                if watch.stamp != Some(now) {
                    let was_fine = watch.stamp.is_some();
                    watch.stamp = Some(now);
                    if !was_fine || now != 0 {
                        stirred.extend(&watch.sleepers);
                    }
                }
            } else {
                // Evicted or coarse tile: clear stamp so returning to fine detail
                // re-checks any edits made while coarse without triggering weather reads.
                watch.stamp = None;
            }
            // Only tiles with fine water can carry flows or swells to sleepers;
            // dry tiles need zero wave or pool lookups.
            let wet = land.wet(*tile);
            if wet {
                if swells || land.flows(*tile) {
                    wet_check.extend(&watch.sleepers);
                }
            } else if check_dryout {
                // A tile that dried completely stops flowing; wake sleepers holding water in it.
                swept.extend(watch.sleepers.iter().filter(|s| {
                    self.beds[s]
                        .water
                        .as_ref()
                        .is_some_and(|w| w.tiles.contains(tile))
                }));
            }
            !watch.sleepers.is_empty()
        });
        if !wet_check.is_empty() {
            wet_check.sort_unstable();
            wet_check.dedup();
            for slot in wet_check {
                let under = &self.beds[&slot];
                // Water that rises to it lifts it, or takes hold of it at least.
                let floods = under.dry.is_some_and(|spots| {
                    let rises = |(cell, most)| {
                        flood(land, cell, m.water_film).is_some_and(|now| now > most)
                    };
                    spots.into_iter().any(rises)
                });
                let wakes = floods
                    || under.water.as_ref().is_some_and(|w| {
                        w.tiles.iter().any(|&t| !land.wet(t))
                            || w.cells.iter().any(|&(c, was)| {
                                land.pool(c).is_none_or(|p| {
                                    p.flow[0].hypot(p.flow[1]) > w.drift
                                        || (p.bed + p.depth + land.wave(c).height - was).abs()
                                            > w.rise
                                })
                            })
                    });
                if wakes {
                    swept.push(slot);
                }
            }
        }
        swept.sort_unstable();
        swept.dedup();
        for slot in swept {
            self.world.wake_up(
                entries.get(slot).expect("only members are watched").handle,
                true,
            );
        }
        stirred.sort_unstable();
        stirred.dedup();
        for slot in stirred {
            let entry = entries.get_mut(slot).expect("only members are watched");
            let under = self.beds.get_mut(&slot).expect("only watched are stirred");
            let mut moved = false;
            let mut near_ground = entry.root().is_some();
            let mut newly_touched = false;
            let mut any_missing = false;
            for (at, was) in &mut under.bed {
                // Only inspect resident fine cells so coarsened or evicted tiles
                // never trigger procedural weather regeneration or false wakes.
                let peak = match (bed_at(land, *at), *was) {
                    (Some(now), Some(prev)) => {
                        if (now - prev).abs() > STIR {
                            moved = true;
                        }
                        prev.max(now)
                    }
                    (Some(now), None) => {
                        *was = Some(now);
                        if land.stamp(at.cell.map(|c| c >> 4)) >= under.since {
                            newly_touched = true;
                        }
                        now
                    }
                    (None, Some(prev)) => {
                        any_missing = true;
                        prev
                    }
                    (None, None) => {
                        any_missing = true;
                        continue;
                    }
                };
                if under.low <= peak + 0.05 {
                    near_ground = true;
                }
            }
            let undercut = entry.lain && newly_touched && !any_missing && !near_ground;
            if (moved && near_ground) || undercut {
                entry.lain = false;
                self.world.wake_up(entry.handle, true);
            }
        }
    }
}
/// Goes through all points at which something bears on a body since the last step of the
/// engine: the ground, of which `whom` hears as nothing, or other bodies. The places count
/// from its centre of mass.
pub(crate) fn touches(
    world: &engine::PhysicsWorld,
    body: &engine::RigidBody,
    touch_gap: f64,
    whom: impl Fn(Option<engine::RigidBodyHandle>) -> bool,
    mut out: impl FnMut(Touch),
) {
    let (v, w) = (body.linvel().to_array(), body.angvel().to_array());
    for (&own, pair) in body
        .colliders()
        .iter()
        .flat_map(|c| world.contact_pairs_with(*c).map(move |pair| (c, pair)))
    {
        let first = pair.collider1 == own;
        let other = if first {
            pair.collider2
        } else {
            pair.collider1
        };
        // What broke in this step is gone, and the engine forgets its touches in the next.
        let Some(other) = world.colliders.get(other) else {
            continue;
        };
        if !whom(other.parent()) {
            continue;
        }
        // The normal points from the first to the second, and so does
        // the push. The rub is what the first one feels.
        let sign = if first { -1. } else { 1. };
        // The plain manifolds hold no impulses where the engine merged
        // them, and points it did not solve keep their last ones.
        for m in pair.solver_manifolds() {
            let normal = scale(m.data.normal.to_array(), sign);
            let all = &m.data.solver_contacts;
            let data = |c: &engine::SolverContact| &m.points[c.contact_indices()[0] as usize].data;
            let arm = |c: &engine::SolverContact| {
                if first {
                    data(c).solver_dp1
                } else {
                    data(c).solver_dp2
                }
                .to_array()
            };
            let kept = |c: &&engine::SolverContact| data(c).impulse > 0. || c.dist <= touch_gap;
            let count = all.iter().filter(kept).count();
            if count == 0 {
                continue;
            }
            // Each point knows the friction of all, which acts in their middle, and
            // what keeps them from turning.
            let part = 1. / count as f64;
            let middle = all
                .iter()
                .filter(kept)
                .fold([0.; 3], |sum, c| add(sum, scale(arm(c), part)));
            let in_plane = |c: &engine::SolverContact| {
                let offset = sub(arm(c), middle);
                sub(offset, scale(normal, dot(offset, normal)))
            };
            let spread: f64 = all
                .iter()
                .filter(kept)
                .map(in_plane)
                .map(|r| dot(r, r))
                .sum();
            // Of the last of the short steps, over that of all.
            let all_of = |all: f64, last: f64| if last > 0. { all / last } else { 0. };
            // All of them turn it together. One that hardly bore anything in the last short
            // step says nothing about how much.
            let turns = all_of(
                all.iter().map(|c| data(c).impulse).sum(),
                all.iter().map(|c| data(c).warmstart_impulse).sum(),
            );
            for c in all.iter().filter(kept) {
                let (data, arm) = (data(c), arm(c));
                let long = |[x, y]: [f64; 2]| x.hypot(y);
                let slides = all_of(
                    long(data.tangent_impulse.into()),
                    long(data.warmstart_tangent_impulse.into()),
                );
                let mut rub = scale(
                    data.warmstart_tangent_world.to_array(),
                    -sign * part * slides,
                );
                // Coincident points on one spot (e.g. a leaning capsule against an edge)
                // have no real lever arm; dividing twist by floating-point noise in
                // `spread` turns roundoff into huge phantom forces.
                if spread > touch_gap * touch_gap {
                    let turns = data.warmstart_twist_impulse * turns;
                    rub = add(rub, scale(cross(normal, in_plane(c)), turns / spread));
                }
                let impulse = add(scale(normal, data.impulse), rub);
                out(Touch {
                    normal,
                    at: arm,
                    impulse,
                    velocity: add(v, cross(w, arm)),
                });
            }
        }
    }
}
/// What each of those that others move holds.
pub(crate) type Grips = BTreeMap<Slot, Hands>;
/// What acts on a body in this tick.
struct Act {
    slot: Slot,
    /// Gravity and what others gave, N and N m.
    force: Six,
    raft: Option<Raft>,
    /// What the ground and other bodies bore in the last step. During a step,
    /// how fast the body would be without them.
    stands: Six,
    /// Its mass, and its inertia about each axis.
    heavy: Six,
    /// How it went before the last step.
    was: Six,
    /// All but the ground and other bodies that acted on it in the last step.
    took: Six,
    /// Where a rod breaks: after this step, or at the end of the tick where it swims.
    breaks: Option<f64>,
}
fn heavy(entry: &Entry, turn: Quat) -> Six {
    let frame = entry.weight.principal_inertia_local_frame;
    let axes = [X, Y, Z].map(|a| {
        rotate(
            turn,
            frame.mul_vec3(engine::Vector::from_array(a)).to_array(),
        )
    });
    let own = entry.weight.principal_inertia().to_array();
    let about = |r: usize| (0..3).map(|k| axes[k][r] * axes[k][r] * own[k]).sum();
    let mass = entry.weight.mass();
    [mass, mass, mass, about(0), about(1), about(2)]
}
/// How long a seat waits for a body that has left it or stands on an edge, s.
const LINGER: f64 = 0.25;
/// What holds a body in this tick.
fn stand(
    entry: &mut Entry,
    world: &mut engine::PhysicsWorld,
    slot: Slot,
    origin: Location,
    land: &Land,
    dt: f64,
    touch: f64,
) -> Hold {
    let mut hold = Hold {
        grip: entry.foot.grip,
        ..Hold::default()
    };
    let body = &world.bodies[entry.handle];
    if let Some(seat) = &mut entry.foot.seat {
        let feet =
            entry.bases[seat.base].feet(body.rotation().to_array(), body.translation().to_array());
        let even = seat.follow(origin, land, &feet);
        if even && dot(feet[0].out, up(seat.slope)) < -0.95 {
            let boxes = body
                .colliders()
                .iter()
                .map(|c| world.colliders[*c].compute_aabb());
            let all = boxes
                .reduce(|a, b| engine::BoundingVolume::merged(&a, &b))
                .expect("a seat needs a side");
            let travel = sweep_margin(body, &all, dt);
            let held = Held::new(seat, &feet, travel[0].max(travel[2]));
            let low = [0, 1, 2].map(|k| all.mins[k] - travel[k]);
            let high = [0, 1, 2].map(|k| all.maxs[k] + travel[k]);
            hold.clear = held.is_clear(origin, land, low, high);
            hold.seat = Some(held);
        } else {
            entry.foot.seat = None;
        }
    }
    match &hold.seat {
        Some(held) => {
            entry.plate = Some(Plate::lay(
                entry.plate.take(),
                world,
                slot.index(),
                held,
                touch,
            ))
        }
        None => {
            if let Some(plate) = entry.plate.take() {
                world.remove_collider(plate.collider);
            }
        }
    }
    hold
}
/// What the air does to it, N.
fn fly(entry: &Entry, now: Motion, origin: Location, out: &Outside, dt: f64) -> Vec3 {
    let at = place(now.at, origin);
    let above = now.at[1] - (out.land.bed(at.cell) - origin.local[1]);
    let air = out.air.at(at, above.max(0.), out.over.from);
    let past = sub([now.twist[0], now.twist[1], now.twist[2]], air.wind);
    let (speed, density) = (norm(past), air.density());
    if speed == 0. || density <= 0. {
        return [0.; 3];
    }
    let way = inverse(now.turn, scale(past, 1. / speed));
    let drag = 0.5 * density * speed * entry.drag.area(way, speed, air.viscosity / density);
    // As at the end of the tick, for what is light.
    scale(past, -drag / (1. + dt * drag / entry.weight.mass()))
}
/// What is lively enough to bounce, slower than this never does, m/s.
const LIVELY: f64 = 0.3;
/// A ball is as hard as the air in it, Pa over the air outside. Law 2 of the game allows 60 to
/// 110 kPa for a football.
const PUMPED: f64 = 80e3;
/// The share of its speed with which a ball comes back from the ground under it, and 0 for
/// all that has no life in it or is far up. What the ground swallows is gone.
fn bounce(entry: &Entry, now: Motion, origin: Location, land: &mut Land, dt: f64) -> f64 {
    let (round, own) = (entry.round, entry.solid.bounce);
    let goes = [now.twist[0], now.twist[1], now.twist[2]];
    if own < LIVELY || norm(goes) < LIVELY || round == 0. || entry.dig.is_some() {
        return 0.;
    }
    let at = place(now.at, origin);
    let above = now.at[1] - (land.bed(at.cell) - origin.local[1]);
    if above > 2. * round + 0.5 + 2. * dt * norm(goes) {
        return 0.;
    }
    // What goes along the ground does not press on it.
    let speed = -dot(goes, land.sample(at).normal);
    if speed < LIVELY {
        return 0.;
    }
    // A shell full of air gives way by a flat round of `2 pi r d` at a depth of d, so it is a
    // spring, and pushes at most with this.
    let (mass, stiff) = (entry.weight.mass(), TAU * round * PUMPED);
    let force = speed * (stiff * mass).sqrt();
    let wide = 2. * (force / PUMPED / PI).sqrt();
    let sinks = land.meet(at, |ground, local| {
        let [x, _, z] = at.relative_to(local);
        ground.strength(x, z, PUMPED, wide)
    });
    let work = force * sinks.map_or(0., |s| s.sinkage);
    own * (1. - work / (0.5 * mass * speed * speed)).max(0.).sqrt()
}
/// Whether it is about to hit soft ground too fast to stop on it.
fn dig(
    entry: &mut Entry,
    world: &mut engine::PhysicsWorld,
    now: Motion,
    origin: Location,
    land: &Land,
    dt: f64,
    motion: &crate::tuning::Motion,
) {
    if entry.dig.is_some()
        || entry.led.is_some()
        || entry.frail.is_some()
        || entry.solid.parts.iter().all(|p| !p.touches)
    {
        return;
    }
    let [x, y, z, a, b, c] = now.twist;
    let body = &world.bodies[entry.handle];
    let (mut far, mut all): (f64, Option<engine::Aabb>) = (0., None);
    for &ch in body.colliders() {
        let collider = &world.colliders[ch];
        let aabb = if let Some(rel) = collider.position_wrt_parent() {
            collider.shape().compute_aabb(&(body.position() * rel))
        } else {
            collider.compute_aabb()
        };
        far = far.max(aabb.half_extents().length());
        all = Some(match all {
            Some(prev) => engine::BoundingVolume::merged(&prev, &aabb),
            None => aabb,
        });
    }
    let fast = -y + far * norm([a, b, c]);
    if fast < motion.dig_entry {
        return;
    }
    // Over open ground far below there is nothing to ask for.
    let under = land.bed(place(now.at, origin).cell) - origin.local[1];
    if now.at[1] - under > 2. * far + 2. + dt * norm([x, y, z]) {
        return;
    }
    if let Some(all) = all {
        let com = engine::Vector::from_array(now.at);
        let reach = (all.center() - com).length() + all.half_extents().length();
        let drop = (-y + reach * norm([a, b, c])).max(0.) * dt;
        if !Dig::can_reach(
            land,
            origin,
            all.mins.to_array(),
            all.maxs.to_array(),
            drop,
            motion.touch,
        ) {
            return;
        }
    }
    let cuts = entry
        .cuts
        .get_or_init(|| Arc::new(Cuts::new(&entry.solid, entry.frame)));
    if let Some(dig) = Dig::begin(land, origin, cuts, now, dt, motion) {
        entry.dig = Some(dig);
        entry.foot.seat = None;
        if let Some(pit) = entry.pit.take() {
            world.remove_collider(pit.collider);
        }
    }
}
/// The ground gives way to what digs, and holds it once it stops.
fn settle(
    entry: &mut Entry,
    world: &mut engine::PhysicsWorld,
    slot: Slot,
    origin: Location,
    land: &mut Land,
    dt: f64,
    motion: &crate::tuning::Motion,
) {
    let (Some(dig), Some(cuts)) = (&mut entry.dig, entry.cuts.get()) else {
        return;
    };
    let now = Motion::of(&world.bodies[entry.handle]);
    dig.dent(land, origin, cuts, now, dt);
    if dig.done(cuts, now, motion) {
        entry.pit = Pit::new(world, land, origin, entry.handle, cuts, dig, slot.index());
        entry.dig = None;
    }
}
/// Where the ground of the world is not what holds it.
fn gone(
    entry: &mut Entry,
    world: &mut engine::PhysicsWorld,
    origin: Location,
    land: &Land,
    tol: f64,
) -> Option<Gone> {
    if let Some(dig) = &entry.dig {
        return Some(Gone {
            low: [f64::NEG_INFINITY; 2],
            high: [f64::INFINITY; 2],
            top: dig.top(land, origin),
        });
    }
    let pit = entry.pit.as_mut()?;
    if pit.is_left(world.bodies[entry.handle].center_of_mass().to_array()) {
        world.remove_collider(pit.collider);
        entry.pit = None;
        return None;
    }
    let top = pit.follow(world, land, origin, tol);
    Some(Gone {
        low: pit.low,
        high: pit.high,
        top,
    })
}
/// Whether a side of a body bears here.
fn on(side: &Rect, touch: &Touch) -> bool {
    dot(sub(touch.at, side.middle), side.out).abs() < 0.01 && dot(touch.normal, side.out) < -0.9
}
/// How fast the fastest point of a rod goes, by half of its length and of its width.
fn goes(now: Motion, [half, thick]: [f64; 2]) -> f64 {
    let [x, y, z, a, b, c] = now.twist;
    let axis = rotate(now.turn, Y);
    let rolls = dot([a, b, c], axis);
    let across = norm(sub([a, b, c], scale(axis, rolls)));
    norm([x, y, z]) + across * half + rolls.abs() * thick
}
/// The side on which a body has come to lie, if there is one.
fn lies(entry: &Entry, turn: Quat, centre: Vec3, touches: &[(Slot, Touch)]) -> Option<usize> {
    let sum = touches.iter().fold([0.; 3], |sum, t| add(sum, t.1.impulse));
    if sum == [0.; 3] {
        return None;
    }
    let off = |i: &usize| dot(rotate(turn, entry.bases[*i].feet[0].out), sum);
    let base = (0..entry.bases.len()).min_by(|a, b| off(a).total_cmp(&off(b)))?;
    let feet = entry.bases[base].feet(turn, centre);
    let (out, along, across) = (feet[0].out, feet[0].along, feet[0].across());
    let flat = || touches.iter().filter(|t| on(&feet[0], &t.1));
    let bears = flat().map(|t| -dot(t.1.impulse, out)).sum::<f64>();
    if bears < 0.95 * norm(sum) {
        return None;
    }
    // It touches on both sides of its middle, both ways.
    let spot = middle(&feet);
    let wide = [along, across].into_iter().all(|axis| {
        let far = feet.iter().map(|f| {
            dot(sub(f.middle, spot), axis)
                + dot(f.along, axis).abs() * f.half[0]
                + dot(f.across(), axis).abs() * f.half[1]
        });
        let far = 0.3 * far.fold(0., f64::max);
        let place = |t: &&(Slot, Touch)| dot(sub(t.1.at, spot), axis);
        flat().any(|t| place(&t) > far) && flat().any(|t| place(&t) < -far)
    });
    wide.then_some(base)
}
/// The level of the water in a cell without what sleeps in it, m.
fn surface(land: &Land, cell: Cell) -> Option<f64> {
    land.pool(cell)
        .map(|p| p.bed + p.depth + land.wave(cell).height)
}
/// The same where there is more than a film of it.
fn flood(land: &Land, cell: Cell, water_film: f64) -> Option<f64> {
    land.pool(cell)
        .filter(|p| p.depth > water_film)
        .map(|p| p.bed + p.depth + land.wave(cell).height)
}
/// Bilinear solid surface height at `at` from resident fine (`level == 0`) tiles only.
fn bed_at(land: &Land, at: Location) -> Option<f64> {
    let [fx, fz] = [
        at.local[0] / oxel_ground::CELL - 0.5,
        at.local[2] / oxel_ground::CELL - 0.5,
    ];
    let [dx, dz] = [fx.floor() as i128, fz.floor() as i128];
    let [tx, tz] = [fx - dx as f64, fz - dz as f64];
    let c = [at.cell[0] + dx, at.cell[1] + dz];
    let h00 = land.pool(c)?.bed;
    let h10 = land.pool([c[0] + 1, c[1]])?.bed;
    let h01 = land.pool([c[0], c[1] + 1])?.bed;
    let h11 = land.pool([c[0] + 1, c[1] + 1])?.bed;
    let h0 = h00 + (h10 - h00) * tx;
    let h1 = h01 + (h11 - h01) * tx;
    Some(h0 + (h1 - h0) * tz)
}
/// The place of something that stands for good and that no water has reached yet.
struct Berth {
    slot: Slot,
    /// The cells under it, the last ones included.
    cells: [Cell; 2],
    /// The tiles of those.
    tiles: Vec<Stretch>,
    /// Elevation of its lowest point, m.
    low: f64,
    /// The one it looked at last.
    next: usize,
}
/// What it knows of the water in one tile.
struct Stretch {
    tile: Key,
    /// Whether it has seen that water since it came to rest.
    seen: bool,
    /// The level in wider cells for which it needs the tile in full detail, m.
    asks: Option<f64>,
    /// The highest one at which it still stood dry there.
    dry: f64,
}
/// The level in wider cells goes so much higher until a wall that stood dry looks again, m.
const RISES: f64 = 0.02;
impl Berth {
    fn new(slot: Slot, origin: Location, all: engine::Aabb) -> Self {
        let cells = [all.mins, all.maxs].map(|p| place(p.to_array(), origin).cell);
        let along = |k: usize| cells[0][k] >> 4..=cells[1][k] >> 4;
        let tiles = along(0).flat_map(|x| along(1).map(move |z| [x, z]));
        let look = |tile| Stretch {
            tile,
            seen: false,
            asks: None,
            dry: f64::NEG_INFINITY,
        };
        Self {
            slot,
            cells,
            tiles: tiles.map(look).collect(),
            low: all.mins.y + origin.local[1],
            next: 0,
        }
    }
    /// Whether water has come to it, over its lowest point. In each step it looks at one of the
    /// tiles where water moves. Wider cells only know a mean. When that rises over its lowest
    /// point, it waits for the tile in full detail. Each time it stands dry after all, the mean
    /// has to rise further, so it does not ask for ever.
    fn floods(&mut self, land: &Land, water_film: f64, awaited: &mut Vec<Key>) -> bool {
        for look in &self.tiles {
            let coarse = land.wet_afar(look.tile) || land.previews(look.tile);
            awaited.extend((look.asks.is_some() && coarse).then_some(look.tile));
        }
        let ([low, high], bottom) = (self.cells, self.low);
        let count = self.tiles.len();
        for _ in 0..count {
            self.next = (self.next + 1) % count;
            let look = &mut self.tiles[self.next];
            let tile = look.tile;
            let along = |k: usize| low[k].max(tile[k] << 4)..=high[k].min((tile[k] << 4) + 15);
            let mut cells = along(0).flat_map(|x| along(1).map(move |z| [x, z]));
            if land.wet_afar(tile) {
                look.seen = false;
                if look.asks.is_some() {
                    continue;
                }
                // A ditch may be as narrow as one cell, and fills so much faster than the mean.
                let stage = cells.filter_map(|cell| land.stage(cell));
                let [stage, share] = stage
                    .max_by(|a, b| a[0].total_cmp(&b[0]))
                    .unwrap_or([f64::NEG_INFINITY, 1.]);
                look.asks = (stage > bottom && stage > look.dry + RISES * share).then_some(stage);
                return false;
            }
            if land.previews(tile) {
                continue;
            }
            if land.wet(tile) {
                if std::mem::replace(&mut look.seen, !land.flows(tile)) && look.seen {
                    continue;
                }
                let over = |cell| flood(land, cell, water_film).is_some_and(|level| level > bottom);
                if cells.any(over) {
                    return true;
                }
            } else {
                look.seen = false;
            }
            if let Some(stage) = look.asks.take() {
                look.dry = look.dry.max(stage);
            }
            if land.wet(tile) {
                return false;
            }
        }
        false
    }
}
/// The middle and the corners of a box along X and Z.
fn spots(low: engine::Vector, high: engine::Vector) -> [[f64; 2]; 5] {
    let middle = 0.5 * (low + high);
    [
        [middle.x, middle.z],
        [low.x, low.z],
        [low.x, high.z],
        [high.x, low.z],
        [high.x, high.z],
    ]
}
fn both([a, b]: [[f64; 2]; 2], [c, d]: [[f64; 2]; 2]) -> [[f64; 2]; 2] {
    [
        [a[0].min(c[0]), a[1].min(c[1])],
        [b[0].max(d[0]), b[1].max(d[1])],
    ]
}
fn reach([low, high]: [[f64; 2]; 2], [x, _, z]: Vec3) -> [[f64; 2]; 2] {
    [
        [low[0].min(x), low[1].min(z)],
        [high[0].max(x), high[1].max(z)],
    ]
}
/// Conservative per-axis linear and angular travel of any collider point about the actual COM over `dt`, m.
fn sweep_margin(body: &engine::RigidBody, all: &engine::Aabb, dt: f64) -> Vec3 {
    let linear = dt * body.linvel().length();
    let angvel = body.angvel();
    let omega = angvel.length();
    if omega == 0. {
        return [linear; 3];
    }
    let com = body.center_of_mass();
    let radius = (all.mins - com).abs().max((all.maxs - com).abs()).length();
    let arc = (dt * omega).min(2.) * radius;
    let axis = (angvel / omega).to_array();
    axis.map(|a| linear + arc * (1. - a * a).max(0.).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bodies, Pose, Shape, Solid};
    use oxel_ground::{Column, Domain, Material};
    use oxel_systems::{Io, Next, Span, Step};
    use std::sync::{Arc, Mutex};

    #[test]
    fn mobile_bodies_ask_once_in_a_step_for_the_box_of_a_wall() {
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        });
        let bodies = Bodies::join(&mut world);
        let block = |half: f64| Solid::new(Shape::cuboid([half; 3]), 600.);
        for i in 0..5 {
            let at = Location::new(-2. + f64::from(i), 0.25, 3.2);
            bodies.lay(&mut world, block(0.25), Pose::at(at), true);
        }
        for i in 0..4 {
            let at = Location::new(-1.5 + f64::from(i), 0.15, 2.6);
            bodies.add(&mut world, block(0.15), Pose::at(at));
        }
        for step in 0..8 {
            world.step(1. / 60., Default::default());
            let mut yard = world.graph_mut().edit(&bodies.yard);
            let mut counts = [0; 2];
            for bubble in yard.bubbles.values_mut() {
                for (sum, n) in counts.iter_mut().zip(&mut bubble.gathered) {
                    *sum += std::mem::take(n.get_mut());
                }
            }
            // Where the wheels are is known from the step before.
            if step >= 4 {
                assert_eq!(
                    counts,
                    [4, 5],
                    "step {step}: crates near a wheel, and boxes of five blocks for them"
                );
            }
        }
    }

    #[test]
    fn extent_and_seat_bound_angular_sweep_about_actual_com() {
        let dt = 1. / 60.;
        let flat_rock = |_: [f64; 2]| Column {
            height: 0.,
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        };
        let mut world = Domain::new_box(flat_rock, [[-1., -1.], [4., 4.]]);
        let bodies = Bodies::join(&mut world);
        let timber = Solid::new(Shape::cuboid([1.0, 0.08, 0.08]), 600.);
        let slot = bodies.add(&mut world, timber, Pose::at(Location::new(1.0, 0.081, 1.0)));

        let inspect_extent = |world: &mut Domain, lin: Vec3, ang: Vec3| -> (Vec3, Vec3) {
            let mut yard = world.graph_mut().edit(&bodies.yard);
            let (bid, handle) = {
                let e = yard.entries.get(slot).unwrap();
                (e.bubble, e.handle)
            };
            {
                let b = &mut yard.bubbles.get_mut(&bid).unwrap().world.bodies[handle];
                b.set_linvel(engine::Vector::from_array(lin), true);
                b.set_angvel(engine::Vector::from_array(ang), true);
            }
            let bubble = &yard.bubbles[&bid];
            bubble.extent(&yard.entries, slot, dt).unwrap()
        };

        // 1. Non-rotating fast path: exact linear + 0.05 m padding on every axis.
        let (lo0, hi0) = inspect_extent(&mut world, [3., 0., 0.], [0.; 3]);
        assert!((hi0[0] - lo0[0] - (2.0 + 2. * (0.05 + 3. * dt))).abs() < 1e-9);
        assert!((hi0[1] - lo0[1] - (0.16 + 2. * (0.05 + 3. * dt))).abs() < 1e-9);
        assert!((hi0[2] - lo0[2] - (0.16 + 2. * (0.05 + 3. * dt))).abs() < 1e-9);

        // 2. Pure Y-spin at 24 rad/s: X/Z expand by >= 0.40 m, Y keeps exact 0.05 m (no vertical bloat).
        let (lo_y, hi_y) = inspect_extent(&mut world, [0.; 3], [0., 24., 0.]);
        let pad_z = (hi_y[2] - lo_y[2] - 0.16) * 0.5;
        let pad_y = (hi_y[1] - lo_y[1] - 0.16) * 0.5;
        assert!(pad_z > 0.45 && pad_z < 0.50, "unexpected Z pad {pad_z}");
        assert!(
            (pad_y - 0.05).abs() < 1e-9,
            "pure Y-spin should not pad Y: {pad_y}"
        );

        // 3. Pitch/roll spin about Z at 24 rad/s: Y expands by >= 0.40 m for vertical reach.
        let (lo_z, hi_z) = inspect_extent(&mut world, [0.; 3], [0., 0., 24.]);
        let pad_y_roll = (hi_z[1] - lo_z[1] - 0.16) * 0.5;
        assert!(
            pad_y_roll > 0.45,
            "roll spin must expand vertical reach: {pad_y_roll}"
        );

        // 4. Extreme spin is capped at 2 * radius (no giant global padding).
        let (lo_fast, hi_fast) = inspect_extent(&mut world, [0.; 3], [0., 500., 0.]);
        let pad_fast = (hi_fast[2] - lo_fast[2] - 0.16) * 0.5;
        assert!(
            pad_fast > 2.0 && pad_fast < 2.2,
            "extreme spin pad should cap near 2*R + 0.05: {pad_fast}"
        );

        // 5. Coat-shifted COM: shifting COM by -0.5 m along X increases far-tip radius to ~1.5 m.
        let base_kg = 2.0 * 0.16 * 0.16 * 600.;
        let coat_kg = base_kg;
        bodies.weigh(
            &mut world,
            slot,
            coat_kg,
            [-coat_kg, 0., 0.],
            [0.5, 1.0, 1.0, 0., 0., 0.],
        );
        let (lo_c, hi_c) = inspect_extent(&mut world, [0.; 3], [0., 24., 0.]);
        let pad_z_coat = (hi_c[2] - lo_c[2] - 0.16) * 0.5;
        assert!(
            pad_z_coat > 0.65,
            "coat-shifted COM should enlarge angular radius to ~1.5 m (pad_z={pad_z_coat})"
        );
        bodies.weigh(&mut world, slot, 0., [0.; 3], [0.; 6]);

        // 6. Seated spinning timber: stand() keeps hold.clear=true on flat ground, and returns
        //    hold.clear=false when an edited ridge sits inside the angular sweep (25 cm sideways).
        let clear_flag: Arc<Mutex<Option<bool>>> = Arc::new(Mutex::new(None));
        let armed = Arc::new(Mutex::new(false));
        let ground = world.ground();
        let yard_port = bodies.yard.clone();
        let armed_run = armed.clone();
        let flag_run = clear_flag.clone();
        world.graph_mut().add("seat-probe", Step::new(0), move |w| {
            w.rank(Domain::TOUCH - 1);
            let land = w.writes(&ground);
            let yard_w = w.writes(&yard_port);
            move |io: &Io, _: Span| {
                if std::mem::take(&mut *armed_run.lock().unwrap()) {
                    let land = io.write(&land);
                    let mut yard = io.write(&yard_w);
                    let yard = &mut *yard;
                    let entry = yard.entries.get_mut(slot).unwrap();
                    let bubble = yard.bubbles.get_mut(&entry.bubble).unwrap();
                    let body = &mut bubble.world.bodies[entry.handle];
                    body.set_position(
                        engine::Pose::from_translation(engine::Vector::new(1.0, 0.081, 1.0)),
                        true,
                    );
                    body.set_linvel(engine::Vector::ZERO, true);
                    body.set_angvel(engine::Vector::new(0., 24., 0.), true);
                    bubble
                        .world
                        .bodies
                        .propagate_modified_body_positions_to_colliders(
                            &mut bubble.world.colliders,
                        );
                    let body = &bubble.world.bodies[entry.handle];
                    let base = (0..entry.bases.len())
                        .find(|&i| entry.bases[i].feet[0].out[1] < -0.9)
                        .expect("cuboid has bottom face");
                    let feet = entry.bases[base]
                        .feet(body.rotation().to_array(), body.translation().to_array());
                    entry.foot.seat = Some(Seat::new(base, &feet));
                    let hold = stand(
                        entry,
                        &mut bubble.world,
                        slot,
                        bubble.origin,
                        &land,
                        dt,
                        2e-3,
                    );
                    *flag_run.lock().unwrap() = Some(hold.clear);
                }
                Next::Again
            }
        });
        *armed.lock().unwrap() = true;
        world.step_empty(dt, Location::new(1., 0., 1.));
        assert!(
            clear_flag.lock().unwrap().take().unwrap(),
            "spinning seated timber on flat ground should stay clear"
        );
        let cell = oxel_ground::CELL;
        let ridge_at = Location::at_cell(13, 4).translated([0.5 * cell, 0., 0.5 * cell]);
        let disk_r = 0.05;
        let factor = cell * cell / (std::f64::consts::PI * disk_r * disk_r);
        world.release_column(ridge_at, disk_r, 0.6 * factor, Material::Sand);
        *armed.lock().unwrap() = true;
        world.step_empty(dt, Location::new(1., 0., 1.));
        assert!(
            !clear_flag.lock().unwrap().take().unwrap(),
            "spinning seated timber with ridge in angular sweep must clear=false"
        );
    }
}
