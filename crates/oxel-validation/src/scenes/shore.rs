//! A landing craft runs onto a beach with its engines on. The water lets go of
//! it while the sand takes over, then the engines go astern.
use crate::scenes::{
    pace::cut,
    scene::{Body, Corner, Form, Graph, Meadow, Scene, Skin, Stand, Triangles, View},
    tick, ticks,
};
use glam::DVec3 as V;
use oxel_boat::{Boat, Controls, look};
use oxel_ground::{Column, Controls as Pedals, Domain, Location};
use std::sync::Arc;

pub const G: f64 = 9.81;
/// The bed lies at `DEEP` until z = 0 and then rises by one in eight.
pub const DEEP: f64 = 1.5;
pub const SLOPE: f64 = 0.125;
pub const CORNERS: [[f64; 2]; 2] = [[-3.5, -12.6], [3.5, 26.6]];
pub fn bed(z: f64) -> f64 {
    (SLOPE * z - DEEP).clamp(-DEEP, 1.6)
}
pub fn beach() -> Domain {
    beach_with_rims([[true, true], [true, false]])
}
fn beach_with_rims(rims: [[bool; 2]; 2]) -> Domain {
    let ground = |[_, z]: [f64; 2]| Column {
        height: bed(z),
        soil: [0., 0.8, 0., 0.],
        water_level: Some(0.),
        moisture: 0.3,
        ..Column::default()
    };
    Domain::new_box(Stand::new(ground, CORNERS, -3.).rims(0.6, rims), CORNERS)
}
/// The boat, its beach, and what the bed got from it.
pub struct Landing {
    pub world: Domain,
    pub boat: Boat,
    pub mass: f64,
    /// What the ground gave the boat since the start, up and along the beach, N s.
    pub got: [f64; 2],
}
impl Default for Landing {
    fn default() -> Self {
        Self::new()
    }
}
impl Landing {
    pub fn new() -> Self {
        let boat = Boat::landing_craft(Location::new(0., 0., -6.), 0.);
        let mass = boat.vessel.mass();
        Self {
            world: beach(),
            boat,
            mass,
            got: [0.; 2],
        }
    }
    pub fn step(&mut self, throttle: f64) {
        self.boat.controls = Controls {
            throttle,
            ..Controls::default()
        };
        let at = self.boat.pose().at;
        self.world
            .step_among(tick(), Pedals::default(), Some(at), &mut [&mut self.boat]);
        let [_, y, z, ..] = self.boat.vessel.borne;
        let legs: V = self.boat.vessel.drives.iter().map(|d| d.struck[0]).sum();
        self.got = [
            self.got[0] + (y + legs.y) * tick(),
            self.got[1] + (z + legs.z) * tick(),
        ];
    }
    pub fn run(&mut self, seconds: f64, throttle: f64) {
        (0..ticks(seconds)).for_each(|_| self.step(throttle));
    }
    pub fn ahead(&self) -> f64 {
        self.boat.pose().at.relative_to(Location::ZERO)[2]
    }
    pub fn speed(&self) -> f64 {
        self.boat.pose().velocity.z
    }
    /// Share of its weight that the water under it bears.
    pub fn floats(&self) -> f64 {
        1e3 * self.boat.vessel.wet.volume / self.mass
    }
    /// Shares of the weight on the sand and on the water, with the engines off. It
    /// still rocks a little, so they are means over some seconds.
    pub fn shares(&mut self, seconds: f64) -> [f64; 2] {
        let (from, count, mut water) = (self.bears()[0], f64::from(ticks(seconds)), 0.);
        for _ in 0..ticks(seconds) {
            self.step(0.);
            water += self.floats() / count;
        }
        [
            (self.bears()[0] - from) / (count * tick() * self.mass * G),
            water,
        ]
    }
    /// What the bed got from it since the start, N s: down, and up the beach.
    pub fn bears(&self) -> [f64; 2] {
        let [_, y, z] = self.world.diagnostics().ground_impulse_ns;
        [-y, z]
    }
}
/// What the lab draws of the boat, as skins.
pub fn shapes() -> Vec<Option<Form>> {
    let all = look::shapes();
    all.iter()
        .map(|s| {
            let corner = |c: &look::Corner| Corner {
                at: c.position,
                normal: c.normal,
                colour: c.colour,
                rough: c.rough,
                metal: c.metal,
            };
            let triangles = Triangles {
                corners: s.corners.iter().map(corner).collect(),
                indices: s.triangles.clone(),
            };
            // A lid has no colour, so there is nothing to show.
            (!s.lid).then(|| Form::Skin(Skin(Arc::new(triangles))))
        })
        .collect()
}
/// Half throttle onto the beach, three seconds of rest, and full astern.
pub fn landing() -> Scene {
    let mut boat = Boat::landing_craft(Location::new(0., 0., -6.), 0.);
    let mass = boat.vessel.mass();
    // Camera sits on the -X, +Z side (yaw = 2.2), so leave out the -X and +Z rims.
    let world = beach_with_rims([[false, true], [true, false]]);
    let forms = shapes();
    let bodies = move |boat: &Boat| {
        let part = |p: &look::Part| {
            Some(Body {
                form: forms[p.shape].clone()?,
                at: p.at,
                turn: p.turn.to_array(),
            })
        };
        look::parts(&boat.pose())
            .iter()
            .filter_map(part)
            .collect::<Vec<_>>()
    };
    let first = bodies(&boat);
    let graph = Graph {
        axes: ["seconds", "share of weight on sand"],
        measured: vec![vec![]],
        ours: vec![],
    };
    let watch = |boat: &Boat| View {
        middle: boat.pose().at.translated([0., 0.2, 1.]),
        range: 15.,
        yaw: 2.2,
        pitch: 0.24,
    };
    let watch_first = watch(&boat);
    let mut borne = 0.;
    let (mut supported, mut displaced) = (0., 0.);
    let mut last_plot = -0.05;
    let mut scene = Scene::new(
        world,
        "A 3.2 t boat runs aground. Compare the missing buoyancy with the load on sand as it rests from 11 to 14 s. In motion they can differ.",
        18.,
        watch_first,
        graph,
        move |world, seen, dt| {
            // A picture may include several boat steps. Use the same
            // interval for the engine command, impulse and displaced water.
            let (parts, part) = cut(dt, 1. / 60.);
            for i in 0..parts {
                let throttle = match seen.time - dt + (i as f64 + 0.5) * part {
                    t if t < 1. => 0.,
                    t if t < 11. => 0.5,
                    t if t < 14. => 0.,
                    _ => -1.,
                };
                boat.controls = Controls {
                    throttle,
                    ..Controls::default()
                };
                let at = boat.pose().at;
                world.step_among(part, Pedals::default(), Some(at), &mut [&mut boat]);
                let now = -world.diagnostics().ground_impulse_ns[1];
                // Over a third of a second, or a keel that touches shows as a comb.
                let share = (now - borne) / (part * mass * G);
                borne = now;
                let missing = 1. - 1e3 * boat.vessel.wet.volume / mass;
                let gain = -(-part / 0.33).exp_m1();
                supported += (share - supported) * gain;
                displaced += (missing - displaced) * gain;
            }
            if seen.time - last_plot >= 0.05 || seen.time >= 18. - 1e-6 {
                last_plot = seen.time;
                seen.graph.ours.push([seen.time, supported]);
                seen.graph.measured[0].push([seen.time, displaced]);
            }
            seen.bodies = bodies(&boat);
            seen.view = watch(&boat);
        },
    )
    .legend("water let go", "sand took")
    .cite("Archimedes balance (3.2 t craft)")
    .x_bounds(Some(0.), Some(18.))
    .y_bounds(Some(0.), Some(1.05))
    .meadow(Meadow::around(CORNERS, -3.));
    scene.play.seen.bodies = first;
    scene
}
