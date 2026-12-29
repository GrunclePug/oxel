//! Free bodies between ticks. Preserve the centre of mass directly. Subtracting
//! and adding its offset to a broken rod's origin can change the last bit.
//! Once in contact, save the local solver as one unit. Sleep timers,
//! manifolds and cached impulses affect even the next step.
use crate::{
    bubble::Bubble,
    dig::{Dig, Pit},
    floor::{Floor, Plate},
    water::Cuts,
};
use crate::{press::Footing, water::Swim, yard::Entry, *};
use oxel_systems::{
    Six,
    state::{self, invalid},
};
use rapier3d_f64::{parry::transformation::try_convex_hull, prelude as engine};
use serde::{Deserialize, Serialize};
use std::io;

const VERSION: u16 = 3;

#[derive(Serialize, Deserialize)]
pub struct Loose {
    pub body: Body,
    pub asleep: bool,
    solid: Solid,
    coat: (f64, Vec3, [f64; 6]),
    frail: Option<Box<Frail>>,
    foot: Footing,
    given: Six,
    fall: Vec3,
    over: f64,
    swim: Swim,
    drags: Six,
    stands: Six,
    lain: bool,
    // The receiving graph can start at a different epoch.
    slept_for: Option<i64>,
    dig: Option<Dig>,
    pit: Option<Pit>,
    plate: Option<Plate>,
    // A single member may carry its own solver. For several touching
    // bodies use encode_group so no contact cache is duplicated.
    solver: Option<Vec<u8>>,
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.
}

fn fits(p: &Part) -> bool {
    positive(p.density)
        && p.at.iter().chain(&p.turn).all(|v| v.is_finite())
        && match p.shape {
            Shape::Ball { radius } => positive(radius),
            Shape::Cuboid { half } => half.into_iter().all(positive),
            Shape::Cylinder { radius, half } | Shape::Capsule { radius, half } => {
                positive(radius) && positive(half)
            }
            Shape::Hull { ref points } => {
                if points.len() < 4 || !points.iter().flatten().all(|v| v.is_finite()) {
                    return false;
                }
                let corners: Vec<_> = points
                    .iter()
                    .copied()
                    .map(engine::Vector::from_array)
                    .collect();
                try_convex_hull(&corners).is_ok()
                    && engine::SharedShape::convex_hull(&corners)
                        .is_some_and(|hull| positive(hull.mass_properties(p.density).mass()))
            }
        }
}

impl Loose {
    fn check(&self) -> io::Result<()> {
        let body = self.body;
        let (coat_kg, coat_first, coat_second) = self.coat;
        if !self.solid.parts.iter().any(|p| p.touches)
            || !coat_kg.is_finite()
            || coat_kg < 0.
            || !coat_first.iter().chain(&coat_second).all(|v| v.is_finite())
            || !self.solid.bounce.is_finite()
            || !self.solid.friction.is_finite()
            || !positive(body.turn.iter().map(|v| v * v).sum())
            || !self.solid.parts.iter().all(fits)
            || !body
                .at
                .local
                .iter()
                .chain(&body.turn)
                .chain(&body.twist)
                .chain(&body.free)
                .chain(body.mobility.iter().flatten())
                .all(|x| x.is_finite())
            || self.asleep && body.twist != [0.; 6]
            || self
                .frail
                .as_ref()
                .is_some_and(|f| f.root.is_some() || !positive(f.rod.length()))
        {
            return Err(invalid("invalid loose body"));
        }
        Ok(())
    }

