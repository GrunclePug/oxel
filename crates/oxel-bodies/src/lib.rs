//! Any number of rigid bodies that share the ground, the water and each other.
//!
//! ```
//! use oxel_ground::{Column, Domain, Location};
//! use oxel_bodies::{Bodies, Pose, Shape, Solid};
//!
//! let sand = |_: [f64; 2]| Column { soil: [0., 0.5, 0., 0.], ..Column::default() };
//! let mut world = Domain::new_box(sand, [[0., -2.], [4., 2.]]);
//! let bodies = Bodies::join(&mut world);
//! let wood = Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 300.);
//! let crate_ = bodies.add(&mut world, wood, Pose::at(Location::new(2., 1., 0.)));
//! bodies.push(&mut world, crate_, Location::new(2., 1., 0.), [40., 0., 0.]); // N s
//! for _ in 0..180 {
//!     world.step_empty(1. / 60., Location::ZERO);
//! }
//! let [x, y, _] = bodies.pose(&world, crate_).unwrap().at.relative_to(Location::ZERO);
//! assert!(x > 2.1 && y < 0.31 && bodies.rests(&world, crate_));
//! ```
//!
//! Bodies are one system in the ticks of a [`Domain`], right before the pickup.
//! Inside a tick they take steps of 1/240 s. Other systems see them in
//! [`Ports::bodies`] and push them through [`Ports::pushes`], next to the pickup
//! and in the same way. What rests on ground that rests costs nothing until
//! something moves it.
//!
//! The engine is [Rapier](https://rapier.rs) in f64. It never sees plain metres
//! from the origin of a world: bodies that can meet share a bubble with an
//! origin of its own.
mod bubble;
pub mod bumps;
mod collision;
mod dig;
mod floor;
mod friction;
mod grip;
mod guest;
mod impact;
mod inertia;
mod joint;
mod obstacles;
mod press;
mod rod;
mod seat;
mod snap;
mod solid;
pub mod state;
mod tuning;
mod water;
mod yard;
pub use friction::{Surface, friction};
pub use grip::Grip;
pub use impact::{Impact, ImpactMaterial};
pub use joint::Joint;
pub use rapier3d_f64 as rapier;
pub use rod::{Foot, Rod, Section, Stuff};
pub use solid::{Part, Shape, Solid};
pub use tuning::Motion;

use oxel_ground::{Domain, Location};
use oxel_systems::math::{IDENTITY, Y, rotate, scale, turn};
use oxel_systems::{
    Body, Port, Ports, Push, Quat, Slot, Span, Step, Time, Vec3,
    skin::{Media, Skin},
};
use rod::{Frail, Root};
use std::sync::Arc;
use yard::Yard;

/// Where the origin of a [`Solid`] is and how its axes lie.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub at: Location,
    pub turn: Quat,
}
impl Pose {
    pub fn at(at: Location) -> Self {
        Self { at, turn: IDENTITY }
    }
    /// Turned by so many radians about an axis of unit length.
    pub fn turned(self, axis: Vec3, radians: f64) -> Self {
        Self {
            turn: oxel_systems::math::compose(turn(axis, radians), self.turn),
            ..self
        }
    }
}

/// A joint between two bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Link(pub(crate) Slot);

/// The bodies of one [`Domain`]. Clones speak of the same bodies.
#[derive(Clone)]
pub struct Bodies {
    yard: Port<Yard>,
    ports: Ports,
}

