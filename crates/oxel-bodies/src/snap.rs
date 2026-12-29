//! Rods in the engine: how one stands in the ground, how it bends there, and what becomes
//! of it when it breaks.
use crate::{
    bubble::Bubble,
    grip,
    joint::Joint,
    press::{FRESH, Hold},
    rod::{self, Crease, Frail, Load},
    solid,
    water::Motion,
    yard::{Entries, Entry, Tie, place},
};
use oxel_ground::{Land, Location};
use oxel_systems::math::*;
use oxel_systems::{Six, Slot, Store, Vec3};
use rapier3d_f64::prelude as engine;
use std::sync::Arc;

/// The upper part of a rod that broke in this tick. It has no slot yet.
pub(crate) struct Born {
    pub from: Slot,
    pub entry: Entry,
    /// Its weight, N.
    pub force: Vec3,
    /// What it still hangs by.
    pub hangs: Option<(engine::ImpulseJointHandle, Joint, Crease)>,
}

/// Give a rod that stands in the ground its foot there.
pub(crate) fn root(world: &mut engine::PhysicsWorld, origin: Location, entry: &mut Entry) {
    let (handle, com, weight) = (entry.handle, entry.com(), entry.weight);
    let Some(frail) = &mut entry.frail else {
        return;
    };
    let Some(root) = &mut frail.root else {
        return;
    };
    let toe = engine::Vector::from_array(root.toe.relative_to(origin));
    root.socket = world.insert_body(engine::RigidBodyBuilder::fixed().translation(toe));
    let mut joint = engine::GenericJoint::new(engine::JointAxesMask::LOCKED_SPHERICAL_AXES);
    joint.set_contacts_enabled(false);
    joint.local_frame1.rotation = root.rest;
    let foot = [0., frail.rod.span[0], 0.];
    let arm = engine::Vector::from_array(sub(foot, com));
    joint.local_frame2.translation = engine::Vector::from_array(sub(foot, entry.frame));
    let own = weight.principal_inertia().max_element();
    let swings = (
        frail.rod.stuff.damping,
        own + weight.mass() * arm.length_squared(),
    );
    rod::spring(&mut joint, root.stiff, root.most, swings);
    root.joint = world.insert_impulse_joint(root.socket, handle, joint);
    world.bodies[handle].set_additional_solver_iterations(crate::yard::ROD_FIRM - 1);
}

/// One that sleeps gets its foot when it wakes. The engine takes a new fixed body for one
/// that was moved, and wakes all that hangs on it.
pub(crate) fn pull(entry: &mut Entry) {
    if let Some(root) = entry.frail.as_mut().and_then(|f| f.root.as_mut()) {
        root.socket = engine::RigidBodyHandle::invalid();
        root.joint = engine::ImpulseJointHandle::invalid();
    }
}
/// What the ground does to a rod before it moves on: it bears as much as it now can, or it
/// lets go.
pub(crate) fn stand(
    entry: &mut Entry,
    world: &mut engine::PhysicsWorld,
    origin: Location,
    land: &Land,
    m: &crate::tuning::Motion,
) {
    let none = engine::RigidBodyHandle::invalid();
    if entry.root().is_some_and(|root| root.socket == none) {
        root(world, origin, entry);
    }
    let body = &world.bodies[entry.handle];
    let (centre, turn) = (body.translation().to_array(), body.rotation().to_array());
    let frame = entry.frame;
    let on = |y: f64| add(centre, rotate(turn, sub([0., y, 0.], frame)));
    let above = |at: Vec3| at[1] - (land.sample(place(at, origin)).height - origin.local[1]);
    let Some(frail) = &mut entry.frail else {
        return;
    };
    let ([low, high], [a, b]) = (frail.rod.span, frail.rod.section.half);
    let thick = a.min(b);
    let upright = rotate(turn, Y)[1];
    if let Some(buried) = frail.buried {
        // Its foot is out once the whole of it lies on the ground.
        if above(on(low)) > frail.rod.clears() && above(on(buried)) > 0.5 * thick {
            frail.buried = None;
            let whole = frail.rod.solid(None);
            entry.bare(world, whole);
            dress(world, entry);
        }
        return;
    }
    let Some(root) = &mut frail.root else {
        return;
    };
    let sample = land.sample(root.toe);
    let depth = sample.height - origin.local[1] - root.toe.relative_to(origin)[1];
    if upright < m.root_out || depth < m.root_loose {
        let clear = low + (depth.max(0.) + 1.5 * thick) / upright.max(0.1);
        let clear = clear.min(high - 4. * thick);
        world.remove_body(root.socket);
        frail.root = None;
        frail.buried = Some(clear);
        let loose = frail.rod.solid(Some(clear));
        entry.bare(world, loose);
        dress(world, entry);
        let handle = entry.handle;
        if world
            .impulse_joints
            .attached_joints(handle)
            .next()
            .is_none()
        {
            world.bodies[handle].set_additional_solver_iterations(0);
        }
        return;
    }
    let line = low + depth / upright;
    let most = rod::bears(
        &land.soil_at(root.toe),
        sample.snow,
        depth,
        frail.rod.wide(),
    );
    if (most / root.most - 1.).abs() > 0.01 || (line - root.line).abs() > 0.005 {
        (root.line, root.most) = (line, most);
        root.stiff = rod::stiffness(&frail.rod, high - line, most);
        if let Some(joint) = world.impulse_joints.get_mut(root.joint, false) {
            for motor in &mut joint.data.motors[3..] {
                (motor.stiffness, motor.max_force) = (root.stiff, most);
            }
        }
    }
}

