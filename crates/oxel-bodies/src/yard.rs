//! All bodies of a world and their turn in its ticks.
use crate::{
    Link, Pose,
    bubble::{Bubble, Grips, Outside},
    dig::{Dig, Pit},
    floor::Plate,
    grip::{Grip, Hands},
    guest::Guest,
    joint::Joint,
    press::{self, Footing},
    rod::{Crease, Frail, Rod, Root},
    seat::{self, Base},
    snap::Born,
    solid::{self, Drag, Solid},
    water::{Cuts, Swim},
};
use oxel_ground::{Afloat, Land, Location};
use oxel_systems::math::*;
use oxel_systems::{
    Body, Field, Io, Keep, Look, Next, Port, Ports, Push, Six, Slot, Span, Store, Tape, Vec3,
    Wires,
    pieces::{Seen, Solids},
    skin::Form,
};
use rapier3d_f64::prelude as engine;
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

/// One body, wherever the engine keeps it.
pub(crate) struct Entry {
    pub solid: Solid,
    /// Origin of the solver frame in solid axes. Its colliders, joints, feet and
    /// slices stay fixed in this frame as a coat moves the centre of mass.
    pub frame: Vec3,
    pub weight: engine::MassProperties,
    pub round: f64,
    pub drag: Drag,
    /// The sides on which it can stand.
    pub bases: Vec<Base>,
    pub bubble: u32,
    pub handle: engine::RigidBodyHandle,
    pub foot: Footing,
    /// What others gave it for this tick, in N s and N m s.
    pub given: Six,
    /// The speed that it has whatever pushes it.
    pub led: Option<Six>,
    /// Whether it stands there for good, like the wall of a quay, until somebody leads it or
    /// lets it go. One that is led and only stops is no such thing.
    pub fixed: bool,
    /// Gravity where it is, m/s².
    pub fall: Vec3,
    /// Seconds of its last tick, 0 if it slept.
    pub over: f64,
    pub cuts: OnceLock<Arc<Cuts>>,
    pub swim: Swim,
    /// Of one that nothing moves: the cells that it fills up to an elevation in m, found
    /// when it first stands in water.
    pub tops: OnceLock<Vec<(crate::seat::Cell, f64)>>,
    /// Water that goes along with it, see [`Raft::drags`](crate::water::Raft).
    pub drags: Six,
    /// What the ground and other bodies bore in its last step, N and N m.
    pub stands: Six,
    /// On its way into soft ground, and where it came to rest there.
    pub dig: Option<Dig>,
    pub pit: Option<Pit>,
    /// What it stands on with a flat side.
    pub plate: Option<Plate>,
    /// Whether the ground meets its skin instead.
    pub ploughs: bool,
    /// Bends and breaks.
    pub frail: Option<Box<Frail>>,
    /// Whether it was laid down where it is, and the ground has not been asked about it.
    pub lain: bool,
    /// World time when this body went to sleep, so surface wetness dries while asleep.
    pub slept: Option<oxel_systems::Time>,
    /// Extra coat mass, first moment and second moments in the solid's axes.
    pub coat: (f64, Vec3, [f64; 6]),
    /// Mass, centre of mass and inertia trace when the body last woke or rested.
    pub woke_load: (f64, Vec3, f64),
}
impl Entry {
    pub fn new(solid: Solid) -> Self {
        let weight = solid.weight();
        let com = weight.local_com.to_array();
        let woke_load = load_of(&weight);
        Self {
            frame: com,
            weight,
            round: solid.round(),
            drag: solid.drag(),
            bases: seat::bases(&solid, com),
            solid,
            bubble: 0,
            handle: engine::RigidBodyHandle::invalid(),
            foot: Footing::default(),
            given: [0.; 6],
            led: None,
            fixed: false,
            fall: [0.; 3],
            cuts: OnceLock::new(),
            swim: Swim::default(),
            tops: OnceLock::new(),
            drags: [0.; 6],
            stands: [0.; 6],
            dig: None,
            pit: None,
            plate: None,
            over: 0.,
            ploughs: false,
            frail: None,
            lain: false,
            slept: None,
            coat: (0., [0.; 3], [0.; 6]),
            woke_load,
        }
    }
    /// Current mass, centre of mass and inertia trace for coat wake checks.
    pub fn load(&self) -> (f64, Vec3, f64) {
        load_of(&self.weight)
    }
    /// The present centre of mass in solid axes, including the coat.
    pub fn com(&self) -> Vec3 {
        self.weight.local_com.to_array()
    }
    pub fn solver_weight(&self) -> engine::MassProperties {
        let mut weight = self.weight;
        weight.local_com -= engine::Vector::from_array(self.frame);
        weight
    }
    /// How it stands in the ground, if it does.
    pub fn root(&self) -> Option<&Root> {
        self.frail.as_ref()?.root.as_ref()
    }
    /// Another form, in which nothing that it knew of the ground counts.
    pub fn reform(&mut self, solid: Solid) {
        let was = std::mem::replace(self, Self::new(solid));
        self.solid.wet = was.solid.wet;
        self.bubble = was.bubble;
        self.handle = was.handle;
        (self.led, self.fixed) = (was.led, was.fixed);
        self.fall = was.fall;
        self.over = was.over;
        self.frail = was.frail;
        self.swim = was.swim.anew();
    }
    /// The same body, of which other parts touch something now.
    pub fn bare(&mut self, world: &mut engine::PhysicsWorld, solid: Solid) {
        let parts = [self.pit.take().map(|p| p.collider)];
        let parts = parts
            .into_iter()
            .chain([self.plate.take().map(|p| p.collider)]);
        parts.flatten().for_each(|part| {
            world.remove_collider(part);
        });
        self.bases = seat::bases(&solid, self.frame);
        (self.round, self.drag) = (solid.round(), solid.drag());
        (self.foot.seat, self.dig, self.cuts) = (None, None, OnceLock::new());
        self.solid = solid.wet(self.solid.wet);
    }
}
pub(crate) struct Tie {
    pub joint: Joint,
    pub ends: [Slot; 2],
    pub handle: engine::ImpulseJointHandle,
    /// Where a rod gave way and both parts hang together yet.
    pub crease: Option<Crease>,
    /// N that a rod feels there, and the most of it in this tick, once somebody has worked it
    /// out, see [`snap::share`](crate::snap::share).
    pub pull: Option<[f64; 2]>,
}
/// Short steps in each of the engine for bodies with joints. With 1 a load of 100 kg
/// on a strut never came to rest over a foot of 40 kg, with 4 one of 400 kg did not
/// if it was welded to it, and with 8 it does. Rods on ball ties or ground springs need
/// fewer extra rounds.
pub(crate) const FIRM: usize = 8;
pub(crate) const ROD_FIRM: usize = 2;
/// So close two bodies come that others move until these know of both, m.
const GAP: f64 = 1.;