    pub fn encode(&self) -> io::Result<Vec<u8>> {
        self.check()?;
        state::encode(*b"FREE", VERSION, self)
    }

    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        let row: Self = state::decode(*b"FREE", VERSION, bytes)?;
        row.check()?;
        Ok(row)
    }

    pub fn restore(mut self, bodies: &Bodies, world: &mut Domain) -> io::Result<Slot> {
        if let Some(solver) = self.solver.take() {
            return Ok(install(bodies, world, &solver, vec![self])?[0]);
        }
        if self.dig.is_some() || self.pit.is_some() || self.plate.is_some() {
            return Err(invalid("missing contact solver"));
        }
        let (e, body, asleep) = self.entry(world.graph().now())?;
        let g = world.graph_mut();
        let slot = g.edit(&bodies.ports.bodies).enter(vec![body]);
        g.edit(&bodies.ports.pieces)
            .set(slot, e.solid.pieces_about(e.com()));
        g.edit(&bodies.yard).resume(slot, e, &body, asleep);
        if !asleep {
            world.hold(body.at);
        }
        Ok(slot)
    }

    fn entry(self, now: oxel_systems::Time) -> io::Result<(Entry, Body, bool)> {
        self.check()?;
        let mut e = Entry::new(self.solid);
        e.coat = self.coat;
        if let Some(coat) = crate::inertia::Weight::from_load(e.coat.0, e.coat.1, e.coat.2) {
            let bare = e.solid.bare_weight();
            e.weight = crate::inertia::Weight::sum(&[bare, coat]).engine();
        }
        e.woke_load = e.load();
        if !positive(e.weight.mass()) {
            return Err(invalid("invalid body mass"));
        }
        if self
            .foot
            .seat
            .as_ref()
            .is_some_and(|seat| seat.base >= e.bases.len())
        {
            return Err(invalid("missing body support"));
        }
        e.frail = self.frail;
        e.foot = self.foot;
        e.given = self.given;
        e.fall = self.fall;
        e.over = self.over;
        e.swim = self.swim;
        e.drags = self.drags;
        e.stands = self.stands;
        e.lain = self.lain;
        if let Some(age) = self.slept_for {
            let since = now
                .0
                .checked_sub(age)
                .filter(|&t| t <= now.0)
                .ok_or_else(|| invalid("invalid sleeping time"))?;
            e.slept = Some(oxel_systems::Time(since));
        }
        e.dig = self.dig;
        e.pit = self.pit;
        e.plate = self.plate;
        if e.dig.is_some() {
            e.cuts
                .get_or_init(|| Arc::new(Cuts::new(&e.solid, e.frame)));
        }
        Ok((e, self.body, self.asleep))
    }
}

fn capture(bodies: &Bodies, world: &Domain, slot: Slot) -> io::Result<Loose> {
    let yard = world.graph().look(&bodies.yard);
    let e = yard
        .entries
        .get(slot)
        .ok_or_else(|| invalid("missing body"))?;
    // Exhaustive on purpose. A new field must enter Loose, be rejected
    // here, or be rebuilt by Entry::new / install on the receiving side.
    let Entry {
        solid,
        foot,
        given,
        led,
        fall,
        over,
        swim,
        drags,
        stands,
        dig,
        pit,
        plate,
        ploughs,
        frail,
        lain,
        slept,
        coat,
        // Derived from the solid and coat.
        frame: _,
        weight: _,
        woke_load: _,
        round: _,
        drag: _,
        bases: _,
        cuts: _,
        // Reassigned from the group's ordered solver handles.
        bubble: _,
        handle: _,
    } = e;
    if led.is_some()
        || yard.held(slot)
        || *ploughs
        || yard.ties.iter().any(|(_, tie)| tie.ends.contains(&slot))
        || frail.as_ref().is_some_and(|f| f.root.is_some())
    {
        return Err(invalid("expected a free body"));
    }
    let loose = Loose {
        body: bodies
            .state(world, slot)
            .ok_or_else(|| invalid("missing pose"))?,
        asleep: yard.rests(slot),
        dig: dig.clone(),
        pit: *pit,
        plate: *plate,
        solver: None,
        solid: solid.clone(),
        coat: *coat,
        frail: frail.as_ref().map(|f| {
            Box::new(Frail {
                rod: f.rod.clone(),
                felt: f.felt,
                root: None,
                buried: f.buried,
            })
        }),
        foot: foot.clone(),
        given: *given,
        fall: *fall,
        over: *over,
        swim: swim.clone(),
        drags: *drags,
        stands: *stands,
        lain: *lain,
        slept_for: slept.map(|since| world.graph().now().0 - since.0),
    };
    loose.check()?;
    Ok(loose)
}