impl Bodies {
    /// Let a world have bodies. Do it once.
    ///
    /// They run into all that has [`Pieces`](oxel_systems::pieces::Pieces) under its slot
    /// in [`Ports::pieces`], whoever moves it: the pickup, a boat, somebody on foot. And
    /// those run into each other. Its mass is what [`Body::mobility`] says. What it gets is
    /// in [`Ports::pushes`] when its owner has their turn in the same tick, for which they
    /// need a rank after [`Domain::TOUCH`]. They take it at the start of that, or the body
    /// ends up inside what it hit. Ground and water it has to meet by itself.
    ///
    /// # Panics
    /// If it has them already.
    pub fn join(world: &mut Domain) -> Self {
        let (ports, ground) = (world.ports(), world.ground());
        let graph = world.graph_mut();
        let yard = graph.port("yard", "", Yard::default());
        graph.add("bodies", Step::new(0), |w| {
            w.rank(Domain::TOUCH);
            yard::system(w, &yard, &ports, &ground)
        });
        graph.add("bodies_wheels", Step::new(0), |w| {
            w.rank(Domain::MEET + 1);
            yard::follow(w, &yard, &ports, &ground)
        });
        Self { yard, ports }
    }
    /// Contact and motion settings for this world.
    pub fn params(&self, world: &mut Domain, to: &mut oxel_systems::params::Walk<'_>) {
        use oxel_systems::params::Params;
        let mut yard = world.graph_mut().edit(&self.yard);
        yard.friction.params(to);
        to.group("motion", |to| yard.motion.params(to));
    }
    /// Put a body at rest somewhere. It has the same slot in [`Ports::bodies`].
    pub fn add(&self, world: &mut Domain, solid: Solid, pose: Pose) -> Slot {
        self.throw(world, solid, pose, [0.; 3], [0.; 3])
    }
    /// The same with a velocity in m/s of its centre of mass and a spin in rad/s.
    pub fn throw(
        &self,
        world: &mut Domain,
        solid: Solid,
        pose: Pose,
        velocity: Vec3,
        spin: Vec3,
    ) -> Slot {
        self.enter(world, (solid, None), pose, velocity, spin)
    }
    fn enter(
        &self,
        world: &mut Domain,
        (solid, frail): (Solid, Option<Frail>),
        pose: Pose,
        velocity: Vec3,
        spin: Vec3,
    ) -> Slot {
        let graph = world.graph_mut();
        let slot = graph.edit(&self.ports.bodies).enter(vec![Body::default()]);
        graph.edit(&self.ports.pieces).set(slot, solid.pieces());
        let pull = graph.look(&self.ports.gravity).down(pose.at, graph.now());
        let body = graph
            .edit(&self.yard)
            .add(slot, (solid, frail), pose, velocity, spin, pull);
        graph.edit(&self.ports.bodies).set(slot, vec![body]);
        // Its first step already meets the ground and the water there.
        world.hold(body.at);
        slot
    }
    /// Lay a rod somewhere that breaks when too much bends it. What breaks off is a body of
    /// its own, see [`Self::rods`].
    pub fn add_rod(&self, world: &mut Domain, rod: impl Into<Arc<Rod>>, pose: Pose) -> Slot {
        let rod = rod.into();
        let solid = rod.solid(None);
        self.enter(
            world,
            (solid, Some(Frail::new(rod))),
            pose,
            [0.; 3],
            [0.; 3],
        )
    }
    /// The same for one that has been there for long, such as a rail between two posts. It
    /// sleeps until something moves it. [`Self::tie`] holds it where it is.
    pub fn lay_rod(&self, world: &mut Domain, rod: impl Into<Arc<Rod>>, pose: Pose) -> Slot {
        let rod = rod.into();
        let solid = rod.solid(None);
        let graph = world.graph_mut();
        let slot = graph.edit(&self.ports.bodies).enter(vec![Body::default()]);
        graph.edit(&self.ports.pieces).set(slot, solid.pieces());
        let body = (graph.edit(&self.yard)).hang(slot, solid, Frail::new(rod), pose);
        graph.edit(&self.ports.bodies).set(slot, vec![body]);
        slot
    }
    /// Drive a rod into the ground at a place, so many metres deep. `turn` leads from
    /// upright to how it leans. The soil holds it as well as it can.
    pub fn plant(
        &self,
        world: &mut Domain,
        rod: impl Into<Arc<Rod>>,
        at: Location,
        deep: f64,
        turn: Quat,
    ) -> Slot {
        let rod = rod.into();
        let here = world.sample(at);
        let up = rotate(turn, Y);
        let mut top = at;
        top.local[1] = here.height;
        let [low, high] = rod.span;
        let line = low + deep;
        let toe = top.translated(scale(up, -deep));
        let depth = deep * up[1];
        let most = rod::bears(&world.soil_at(at), here.snow, depth, rod.wide());
        let solid = rod.solid(Some(line + 0.01));
        let mut frail = Frail::new(rod.clone());
        frail.root = Some(Root {
            toe,
            rest: rapier::math::Rotation::from_array(turn),
            line,
            most,
            stiff: rod::stiffness(&rod, high - line, most),
            socket: rapier::prelude::RigidBodyHandle::invalid(),
            joint: rapier::prelude::ImpulseJointHandle::invalid(),
        });
        // The origin of a rod need not be its end.
        let pose = Pose {
            at: toe.translated(scale(up, -low)),
            turn,
        };
        self.enter(world, (solid, Some(frail)), pose, [0.; 3], [0.; 3])
    }
    /// All rods and parts of rods.
    pub fn rods<'a>(&self, world: &'a Domain) -> impl Iterator<Item = (Slot, Arc<Rod>)> + 'a {
        let yard = world.graph().look(&self.yard);
        yard.rods().collect::<Vec<_>>().into_iter()
    }
    /// Another number whenever a rod has moved, broken, come or left.
    pub fn stirs(&self, world: &Domain) -> u64 {
        world.graph().look(&self.yard).stirs
    }
    /// Whether the ground holds it by its foot.
    pub fn stands(&self, world: &Domain, body: Slot) -> bool {
        world.graph().look(&self.yard).stands(body)
    }
    /// Put a body where it has lain for long, such as a rock. It sleeps until something
    /// moves it, and the ground under it has the form of the side that faces down. So
    /// hundreds of them do not have to settle first. With `fixed` nothing ever moves it, as
    /// if somebody [led](Self::lead) it nowhere: the wall of a quay.
    pub fn lay(&self, world: &mut Domain, solid: Solid, pose: Pose, fixed: bool) -> Slot {
        let graph = world.graph_mut();
        let slot = graph.edit(&self.ports.bodies).enter(vec![Body::default()]);
        graph.edit(&self.ports.pieces).set(slot, solid.pieces());
        let body = graph.edit(&self.yard).lay(slot, solid, pose, fixed);
        graph.edit(&self.ports.bodies).set(slot, vec![body]);
        slot
    }
    /// Take it out of the world, with its joints. False if it had left.
    pub fn remove(&self, world: &mut Domain, body: Slot) -> bool {
        let graph = world.graph_mut();
        if !graph.edit(&self.yard).remove(body) {
            return false;
        }
        graph.edit(&self.ports.bodies).leave(body);
        graph.edit(&self.ports.pushes).leave(body);
        graph.edit(&self.ports.skins).leave(body);
        graph.edit(&self.ports.pieces).leave(body);
        true
    }
    /// The same for one that nobody is near enough to see. The water that was taken out of the
    /// world to make room for it comes back, so that it leaves no wave.
    pub fn put_away(&self, world: &mut Domain, body: Slot) -> bool {
        let yard = world.graph().look(&self.yard);
        let room = yard
            .displaced(body)
            .map(|(holds, took)| (holds.to_vec(), took));
        drop(yard);
        if let Some((holds, took)) = room {
            world.put_away(&holds, took);
        }
        self.remove(world, body)
    }
    /// Let the shape of a body decide what the ground does with it. It cuts in with
    /// its edges, sinks, heaps up soil ahead of it and leaves a furrow, where others
    /// stand on what is below them. For a spade, a stake, an anchor or the blade of a
    /// plough. No face of its skin is longer than `pitch` m. False if it had left.
    pub fn plough(&self, world: &mut Domain, body: Slot, pitch: f64) -> bool {
        let graph = world.graph_mut();
        let Some(form) = graph.edit(&self.yard).plough(body, pitch) else {
            return false;
        };
        // Water and air have laws of their own here.
        let asks = Media {
            ground: true,
            water: false,
            air: false,
        };
        graph.edit(&self.ports.skins).set(
            body,
            Skin {
                asks,
                ..Skin::of(form)
            },
        );
        true
    }
    /// Give it an impulse in N s at a point. It wakes a body at rest. For a force
    /// that lasts, add a system that gives to [`Ports::pushes`].
    pub fn push(&self, world: &mut Domain, body: Slot, at: Location, impulse: Vec3) {
        let graph = world.graph_mut();
        let Some(seen) = graph.look(&self.ports.bodies).last(body).map(|b| b[0]) else {
            return;
        };
        let from = graph.now();
        let push = Push::at(seen.at.chart, at.relative_to(seen.at), impulse);
        graph.edit(&self.ports.pushes).give(
            body,
            0,
            push,
            Span {
                from,
                to: Time(from.0 + 1),
            },
        );
    }
    /// Update the coat weight on a body, in the axes of its [`Solid`]: kg, first moment in
    /// kg m and second moments `xx, yy, zz, xy, yz, zx` in kg m². Shifts mass, centre of mass
    /// and inertia without moving the body in the world.
    pub fn weigh(&self, world: &mut Domain, body: Slot, kg: f64, first: Vec3, second: [f64; 6]) {
        let graph = world.graph_mut();
        let updated = graph.edit(&self.yard).weigh(body, kg, first, second);
        if let Some((pieces, shown)) = updated {
            graph.edit(&self.ports.pieces).set(body, pieces);
            graph.edit(&self.ports.bodies).set(body, vec![shown]);
        }
    }
    /// Let a body go its way at this velocity in m/s and spin in rad/s, whatever
    /// pushes it, as if its mass were endless: a lift, a carriage in a test rig.
    /// `None` lets go of it. False if it had left.
    pub fn lead(&self, world: &mut Domain, body: Slot, twist: Option<[Vec3; 2]>) -> bool {
        let twist = twist.map(|[[x, y, z], [a, b, c]]| [x, y, z, a, b, c]);
        world.graph_mut().edit(&self.yard).lead(body, twist)
    }
    /// Let somebody that others move, who has [`Pieces`](oxel_systems::pieces::Pieces) under
    /// this slot, hold a body with their hands, or let go of what they hold. Say anew in every
    /// tick where the hands are. What it takes comes to them as every push does. False if
    /// the body had left.
    pub fn grip(&self, world: &mut Domain, who: Slot, grip: Option<Grip>) -> bool {
        world.graph_mut().edit(&self.yard).grip(who, grip)
    }
    /// What somebody holds. None once it has left the world.
    pub fn gripped(&self, world: &Domain, who: Slot) -> Option<Grip> {
        world.graph().look(&self.yard).gripped(who)
    }
    /// Where the origin of the solid is, and its axes.
    pub fn pose(&self, world: &Domain, body: Slot) -> Option<Pose> {
        let graph = world.graph();
        let seen = graph.look(&self.ports.bodies).last(body)?[0];
        let com = graph.look(&self.yard).solid(body)?.1;
        let at = seen.at.translated(solid::origin([0.; 3], seen.turn, com));
        Some(Pose {
            at,
            turn: seen.turn,
        })
    }
    /// Its centre of mass, its axes, how it moves and how it answers a push.
    pub fn state(&self, world: &Domain, body: Slot) -> Option<Body> {
        Some(world.graph().look(&self.ports.bodies).last(body)?[0])
    }
    /// All of them.
    pub fn slots(&self, world: &Domain) -> Vec<Slot> {
        world.graph().look(&self.yard).slots().collect()
    }
    /// The same, for a picture.
    pub fn poses(&self, world: &Domain) -> Vec<(Slot, Pose)> {
        let all: Vec<_> = world.graph().look(&self.yard).slots().collect();
        all.into_iter()
            .filter_map(|slot| Some((slot, self.pose(world, slot)?)))
            .collect()
    }
    /// What it is made of.
    pub fn solid(&self, world: &Domain, body: Slot) -> Option<Solid> {
        world
            .graph()
            .look(&self.yard)
            .solid(body)
            .map(|(solid, _)| solid.clone())
    }
    /// Whether it sleeps and costs nothing.
    pub fn rests(&self, world: &Domain, body: Slot) -> bool {
        world.graph().look(&self.yard).rests(body)
    }
    /// Report blows closing faster than this many m/s at the point of contact.
    /// Pass `None` to stop listening and clear the last tick. Off by default.
    pub fn report_impacts(&self, world: &mut Domain, min_speed: Option<f64>) {
        let mut yard = world.graph_mut().edit(&self.yard);
        match min_speed {
            Some(speed) => {
                yard.impacts.get_or_insert_with(Default::default).min_speed = speed.max(0.)
            }
            None => yard.impacts = None,
        }
    }
    /// Up to 32 of the strongest blows in the last tick after enabling
    /// [reports](Self::report_impacts). Largest impulse times closing speed
    /// first. Drop the slice before changing the world.
    pub fn impacts<'a>(
        &'a self,
        world: &'a Domain,
    ) -> impl std::ops::Deref<Target = [Impact]> + 'a {
        struct Hits<'a>(std::sync::RwLockReadGuard<'a, Yard>);
        impl std::ops::Deref for Hits<'_> {
            type Target = [Impact];
            fn deref(&self) -> &[Impact] {
                self.0.impacts.as_ref().map_or(&[], |hits| &hits.all)
            }
        }
        Hits(world.graph().look(&self.yard))
    }
    /// How many are awake.
    pub fn awake(&self, world: &Domain) -> usize {
        world.graph().look(&self.yard).awake()
    }
    /// Add those to a list that were awake in the last tick. Nobody looks at the others.
    pub fn moved(&self, world: &Domain, into: &mut Vec<Slot>) {
        into.extend(world.graph().look(&self.yard).moved());
    }
    /// Join two bodies. The frames of the joint are in the axes of their solids.
    ///
    /// # Panics
    /// If one of them has left.
    pub fn link(&self, world: &mut Domain, a: Slot, b: Slot, joint: Joint) -> Link {
        world.graph_mut().edit(&self.yard).link(a, b, joint, true)
    }
    /// The same for two that have held together for long. Who sleeps sleeps on. A
    /// [ball](Joint::ball) bends the rods that it holds, and breaks under what they feel
    /// there.
    ///
    /// # Panics
    /// If one of them has left.
    pub fn tie(&self, world: &mut Domain, a: Slot, b: Slot, joint: Joint) -> Link {
        world.graph_mut().edit(&self.yard).link(a, b, joint, false)
    }
    /// False if it had broken or left with a body.
    pub fn unlink(&self, world: &mut Domain, link: Link) -> bool {
        world.graph_mut().edit(&self.yard).unlink(link)
    }
    /// Whether a joint still holds.
    pub fn holds(&self, world: &Domain, link: Link) -> bool {
        world.graph().look(&self.yard).holds(link)
    }
}

