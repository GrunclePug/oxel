//! A stone and a ball of wood fall into shallow water, onto mud and onto sand.
//! What they weigh, the water and the bed must bear together, and the ring that
//! they throw up runs away as fast as shallow water lets it.
use crate::scenes::skin;
use crate::scenes::{
    scene::{Body, Form, Graph, Meadow, Scene, Stand, View},
    tick, ticks,
};
use glam::DVec3 as V;
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_bodies::bolts::mesh;
use oxel_ground::{CELL, Column, Domain, Location, systems::Slot};
use std::f64::consts::PI;

pub const G: f64 = 9.81;
/// Half of the pond, its depth, and the radius of what falls.
pub const HALF: f64 = 20. * CELL;
pub const DEEP: f64 = 0.35;
pub const RADIUS: f64 = 0.25;
pub const CORNERS: [[f64; 2]; 2] = [[-HALF; 2], [HALF; 2]];
pub const STONE: f64 = 2650.;
pub const WOOD: f64 = 500.;
pub const MUD: [f64; 4] = [0., 0., 0., 0.6];
pub fn pond(soil: [f64; 4]) -> Domain {
    let ground = move |_: [f64; 2]| Column {
        soil,
        moisture: 0.45,
        water_level: Some(DEEP),
        ..Column::default()
    };
    Domain::new_box(
        Stand::new(ground, CORNERS, -0.8).rims(0.6, [[true; 2]; 2]),
        CORNERS,
    )
}
/// A pond in which things have fallen.
pub struct Pond {
    pub world: Domain,
    pub bodies: Bodies,
    pub balls: Vec<(Slot, f64)>,
}
impl Pond {
    /// Each ball by its density, the height that it falls through, and its place.
    pub fn new(soil: [f64; 4], balls: &[(f64, f64, [f64; 2])]) -> Self {
        let mut world = pond(soil);
        let bodies = Bodies::join(&mut world);
        let balls = balls.iter().map(|(density, fall, [x, z])| {
            let solid = Solid::new(Shape::ball(RADIUS), *density);
            let mass = solid.mass();
            (
                bodies.add(
                    &mut world,
                    solid,
                    Pose::at(Location::new(*x, DEEP + RADIUS + fall, *z)),
                ),
                mass,
            )
        });
        let balls = balls.collect();
        Self {
            world,
            bodies,
            balls,
        }
    }
    pub fn step(&mut self) {
        self.world.step_empty(tick(), Location::ZERO);
    }
    pub fn run(&mut self, seconds: f64) {
        (0..ticks(seconds)).for_each(|_| self.step());
    }
    pub fn place(&self, ball: usize) -> [f64; 3] {
        self.bodies
            .pose(&self.world, self.balls[ball].0)
            .expect("a ball")
            .at
            .relative_to(Location::ZERO)
    }
    pub fn high(&self, ball: usize) -> f64 {
        self.place(ball)[1]
    }
    pub fn velocity(&self, ball: usize) -> V {
        let [x, y, z, ..] = self
            .bodies
            .state(&self.world, self.balls[ball].0)
            .expect("a ball")
            .twist;
        V::new(x, y, z)
    }
    /// Height of the bed and of the water somewhere.
    pub fn at(&self, x: f64, z: f64) -> [f64; 2] {
        let s = self.world.sample(Location::new(x, 0., z));
        [s.height, s.height + s.water]
    }
    /// The mean of both over the whole pond.
    pub fn means(&self) -> [f64; 2] {
        let cells = (-20..20)
            .flat_map(|i| (-20..20).map(move |j| [i, j].map(|k| (f64::from(k) + 0.5) * CELL)));
        let sum = cells
            .map(|[x, z]| self.at(x, z))
            .fold([0.; 2], |a, b| [a[0] + b[0], a[1] + b[1]]);
        sum.map(|s| s / 1600.)
    }
    /// N s that the bed got since the start, downwards.
    pub fn bears(&self) -> f64 {
        -self.world.diagnostics().ground_impulse_ns[1]
    }
}
/// The stone and then the wood, with a gauge between them and the wall.
pub fn two_splashes() -> Scene {
    let Pond {
        world,
        bodies,
        balls,
    } = Pond::new(MUD, &[(STONE, 1.5, [-1., 0.3]), (WOOD, 6., [1.1, -0.5])]);
    // The stone in grey and the wood in brown.
    let looks = [
        mesh::look([0.2, 0.2, 0.21], 0.85, 0.),
        mesh::look([0.45, 0.24, 0.09], 0.7, 0.),
    ]
    .map(|look| {
        let round = |i: i32| (PI * f64::from(i) / 24.).sin_cos();
        let arc: Vec<_> = (0..=24)
            .map(round)
            .map(|(s, c)| (RADIUS * s, -RADIUS * c))
            .collect();
        let mut ball = mesh::Shape::default();
        ball.lathe(&arc, 48, look);
        skin(&ball, 1.)
    });
    let gauge = [-1. + 1.4, 0.3];
    let pole = Location::new(gauge[0], DEEP, gauge[1]);
    let show = move |world: &Domain| {
        let ball = |((slot, _), form): (&(Slot, f64), &Form)| {
            let Pose { at, turn } = bodies.pose(world, *slot).expect("a ball");
            Body {
                form: form.clone(),
                at,
                turn,
            }
        };
        let mut out: Vec<_> = balls.iter().zip(&looks).map(ball).collect();
        out.push(Body {
            form: Form::Rod {
                radius: 0.012,
                half: 0.3,
            },
            at: pole,
            turn: [0., 0., 0., 1.],
        });
        out
    };
    let first = show(&world);
    // From the surface to the gauge over still water.
    let falls = (2. * 1.5 / G).sqrt();
    let comes = falls + (1.4 - RADIUS) / (G * DEEP).sqrt();
    let graph = Graph {
        axes: ["seconds", "mm of water at the pole"],
        measured: vec![vec![[comes, -20.], [comes, 30.]]],
        ours: vec![],
    };
    let collar: Vec<Location> = (0..=24)
        .map(|i| {
            let (s, c) = (2. * PI * f64::from(i) / 24.).sin_cos();
            Location::new(gauge[0] + 0.045 * s, DEEP, gauge[1] + 0.045 * c)
        })
        .collect();
    let mut last = 0.;
    let mut scene = Scene::new(
        world,
        "Stone and wood fall into 35 cm of water. Time the first 1 mm rise at the pole against a long wave from the near edge of the stone.",
        8.,
        View {
            middle: Location::new(-0.2, 0.8, -0.2),
            range: 6.2,
            yaw: 0.5,
            pitch: 0.32,
        },
        graph,
        move |world, seen, dt| {
            world.step_empty(dt, Location::ZERO);
            seen.bodies = show(world);
            let s = world.sample(pole);
            let mm = 1e3 * (s.height + s.liquid - DEEP);
            let rose = seen.gauges.is_none() && last < 1. && mm >= 1.;
            if rose {
                let t = seen.time - dt + dt * (1. - last) / (mm - last);
                seen.gauges = Some([(t, "s rise"), (comes, "s ideal")]);
            }
            seen.graph.record([seen.time, mm], 0.02, rose || seen.time >= 8. - 1e-6);
            last = mm;
        },
    )
    .legend("long wave", "pole")
    .cite("Shallow-water wave speed sqrt(g h)")
    .x_bounds(Some(0.), Some(8.))
    .y_bounds(Some(-35.), Some(35.))
    .meadow(Meadow::around(CORNERS, -0.8));
    scene.play.seen.bodies = first;
    scene.play.seen.outlines = vec![collar];
    scene
}