/// The undelivered part of the last blow, about the saved centre.
/// On restart the stand-in has no record of the previous centre. Apply
/// exactly the shift it would have made at the start of the next tick.
pub fn pending(bodies: &Bodies, world: &Domain, slot: Slot, at: Location) -> Push {
    let due = Time(world.graph().now().0 + 1);
    let mut push = world.graph().look(&world.ports().pushes).due(slot, 0, due);
    if let Some(guest) = world.graph().look(&bodies.yard).guests.get(slot) {
        for (turn, shift) in push.six[3..].iter_mut().zip(guest.shift_to(at)) {
            *turn += shift;
        }
    }
    push
}

fn solver(id: u32, yard: &Yard, external: &[Slot]) -> io::Result<Vec<u8>> {
    let home = &yard.bubbles[&id];
    // A session saves registered vehicles separately. Their temporary
    // colliders must never survive as extra vehicles on restart. Remove
    // them only from a copy, keeping the live contact graph untouched.
    let mut copy: engine::PhysicsWorld;
    let physics = if home.world.bodies.len() == home.members.len() {
        &home.world
    } else {
        let transient: Vec<_> = yard
            .guests
            .iter()
            .filter(|(slot, _)| external.contains(slot))
            .filter_map(|(_, guest)| guest.stand(id))
            .collect();
        if home.world.bodies.len() != home.members.len() + transient.len() {
            return Err(invalid("body group has guests"));
        }
        let snapshot = state::encode(*b"COPY", 1, &home.world)?;
        copy = state::decode(*b"COPY", 1, &snapshot)?;
        for handle in transient {
            copy.remove_body(handle)
                .ok_or_else(|| invalid("missing stand-in"))?;
        }
        &copy
    };
    let handles: Vec<_> = home
        .members
        .iter()
        .map(|&s| yard.entries.get(s).expect("member").handle)
        .collect();
    state::encode(
        *b"RAPI",
        VERSION,
        &(home.origin, handles, physics, &home.floor),
    )
}

pub fn encode(bodies: &Bodies, world: &Domain, slot: Slot) -> io::Result<Vec<u8>> {
    let mut row = capture(bodies, world, slot)?;
    if row.over != 0. || row.pit.is_some() || row.plate.is_some() || row.dig.is_some() {
        let yard = world.graph().look(&bodies.yard);
        let id = yard.entries.get(slot).expect("captured").bubble;
        if yard.bubbles[&id].members.len() != 1 {
            return Err(invalid("save contacting bodies together"));
        }
        row.solver = Some(solver(id, &yard, &[])?);
    }
    row.encode()
}

/// The identities in an encoded group, in the order returned by restore_group.
/// A host uses these to map fresh solver slots back onto persistent guest IDs.
pub fn group(bodies: &Bodies, world: &Domain, member: Slot) -> io::Result<Vec<Slot>> {
    let yard = world.graph().look(&bodies.yard);
    let e = yard
        .entries
        .get(member)
        .ok_or_else(|| invalid("missing member"))?;
    Ok(yard.bubbles[&e.bubble].members.clone())
}

/// A bubble in contact must be restored together. Rows follow slot order.
pub fn encode_group(bodies: &Bodies, world: &Domain, member: Slot) -> io::Result<Vec<u8>> {
    encode_group_with_movers(bodies, world, member, &[])
}

/// As [`encode_group`], when the caller saves these externally driven
/// bodies in their own rows and registers them again before the next step.
pub fn encode_group_with_movers(
    bodies: &Bodies,
    world: &Domain,
    member: Slot,
    external: &[Slot],
) -> io::Result<Vec<u8>> {
    let yard = world.graph().look(&bodies.yard);
    let e = yard
        .entries
        .get(member)
        .ok_or_else(|| invalid("missing member"))?;
    let home = &yard.bubbles[&e.bubble];
    let members = home.members.clone();
    let solver = solver(e.bubble, &yard, external)?;
    drop(yard);
    let rows = members
        .iter()
        .map(|&s| capture(bodies, world, s))
        .collect::<io::Result<Vec<_>>>()?;
    state::encode(*b"NEAR", VERSION, &(solver, rows))
}