#[derive(Default)]
pub(crate) struct Yard {
    pub entries: Entries,
    pub impacts: Option<crate::impact::Impacts>,
    pub friction: oxel_systems::params::Tuned<crate::friction::Friction>,
    pub motion: oxel_systems::params::Tuned<crate::tuning::Motion>,
    pub ties: Store<Tie>,
    /// Bodies that others move and these run into.
    pub guests: Seen<Guest>,
    grips: Grips,
    pub(crate) bubbles: BTreeMap<u32, Bubble>,
    named: u32,
    /// Seconds since somebody looked whether a bubble has come apart.
    since: f64,
    /// Whether the water has to hear anew what is displaced.
    stirred: bool,
    /// Tiles in which something displaces water that does not move by itself. It never sleeps
    /// and never wakes, so no bubble names them.
    walled: Vec<crate::seat::Cell>,
    /// How often a rod has moved.
    pub stirs: u64,
    /// Shared obstacle batch for the current tick's wheel contacts.
    pub(crate) pending_blocks: Option<Arc<crate::obstacles::Blocks>>,
}
/// Bodies under the slots that they have in [`Ports::bodies`], where others
/// have theirs too.
#[derive(Default)]
pub(crate) struct Entries(Vec<Option<(Slot, Entry)>>, usize);
impl Entries {
    /// The engine knows a body by index until the end of the tick.
    pub fn solid(&self, index: u32) -> Option<&Solid> {
        Some(&self.0.get(index as usize)?.as_ref()?.1.solid)
    }
    pub fn get_by_index(&self, index: u32) -> Option<&Entry> {
        Some(&self.0.get(index as usize)?.as_ref()?.1)
    }
    pub fn get(&self, slot: Slot) -> Option<&Entry> {
        self.0
            .get(slot.index() as usize)?
            .as_ref()
            .filter(|e| e.0 == slot)
            .map(|e| &e.1)
    }
    pub fn get_mut(&mut self, slot: Slot) -> Option<&mut Entry> {
        self.0
            .get_mut(slot.index() as usize)?
            .as_mut()
            .filter(|e| e.0 == slot)
            .map(|e| &mut e.1)
    }
    fn put(&mut self, slot: Slot, entry: Entry) {
        let index = slot.index() as usize;
        if self.0.len() <= index {
            self.0.resize_with(index + 1, || None);
        }
        self.1 += usize::from(entry.frail.is_some());
        self.0[index] = Some((slot, entry));
    }
    fn remove(&mut self, slot: Slot) -> Option<Entry> {
        self.get(slot)?;
        let entry = self.0[slot.index() as usize].take().map(|e| e.1);
        self.1 -= usize::from(entry.as_ref().is_some_and(|e| e.frail.is_some()));
        entry
    }
    fn iter(&self) -> impl Iterator<Item = &(Slot, Entry)> {
        self.0.iter().flatten()
    }
    /// Whether any of them can break.
    pub fn have_rods(&self) -> bool {
        self.1 > 0
    }
    /// One more than the index of the last body.
    pub fn rows(&self) -> usize {
        self.0.len()
    }
}
impl Keep for Yard {
    fn keep(&mut self, tape: &mut Tape) {
        tape.refuse("the bodies of a Domain cannot be saved yet");
    }
}

impl Yard {
    pub fn add(
        &mut self,
        slot: Slot,
        (solid, frail): (Solid, Option<Frail>),
        pose: Pose,
        velocity: Vec3,
        spin: Vec3,
        pull: f64,
    ) -> Body {
        self.put(slot, (solid, frail), pose, [velocity, spin], pull, None)
    }
    /// One that sleeps, and that nothing ever moves if it is `fixed`.
    pub fn lay(&mut self, slot: Slot, solid: Solid, pose: Pose, fixed: bool) -> Body {
        self.put(slot, (solid, None), pose, [[0.; 3]; 2], 0., Some(fixed))
    }
    /// A rod that has lain or hung there for long.
    pub fn hang(&mut self, slot: Slot, solid: Solid, frail: Frail, pose: Pose) -> Body {
        let still = [[0.; 3]; 2];
        self.put(slot, (solid, Some(frail)), pose, still, 0., Some(false))
    }
    /// `laid` is what `lay` got: whether nothing ever moves it.
    fn put(
        &mut self,
        slot: Slot,
        (solid, frail): (Solid, Option<Frail>),
        pose: Pose,
        [velocity, spin]: [Vec3; 2],
        pull: f64,
        laid: Option<bool>,
    ) -> Body {
        let (asleep, fixed) = (laid.is_some(), laid == Some(true));
        let sound = pose
            .at
            .local
            .iter()
            .chain(&pose.turn)
            .chain(&velocity)
            .chain(&spin)
            .all(|v| v.is_finite());
        assert!(
            sound,
            "a body at {pose:?} with {velocity:?} m/s and {spin:?} rad/s"
        );
        self.stirs += u64::from(frail.is_some());
        let mut entry = Entry::new(solid);
        entry.foot.sunk = self.motion.init_sink;
        entry.foot.grip = self.motion.init_grip;
        entry.frail = frail.map(Box::new);
        (entry.led, entry.fixed) = (fixed.then_some([0.; 6]), fixed);
        entry.lain = asleep && !fixed && entry.frail.is_none();
        let com = entry.com();
        self.entries.put(slot, entry);
        let at = pose.at.translated(solid::centre([0.; 3], pose.turn, com));
        let state = Body {
            at,
            turn: pose.turn,
            twist: [
                velocity[0],
                velocity[1],
                velocity[2],
                spin[0],
                spin[1],
                spin[2],
            ],
            ..Body::default()
        };
        let bubble = self.bubble([at]);
        let home = self
            .bubbles
            .get_mut(&bubble)
            .expect("the bubble was just found or made");
        let entry = self.entries.get_mut(slot).expect("it was just put there");
        entry.bubble = bubble;
        // What the soil holds with ease stands there since long ago. A hundred poles that
        // first have to come to rest would stop the game for half a second.
        let holds = entry.root().is_some_and(|root| {
            let low = entry.frail.as_ref().map_or(0., |f| f.rod.span[0]);
            let [x, _, z] = rotate(pose.turn, sub(com, [0., low, 0.]));
            entry.weight.mass() * pull * x.hypot(z) < 0.5 * root.most
        });
        home.take_in(slot, entry, &state, asleep || holds);
        home.show(entry, 0.)
    }
    pub(crate) fn restore_group(&mut self, mut home: Bubble, rows: Vec<(Slot, Entry, Body, bool)>) {
        self.named += 1;
        for (slot, mut entry, _body, asleep) in rows {
            entry.bubble = self.named;
            home.register(slot, &entry, asleep);
            self.stirs += u64::from(entry.frail.is_some());
            self.entries.put(slot, entry);
        }
        self.bubbles.insert(self.named, home);
    }

