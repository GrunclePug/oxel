//! A raft with a square sail. The wind pulls the cloth, the cloth its yard, the
//! mast the raft, and the raft the water. What the wind gave has to arrive in
//! the water, and the raft goes as fast as both let it.
use crate::scenes::{
    Lengths,
    scene::{Body, Form, Graph, Meadow, Scene, Stand, View},
    skin,
    tarp::{faces, hem, rope},
};
use glam::{DQuat, DVec3 as V, Vec3A};
use oxel_bodies::bolts::mesh;
use oxel_bodies::cloth::{
    Cloth, Fabric, Form as Touched, Pin, Sheet, Solid as Holder, Weave, mesh::Net,
};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::systems::math::*;
use oxel_ground::{CELL, Column, Domain, Location, Wind, systems::Slot};
use std::f64::consts::FRAC_PI_2;

pub const G: f64 = 9.81;
pub const DEEP: f64 = 1.2;
/// Half of the pond, across the wind and along it.
pub const POND: [f64; 2] = [24. * CELL, 96. * CELL];
/// Half of the raft. It weighs half as much as water.
pub const RAFT: [f64; 3] = [0.7, 0.15, 0.9];
pub const MASS: f64 = 8. * RAFT[0] * RAFT[1] * RAFT[2] * 500.;
pub const DRAUGHT: f64 = RAFT[1];
/// Points of the sail across and up, and m between two.
pub const POINTS: [usize; 2] = [15, 17];
pub const APART: f64 = 0.1;
pub const AREA: f64 = 14. * 16. * APART * APART;
/// The yard over the middle of the raft, and the hooks on deck for the cords at
/// the lower corners, m.
pub const YARD: f64 = 2.3;
pub const FOOT: f64 = YARD - 16. * APART;
/// Radius of the mast, and where along the raft it stands, m.
const MAST: [f64; 2] = [0.035, -0.05];
pub const AIR: f64 = 1.225;
/// A fresh wind over water, m/s 10 m up. It blows to +Z.
pub const WIND: Wind = Wind {
    speed: 10.,
    towards: 0.,
    roughness: 2e-4,
};
pub struct Sailing {
    pub bodies: Bodies,
    pub raft: Slot,
    pub sail: Cloth,
    /// Of the last tick: from the air to the cloth and from the cloth to the raft
    /// with its mast, N s, the latter also about the middle of the raft, N m s.
    pub given: [V; 3],
    /// What the wind that it feels has in it over the shadow of the sail, N, and how
    /// fast it blows there, m/s.
    pub head: f64,
    pub blows: f64,
}
impl Sailing {
    pub fn new(z: f64) -> (Domain, Self) {
        let ground = |_: [f64; 2]| Column {
            height: -DEEP,
            hardness: 1.,
            joints: 0.,
            water_level: Some(0.),
            ..Column::default()
        };
        let corners = [POND.map(|p| -p), POND];
        let mut world = Domain::new_box(
            Stand::new(ground, corners, -DEEP - 0.1).rims(0.4, [[true; 2]; 2]),
            corners,
        );
        let bodies = Bodies::join(&mut world);
        let start = Location::new(0., 0., z);
        let raft = bodies.add(
            &mut world,
            Solid::new(Shape::cuboid(RAFT), 500.),
            Pose::at(start),
        );
        let cotton = Fabric::cotton();
        let sheet = Sheet::rectangle(POINTS, APART, &cotton);
        let middle = 0.5 * (YARD + FOOT);
        let mut sail = Cloth::new(Weave::new(sheet, cotton), |p| V::new(p.x, middle + p.y, z));
        sail.air.density = AIR as f32;
        let high = POINTS[1] - 1;
        for i in 0..POINTS[0] {
            let k = sail.weave.at(i, high);
            sail.pins
                .push(Pin::new(k, 0, (sail.x[k] - V::Z * z).as_vec3a()));
        }
        for i in [0, POINTS[0] - 1] {
            let k = sail.weave.at(i, 0);
            let hook = V::new(sail.x[k].x, RAFT[1], 0.);
            sail.pins
                .push(Pin::new(k, 0, hook.as_vec3a()).cord((FOOT - RAFT[1]) as f32));
        }
        (
            world,
            Self {
                bodies,
                raft,
                sail,
                given: [V::ZERO; 3],
                head: 0.,
                blows: 0.,
            },
        )
    }
    /// The middle of the raft, its turn and its twist.
    pub fn state(&self, world: &Domain) -> (V, DQuat, [f64; 6]) {
        let b = self.bodies.state(world, self.raft).expect("a raft");
        (
            V::from_array(b.at.relative_to(Location::ZERO)),
            DQuat::from_array(b.turn),
            b.twist,
        )
    }
    pub fn step(&mut self, world: &mut Domain, dt: f64) {
        let (at, turn, [x, y, z, a, b, c]) = self.state(world);
        let inertia = [(1, 2), (0, 2), (0, 1)]
            .map(|(i, j)| (MASS / 3. * (RAFT[i].powi(2) + RAFT[j].powi(2))) as f32);
        let form = Touched::Box(V::from_array(RAFT).as_vec3a());
        let (speed, spin) = (V::new(x, y, z), V::new(a, b, c));
        // The mast goes as the raft does. Within a tick it gives way to nothing, as the
        // sail weighs next to nothing beside the raft, and then the raft gets its push.
        let stands = turn * V::new(0., 0.5 * YARD, MAST[1]);
        let mast = Touched::Capsule(MAST[0] as f32, (0.5 * YARD) as f32);
        let mut on = [
            Holder {
                speed: speed.as_vec3a(),
                spin: spin.as_vec3a(),
                ..Holder::free(form, at, turn, MASS as f32, Vec3A::from_array(inertia))
            },
            Holder {
                turn,
                speed: (speed + spin.cross(stands)).as_vec3a(),
                spin: spin.as_vec3a(),
                ..Holder::fixed(mast, at + stands)
            },
        ];
        (self.head, self.blows) = (0., 0.);
        for k in 0..self.sail.x.len() {
            let area = f64::from(self.sail.weave.area[k]);
            if area == 0. {
                continue;
            }
            let p = self.sail.x[k];
            let wind = V::from_array(world.wind_at(Location::new(p.x, p.y, p.z), p.y.max(0.05)));
            self.sail.air.wind.set(k, wind.as_vec3a());
            self.head += 0.5
                * AIR
                * (wind.z - z).powi(2)
                * area
                * f64::from(self.sail.air.normal.get(k).z.abs());
            self.blows += wind.z * area / AREA;
        }
        self.sail
            .tick(dt as f32, 1. / 240., Vec3A::Y * -G as f32, &mut on);
        let [[push, twist], [more, round]] = on
            .each_ref()
            .map(|s| [s.push, s.twist].map(|v| v.as_dvec3()));
        let (push, twist) = (push + more, twist + round + stands.cross(more));
        self.given = [self.sail.air.push.as_dvec3(), push, twist];
        // Where one push does what all pins do, but for a turn about its own line.
        let arm = push.cross(twist) / push.length_squared().max(1e-12);
        let place = at + arm;
        self.bodies.push(
            world,
            self.raft,
            Location::new(place.x, place.y, place.z),
            push.to_array(),
        );
        world.step_empty(dt, Location::ZERO);
    }
}
pub fn canvas(sail: &Cloth, net: &Net, hem: &[[u32; 2]]) -> Body {
    let (mut places, mut normals) = (vec![], vec![]);
    let mid = net.lay(sail, 0., &mut places, &mut normals);
    Body {
        form: faces(&places, &normals, &net.sides, hem, [0.62, 0.55, 0.42]),
        at: Location::new(mid.x, mid.y, mid.z),
        turn: [0., 0., 0., 1.],
    }
}
/// The raft crosses the pond, and the wind drops.
pub fn across_the_pond() -> Scene {
    let (mut world, mut it) = Sailing::new(-9.);
    world.set_wind(WIND);
    let net = Net::new(&it.sail, 2);
    let mut log = mesh::Shape::default();
    log.lathe(
        &[
            (0., -RAFT[2]),
            (0.1, -RAFT[2]),
            (0.1, RAFT[2]),
            (0., RAFT[2]),
        ],
        24,
        mesh::look([0.33, 0.2, 0.09], 0.8, 0.),
    );
    let log = skin(&log, 1.);
    let pole = |radius: f64, half: f64| {
        let mut pole = mesh::Shape::default();
        let wood = mesh::look([0.33, 0.2, 0.09], 0.8, 0.);
        pole.bar(radius, -half, half, 0.2 * radius, 20, wood);
        skin(&pole, 1.)
    };
    let (mast, yard) = (pole(MAST[0], 0.5 * YARD), pole(0.025, 0.8));
    let mut ropes = Lengths::new(|half| rope(0.008, half, [0.5, 0.4, 0.25]));
    let hem = hem(&net.sides);
    // The sail, keyed by `Cloth::revision` so sleeping frames keep their triangles.
    let mut still: Option<(u64, Body)> = None;
    let [along, across] = [turn(X, FRAC_PI_2), turn(Z, FRAC_PI_2)];
    let mut show = move |it: &Sailing, world: &Domain| {
        let Pose { at, turn } = it.bodies.pose(world, it.raft).expect("a raft");
        let part = |form: Form, off: [f64; 3], way| Body {
            form,
            at: at.translated(rotate(turn, off)),
            turn: compose(turn, way),
        };
        let mut all: Vec<_> = (-3..=3)
            .map(|i| part(log.clone(), [0.2 * f64::from(i), 0.03, 0.], along))
            .collect();
        all.push(part(mast.clone(), [0., 0.5 * YARD, MAST[1]], IDENTITY));
        all.push(part(yard.clone(), [0., YARD + 0.02, 0.], across));
        for pin in it.sail.pins.iter().filter(|p| p.cord > 0.) {
            let corner = it.sail.x[pin.point];
            let hook = at.translated(rotate(turn, pin.arm.as_dvec3().to_array()));
            all.push(ropes.between(hook, Location::new(corner.x, corner.y, corner.z)));
        }
        let rev = it.sail.revision();
        let sail = match &still {
            Some((kept_rev, body)) if *kept_rev == rev => body.clone(),
            _ => {
                let body = canvas(&it.sail, &net, &hem);
                still = Some((rev, body.clone()));
                body
            }
        };
        all.push(sail);
        all
    };
    let first = show(&it, &world);
    // As fast as a plate as large as the sail drags a box of its front.
    let share = (AIR * 1.17 * AREA / (1e3 * 0.95 * 2. * RAFT[0] * DRAUGHT)).sqrt();
    let blows = world.wind_at(Location::ZERO, 0.5 * (YARD + FOOT))[2];
    let law = blows * share / (1. + share);
    let graph = Graph {
        axes: ["seconds", "m/s of the raft"],
        measured: vec![vec![[8., law], [DROPS, law]]],
        ours: vec![],
    };
    let watch = |at: V| View {
        middle: Location::new(0., 0.7, at.z),
        range: 6.5,
        yaw: 0.9,
        pitch: 0.2,
    };
    let mut scene = Scene::new(
        world,
        "The wind fills a sail and pulls a raft across a pond, until the water holds it back as hard. At 14 s the wind drops. The orange line is for a plate in the wind and a box in the water.",
        DROPS + 6.,
        watch(V::Z * -9.),
        graph,
        move |world, seen, dt| {
            let left = 1. - ((seen.time - DROPS) / FADES).clamp(0., 1.);
            let speed = left * WIND.speed;
            world.set_wind(Wind { speed, ..WIND });
            it.step(world, dt);
            seen.bodies = show(&it, world);
            let (at, _, twist) = it.state(world);
            seen.view.middle = watch(at).middle;
            let over = seen.time >= seen.lasts - 1e-6;
            seen.graph.record([seen.time, twist[2]], 0.05, over);
        },
    )
    .cite("Hoerner 1965 (flat plate vs box)")
    .legend("plate-box law", "raft speed")
    .x_bounds(Some(0.), Some(DROPS + 6.))
    .y_bounds(Some(0.), Some(1.1))
    .meadow(Meadow::around([POND.map(|p| -p), POND], -DEEP - 0.1));
    scene.play.seen.bodies = first;
    scene
}
/// When the wind drops in the scene, and how long that takes, s.
pub const DROPS: f64 = 14.;
const FADES: f64 = 1.;