pub fn restore_group(bodies: &Bodies, world: &mut Domain, bytes: &[u8]) -> io::Result<Vec<Slot>> {
    let (solver, rows): (Vec<u8>, Vec<Loose>) = state::decode(*b"NEAR", VERSION, bytes)?;
    install(bodies, world, &solver, rows)
}

fn install(
    bodies: &Bodies,
    world: &mut Domain,
    solver: &[u8],
    rows: Vec<Loose>,
) -> io::Result<Vec<Slot>> {
    let (origin, handles, physics, floor): (
        Location,
        Vec<engine::RigidBodyHandle>,
        engine::PhysicsWorld,
        Floor,
    ) = state::decode(*b"RAPI", VERSION, solver)?;
    if !floor.fits(&physics)
        || handles.len() != rows.len()
        || handles.len() != physics.bodies.len()
        || handles.is_empty()
    {
        return Err(invalid("incomplete body group"));
    }
    let mut seen = std::collections::HashSet::new();
    if !handles.iter().all(|h| seen.insert(*h)) || rows.iter().any(|r| r.solver.is_some()) {
        return Err(invalid("duplicate body or solver"));
    }
    let mut home = Bubble::with_solver(origin, physics);
    home.floor = floor;
    let mut entries = vec![];
    for (row, handle) in rows.into_iter().zip(handles) {
        let (mut e, body, asleep) = row.entry(world.graph().now())?;
        if home
            .world
            .bodies
            .get(handle)
            .is_none_or(|b| b.is_sleeping() != asleep)
            || e.pit
                .is_some_and(|pit| home.world.colliders.get(pit.collider).is_none())
            || e.plate
                .is_some_and(|p| home.world.colliders.get(p.collider).is_none())
        {
            return Err(invalid("missing contact or body"));
        }
        e.handle = handle;
        // Older snapshots moved the entire solver frame to the coated centre.
        let local = home.world.bodies[handle].local_center_of_mass();
        if !local.is_finite() {
            return Err(invalid("invalid body centre"));
        }
        if local != e.solver_weight().local_com {
            e.frame = (e.weight.local_com - local).to_array();
            e.bases = crate::seat::bases(&e.solid, e.frame);
            if e.dig.is_some() {
                e.cuts = Arc::new(Cuts::new(&e.solid, e.frame)).into();
            }
        }
        entries.push((e, body, asleep));
    }
    // Validate every member before publishing any of them to the graph.
    let mut assigned = vec![];
    let mut ids = vec![];
    for (e, body, asleep) in entries {
        let g = world.graph_mut();
        let slot = g.edit(&bodies.ports.bodies).enter(vec![body]);
        g.edit(&bodies.ports.pieces)
            .set(slot, e.solid.pieces_about(e.com()));
        let label = u128::from(slot.index());
        let old = home.world.bodies[e.handle].user_data as u32;
        let groups = crate::guest::body_groups(
            e.frail.as_ref().and_then(|f| f.rod.lane),
            e.root().is_some(),
            slot.index(),
        );
        let rebound = home.world.bodies[e.handle].user_data != label;
        if rebound {
            home.world.bodies[e.handle].user_data = label;
            home.floor.rebind(&mut home.world, old, slot.index());
        }
        let colliders: Vec<_> = home.world.bodies[e.handle].colliders().to_vec();
        for ch in colliders {
            if home.world.colliders[ch].collision_groups() != groups {
                home.world.colliders[ch].set_collision_groups(groups);
            }
        }
        let private = crate::guest::private_ground(slot.index());
        if let Some(p) = &e.pit {
            if rebound {
                home.world.colliders[p.collider].user_data = floor::Part::Pit(slot.index()).data();
            }
            if home.world.colliders[p.collider].collision_groups() != private {
                home.world.colliders[p.collider].set_collision_groups(private);
            }
        }
        if let Some(p) = &e.plate {
            if rebound {
                home.world.colliders[p.collider].user_data =
                    floor::Part::Plate(slot.index()).data();
            }
            if home.world.colliders[p.collider].collision_groups() != private {
                home.world.colliders[p.collider].set_collision_groups(private);
            }
        }
        if !asleep {
            world.hold(body.at);
        }
        ids.push(slot);
        assigned.push((slot, e, body, asleep));
    }
    world
        .graph_mut()
        .edit(&bodies.yard)
        .restore_group(home, assigned);
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sleeping_crate_a_thrown_rock_and_a_snapped_pole() -> io::Result<()> {
        let mut world = Domain::new_empty(oxel_ground::TestBed::default());
        let bodies = Bodies::join(&mut world);
        let pose = Pose::at(Location::at_cell(1 << 60, -900));
        let wood = Solid::new(Shape::cuboid([0.5; 3]), 420.);
        let rock = Part::new(
            Shape::Hull {
                points: vec![[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            },
            2700.,
        );
        let stone = Solid::of([rock.clone(), rock.at([0., -1., 0.]).ballast()]);
        let rod = Rod::new(Stuff::WOOD, Section::round(0.08), 7.).marked(11);
        let piece = rod.cut(2.)[1].clone();
        let ids = [
            bodies.lay(&mut world, wood, pose, false),
            bodies.throw(&mut world, stone, pose, [6., 0., 1.], [-0., 2., 3.]),
            bodies.add_rod(&mut world, piece.clone(), pose),
        ];
        let mut fresh = Domain::new_empty(oxel_ground::TestBed::default());
        let other = Bodies::join(&mut fresh);
        for slot in ids {
            let row = encode(&bodies, &world, slot)?;
            let id = Loose::decode(&row)?.restore(&other, &mut fresh)?;
            assert_eq!(other.rests(&fresh, id), bodies.rests(&world, slot));
            assert_eq!(encode(&other, &fresh, id)?, row);
        }
        assert_eq!(*other.rods(&fresh).next().unwrap().1, piece);
        Ok(())
    }

    #[test]
    fn restore_during_contact_without_restarting_the_sleep_clock() -> io::Result<()> {
        let make = || {
            let mut w = Domain::new_box(
                |_: [f64; 2]| oxel_ground::Column::default(),
                [[-2.25; 2], [2.25; 2]],
            );
            let b = Bodies::join(&mut w);
            let k = b.add(
                &mut w,
                Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 400.),
                Pose::at(Location::new(1.3, 1.5, 0.7)),
            );
            (w, b, k)
        };
        let (mut run, a, i) = make();
        let (mut new, b, j) = make();
        let step = |w: &mut Domain| w.step_empty(oxel_systems::TICK, Location::ZERO);
        for _ in 0..55 {
            step(&mut run);
            step(&mut new);
        }
        assert!(!a.rests(&run, i));
        let data = encode(&a, &run, i)?;
        assert!(b.remove(&mut new, j));
        let j = Loose::decode(&data)?.restore(&b, &mut new)?;
        for _ in 0..120 {
            step(&mut run);
            step(&mut new);
            assert_eq!(a.state(&run, i), b.state(&new, j));
            assert_eq!(a.rests(&run, i), b.rests(&new, j));
        }
        assert!(a.rests(&run, i));
        Ok(())
    }

    #[test]
    fn stacked_crates_share_their_solver() -> io::Result<()> {
        let make = || {
            let mut w = Domain::new_box(
                |_: [f64; 2]| oxel_ground::Column::default(),
                [[-2.25; 2], [2.25; 2]],
            );
            let b = Bodies::join(&mut w);
            (w, b)
        };
        let (mut run, a) = make();
        let (mut new, b) = make();
        let ids = [1.5, 2.2].map(|y| {
            a.add(
                &mut run,
                Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 400.),
                Pose::at(Location::new(1.3, y, 0.7)),
            )
        });
        let step = |w: &mut Domain| w.step_empty(oxel_systems::TICK, Location::ZERO);
        for _ in 0..55 {
            step(&mut run);
            step(&mut new);
        }
        assert!(encode(&a, &run, ids[0]).is_err());
        let data = encode_group(&a, &run, ids[0])?;
        let restored = restore_group(&b, &mut new, &data)?;
        assert_eq!(restored.len(), 2);
        for _ in 0..120 {
            step(&mut run);
            step(&mut new);
            for (i, &j) in ids.iter().zip(&restored) {
                assert_eq!(a.state(&run, *i), b.state(&new, j));
                assert_eq!(a.rests(&run, *i), b.rests(&new, j));
            }
        }
        Ok(())
    }
}
