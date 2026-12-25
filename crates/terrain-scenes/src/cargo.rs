//! A crate on the bed of the pickup, loose and under a strap. The road, the
//! tyres, the springs, the friction on the bed and the webbing all have to be
//! right before it stays where it is.
use crate::skin;
use crate::{
    scene::{Body, Graph, Scene, View},
    tick, ticks,
};
use glam::DVec3 as V;
use terrain::systems::math::*;
use terrain::{
    Column, Controls, Domain, Location,
    systems::{Slot, Vec3},
};
use terrain_bodies::{Bodies, Pose, Shape, Solid};
use terrain_bolts::mesh;
use terrain_vehicle::rigid::HULL_BOXES;

pub const G: f64 = 9.81;
pub const HALF: Vec3 = [0.4, 0.25, 0.3];
pub const LOAD: f64 = 200.;
pub const PICKUP: f64 = 1650.;
/// Where along the pickup the crate is put on its bed, m.
pub const PUT: f64 = -1.75;
/// How high the bed is there, in the axes of the pickup, m.
pub fn bed() -> f64 {
    let under = HULL_BOXES.iter().filter(|[low, high]| {
        [0, 2]
            .into_iter()
            .zip([0., PUT])
            .all(|(k, at)| low[k] <= at && at <= high[k])
    });
    under.map(|[_, high]| high[1]).fold(f64::MIN, f64::max)
}
/// Sawn timber packages on painted steel, by tilting: 0.43 to 0.48 in three
/// repeats (MariTerm 2008, Practical Tests with Timber Deck Cargoes).
pub const RUB: f64 = 0.46;
/// How far up the webbing goes on both sides, as the sine of its angle.
pub const STEEP: f64 = 0.73;
pub fn brake() -> Controls {
    Controls {
        brake: true,
        ..Controls::default()
    }
}
pub fn gas() -> Controls {
    Controls {
        throttle: 1.,
        ..Controls::default()
    }
}
/// A band of polyester from one side of the bed over the crate to the other. It
/// runs freely over the edges, so it pulls as hard on both sides.
#[derive(Clone)]
pub struct Strap {
    /// Where it is hooked in, in the axes of the pickup.
    pub hooks: [Vec3; 2],
    /// Over which edges of the crate it runs, in its axes.
    pub edges: [Vec3; 2],
    /// Its length when it hangs loose, m.
    pub long: f64,
    pub was: Option<f64>,
}
/// N/m: 5 kN stretch the 2.1 m by the 7 % that EN 12195-2 allows.
pub const STIFF: f64 = 5e3 / (0.07 * 2.1);
/// N s/m. Webbing gives back about two thirds of the work.
pub const DAMPS: f64 = 600.;
/// The pickup is in the world, and this is on it.
pub struct Cargo {
    pub bodies: Bodies,
    pub load: Slot,
    pub strap: Option<Strap>,
}
pub fn span(ends: &[[Location; 2]; 2]) -> f64 {
    ends.iter().map(|[a, b]| norm(b.relative_to(*a))).sum()
}
impl Cargo {
    /// Parked for two seconds on asphalt with this height, with the crate put on.
    pub fn new(height: impl Fn([f64; 2]) -> f64 + Send + Sync + 'static) -> (Domain, Self) {
        let mut world = Domain::new_with_pickup(move |at: [f64; 2]| Column {
            height: height(at),
            hardness: 1.,
            joints: 0.,
            asphalt: 1.,
            ..Column::default()
        });
        let bodies = Bodies::join(&mut world);
        (0..ticks(2.)).for_each(|_| world.step(tick(), brake()));
        // Two bodies rub with the mean of both, and the pickup has 0.45.
        let wood = Solid::new(Shape::cuboid(HALF), 500.)
            .weighing(LOAD)
            .rubbing(2. * RUB - 0.45);
        let pose = world.pose();
        let at = pose
            .position
            .translated(rotate(pose.orientation, [0., bed() + HALF[1], PUT]));
        let load = bodies.add(
            &mut world,
            wood,
            Pose {
                at,
                turn: pose.orientation,
            },
        );
        (
            world,
            Self {
                bodies,
                load,
                strap: None,
            },
        )
    }
    /// Pull a strap over it with this force, N.
    pub fn tie(&mut self, world: &Domain, pull: f64) {
        let [x, y, z] = [HALF[0], HALF[1], PUT];
        let hook = bed() + 0.013;
        let mut strap = Strap {
            hooks: [[-0.84, hook, z], [0.84, hook, z]],
            edges: [[-x, y, 0.], [x, y, 0.]],
            long: 0.,
            was: None,
        };
        strap.long = span(&self.ends(world, &strap)) - pull / STIFF;
        self.strap = Some(strap);
    }
    pub fn ends(&self, world: &Domain, strap: &Strap) -> [[Location; 2]; 2] {
        let pose = world.pose();
        let load = self.bodies.pose(world, self.load).expect("a crate");
        [0, 1].map(|i| {
            [
                pose.position
                    .translated(rotate(pose.orientation, strap.hooks[i])),
                load.at.translated(rotate(load.turn, strap.edges[i])),
            ]
        })
    }
    pub fn step(&mut self, world: &mut Domain, dt: f64, controls: Controls) {
        if let Some(mut strap) = self.strap.take() {
            let ends = self.ends(world, &strap);
            let long = span(&ends);
            let speed = strap.was.map_or(0., |was| (long - was) / dt);
            strap.was = Some(long);
            let pull = (STIFF * (long - strap.long) + DAMPS * speed).max(0.);
            for [hook, edge] in ends {
                let push = scale(unit_or(edge.relative_to(hook), Y), pull * dt);
                self.bodies.push(world, Domain::PICKUP, hook, push);
                self.bodies.push(world, self.load, edge, scale(push, -1.));
            }
            self.strap = Some(strap);
        }
        world.step(dt, controls);
    }
    pub fn run(&mut self, world: &mut Domain, seconds: f64, controls: Controls) {
        (0..ticks(seconds)).for_each(|_| self.step(world, tick(), controls));
    }
    /// Where the crate is, in the axes of the pickup.
    pub fn sits(&self, world: &Domain) -> Vec3 {
        let pose = world.pose();
        let load = self.bodies.pose(world, self.load).expect("a crate");
        inverse(pose.orientation, load.at.relative_to(pose.position))
    }
    pub fn velocity(&self, world: &Domain) -> Vec3 {
        let [x, y, z, ..] = self.bodies.state(world, self.load).expect("a crate").twist;
        [x, y, z]
    }
    /// How fast the pickup and the crate go along the road, m/s.
    pub fn speeds(&self, world: &Domain) -> [f64; 2] {
        [world.pose().velocity[2], self.velocity(world)[2]]
    }
}
/// EN 12195-1:2010, equation 10: what a strap over the top has to be pulled with so
/// that friction holds a load against this much of g ahead, with its factor of
/// safety. It counts with 0.8 g for trucks, and the pickup brakes harder.
pub fn asked(g: f64) -> f64 {
    1.25 * (g - RUB) * LOAD * G / (2. * RUB * STEEP)
}
/// Twice from 12 m/s to rest: with the strap, and after somebody took it off.
pub fn hard_brakes() -> Scene {
    let (world, mut cargo) = Cargo::new(|_| 0.);
    cargo.tie(&world, asked(1.1));
    let mut wood = mesh::Shape::default();
    wood.block(
        V::ZERO,
        V::from_array(HALF),
        0.01,
        mesh::look([0.42, 0.25, 0.1], 0.8, 0.),
    );
    let wood = skin(&wood, 1.);
    let view = |world: &Domain| View {
        middle: world.pose().position.translated([0., 0.35, -1.3]),
        range: 4.4,
        yaw: -0.75,
        pitch: 0.42,
    };
    let bodies = move |world: &Domain, cargo: &Cargo| {
        let load = cargo.bodies.pose(world, cargo.load).expect("a crate");
        let mut out = vec![Body {
            form: wood.clone(),
            at: load.at,
            turn: load.turn,
        }];
        if let Some(strap) = &cargo.strap {
            let [[a, b], [d, c]] = cargo.ends(world, strap);
            out.extend(
                [[a, b], [b, c], [c, d]].map(|ends| webbing(ends, world.pose().orientation)),
            );
        }
        out
    };
    let (middle, first) = (view(&world), bodies(&world, &cargo));
    let graph = Graph {
        axes: ["seconds", "metres that the crate slid"],
        measured: vec![vec![[0., 0.], [0.45 * LASTS, 0.]]],
        ours: vec![],
    };
    let start = cargo.sits(&world)[2];
    let (mut braking, mut since) = (false, 0.);
    let mut scene = Scene::new(
        world,
        "The pickup brakes twice from 43 km/h. The first time a strap holds the crate, pulled as EN 12195-1 asks for. Then it is loose.",
        LASTS,
        middle,
        graph,
        move |world, seen, dt| {
            let speed = cargo.speeds(world)[0];
            since += dt;
            if !braking && speed > 12. {
                (braking, since) = (true, 0.);
            } else if braking && speed < 0.05 && since > 4. && cargo.strap.is_some() {
                cargo.strap = None;
                (braking, since) = (false, 0.);
            }
            cargo.step(
                world,
                dt,
                if braking || seen.time < 0.5 {
                    brake()
                } else {
                    gas()
                },
            );
            seen.graph
                .ours
                .push([seen.time, cargo.sits(world)[2] - start]);
            (seen.view, seen.bodies) = (view(world), bodies(world, &cargo));
        },
    );
    scene.play.seen.bodies = first;
    scene
}
/// How long that takes, s.
pub const LASTS: f64 = 16.;
/// A flat band between two places, 5 cm wide along the pickup.
pub fn webbing([a, b]: [Location; 2], turn: [f64; 4]) -> Body {
    let way = b.relative_to(a);
    let own = inverse(turn, way);
    let lean = glam::DQuat::from_rotation_arc(V::X, V::from_array(own).normalize_or(V::X));
    let turn = glam::DQuat::from_array(turn) * lean;
    let half = [0.5 * norm(way), 0.004, 0.025];
    let mut band = mesh::Shape::default();
    band.block(
        V::ZERO,
        V::from_array(half),
        0.,
        mesh::look([0.9, 0.25, 0.02], 0.8, 0.),
    );
    Body {
        form: skin(&band, 1.),
        at: a.translated(scale(way, 0.5)),
        turn: turn.to_array(),
    }
}