    pub(crate) fn resume(&mut self, slot: Slot, mut entry: Entry, body: &Body, asleep: bool) {
        self.stirs += u64::from(entry.frail.is_some());
        entry.bubble = self.bubble([body.at]);
        self.bubbles
            .get_mut(&entry.bubble)
            .expect("new home")
            .take_in(slot, &mut entry, body, asleep);
        // The ground does not keep which of them are walls.
        self.stirred |= !entry.swim.holds.is_empty();
        self.entries.put(slot, entry);
    }

    /// The bubble that one of these places is close to, or else a new one.
    fn bubble<const N: usize>(&mut self, places: [Location; N]) -> u32 {
        let radius = self.motion.bubble_near;
        let near = self
            .bubbles
            .iter()
            .find(|(_, b)| places.iter().any(|at| b.is_near(*at, radius)))
            .map(|(k, _)| *k);
        near.unwrap_or_else(|| {
            self.named += 1;
            self.bubbles.insert(self.named, Bubble::new(places[0]));
            self.named
        })
    }
    /// These run into every body that somebody else moves. One whose form has changed gets
    /// new stand-ins.
    fn host(&mut self, solids: &Solids) {
        let mut old = Vec::new();
        let gone = self.guests.look(solids, |slot, pieces, was| {
            let new = Guest::new(pieces).filter(|_| self.entries.get(slot).is_none());
            old.extend(was.iter().flat_map(Guest::stands));
            Some(match &was {
                Some(was) => new?.after(was),
                None => new?,
            })
        });
        old.extend(gone.iter().flat_map(|g| g.1.stands()));
        for (bubble, body) in old {
            self.bubbles
                .get_mut(&bubble)
                .expect("guests forget a bubble that goes")
                .world
                .remove_body(body);
        }
    }
    /// What a body displaces, m in each cell, and how much water was taken out of the world to
    /// make room for it, m³.
    pub fn displaced(&self, slot: Slot) -> Option<(&[(crate::seat::Cell, f64)], f64)> {
        let swim = &self.entries.get(slot)?.swim;
        Some((&swim.holds, swim.took))
    }
    pub fn remove(&mut self, slot: Slot) -> bool {
        if self.entries.get(slot).is_none() {
            return false;
        }
        let gone: Vec<_> = self
            .ties
            .iter()
            .filter(|t| t.1.ends.contains(&slot))
            .map(|t| t.0)
            .collect();
        let ends: Vec<Slot> = gone
            .into_iter()
            .filter_map(|tie| self.ties.remove(tie))
            .flat_map(|tie| tie.ends)
            .collect();
        ends.into_iter().for_each(|end| self.firm(end));
        let entry = self
            .entries
            .remove(slot)
            .expect("it was there a moment ago");
        let home = self
            .bubbles
            .get_mut(&entry.bubble)
            .expect("every body is in a bubble");
        home.let_go(slot, &entry);
        self.stirs += u64::from(entry.frail.is_some());
        self.stirred |= !entry.swim.holds.is_empty();
        if home.members.is_empty() {
            self.bubbles.remove(&entry.bubble);
            self.guests
                .iter_mut()
                .for_each(|g| g.1.forget(entry.bubble));
        }
        true
    }
    /// Leave the ground to the skin of a body, which this returns.
    pub fn plough(&mut self, slot: Slot, pitch: f64) -> Option<Form> {
        let entry = self.entries.get_mut(slot)?;
        let world = &mut self
            .bubbles
            .get_mut(&entry.bubble)
            .expect("every body is in a bubble")
            .world;
        for part in [
            entry.pit.take().map(|p| p.collider),
            entry.plate.take().map(|p| p.collider),
        ]
        .into_iter()
        .flatten()
        {
            world.remove_collider(part);
        }
        (entry.ploughs, entry.dig, entry.foot) = (true, None, Footing::default());
        world.wake_up(entry.handle, true);
        Some(entry.solid.skin(pitch))
    }
    /// With `wakes` both of them move until the joint has come to rest.
    pub fn link(&mut self, a: Slot, b: Slot, mut joint: Joint, wakes: bool) -> Link {
        let home = |slot| {
            self.entries
                .get(slot)
                .expect("a joint needs two bodies that are there")
                .bubble
        };
        let (first, second) = (home(a), home(b));
        self.merge(first, second);
        let rod_tie = [a, b]
            .into_iter()
            .any(|s| self.entries.get(s).is_some_and(|e| e.frail.is_some()));
        if rod_tie
            && joint.engine.locked_axes == engine::JointAxesMask::LOCKED_SPHERICAL_AXES
            && joint.strength[0].is_finite()
        {
            let [ma, mb] = [a, b].map(|s| {
                let e = self.entries.get(s).expect("both ends of a tie are there");
                if e.led.is_some() {
                    f64::INFINITY
                } else {
                    e.weight.mass()
                }
            });
            let mass = if ma.is_finite() && mb.is_finite() {
                ma * mb / (ma + mb)
            } else {
                ma.min(mb)
            };
            let most = joint.strength[0];
            let stiff = most / self.motion.touch;
            // Only soft ties (like wooden withies) use a force-limited spring motor; stiff bolted
            // joints (like steel sign clamps) stay locked so they do not overshoot and catapult.
            if stiff <= 250_000. * mass.max(1e-3) {
                let damper = 2. * (stiff * mass.max(1e-3)).sqrt();
                joint.engine.locked_axes = engine::JointAxesMask::empty();
                for axis in [
                    engine::JointAxis::LinX,
                    engine::JointAxis::LinY,
                    engine::JointAxis::LinZ,
                ] {
                    joint
                        .engine
                        .set_motor_model(axis, engine::MotorModel::ForceBased);
                    joint.engine.set_motor_position(axis, 0., stiff, damper);
                    joint.engine.set_motor_max_force(axis, most);
                }
            }
        }
        let [(ha, ca), (hb, cb)] = [a, b].map(|s| {
            self.entries
                .get(s)
                .map(|e| (e.handle, e.frame))
                .expect("both ends of a tie are there")
        });
        // The smaller bubble has gone into the other one, and that may have been the first.
        let home = self
            .entries
            .get(a)
            .expect("both ends of a tie are there")
            .bubble;
        let world = &mut self
            .bubbles
            .get_mut(&home)
            .expect("every body is in a bubble")
            .world;
        let about = joint.about(ca, cb);
        let handle = world.impulse_joints.insert(ha, hb, about, wakes);
        for body in [ha, hb].into_iter().filter(|_| wakes) {
            world.wake_up(body, true);
        }
        let tie = self.ties.add(Tie {
            joint,
            ends: [a, b],
            handle,
            crease: None,
            pull: None,
        });
        [a, b].into_iter().for_each(|end| self.firm(end));
        Link(tie)
    }
    /// What hangs together gets shorter steps, and so does what touches it.
    fn firm(&mut self, slot: Slot) {
        let mut extra = 0;
        for (_, tie) in self.ties.iter().filter(|t| t.1.ends.contains(&slot)) {
            let ball = tie.joint.engine.locked_axes == engine::JointAxesMask::LOCKED_SPHERICAL_AXES
                || (tie.joint.engine.locked_axes.is_empty() && tie.joint.strength[0].is_finite());
            let need = if !ball
                || tie
                    .ends
                    .iter()
                    .any(|e| self.entries.get(*e).is_some_and(|e| e.frail.is_none()))
            {
                FIRM - 1
            } else {
                ROD_FIRM - 1
            };
            extra = extra.max(need);
        }
        let entry = self
            .entries
            .get_mut(slot)
            .expect("a body goes after its ties");
        if entry.root().is_some() {
            extra = extra.max(ROD_FIRM - 1);
        }
        let body = &mut self
            .bubbles
            .get_mut(&entry.bubble)
            .expect("every body is in a bubble")
            .world
            .bodies[entry.handle];
        body.set_additional_solver_iterations(extra);
    }
    pub fn unlink(&mut self, link: Link) -> bool {
        let Some(tie) = self.ties.remove(link.0) else {
            return false;
        };
        let home = self
            .entries
            .get(tie.ends[0])
            .expect("both ends of a tie are there")
            .bubble;
        let world = &mut self
            .bubbles
            .get_mut(&home)
            .expect("every body is in a bubble")
            .world;
        world.remove_impulse_joint(tie.handle);
        for end in tie.ends {
            world.wake_up(
                self.entries
                    .get(end)
                    .expect("both ends of a tie are there")
                    .handle,
                true,
            );
        }
        tie.ends.into_iter().for_each(|end| self.firm(end));
        true
    }
    /// Update mass, centre of mass and inertia for a coat on this body, in its solid's axes.
    /// Returns updated `Pieces` and `Body` when the coat changed.
    pub fn weigh(
        &mut self,
        slot: Slot,
        kg: f64,
        first: Vec3,
        second: [f64; 6],
    ) -> Option<(oxel_systems::pieces::Pieces, Body)> {
        let (kg, first, second) = if kg > 0. {
            (kg, first, second)
        } else {
            (0., [0.; 3], [0.; 6])
        };
        let entry = self.entries.get_mut(slot)?;
        let delta_kg = (kg - entry.coat.0).abs();
        let delta_first = norm(sub(first, entry.coat.1));
        let delta_second = (0..6)
            .map(|i| (second[i] - entry.coat.2[i]).abs())
            .fold(0., f64::max);
        if delta_kg < 1e-6 && delta_first < 1e-6 && delta_second < 1e-6 {
            return None;
        }
        let bare = entry.solid.bare_weight();
        let combined = match crate::inertia::Weight::from_load(kg, first, second) {
            Some(coat) => crate::inertia::Weight::sum(&[bare, coat]).engine(),
            None => bare.engine(),
        };
        let new_com = combined.local_com.to_array();
        let shift = sub(new_com, entry.com());
        entry.coat = (kg, first, second);
        entry.weight = combined;
        let new_load = entry.load();
        let (woke_mass, woke_com, woke_inertia) = entry.woke_load;
        let wake = (new_load.0 - woke_mass).abs() > 1e-3 * new_load.0.max(1e-6)
            || norm(sub(new_load.1, woke_com)) > 1e-3
            || (new_load.2 - woke_inertia).abs() > 1e-3 * new_load.2.max(1e-6);
        if wake {
            entry.woke_load = new_load;
        }
        let bubble_id = entry.bubble;
        let handle = entry.handle;
        let pieces = entry.solid.pieces_about(new_com);
        let home = self
            .bubbles
            .get_mut(&bubble_id)
            .expect("every body is in a bubble");
        // Changing a collider's parent pose wakes its contact partners, even
        // for a film drying on a stationary box. Only the load moved.
        let weight = entry.solver_weight();
        let shifted = norm(shift) > 0.;
        let body = &mut home.world.bodies[handle];
        if shifted {
            let turn = body.rotation().to_array();
            let by = rotate(turn, shift);
            // Keep material point velocities unchanged when shifting the COM of a spinning body.
            let spin = body.angvel().to_array();
            let vel = add(body.linvel().to_array(), cross(spin, by));
            body.set_linvel(engine::Vector::from_array(vel), wake);
        }
        body.set_additional_mass_properties(weight, wake);
        home.world.bodies[handle].recompute_mass_properties_from_colliders(&home.world.colliders);
        if shifted {
            // Rapier 0.36 recycles CoM-relative contact anchors for unhooked pairs when
            // only local mass properties change. Opting shifted colliders into the hook
            // forces fresh anchors without waking untouched sleepers.
            let colliders: Vec<_> = home.world.bodies[handle].colliders().to_vec();
            for ch in colliders {
                let collider = &mut home.world.colliders[ch];
                let hooks = collider.active_hooks();
                if !hooks.contains(engine::ActiveHooks::MODIFY_SOLVER_CONTACTS) {
                    collider.set_active_hooks(hooks | engine::ActiveHooks::MODIFY_SOLVER_CONTACTS);
                }
            }
        }
        if wake {
            home.world.wake_up(handle, true);
        }
        let entry = self.entries.get(slot).expect("just updated");
        let shown = home.show(entry, 0.);
        Some((pieces, shown))
    }
    /// Lead a body, or let it go.
    pub fn lead(&mut self, slot: Slot, twist: Option<Six>) -> bool {
        let Some(entry) = self.entries.get_mut(slot) else {
            return false;
        };
        (entry.led, entry.fixed) = (twist, false);
        entry.tops = OnceLock::new();
        self.stirred |= !entry.swim.holds.is_empty();
        let world = &mut self
            .bubbles
            .get_mut(&entry.bubble)
            .expect("every body is in a bubble")
            .world;
        let body = &mut world.bodies[entry.handle];
        let kind = if twist.is_some() {
            engine::RigidBodyType::KinematicVelocityBased
        } else {
            engine::RigidBodyType::Dynamic
        };
        body.set_body_type(kind, true);
        if let Some([x, y, z, a, b, c]) = twist {
            body.set_linvel(engine::Vector::new(x, y, z), true);
            body.set_angvel(engine::Vector::new(a, b, c), true);
        }
        true
    }
    /// Let somebody that others move hold a body, or let go of it.
    pub fn grip(&mut self, who: Slot, grip: Option<Grip>) -> bool {
        let there = grip.is_none_or(|g| self.entries.get(g.body).is_some());
        let grip = grip.filter(|_| there);
        let same = |held: &Hands| grip.is_some_and(|g| g.body == held.grip.body);
        match (self.grips.get_mut(&who), grip) {
            (Some(held), Some(grip)) if same(held) => held.grip = grip,
            (held, grip) => {
                if let Some(held) = held
                    && let Some(home) = held.home().and_then(|h| self.bubbles.get_mut(&h))
                {
                    held.open(&mut home.world);
                }
                match grip {
                    Some(grip) => _ = self.grips.insert(who, Hands::new(grip)),
                    None => _ = self.grips.remove(&who),
                }
            }
        }
        there
    }
    pub(crate) fn held(&self, slot: Slot) -> bool {
        self.grips.values().any(|h| h.grip.body == slot)
    }
    pub fn gripped(&self, who: Slot) -> Option<Grip> {
        self.grips.get(&who).map(|held| held.grip)
    }
    pub fn holds(&self, link: Link) -> bool {
        self.ties.get(link.0).is_some()
    }
    pub fn solid(&self, slot: Slot) -> Option<(&Solid, Vec3)> {
        self.entries.get(slot).map(|e| (&e.solid, e.com()))
    }
    pub fn rods(&self) -> impl Iterator<Item = (Slot, Arc<Rod>)> {
        let all = self.entries.iter();
        all.filter_map(|(slot, e)| Some((*slot, e.frail.as_ref()?.rod.clone())))
    }
    pub fn stands(&self, slot: Slot) -> bool {
        self.entries.get(slot).is_some_and(|e| e.root().is_some())
    }
    pub fn slots(&self) -> impl Iterator<Item = Slot> {
        self.entries.iter().map(|e| e.0)
    }
    /// Whether it sleeps, or stands there for good. The engine may keep such a one awake
    /// among others that move, but nothing moves it.
    pub fn rests(&self, slot: Slot) -> bool {
        self.entries.get(slot).is_some_and(|e| {
            e.fixed || self.bubbles[&e.bubble].world.bodies[e.handle].is_sleeping()
        })
    }
    pub fn awake(&self) -> usize {
        self.entries
            .iter()
            .filter(|(slot, _)| !self.rests(*slot))
            .count()
    }
    pub fn moved(&self) -> impl Iterator<Item = Slot> {
        self.bubbles.values().flat_map(|b| b.moved())
    }
    /// Make two bubbles one. The one with fewer bodies moves.
    fn merge(&mut self, a: u32, b: u32) {
        if a == b {
            return;
        }
        let count = |k: u32| self.bubbles[&k].members.len();
        let (into, from) = if count(a) >= count(b) { (a, b) } else { (b, a) };
        let members = self.bubbles[&from].members.clone();
        self.carry(&members, from, into);
    }
    /// Move bodies with all that ties them from one bubble into another.
    fn carry(&mut self, members: &[Slot], from: u32, into: u32) {
        let mut old = self.bubbles.remove(&from).expect("both bubbles are there");
        let home = self.bubbles.get_mut(&into).expect("both bubbles are there");
        let by = old.origin.relative_to(home.origin);
        for &slot in members {
            let entry = self
                .entries
                .get_mut(slot)
                .expect("every member has an entry");
            let (state, asleep) = (
                old.show(entry, 0.),
                old.world.bodies[entry.handle].is_sleeping(),
            );
            let pit = entry.pit.as_mut().map(|pit| pit.shift(&old.world, by));
            old.let_go(slot, entry);
            if let (Some(pit), Some(shape)) = (&mut entry.pit, pit) {
                pit.collider = home.world.insert_collider(shape, None);
            }
            // It begins anew if it is still fast.
            entry.dig = None;
            entry.plate = None;
            entry.bubble = into;
            if let Some(level) = &mut entry.swim.level {
                *level += by[1];
                entry.swim.middle += by[1];
            }
            if let Some(seat) = &mut entry.foot.seat {
                seat.shift(by);
            }
            home.take_in(slot, entry, &state, asleep);
        }
        if old.members.is_empty() {
            home.expect_all(&old);
        }
        let ties: Vec<_> = self
            .ties
            .iter()
            .filter(|t| members.contains(&t.1.ends[0]))
            .map(|t| t.0)
            .collect();
        for tie in ties {
            let tie = self.ties.get_mut(tie).expect("nothing unties them here");
            let [(ha, ca), (hb, cb)] = tie.ends.map(|s| {
                self.entries
                    .get(s)
                    .map(|e| (e.handle, e.frame))
                    .expect("both ends of a tie are there")
            });
            // Those that slept in the other bubble sleep on here.
            let joint = tie.joint.about(ca, cb);
            tie.handle = home.world.impulse_joints.insert(ha, hb, joint, false);
        }
        if old.members.is_empty() {
            self.guests.iter_mut().for_each(|g| g.1.forget(from));
        } else {
            self.bubbles.insert(from, old);
        }
        let ends: Vec<Slot> = self
            .ties
            .iter()
            .flat_map(|t| t.1.ends)
            .filter(|end| members.contains(end))
            .collect();
        ends.into_iter().for_each(|end| self.firm(end));
    }
    /// Bubbles that come close become one, and one that has come apart becomes two.
    fn meet(&mut self, look: &Look<Body>, dt: f64) {
        self.since += dt;
        if self.since > 2. {
            self.since = 0.;
            let names: Vec<u32> = self.bubbles.keys().copied().collect();
            names.into_iter().for_each(|name| self.part(name));
        }
        self.gather(look, dt);
        // Two of those that others move are never both in two bubbles, or they would
        // hit each other twice. One that has grown may be close to one that it was not
        // close to before.
        while let Some((a, b)) = self.close() {
            self.merge(a, b);
        }
    }
    fn close(&self) -> Option<(u32, u32)> {
        let radius = self.motion.bubble_near;
        let mut rest = self.bubbles.iter();
        while let Some((a, one)) = rest.next() {
            if let Some((b, _)) = rest.clone().find(|b| one.touches(b.1, radius)) {
                return Some((*a, *b));
            }
        }
        None
    }
    /// Those that others move need a bubble wherever they come close to each other,
    /// also where there is nothing else. While they do not, they cost this look.
    fn gather(&mut self, look: &Look<Body>, dt: f64) {
        self.bubbles.values_mut().for_each(Bubble::clear);
        let all: Vec<(Location, f64, f64)> = (self.guests.iter())
            .filter_map(|(slot, guest)| {
                let body = look.last(slot)?[0];
                let [x, y, z, a, b, c] = body.twist;
                Some((
                    body.at,
                    guest.size,
                    guest.size + dt * (norm([x, y, z]) + guest.size * norm([a, b, c])),
                ))
            })
            .collect();
        crate::collision::nearby(&all, GAP, |i, j| {
            let (a, size, _) = all[i];
            let (b, other, _) = all[j];
            let name = self.bubble([a, b]);
            let home = self
                .bubbles
                .get_mut(&name)
                .expect("the bubble was just found or made");
            home.expect(a, size);
            home.expect(b, other);
        });
        let idle: Vec<u32> = self
            .bubbles
            .iter()
            .filter(|b| b.1.is_idle())
            .map(|b| *b.0)
            .collect();
        for name in idle {
            self.bubbles.remove(&name);
            self.guests.iter_mut().for_each(|g| g.1.forget(name));
        }
    }
    /// Move those out of a bubble that have come far from the others.
    fn part(&mut self, name: u32) {
        let Some(bubble) = self.bubbles.get_mut(&name) else {
            return;
        };
        bubble.measure(&self.entries);
        let apart = bubble.apart(&self.entries, self.motion.bubble_near);
        let tied = |t: &(Slot, &Tie)| apart.contains(&t.1.ends[0]) != apart.contains(&t.1.ends[1]);
        if apart.is_empty() || self.ties.iter().any(|t| tied(&t)) {
            return;
        }
        let at = bubble.place_of(
            self.entries
                .get(apart[0])
                .expect("every member has an entry"),
        );
        self.named += 1;
        self.bubbles.insert(self.named, Bubble::new(at));
        self.carry(&apart, name, self.named);
        self.bubbles
            .get_mut(&name)
            .expect("the others are still in it")
            .measure(&self.entries);
    }
}