/// Give a body the form that its entry has now.
pub(crate) fn dress(world: &mut engine::PhysicsWorld, entry: &Entry) {
    let old = world.bodies[entry.handle].colliders().to_vec();
    for part in old {
        world.remove_collider(part);
    }
    solid::clothe(world, entry);
}

/// Whether a rod leans so far that its foot comes out.
pub(crate) fn falls(
    entry: &Entry,
    world: &engine::PhysicsWorld,
    m: &crate::tuning::Motion,
) -> bool {
    let up = || *world.bodies[entry.handle].rotation() * engine::Vector::Y;
    entry.root().is_some() && up().y < m.root_out
}
/// The soil in which a rod leans gives way for good.
pub(crate) fn yields(entry: &mut Entry, world: &mut engine::PhysicsWorld) {
    let now = *world.bodies[entry.handle].rotation();
    let Some(root) = entry.frail.as_mut().and_then(|f| f.root.as_mut()) else {
        return;
    };
    if let Some((by, _)) = rod::flows(root.rest, now, root.stiff, root.most) {
        root.rest = (by * root.rest).normalize();
        if let Some(joint) = world.impulse_joints.get_mut(root.joint, false) {
            joint.data.local_frame1.rotation = root.rest;
        }
    }
}
/// The same where a rod is folded. It tears off once it has turned too far.
pub(crate) fn folds(
    (handle, own, crease): (engine::ImpulseJointHandle, &mut Joint, &mut Crease),
    world: &mut engine::PhysicsWorld,
) {
    let Some(joint) = world.impulse_joints.get(handle) else {
        return;
    };
    let [a, b] = [joint.body1(), joint.body2()].map(|b| *world.bodies[b].rotation());
    let rest = a * joint.data.local_frame1.rotation;
    let Some((by, far)) = rod::flows(rest, b, crease.stiff, crease.most) else {
        return;
    };
    crease.left -= far;
    if crease.left <= 0. {
        world.remove_impulse_joint(handle);
        return;
    }
    let turned = (a.inverse() * by * rest).normalize();
    own.engine.local_frame1.rotation = turned;
    if let Some(joint) = world.impulse_joints.get_mut(handle, false) {
        joint.data.local_frame1.rotation = turned;
    }
}

