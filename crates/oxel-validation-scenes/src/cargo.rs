//! A crate on the bed of the pickup, loose and under a strap. The road, the
//! tyres, the springs, the friction on the bed and the webbing all have to be
//! right before it stays where it is.
use crate::{
    Lengths,
    pace::cut,
    scene::{Body, Form, Graph, Scene, View},
    skin, tick, ticks,
};
use glam::{DQuat, DVec3 as V};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_bolts::mesh;
use oxel_ground::systems::math::*;
use oxel_ground::{
    Column, Controls, Domain, Location,
    systems::{Slot, Vec3},
};
use oxel_vehicle::rigid::HULL_BOXES;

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
        Self::on(move |at: [f64; 2]| Column {
            height: height(at),
            hardness: 1.,
            joints: 0.,
            asphalt: 1.,
            ..Column::default()
        })
    }
    /// Parked for two seconds on a proving-ground runway, with the crate put on.
    fn on_runway() -> (Domain, Self) {
        Self::on(|[x, _]: [f64; 2]| {
            let ax = x.abs();
            if ax <= 4.5 {
                Column {
                    hardness: 1.,
                    joints: 0.,
                    asphalt: 1.,
                    steepest: 0.,
                    ..Column::default()
                }
            } else if ax <= 5.8 {
                Column {
                    soil: [0.25, 0., 0., 0.],
                    compaction: 0.9,
                    hardness: 0.9,
                    joints: 0.,
                    moisture: 0.,
                    steepest: 0.,
                    ..Column::default()
                }
            } else {
                Column {
                    soil: [0.05, 0.05, 0.3, 0.],
                    turf: [0.68, 0.24, 0.08, 0.],
                    compaction: 0.5,
                    moisture: 0.2,
                    hardness: 0.7,
                    joints: 0.2,
                    steepest: 0.,
                    ..Column::default()
                }
            }
        })
    }
    fn on(ground: impl Fn([f64; 2]) -> Column + Send + Sync + 'static) -> (Domain, Self) {
        let mut world = Domain::new_with_pickup(ground);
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
    /// The hooks of a strap and the edges that it runs over, in the axes of the pickup.
    fn laid(&self, world: &Domain, strap: &Strap) -> [[V; 2]; 2] {
        let (pose, ends) = (world.pose(), self.ends(world, strap));
        let own =
            |at: Location| V::from_array(inverse(pose.orientation, at.relative_to(pose.position)));
        [0, 1].map(|k| ends.map(|end| own(end[k])))
    }
    /// The strap pulls once in each part, and in a long one it would pull far too late.
    pub fn step(&mut self, world: &mut Domain, dt: f64, controls: Controls) {
        let (parts, part) = cut(dt, 1. / 60.);
        (0..parts).for_each(|_| self.part(world, part, controls));
    }
    fn part(&mut self, world: &mut Domain, dt: f64, controls: Controls) {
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
    let (world, mut cargo) = Cargo::on_runway();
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
    let mut webs = Lengths::new(web);
    // `off` is the strap that somebody took off, and for how long it has been falling.
    let mut bodies = move |world: &Domain, cargo: &Cargo, off: Option<([[V; 2]; 2], f64)>| {
        let load = cargo.bodies.pose(world, cargo.load).expect("a crate");
        let mut out = vec![Body {
            form: wood.clone(),
            at: load.at,
            turn: load.turn,
        }];
        let tight = cargo.strap.as_ref();
        let strap = tight.map(|s| (cargo.laid(world, s), 0.)).or(off);
        if let Some((laid, since)) = strap {
            let pieces = pieces(laid, (since / FALLS).min(1.));
            out.extend(pieces.map(|ends| webbing(world, &mut webs, ends)));
        }
        out
    };
    let (middle, first) = (view(&world), bodies(&world, &cargo, None));
    let graph = Graph {
        axes: ["seconds", "metres that the crate slid"],
        measured: vec![vec![[0., 0.], [0.5 * LASTS, 0.]]],
        ours: vec![],
    };
    let start = cargo.sits(&world)[2];
    let (mut braking, mut since, mut off) = (false, 0., None);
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
                let strap = cargo.strap.take();
                off = strap.map(|s| (cargo.laid(world, &s), 0.));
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
            off = off.map(|(laid, falls)| (laid, falls + dt));
            let slid = cargo.sits(world)[2] - start;
            let over = seen.time >= seen.lasts - 1e-6;
            seen.graph.record([seen.time, slid], 0.05, over);
            (seen.view, seen.bodies) = (view(world), bodies(world, &cargo, off));
        },
    )
    .cite("EN 12195-1 / MariTerm 2008")
    .legend("EN 12195-1 (no slip)", "crate slide")
    .x_bounds(Some(0.), Some(LASTS))
    .y_bounds(Some(-0.15), Some(0.75));
    scene.play.seen.bodies = first;
    scene
}
/// How long that takes, s.
pub const LASTS: f64 = 16.;
/// How long a strap takes to fall from the crate onto the bed, s.
const FALLS: f64 = 0.3;
/// A strap in four pieces, each from its left to its right end, in the axes of the pickup:
/// from a hook up to the edge of the crate, to the middle over it, to the other edge and
/// down to the other hook. `fell` is 0 while it holds, and at 1 both halves lie on the bed.
fn pieces([hooks, edges]: [[V; 2]; 2], fell: f64) -> [[V; 2]; 4] {
    let middle = 0.5 * (edges[0] + edges[1]);
    // Its ends slip off the top before they fall, or they would go through the crate.
    let slips = (2. * fell).min(1.);
    let falls = (2. * fell - 1.).max(0.).powi(2);
    let half = |i: usize| {
        let side = hooks[i].x.signum();
        let beside = edges[i] + V::X * (0.03 * side * slips);
        // Between the crate and the wheel arch.
        let lies = V::new(0.5 * side, bed() + 0.006, edges[i].z);
        let (bend, over) = (beside.lerp(lies, falls), middle - edges[i]);
        (bend, bend + over.slerp(V::Z * over.length(), slips))
    };
    let [(a, b), (d, c)] = [half(0), half(1)];
    [[hooks[0], a], [a, b], [c, d], [d, hooks[1]]]
}
/// A flat band along X, 5 cm wide.
fn web(half: f64) -> Form {
    let mut band = mesh::Shape::default();
    band.block(
        V::ZERO,
        V::new(half, 0.004, 0.025),
        0.,
        mesh::look([0.9, 0.25, 0.02], 0.8, 0.),
    );
    skin(&band, 1.)
}
/// Such a band between two places in the axes of the pickup.
fn webbing(world: &Domain, webs: &mut Lengths, [a, b]: [V; 2]) -> Body {
    let pose = world.pose();
    let turn = DQuat::from_array(pose.orientation);
    let lean = DQuat::from_rotation_arc(V::X, (b - a).normalize_or(V::X));
    Body {
        form: webs.of(0.5 * a.distance(b)),
        at: pose
            .position
            .translated((turn * (0.5 * (a + b))).to_array()),
        turn: (turn * lean).to_array(),
    }
}
