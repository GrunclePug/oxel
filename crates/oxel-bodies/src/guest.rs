//! Bodies that another system moves, such as the pickup. They run into the bodies
//! here and into each other.
//!
//! The engine gets a stand-in with their form and mass. At the start of each tick
//! it is where its owner has it, and goes on as it did. What the contacts do to it
//! goes to the owner, who takes its turn after this one: how far they moved it off
//! its way at once, and what is left of the blow when the next tick begins. So the
//! owner ends the tick where its stand-in does.
use crate::solid::{self, Forms};
use oxel_ground::Location;
use oxel_systems::math::*;
use oxel_systems::{Body, Six, pieces::Pieces};
use rapier3d_f64::prelude as engine;
use std::collections::BTreeMap;

/// Which bodies meet which: these and stand-ins meet all of both. The ground meets
/// these alone, because the owners of the stand-ins have it by themselves. Rods of
/// neighbouring bays that reach into each other take alternate lanes (`LANES`), so each
/// bay meets itself, vehicles, ground and other bodies without pinching the next bay.
pub(crate) const OURS: engine::Group = engine::Group::GROUP_1;
pub(crate) const THEIRS: engine::Group = engine::Group::GROUP_2;
const FLOOR: engine::Group = engine::Group::GROUP_3;
pub(crate) const LANES: [engine::Group; 3] = [
    engine::Group::GROUP_4,
    engine::Group::GROUP_5,
    engine::Group::GROUP_6,
];
pub(crate) const ALL_OURS: engine::Group = OURS.union(LANES[0]).union(LANES[1]).union(LANES[2]);
pub(crate) const GROUND: engine::InteractionGroups =
    engine::InteractionGroups::new(FLOOR, ALL_OURS, engine::InteractionTestMode::And);
/// One that the ground holds by its foot meets the others alone.
pub(crate) const HELD: engine::InteractionGroups = engine::InteractionGroups::new(
    OURS,
    ALL_OURS.union(THEIRS),
    engine::InteractionTestMode::And,
);
/// A free body that meets everything, including all rod lanes.
pub(crate) const FREE: engine::InteractionGroups = engine::InteractionGroups::new(
    OURS,
    ALL_OURS.union(THEIRS).union(FLOOR),
    engine::InteractionTestMode::And,
);
/// A rod in one of three cyclic lanes, either held in the ground or free.
pub(crate) fn lane_groups(lane: u8, held: bool) -> engine::InteractionGroups {
    let own = LANES[usize::from(lane) % LANES.len()];
    let mut filter = OURS.union(THEIRS).union(own);
    if !held {
        filter = filter.union(FLOOR);
    }
    engine::InteractionGroups::new(own, filter, engine::InteractionTestMode::And)
}
/// Private floor-lane bit for one body's seat plate and pit (`GROUP_7..=GROUP_30`),
/// keeping a moving plate or pit from waking unrelated neighbours via broadphase overlap.
pub(crate) fn slot_group(slot: u32) -> engine::Group {
    engine::Group::from_bits_retain(1 << (6 + (slot % 24)))
}
/// Collision groups for a body in `slot`, combining its lane/floor membership with its private bit.
pub(crate) fn body_groups(lane: Option<u8>, held: bool, slot: u32) -> engine::InteractionGroups {
    let mut groups = match lane {
        Some(lane) => lane_groups(lane, held),
        None if held => HELD,
        None => FREE,
    };
    groups.memberships |= slot_group(slot);
    groups
}
/// Ground group for a body's private plate or pit collider.
pub(crate) fn private_ground(slot: u32) -> engine::InteractionGroups {
    floor_groups(slot_group(slot))
}
/// Ground group for a heightfield slab, filtering to only the slot lanes that have woken over it
/// so updating the slab shape does not wake untouched sleepers on the same tile.
pub(crate) fn floor_groups(who: engine::Group) -> engine::InteractionGroups {
    engine::InteractionGroups::new(FLOOR, who, engine::InteractionTestMode::And)
}
/// How far ahead of a stand-in the engine looks for what it will hit in one of its
/// steps, m. At 240 km/h it goes 28 cm in one, and twice that against another one.
const AHEAD: f64 = 1.;