/// Which joints pull at rods, for the steps of a tick.
pub(crate) fn strung(ties: &mut Store<Tie>, members: &[Slot], entries: &Entries) -> Vec<Slot> {
    let ball = engine::JointAxesMask::LOCKED_SPHERICAL_AXES;
    let frail = |end: Slot| entries.get(end).is_some_and(|e| e.frail.is_some());
    let is_tie = |tie: &Tie| {
        tie.joint.engine.locked_axes == ball
            || (tie.joint.engine.locked_axes.is_empty() && tie.joint.strength[0].is_finite())
    };
    let own: Vec<Slot> = ties
        .iter()
        .filter(|(_, tie)| members.binary_search(&tie.ends[0]).is_ok())
        .filter(|(_, tie)| is_tie(tie) && tie.ends.into_iter().any(frail))
        .map(|(slot, _)| slot)
        .collect();
    for tie in &own {
        if let Some([_, most]) = ties.get_mut(*tie).and_then(|t| t.pull.as_mut()) {
            *most = 0.;
        }
    }
    own
}
/// What joints pull at the bodies that they hold, each load in the axes of its solid. What
/// neither the weight of a body nor what touches it explains came through its joints: with
/// one or two of them that says how much through each. Who is on their other end feels the
/// opposite, and so may be the next one with no more than two that are unknown. The engine
/// knows it too, but along axes that it does not tell.
///
/// `moves` says how a body went before the last step of `h` s and what else acted on it.
pub(crate) fn share(
    (ties, strung): (&mut Store<Tie>, &[Slot]),
    (entries, world): (&Entries, &engine::PhysicsWorld),
    moves: impl Fn(Slot) -> Option<(Six, Six)>,
    [h, touch]: [f64; 2],
    loads: &mut Vec<(Slot, Load)>,
) {
    loads.clear();
    // One that went over to a part which broke off in this tick has no slot there yet.
    let known = |tie: &Tie| {
        let joint = world.impulse_joints.get(tie.handle)?;
        let ends = tie.ends.map(|end| entries.get(end).map(|e| e.handle));
        (ends == [Some(joint.body1()), Some(joint.body2())]).then_some(())
    };
    // Only active ties need force sharing; sleeping bays do no work.
    let mut open: Vec<(Slot, [Slot; 2])> = (strung.iter())
        .filter_map(|slot| {
            let tie = ties.get(*slot)?;
            known(tie)?;
            let active = tie.ends.into_iter().any(|end| {
                entries
                    .get(end)
                    .is_some_and(|e| !world.bodies[e.handle].is_sleeping())
            });
            active.then_some((*slot, tie.ends))
        })
        .collect();
    loop {
        let next = open.iter().flat_map(|t| t.1).find_map(|slot| {
            let (was, took) = moves(slot)?;
            let entry = entries.get(slot)?;
            let free = entry.root().is_none() && entry.led.is_none();
            if !free {
                return None;
            }
            let unknown = open.iter().filter(|t| t.1.contains(&slot)).count();
            let found = loads.iter().filter(|l| l.0 == slot).count();
            let all = world.impulse_joints.attached_joints(entry.handle).count();
            (unknown <= 2 && unknown + found == all).then_some((slot, entry, (was, took)))
        });
        let Some((slot, entry, (was, took))) = next else {
            return;
        };
        let own: Vec<_> = open.extract_if(.., |t| t.1.contains(&slot)).collect();
        let place = |ties: &Store<Tie>, tie: Slot, end: usize| {
            let joint = &ties.get(tie).expect("it was just there").joint.engine;
            [joint.local_frame1, joint.local_frame2][end]
                .translation
                .to_array()
        };
        let points: Vec<Vec3> = (own.iter())
            .map(|(tie, ends)| place(ties, *tie, usize::from(ends[1] == slot)))
            .collect();
        let pulls = through(
            entry,
            world,
            (&was, &took, [h, touch]),
            &points,
            loads,
            slot,
        );
        let turn = world.bodies[entry.handle].rotation().to_array();
        let pace =
            (entry.frail.as_ref()).map_or(f64::INFINITY, |f| f.rod.swings(f.rod.length(), false));
        for (k, (tie, ends)) in own.into_iter().enumerate() {
            let end = usize::from(ends[1] == slot);
            let force = pulls[k];
            loads.push((
                slot,
                Load {
                    at: points[k],
                    force,
                },
            ));
            let other = ends[1 - end];
            if let Some(entry) = entries.get(other) {
                let way = world.bodies[entry.handle].rotation().to_array();
                let force = scale(inverse(way, rotate(turn, force)), -1.);
                let at = place(ties, tie, 1 - end);
                loads.push((other, Load { at, force }));
            }
            // It gives as the rod does, like the fibres in `Frail::bend`.
            if let Some(tie) = ties.get_mut(tie) {
                let [felt, most] = tie.pull.unwrap_or_default();
                let felt = felt - (norm(force) - felt) * (-h * pace).exp_m1();
                tie.pull = Some([felt, most.max(felt)]);
            }
        }
    }
}
/// What came through the joints of a body at one or two points, in the axes of its solid.
fn through(
    entry: &Entry,
    world: &engine::PhysicsWorld,
    (was, took, [h, touch]): (&Six, &Six, [f64; 2]),
    points: &[Vec3],
    loads: &[(Slot, Load)],
    slot: Slot,
) -> [Vec3; 2] {
    let body = &world.bodies[entry.handle];
    let now = Motion::of(body);
    let gains = |from: usize| -> Vec3 {
        std::array::from_fn(|k| (now.twist[from + k] - was[from + k]) / h)
    };
    let mut push = scale(gains(0), entry.weight.mass());
    let frame = entry.weight.principal_inertia_local_frame.to_array();
    let heavy = entry.weight.principal_inertia().to_array();
    let spin = inverse(frame, inverse(now.turn, gains(3)));
    let own = rotate(frame, std::array::from_fn(|k| heavy[k] * spin[k]));
    let mut turns = rotate(now.turn, own);
    push = sub(push, [took[0], took[1], took[2]]);
    turns = sub(turns, [took[3], took[4], took[5]]);
    crate::bubble::touches(
        world,
        body,
        touch,
        |_| true,
        |touch| {
            let force = scale(touch.impulse, 1. / h);
            push = sub(push, force);
            turns = sub(turns, cross(touch.at, force));
        },
    );
    let (mut push, mut turns) = (inverse(now.turn, push), inverse(now.turn, turns));
    for (_, load) in loads.iter().filter(|l| l.0 == slot) {
        push = sub(push, load.force);
        turns = sub(turns, cross(sub(load.at, entry.com()), load.force));
    }
    let &[a, b] = points else {
        return [push, [0.; 3]];
    };
    let arm = sub(b, a);
    let long = dot(arm, arm);
    if long < 1e-6 {
        return [scale(push, 0.5); 2];
    }
    // Nobody can tell how two share what pulls along the line between them.
    let rest = sub(turns, cross(sub(a, entry.com()), push));
    let along = scale(arm, 0.5 * dot(push, arm) / long);
    let second = add(scale(cross(rest, arm), 1. / long), along);
    [sub(push, second), second]
}

