//! Any number of rigid bodies that share the ground, the water and each other.
//!
//! ```
//! use terrain::{Column, Domain, Location};
//! use terrain_bodies::{Bodies, Pose, Shape, Solid};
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
mod dig;
mod floor;
mod guest;
mod inertia;
mod joint;
mod press;
mod seat;
mod solid;
mod water;
mod yard;
pub use joint::Joint;
pub use rapier3d_f64 as rapier;
pub use solid::{Part, Shape, Solid};

use terrain::{Domain, Location};
use terrain_systems::math::{IDENTITY, turn};
use terrain_systems::{
    Body, Port, Ports, Push, Quat, Slot, Span, Step, Time, Vec3,
    skin::{Media, Skin},
};
use yard::Yard;

/// Where the origin of a [`Solid`] is and how its axes lie.
#[derive(Clone, Copy, Debug, PartialEq)]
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
            turn: terrain_systems::math::compose(turn(axis, radians), self.turn),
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
    /// Let a world have bodies. Do it once. If it has the pickup, they run into it
    /// and it into them.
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
        let bodies = Self { yard, ports };
        if world
            .graph()
            .look(&bodies.ports.bodies)
            .last(Domain::PICKUP)
            .is_some()
        {
            bodies.meet(world, Domain::PICKUP, Self::pickup());
        }
        bodies
    }
    /// What is solid of the reference pickup, about its centre of mass: its shell, and
    /// its wheels where they are when it stands.
    pub fn pickup() -> Solid {
        guest::pickup()
    }
    /// Let these bodies run into one that another system moves under this slot of
    /// [`Ports::bodies`]: a boat, somebody on foot. It runs into others of its kind
    /// too, the pickup among them. The origin of the solid is the centre of mass
    /// there. Its mass is what [`Body::mobility`] says. What it gets is in
    /// [`Ports::pushes`] when its owner has their turn in the same tick, for which they
    /// need a rank after [`Domain::TOUCH`]. They take it at the start of that, or the
    /// body ends up inside what it hit. Ground and water it has to meet by itself. Call
    /// it again when its form or its centre of mass has changed.
    pub fn meet(&self, world: &mut Domain, body: Slot, solid: Solid) {
        world.graph_mut().edit(&self.yard).host(body, solid);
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
        let graph = world.graph_mut();
        let slot = graph.edit(&self.ports.bodies).enter(vec![Body::default()]);
        let body = graph
            .edit(&self.yard)
            .add(slot, solid, pose, velocity, spin);
        graph.edit(&self.ports.bodies).set(slot, vec![body]);
        // Its first step already meets the ground and the water there.
        world.hold(body.at);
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
        true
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
    /// Let a body go its way at this velocity in m/s and spin in rad/s, whatever
    /// pushes it, as if its mass were endless: a lift, a carriage in a test rig.
    /// `None` lets go of it. False if it had left.
    pub fn lead(&self, world: &mut Domain, body: Slot, twist: Option<[Vec3; 2]>) -> bool {
        let twist = twist.map(|[[x, y, z], [a, b, c]]| [x, y, z, a, b, c]);
        world.graph_mut().edit(&self.yard).lead(body, twist)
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
    /// How many are awake.
    pub fn awake(&self, world: &Domain) -> usize {
        world.graph().look(&self.yard).awake()
    }
    /// Join two bodies. The frames of the joint are in the axes of their solids.
    ///
    /// # Panics
    /// If one of them has left.
    pub fn link(&self, world: &mut Domain, a: Slot, b: Slot, joint: Joint) -> Link {
        world.graph_mut().edit(&self.yard).link(a, b, joint)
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