/// The turn of all bodies.
pub(crate) fn system(
    w: &mut Wires,
    yard: &Port<Yard>,
    ports: &Ports,
    ground: &Port<Land>,
) -> impl FnMut(&Io, Span) -> Next + Send + use<> {
    let (yard, look, pushes) = (
        w.writes(yard),
        w.writes(&ports.bodies),
        w.takes(&ports.pushes),
    );
    let gives = w.gives(&ports.pushes);
    let (gravity, air, land) = (
        w.reads(&ports.gravity),
        w.reads(&ports.air),
        w.writes(ground),
    );
    let solids = w.writes(&ports.pieces);
    let mut known: Option<Field<Vec3>> = None;
    let mut friction_stamp = 0;
    let mut holds = Vec::new();
    move |io, over| {
        let (mut yard, mut look, mut pushes) = (io.write(&yard), io.write(&look), io.take(&pushes));
        let (yard, gravity, air): (&mut Yard, _, _) = (&mut yard, io.read(&gravity), io.read(&air));
        let mut land = io.write(&land);
        let mut solids = io.write(&solids);
        yard.host(&solids);
        let (entries, guests) = (&yard.entries, &yard.guests);
        (yard.grips).retain(|who, held| {
            guests.get(*who).is_some() && entries.get(held.grip.body).is_some()
        });
        yard.meet(&look, over.dt());
        // A lighter grip can set a sleeping stack sliding.
        if yard.friction.news(&mut friction_stamp) || known.as_ref() != Some(&*gravity) {
            if known.is_some() {
                yard.bubbles.values_mut().for_each(Bubble::wake);
            }
            known = Some(gravity.clone());
        }
        holds.clear();
        holds.resize(yard.entries.rows(), press::Hold::default());
        let mut held = Vec::new();
        if pushes.waits() {
            yard.bubbles
                .values_mut()
                .for_each(|b| b.receive(&mut yard.entries, &mut pushes, over));
        }
        for (slot, guest) in yard.guests.iter_mut() {
            let state = look.last(slot).map(|b| &b[0]);
            guest.begin(pushes.due(slot, 0, over.to).six, state, over.dt());
        }
        drop(pushes);
        let waves = land.waves();
        if let Some(hits) = &mut yard.impacts {
            hits.all.clear();
        }
        let mut blocks = crate::obstacles::Blocks::new(over.dt());
        let mut outside = Outside {
            blocks: &mut blocks,
            impacts: yard.impacts.as_mut(),
            land: &mut land,
            waves: &waves,
            look: &mut look,
            friction: &yard.friction,
            motion: &yard.motion,
            gravity: &gravity,
            air: &air,
            over,
        };
        for (name, bubble) in &mut yard.bubbles {
            bubble.step(
                *name,
                &mut yard.entries,
                (&mut yard.guests, &mut yard.ties, &mut yard.grips),
                &mut outside,
                &mut holds,
            );
            bubble.holds(&mut held);
            yard.stirred |= bubble.stirred;
            yard.stirs += u64::from(bubble.waves);
        }
        let finished = blocks.finish();
        land.set_obstacles(finished.as_ref().map(|b| {
            Box::new(crate::obstacles::Shared(b.clone())) as Box<dyn oxel_vehicle::rigid::Obstacles>
        }));
        yard.pending_blocks = finished;
        if let Some(hits) = &mut yard.impacts {
            hits.all.sort_unstable_by(crate::Impact::strongest_first);
        }
        // Even a push of zero would round the way of who gets it.
        for (slot, guest) in yard
            .guests
            .iter()
            .filter(|(_, guest)| guest.gets() != [[0.; 6]; 2])
        {
            let Some(axes) = look.last(slot).map(|b| b[0].at.chart) else {
                continue;
            };
            let [mean, all] = guest.gets().map(|six| Push { axes, six });
            io.give(&gives).blow(slot, 0, mean, all, over);
        }
        if std::mem::take(&mut yard.stirred) {
            let mut all: BTreeMap<_, [f64; 2]> = BTreeMap::new();
            for (_, entry) in yard.entries.iter() {
                let level =
                    entry.swim.level.unwrap_or(0.) + yard.bubbles[&entry.bubble].origin.local[1];
                for &(cell, depth) in &entry.swim.holds {
                    let sum = all.entry(cell).or_default();
                    *sum = [sum[0] + depth, sum[1] + depth * level];
                }
            }
            land.float(
                all.into_iter()
                    .map(|(cell, [depth, level])| Afloat {
                        cell,
                        depth,
                        level: level / depth,
                    })
                    .collect(),
            );
            let mut tops: Vec<_> = yard
                .entries
                .iter()
                .filter(|(_, e)| e.fixed && !e.swim.holds.is_empty())
                .flat_map(|(_, e)| yard.bubbles[&e.bubble].tops(e, &land))
                .copied()
                .collect();
            tops.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
            tops.dedup_by_key(|top| top.0);
            land.build(&tops);
            yard.walled = (yard.entries.iter())
                .filter(|(_, e)| e.led.is_some())
                .flat_map(|(_, e)| e.swim.holds.iter().map(|(cell, _)| cell.map(|c| c >> 4)))
                .collect();
            yard.walled.sort_unstable();
            yard.walled.dedup();
        }
        held.extend_from_slice(&yard.walled);
        held.sort_unstable();
        held.dedup();
        land.hold(&held);
        yard.bear(&mut look, &mut solids, over.dt());
        yard.snap();
        Next::Again
    }
}