/// Whether a rod breaks under what touched it in the last step of `h` s, and where. Before
/// that it went as `was`, and `force` is what else acted on it, spread like its mass. `held`
/// is what its joints did.
pub(crate) fn breaks(
    entry: &mut Entry,
    world: &engine::PhysicsWorld,
    (was, force, h): (&Six, &Six, f64),
    held: impl Iterator<Item = Load>,
    loads: &mut Vec<Load>,
    m: &crate::tuning::Motion,
) -> Option<f64> {
    let com = entry.com();
    let frail = entry.frail.as_mut()?;
    let body = &world.bodies[entry.handle];
    let now = Motion::of(body);
    loads.clear();
    loads.extend(held);
    // Joints of which nobody knows what they do bend it too. Hands are added below.
    let joints = world
        .impulse_joints
        .attached_joints(entry.handle)
        .filter(|(_, _, _, j)| !grip::is_grip(j))
        .count();
    let sure = joints == loads.len() + usize::from(frail.root.is_some());
    crate::bubble::touches(
        world,
        body,
        m.touch,
        |_| true,
        |touch| {
            loads.push(Load {
                at: add(inverse(now.turn, touch.at), com),
                force: scale(inverse(now.turn, touch.impulse), 1. / h),
            });
        },
    );
    // Hands that pull at it touch nothing as far as the engine knows.
    loads.extend(
        grip::pulls(world, entry.handle, m.hand_span).map(|(at, force)| Load {
            at: add(at, entry.frame),
            force: inverse(now.turn, force),
        }),
    );
    if loads.is_empty() && frail.root.is_none() && !frail.is_bent() {
        return None;
    }
    let gains = |from: usize| {
        inverse(
            now.turn,
            std::array::from_fn(|k| (now.twist[from + k] - was[from + k]) / h),
        )
    };
    let (speeds, spins) = (gains(0), gains(3));
    let pulls = inverse(now.turn, [force[0], force[1], force[2]]);
    let mass = entry.weight.mass();
    let left = |k: usize| pulls[k] / mass - speeds[k];
    let more = [spins[2], -spins[0]];
    let here = [left(0) - more[0] * com[1], left(2) - more[1] * com[1]];
    frail.bend(loads, [here, more], h).filter(|_| sure)
}