pub(crate) struct Guest {
    /// The solid parts of its body.
    pub pieces: Pieces,
    /// No part of it is farther from there, m.
    pub size: f64,
    pub wheeled: bool,
    /// The stand-in in each bubble that the body is close to.
    here: BTreeMap<u32, Stand>,
    /// What the contacts give it in this tick, N s and N m s, as
    /// [`Giving::blow`](oxel_systems::Giving::blow) wants it: what moves it as far
    /// as they did, and all of it.
    gets: [Six; 2],
    /// The part of the last ones that lasts, N and N m. Springs and ground of the
    /// owner bear it.
    lasts: Six,
    /// What is on its way to its owner and not in its speed yet, N s and N m s.
    due: Six,
    /// The delayed part of a vehicle impact was measured at the old origin.
    tail: Option<(Location, Vec3)>,
    shift: Vec3,
    /// How it would have gone on from the start of the last tick with nothing but
    /// what its owner had told, m/s and rad/s.
    went: Option<Six>,
    /// It does not move at all, as one that is parked.
    stands: bool,
}
struct Stand {
    body: engine::RigidBodyHandle,
    /// Where it began this tick and how it set out.
    start: engine::Pose,
    goes: Six,
}
impl Guest {
    /// None if nothing of it runs into bodies.
    pub fn new(pieces: &Pieces) -> Option<Self> {
        let far = pieces
            .iter()
            .filter(|p| p.meets.bodies)
            .map(|p| norm(p.at) + p.shape.reach());
        let size = far.reduce(f64::max)?;
        Some(Self {
            pieces: pieces.clone(),
            size,
            wheeled: pieces
                .iter()
                .any(|p| p.meets.bodies && p.gives == oxel_systems::pieces::Gives::TYRE),
            here: BTreeMap::new(),
            gets: [[0.; 6]; 2],
            lasts: [0.; 6],
            due: [0.; 6],
            tail: None,
            shift: [0.; 3],
            went: None,
            stands: false,
        })
    }
    /// Goes on bearing what it bore in another form, such as that of a ship that folds its
    /// legs.
    pub fn after(self, old: &Self) -> Self {
        Self {
            lasts: old.lasts,
            tail: old.tail,
            ..self
        }
    }
    /// Its stand-ins, each with its bubble.
    pub fn stands(&self) -> impl Iterator<Item = (u32, engine::RigidBodyHandle)> {
        self.here
            .iter()
            .map(|(bubble, stand)| (*bubble, stand.body))
    }
    /// Its stand-in in one bubble.
    pub fn stand(&self, bubble: u32) -> Option<engine::RigidBodyHandle> {
        self.here.get(&bubble).map(|stand| stand.body)
    }
    /// A new tick, at the start of which its owner shows `state` and has not got `due`
    /// yet.
    pub fn begin(&mut self, due: Six, state: Option<&Body>, dt: f64) {
        let [mean, all] = std::mem::take(&mut self.gets);
        let took = std::array::from_fn(|k| self.due[k] + mean[k]);
        let goes = state.map(|b| std::array::from_fn(|k| b.twist[k] + b.free[k]));
        // One that is parked bears all of it.
        self.stands = goes == Some([0.; 6]);
        let bore = match state.zip(self.went) {
            _ if self.stands => all,
            Some((now, went)) => bore(now, &went, &took, &all),
            None => [0.; 6],
        };
        // What its owner bears for a sixth of a second is part of how it goes.
        let share = -(-6. * dt).exp_m1();
        self.lasts =
            std::array::from_fn(|k| self.lasts[k] + (bore[k] / dt - self.lasts[k]) * share);
        self.went = goes;
        self.due = due;
        // Transfer the remaining impulse to the new origin before the
        // stand-in and the owner take it. Both still act at the same
        // world point even after a glancing blow or a change of origin.
        self.shift = state.map_or([0.; 3], |now| self.shift_to(now.at));
        self.tail = None;
        for (turn, shift) in self.due[3..].iter_mut().zip(self.shift) {
            *turn += shift;
        }
    }
    pub fn shift_to(&self, now: Location) -> Vec3 {
        self.tail
            .filter(|(at, _)| at.chart == now.chart)
            .map_or([0.; 3], |(at, tail)| cross(at.relative_to(now), tail))
    }