#[cfg(test)]
mod coat_tests {
    use super::*;
    use oxel_ground::Column;

    #[test]
    fn a_coat_moves_the_balance_point_without_recutting_the_box() {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            height: -3.,
            water_level: Some(0.),
            ..Column::default()
        });
        let bodies = Bodies::join(&mut world);
        let slot = bodies.add(
            &mut world,
            Solid::new(Shape::cuboid([0.5; 3]), 350.),
            Pose::at(Location::ZERO).turned(Y, 0.3),
        );
        world.step_empty(oxel_systems::TICK, Location::ZERO);
        let ends = |world: &Domain| {
            let yard = world.graph().look(&bodies.yard);
            let entry = yard.entries.get(slot).unwrap();
            let cuts = entry.cuts.get().expect("a wet box keeps its slices");
            let body = bodies.state(world, slot).unwrap();
            let engine = &yard.bubbles[&entry.bubble].world.bodies[entry.handle];
            cuts.placed(1, water::Motion::of(engine))
                .into_iter()
                .map(|s| body.at.translated(s.low))
                .collect::<Vec<_>>()
        };
        let before = ends(&world);
        assert!(!before.is_empty());
        for kg in [35., 7., 0.] {
            bodies.weigh(
                &mut world,
                slot,
                kg,
                [0.5 * kg, 0., 0.],
                [0.25 * kg, 0., 0., 0., 0., 0.],
            );
            let after = ends(&world);
            assert_eq!(before.len(), after.len());
            for (a, b) in before.iter().zip(after) {
                assert!(oxel_systems::math::norm(a.relative_to(b)) < 1e-10);
            }
        }
    }

    #[test]
    fn a_coated_box_keeps_its_skin_when_the_solver_is_restored() -> std::io::Result<()> {
        let mut world = Domain::new_empty(oxel_ground::TestBed::default());
        let bodies = Bodies::join(&mut world);
        let slot = bodies.throw(
            &mut world,
            Solid::new(Shape::cuboid([0.5; 3]), 350.),
            Pose::at(Location::new(0., 2., 0.)),
            [0.; 3],
            [0., 0., 2.],
        );
        bodies.weigh(
            &mut world,
            slot,
            35.,
            [17.5, 0., 0.],
            [8.75, 0., 0., 0., 0., 0.],
        );
        world.step_empty(oxel_systems::TICK, Location::ZERO);
        let data = state::encode(&bodies, &world, slot)?;
        let mut fresh = Domain::new_empty(oxel_ground::TestBed::default());
        let other = Bodies::join(&mut fresh);
        let copy = state::Loose::decode(&data)?.restore(&other, &mut fresh)?;
        let offset = |w: &Domain, b: &Bodies, id| {
            w.graph()
                .look(&b.ports.pieces)
                .get(id)
                .unwrap()
                .iter()
                .next()
                .unwrap()
                .at
        };
        assert_eq!(offset(&world, &bodies, slot), offset(&fresh, &other, copy));
        for kg in [7., 0.] {
            for (w, b, id) in [(&mut world, &bodies, slot), (&mut fresh, &other, copy)] {
                b.weigh(
                    w,
                    id,
                    kg,
                    [kg * 0.5, 0., 0.],
                    [kg * 0.25, 0., 0., 0., 0., 0.],
                );
                w.step_empty(oxel_systems::TICK, Location::ZERO);
            }
            assert_eq!(bodies.state(&world, slot), other.state(&fresh, copy));
        }
        Ok(())
    }

    #[test]
    fn a_coat_does_not_move_a_weld_on_the_box() {
        for already_wet in [false, true] {
            let mut world = Domain::new_empty(oxel_ground::TestBed::default());
            let bodies = Bodies::join(&mut world);
            let [a, b] = [0., 1.].map(|x| {
                bodies.add(
                    &mut world,
                    Solid::new(Shape::cuboid([0.5; 3]), 350.),
                    Pose::at(Location::new(x, 5., 0.)),
                )
            });
            let coat = |w: &mut Domain| {
                bodies.weigh(w, a, 35., [17.5, 0., 0.], [8.75, 0., 0., 0., 0., 0.]);
            };
            if already_wet {
                coat(&mut world);
            }
            bodies.link(&mut world, a, b, Joint::weld([0.5, 0., 0.], [-0.5, 0., 0.]));
            if !already_wet {
                coat(&mut world);
            }
            for _ in 0..12 {
                world.step_empty(oxel_systems::TICK, Location::ZERO);
                let at = |id| bodies.pose(&world, id).unwrap().at;
                let gap = at(b).relative_to(at(a))[0] - 1.;
                assert!(gap.abs() < 1e-6, "change of distance at the weld {gap} m");
            }
        }
    }

    #[test]
    fn coat_weight_shifts_mass_com_inertia_and_draught() {
        let pool = |_: [f64; 2]| Column {
            height: -3.,
            water_level: Some(0.),
            ..Column::default()
        };
        let mut world = Domain::new_empty(pool);
        let bodies = Bodies::join(&mut world);
        let crate_solid = Solid::new(Shape::cuboid([0.5, 0.5, 0.5]), 300.);
        let clean = bodies.add(
            &mut world,
            crate_solid.clone(),
            Pose::at(Location::new(-3., 0., 0.)),
        );
        let muddy = bodies.add(&mut world, crate_solid, Pose::at(Location::new(3., 0., 0.)));

        let before_pose = bodies.pose(&world, muddy).unwrap();
        let before_state = bodies.state(&world, muddy).unwrap();

        // 150 kg of mud stuck to the +X side (0.5, 0, 0) of the crate.
        let kg = 150.;
        bodies.weigh(
            &mut world,
            muddy,
            kg,
            [kg * 0.5, 0., 0.],
            [kg * 0.25, 0., 0., 0., 0., 0.],
        );

        let after_pose = bodies.pose(&world, muddy).unwrap();
        let after_state = bodies.state(&world, muddy).unwrap();
        // Solid origin stays put in world space while COM and mobility shift.
        let drift = oxel_systems::math::norm(after_pose.at.relative_to(before_pose.at));
        assert!(
            drift < 1e-9,
            "weigh must not teleport the solid: drift={drift}"
        );
        assert!(after_state.mobility[0][0] < before_state.mobility[0][0] * 0.75);

        for _ in 0..240 {
            world.step_empty(1. / 60., Location::ZERO);
        }
        let clean_pose = bodies.pose(&world, clean).unwrap();
        let muddy_pose = bodies.pose(&world, muddy).unwrap();
        assert!(
            muddy_pose.at.local[1] < clean_pose.at.local[1] - 0.1,
            "muddy crate should float lower: clean={}, muddy={}",
            clean_pose.at.local[1],
            muddy_pose.at.local[1]
        );
        // +X side is heavier, so local +X dips downward in world space.
        let right_world = rotate(muddy_pose.turn, [1., 0., 0.]);
        assert!(
            right_world[1] < -0.15,
            "mud on +X side should tilt crate: +X_y={}",
            right_world[1]
        );
    }
}