impl Bubble {
    /// Break a rod in two. The lower part stays who it was, foot and all. `hold` is how the
    /// ground held the whole.
    pub(crate) fn snap(
        &mut self,
        slot: Slot,
        entry: &mut Entry,
        at: f64,
        hold: &mut Hold,
        ties: &mut Store<Tie>,
        m: &crate::tuning::Motion,
    ) -> Option<Born> {
        let mut frail = entry.frail.take()?;
        let now = Motion::of(&self.world.bodies[entry.handle]);
        let was = entry.com();
        let old_frame = entry.frame;
        self.basin.give(&entry.swim.holds);
        self.stirred |= !entry.swim.holds.is_empty();
        // The engine drops the joints of a body that goes, and they have to go on without a
        // gap: one that came back at the end of the tick would snap both ends together.
        let (whole, foot) = (entry.handle, frail.root.as_ref().map(|r| r.joint));
        let held: Vec<_> = (self.world.impulse_joints.attached_joints(whole))
            .filter(|(_, _, joint, _)| Some(*joint) != foot)
            // Hands take hold of the part anew in the next tick.
            .filter(|(_, _, _, joint)| !grip::is_grip(joint))
            .map(|(_, _, old, joint)| (old, joint.data, [joint.body1(), joint.body2()]))
            .collect();
        self.strip(entry);
        self.touches.retain(|t| t.0 != slot);
        if let Some(root) = &frail.root {
            self.world.remove_body(root.socket);
        }
        let [low, high] = frail.rod.cut(at).map(Arc::new);
        let state = |com: Vec3| {
            let arm = rotate(now.turn, sub(com, was));
            let [x, y, z, a, b, c] = now.twist;
            let [x, y, z] = add([x, y, z], cross([a, b, c], arm));
            oxel_systems::Body {
                at: place(add(now.at, arm), self.origin),
                turn: now.turn,
                twist: [x, y, z, a, b, c],
                ..Default::default()
            }
        };
        let mut upper = Entry::new(high.solid(None).wet(entry.solid.wet));
        upper.frail = Some(Box::new(Frail::new(high.clone())));
        upper.bubble = entry.bubble;
        upper.fall = entry.fall;
        upper.over = entry.over;
        upper.swim = entry.swim.anew();
        let above = state(upper.com());
        *hold = Hold {
            grip: upper.foot.grip,
            clear: frail.root.is_some(),
            ..Hold::default()
        };
        let buried = frail.root.as_ref().map(|r| r.line).or(frail.buried);
        frail.felt = Default::default();
        frail.rod = low.clone();
        if let Some(root) = &mut frail.root {
            // The whole of it was bent, and that went into the splinters. A stump that sprang
            // back from there would whip whatever hangs on it.
            root.rest = engine::Rotation::from_array(now.turn);
            root.stiff = rod::stiffness(&low, at - root.line, root.most);
        }
        entry.reform(low.solid(buried));
        entry.frail = Some(frail);
        let below = state(entry.com());
        self.embody(slot, entry, &below, false);
        self.before.enter(entry.handle, slot);
        // The top can report its own hits once Yard::bear gives it a slot.
        self.embody(slot, &mut upper, &above, false);
        self.world.bodies[upper.handle].user_data |= FRESH;
        for (old, mut joint, mut ends) in held {
            let frames = [&mut joint.local_frame1, &mut joint.local_frame2];
            for (end, frame) in ends.iter_mut().zip(frames) {
                if *end != whole {
                    continue;
                }
                let part = if frame.translation.y + old_frame[1] > at {
                    &upper
                } else {
                    &*entry
                };
                frame.translation += engine::Vector::from_array(sub(old_frame, part.frame));
                *end = part.handle;
                let body = &mut self.world.bodies[part.handle];
                body.set_additional_solver_iterations(crate::yard::ROD_FIRM - 1);
            }
            let new = (self.world).insert_impulse_joint(ends[0], ends[1], joint);
            let known = ties
                .iter()
                .find(|t| t.1.handle == old && t.1.ends.contains(&slot))
                .map(|t| t.0);
            if let Some(tie) = known.and_then(|t| ties.get_mut(t)) {
                tie.handle = new;
            }
            let young = self.born.iter_mut().filter_map(|b| b.hangs.as_mut());
            (young.filter(|h| h.0 == old)).for_each(|h| h.0 = new);
        }
        let stuff = low.stuff;
        let hangs = (stuff.tears > 0.).then(|| {
            let [a, b] = low.section.modulus();
            let most = stuff.holds * stuff.strength * a.min(b);
            let point = [0., at, 0.];
            let mut joint = Joint::ball(point, point);
            let short = low.length().min(high.length());
            let heavy = low.line() * short.powi(3) / 3.;
            let fold = m.crease_fold;
            rod::spring(&mut joint.engine, most / fold, most, (stuff.damping, heavy));
            let handle = self.world.insert_impulse_joint(
                entry.handle,
                upper.handle,
                joint.about(entry.frame, upper.frame),
            );
            for body in [entry.handle, upper.handle] {
                self.world.bodies[body].set_additional_solver_iterations(crate::yard::ROD_FIRM - 1);
            }
            let crease = Crease {
                stiff: most / fold,
                most,
                left: stuff.tears,
            };
            (handle, joint, crease)
        });
        let force = scale(upper.fall, upper.weight.mass());
        Some(Born {
            from: slot,
            entry: upper,
            force,
            hangs,
        })
    }
}

/// Which of the ties are folds, for the steps of a tick.
pub(crate) fn creases(ties: &Store<Tie>, members: &[Slot]) -> Vec<Slot> {
    ties.iter()
        .filter(|(_, tie)| tie.crease.is_some() && members.binary_search(&tie.ends[0]).is_ok())
        .map(|(slot, _)| slot)
        .collect()
}