    /// What its owner is to get, N s and N m s: on average over the tick, and all.
    pub fn gets(&self) -> [Six; 2] {
        self.gets.map(|mut push| {
            for (turn, shift) in push[3..].iter_mut().zip(self.shift) {
                *turn += shift;
            }
            push
        })
    }
    /// Put it where it is now into a bubble, or take it out when there is none for
    /// it. False if it is not there or sleeps. Whoever `holds` something stays awake.
    pub fn enter(
        &mut self,
        bubble: u32,
        world: &mut engine::PhysicsWorld,
        origin: Location,
        (state, holds): (Option<&Body>, bool),
        dt: f64,
    ) -> bool {
        let Some(state) = state else {
            if let Some(stand) = self.here.remove(&bubble) {
                world.remove_body(stand.body);
            }
            return false;
        };
        // Its owner takes what lasts at the start of a tick, and what bears it
        // answers over the whole tick. So at the end it is too fast by half of it.
        // One that is parked bears it without a move and is not too fast.
        let half = if self.stands { 0. } else { 0.5 };
        let more: Six = std::array::from_fn(|i| self.due[i] + half * dt * self.lasts[i]);
        let twist: Six = std::array::from_fn(|k| {
            state.twist[k]
                + state.free[k]
                + (0..6).map(|i| state.mobility[k][i] * more[i]).sum::<f64>()
        });
        let at = state.at.relative_to(origin);
        let pose = solid::pose(at, state.turn);
        let stand = self.here.entry(bubble).or_insert_with(|| {
            let body = engine::RigidBodyBuilder::dynamic()
                .pose(pose)
                .additional_mass_properties(weight(state))
                .soft_ccd_prediction(AHEAD)
                .build();
            let handle = world.insert_body(body);
            for (index, piece) in self
                .pieces
                .iter()
                .enumerate()
                .filter(|(_, p)| p.meets.bodies)
            {
                let collider = engine::ColliderBuilder::new(piece.shape.engine())
                    .user_data(index as u128)
                    .position(solid::pose(piece.at, piece.turn))
                    .density(0.)
                    .friction(self.pieces.friction)
                    .collision_groups(engine::InteractionGroups::new(
                        THEIRS,
                        ALL_OURS | THEIRS,
                        engine::InteractionTestMode::And,
                    ));
                // Only a pair of body panels has the vehicle impact law.
                // Leave the default material pair for tyres and loose props.
                let collider = if self.wheeled && piece.gives == oxel_systems::pieces::Gives::SHEET
                {
                    collider.active_hooks(engine::ActiveHooks::MODIFY_SOLVER_CONTACTS)
                } else if piece.gives == oxel_systems::pieces::Gives::TYRE {
                    collider.active_hooks(engine::ActiveHooks::FILTER_CONTACT_PAIRS)
                } else {
                    collider
                };
                world.insert_collider(collider, Some(handle));
            }
            world.bodies[handle].recompute_mass_properties_from_colliders(&world.colliders);
            Stand {
                body: handle,
                start: pose,
                goes: twist,
            }
        });
        let body = &mut world.bodies[stand.body];
        let off = pose.translation - body.translation();
        let askew = (pose.rotation * body.rotation().inverse()).to_scaled_axis();
        let still = twist.iter().all(|v| v.abs() < 0.01) && off.length() + askew.length() < 5e-3;
        if body.is_sleeping() && still && !holds {
            // It bears what it bore.
            if self.gets == [[0.; 6]; 2] {
                self.gets = [self.lasts.map(|f| f * dt); 2];
            }
            return false;
        }
        let ([x, y, z], [a, b, c]) = (off.to_array(), askew.to_array());
        let off = [x, y, z, a, b, c];
        // Whoever is put somewhere anew never falls asleep. So it goes there slowly.
        let twist = if still {
            off.map(|s| s / 0.13_f64.max(dt))
        } else if norm([x, y, z]) + norm([a, b, c]) < 0.05 {
            // It is off by what its owner did meanwhile that nobody here knew, such
            // as braking. It catches up on its way, or what lies on it would be left
            // where it was.
            std::array::from_fn(|k| twist[k] + off[k] / dt)
        } else {
            body.set_position(pose, true);
            twist
        };
        (stand.start, stand.goes) = (*body.position(), twist);
        let v = |a: &[f64]| engine::Vector::new(a[0], a[1], a[2]);
        body.set_linvel(v(&twist[..3]), !still);
        body.set_angvel(v(&twist[3..]), !still);
        body.reset_forces(false);
        body.reset_torques(false);
        body.add_force(-v(&self.lasts[..3]), false);
        body.add_torque(-v(&self.lasts[3..]), false);
        true
    }
    /// What the contacts changed of how it goes on and of where it is.
    pub fn feel(&mut self, bubble: u32, world: &engine::PhysicsWorld, dt: f64) {
        let Some(stand) = self.here.get(&bubble) else {
            return;
        };
        let body = &world.bodies[stand.body];
        let v = |a: &[f64]| engine::Vector::new(a[0], a[1], a[2]);
        let own = &body.mass_properties().local_mprops;
        let frame = body.rotation() * own.principal_inertia_local_frame;
        // What it takes to change its speed and its spin by so much.
        let takes = |by: engine::Vector, turned: engine::Vector| -> Six {
            let ([x, y, z], [a, b, c]) = (
                (by * body.mass()).to_array(),
                (frame * (frame.inverse() * turned * own.principal_inertia())).to_array(),
            );
            [x, y, z, a, b, c]
        };
        let (went, turned) = (
            body.translation() - stand.start.translation,
            (body.rotation() * stand.start.rotation.inverse()).to_scaled_axis(),
        );
        let (goes, spins) = (v(&stand.goes[..3]), v(&stand.goes[3..]));
        let mean = takes(went / dt - goes, turned / dt - spins);
        let all = takes(body.linvel() - goes, body.angvel() - spins);
        for (gets, more) in self.gets.iter_mut().zip([mean, all]) {
            (0..6).for_each(|k| gets[k] += more[k] + dt * self.lasts[k]);
        }
    }
    pub fn strike(&mut self, at: Location, [mean, all]: [Six; 2]) {
        self.gets = [mean, all];
        let tail = std::array::from_fn(|i| all[i] - mean[i]);
        self.tail = (tail != [0.; 3]).then_some((at, tail));
    }
    pub fn forget(&mut self, bubble: u32) {
        self.here.remove(&bubble);
    }
}
/// The part of `all` that the owner of a body held against in a tick in which it got
/// `took`: its springs, the ground, its legs or its engine. They made it slower than
/// what it got did. Nothing holds against a blow in free air, so none of it lasts.
fn bore(now: &Body, went: &Six, took: &Six, all: &Six) -> Six {
    let moves = |by: &Six| -> Six {
        std::array::from_fn(|k| (0..6).map(|i| now.mobility[k][i] * by[i]).sum())
    };
    let (took, whole) = (moves(took), moves(all));
    std::array::from_fn(|k| {
        let own = now.twist[k] - went[k] - took[k];
        let share = if whole[k] == 0. {
            0.
        } else {
            (-own / whole[k]).clamp(0., 1.)
        };
        share * all[k]
    })
}
/// Mass and inertia from how a body answers a push, in its own axes.
fn weight(state: &Body) -> engine::MassProperties {
    let mass = 1. / state.mobility[0][0].max(1e-12);
    let axes = [X, Y, Z].map(|a| rotate(state.turn, a));
    let ease = |a: Vec3, b: Vec3| {
        (0..3)
            .map(|r| {
                (0..3)
                    .map(|s| a[r] * state.mobility[r + 3][s + 3] * b[s])
                    .sum::<f64>()
            })
            .sum::<f64>()
    };
    let own =
        [0, 1, 2].map(|k| engine::Vector::from_array([0, 1, 2].map(|j| ease(axes[k], axes[j]))));
    let ease = rapier3d_f64::math::Matrix::from_cols(own[0], own[1], own[2]);
    if ease.determinant() <= 0. {
        // Nothing turns somebody who stands on two feet. Here 0 is endless.
        return engine::MassProperties::new(engine::Vector::ZERO, mass, engine::Vector::ZERO);
    }
    engine::MassProperties::with_inertia_matrix(engine::Vector::ZERO, mass, ease.inverse())
}