/// Apply wheel impulses back to pushed mobile bodies in the same tick.
pub(crate) fn follow(
    w: &mut Wires,
    yard: &Port<Yard>,
    ports: &Ports,
    ground: &Port<Land>,
) -> impl FnMut(&Io, Span) -> Next + Send + use<> {
    let (yard, look, land) = (w.writes(yard), w.writes(&ports.bodies), w.writes(ground));
    move |io, over| {
        let mut yard = io.write(&yard);
        let Some(blocks) = yard.pending_blocks.take() else {
            return Next::Again;
        };
        io.write(&land).set_obstacles(None);
        let pushed = blocks.drain_pushed();
        if pushed.is_empty() {
            return Next::Again;
        }
        let mut look = io.write(&look);
        let yard = &mut *yard;
        let dt = over.dt();
        for item in pushed {
            let slot = item.slot;
            if let Some(bubble) = yard.bubbles.get_mut(&item.bubble)
                && let Some(state) = bubble.apply_wheel_push(&mut yard.entries, item, dt)
            {
                look.set(slot, vec![state]);
            }
        }
        Next::Again
    }
}
impl Yard {
    /// Give what broke off in this tick a place of its own.
    fn bear(&mut self, look: &mut Look<Body>, solids: &mut Solids, dt: f64) {
        let names: Vec<u32> = (self.bubbles.iter())
            .filter(|b| !b.1.born.is_empty())
            .map(|b| *b.0)
            .collect();
        let mut tied = Vec::new();
        for name in names {
            let home = self.bubbles.get_mut(&name).expect("it was just there");
            for born in std::mem::take(&mut home.born) {
                let Born {
                    from, entry, hangs, ..
                } = born;
                let slot = look.enter(vec![home.show(&entry, dt)]);
                home.world.bodies[entry.handle].user_data = u128::from(slot.index());
                let groups = crate::guest::body_groups(
                    entry.frail.as_ref().and_then(|f| f.rod.lane),
                    entry.root().is_some(),
                    slot.index(),
                );
                let colliders: Vec<_> = home.world.bodies[entry.handle].colliders().to_vec();
                for ch in colliders {
                    home.world.colliders[ch].set_collision_groups(groups);
                }
                home.before.enter(entry.handle, slot);
                let at = home.members.partition_point(|m| *m < slot);
                home.members.insert(at, slot);
                solids.set(slot, entry.solid.pieces());
                let cut = entry.frail.as_ref().map_or(0., |f| f.rod.span[0]);
                self.entries.put(slot, entry);
                let lower = self.entries.get(from).expect("the lower part stays");
                solids.set(from, lower.solid.pieces());
                look.set(from, vec![home.show(lower, dt)]);
                // What was tied to it holds the part on which it was.
                let own: Vec<Slot> = (self.ties.iter())
                    .filter(|t| t.1.ends.contains(&from))
                    .map(|t| t.0)
                    .collect();
                for tie in own {
                    let tie = self.ties.get_mut(tie).expect("it was just there");
                    let frames = [tie.joint.engine.local_frame1, tie.joint.engine.local_frame2];
                    for (end, frame) in tie.ends.iter_mut().zip(frames) {
                        if *end == from && frame.translation.y > cut {
                            *end = slot;
                        }
                    }
                    tied.extend(tie.ends);
                }
                // So does whoever has it in their hands.
                for held in self.grips.values_mut() {
                    if held.grip.body == from && held.grip.at[1] > cut {
                        held.open(&mut home.world);
                        held.grip.body = slot;
                    }
                }
                if let Some((handle, joint, crease)) = hangs {
                    self.ties.add(Tie {
                        joint,
                        ends: [from, slot],
                        handle,
                        crease: Some(crease),
                        pull: None,
                    });
                    tied.extend([from, slot]);
                }
            }
        }
        tied.into_iter().for_each(|end| self.firm(end));
    }
    /// Joints that had to hold too much break.
    fn snap(&mut self) {
        let mut broken = Vec::new();
        for (slot, tie) in self
            .ties
            .iter()
            .filter(|t| t.1.joint.strength != [f64::INFINITY; 2] || t.1.crease.is_some())
        {
            if let Some(crease) = &tie.crease {
                if crease.left <= 0. {
                    broken.push(Link(slot));
                }
                continue;
            }
            let home = self
                .entries
                .get(tie.ends[0])
                .expect("both ends of a tie are there")
                .bubble;
            let world = &self.bubbles[&home].world;
            let Some(joint) = world.impulse_joints.get(tie.handle) else {
                broken.push(Link(slot));
                continue;
            };
            if let Some([_, most]) = tie.pull {
                if most > tie.joint.strength[0] {
                    broken.push(Link(slot));
                }
                continue;
            }
            let (force, moment) = joint_load(joint, world.integration_parameters.dt / FIRM as f64);
            if force > tie.joint.strength[0] || moment > tie.joint.strength[1] {
                broken.push(Link(slot));
            }
        }
        broken.into_iter().for_each(|link| {
            self.unlink(link);
        });
    }
}
/// Force and moment in the last of the short steps, `dt` long.
fn joint_load(joint: &engine::ImpulseJoint, dt: f64) -> (f64, f64) {
    let part = |from: usize| {
        (from..from + 3)
            .map(|i| (joint.impulses[i] / dt).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    (part(0), part(3))
}
pub(crate) fn place(at: Vec3, origin: Location) -> Location {
    origin.translated(at)
}
fn load_of(weight: &engine::MassProperties) -> (f64, Vec3, f64) {
    let [ix, iy, iz] = weight.principal_inertia().to_array();
    (weight.mass(), weight.local_com.to_array(), ix + iy + iz)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bodies, Shape};
    use oxel_ground::{Brush, Column, Domain, Tool};
    use oxel_systems::Slot;

    /// Two pairs 80 m apart are one bubble for as long as a joint ties them, and two again
    /// before the next tick. The one that sleeps through all of it belongs to one of them
    /// only, or the other one goes on asking for it when it has long left.
    #[test]
    fn a_sleeper_that_moves_on_at_once_is_forgotten() {
        let soil = |_: [f64; 2]| Column {
            soil: [0., 0.4, 0., 0.],
            ..Column::default()
        };
        let mut world = Domain::new_box(soil, [[-3., -3.], [90., 3.]]);
        let bodies = Bodies::join(&mut world);
        let start = world.sample(Location::ZERO).height;
        let wood = Solid::new(Shape::cuboid([0.3; 3]), 400.);
        let [a, sleeper, b, _, _]: [Slot; 5] = [0., 2., 80., 82., 84.].map(|x| {
            let at = Location::new(x, start + 0.301, 0.);
            bodies.add(&mut world, wood.clone(), Pose::at(at))
        });
        let run = |world: &mut Domain, ticks: usize| {
            (0..ticks).for_each(|_| {
                world.step_empty(1. / 60., Location::ZERO);
            });
        };
        run(&mut world, 300);
        assert!(bodies.rests(&world, sleeper));
        let link = bodies.link(&mut world, a, b, Joint::ball([0.; 3], [-80., 0., 0.]));
        bodies.unlink(&mut world, link);
        world.graph_mut().edit(&bodies.yard).since = 3.;
        run(&mut world, 1);
        let yard = world.graph().look(&bodies.yard);
        assert_eq!(yard.bubbles.len(), 2);
        for bubble in yard.bubbles.values() {
            assert!(bubble.watches().all(|slot| bubble.members.contains(&slot)));
        }
        drop(yard);
        bodies.remove(&mut world, sleeper);
        for x in [80., 82., 84.] {
            let brush = Brush {
                tool: Tool::Excavate,
                radius: 0.8,
                strength: 1.,
                ..Brush::default()
            };
            world.brush(Location::new(x, start, 0.), brush, 0.5);
        }
        run(&mut world, 5);
    }
}
