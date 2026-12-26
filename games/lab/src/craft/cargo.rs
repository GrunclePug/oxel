//! Two wooden crates and a drum. `oxel-bodies` moves them, with the ground,
//! the water and all that they run into. Here the player gets hands to push the
//! first crate with.
use super::{Camera, Card, Craft, Helm, Shape, Shown, bumps::Moves};
use egui::Key;
use glam::{DVec3, dvec3};
use oxel_bodies::{Bodies, Pose, Shape as Form, Solid};
use oxel_ground::{
    Domain, Location,
    systems::{Body, Slot},
};
use oxel_ground_render::{Part, SolidVertex};
use std::f64::consts::TAU;

pub const CARD: Card = Card {
    key: "crate",
    label: "Crates, drum",
    stick: [
        "Push away, pull back",
        "Push aside",
        "Hold against the water",
    ],
    keys: &[Key::ShiftLeft, Key::B],
    help: &[("Push harder, bob", "Shift    B")],
    camera: Camera {
        range: 6.5,
        lift: 0.5,
        behind: true,
    },
    reach: 3.5,
    only: None,
    build: || Box::<Cargo>::default(),
    shapes: || vec![planks(), drum()],
    hooks: &[],
    switches: &[],
    bench: false,
};

/// Half the size of a crate and its mass: planks and air, a seventh as heavy as
/// water.
const HALF: DVec3 = dvec3(0.75, 0.55, 0.75);
const MASS: f64 = 350.;
/// Radius and half the height of a steel drum of 200 l, and its mass with a
/// quarter of that in it. These are usual sizes, not from a standard.
const DRUM: [f64; 2] = [0.29, 0.44];
const FULL: f64 = 70.;
/// Which shape, and how many metres to the left of the first crate.
const SET: [(usize, f64); 3] = [(0, 0.), (0, 2.1), (1, -1.7)];
/// A few people against it, N, enough to slide it over dry ground. Nobody pushes
/// what runs from them this fast, m/s. And one of them jumping onto it, N s. All
/// three are guesses.
const PUSH: f64 = 2000.;
const RUN: f64 = 4.;
const JUMP: f64 = 500.;

#[derive(Default)]
struct Cargo {
    bodies: Option<Bodies>,
    /// Those of [`SET`], once they are somewhere.
    slots: Vec<Slot>,
    helm: Option<Helm>,
    placed: u64,
}
/// What it is made of, half its height, and how deep it floats upright.
fn thing(shape: usize) -> (Solid, f64, f64) {
    let [radius, half] = DRUM;
    let (form, mass, high, area) = match shape {
        0 => (
            Form::cuboid(HALF.to_array()),
            MASS,
            HALF.y,
            4. * HALF.x * HALF.z,
        ),
        _ => (
            Form::Cylinder { radius, half },
            FULL,
            half,
            0.5 * TAU * radius * radius,
        ),
    };
    (
        Solid::new(form, 1.).weighing(mass),
        high,
        mass / (1000. * area),
    )
}
impl Cargo {
    fn first(&self, world: &Domain) -> Option<Body> {
        self.bodies.as_ref()?.state(world, *self.slots.first()?)
    }
}

impl Craft for Cargo {
    fn launch(&mut self, _: &mut Domain, bodies: &Bodies) {
        self.bodies = Some(bodies.clone());
    }
    fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        let Some(bodies) = &self.bodies else { return };
        for slot in self.slots.drain(..) {
            bodies.remove(world, slot);
        }
        let (sin, cos) = heading.sin_cos();
        for (shape, left) in SET {
            let mut at = at.translated([left * cos, 0., -left * sin]);
            let (solid, high, deep) = thing(shape);
            // On a slope the highest corner decides.
            let around = [[0., 0.], [-1., -1.], [-1., 1.], [1., -1.], [1., 1.]];
            let beds =
                around.map(|[x, z]| world.sample(at.translated([x * HALF.x, 0., z * HALF.z])));
            let floor = beds
                .iter()
                .map(|b| b.height)
                .fold(f64::NEG_INFINITY, f64::max);
            let level = if beds[0].water > 0. {
                beds[0].height + beds[0].water
            } else {
                f64::NEG_INFINITY
            };
            at.local[1] = high + (floor + 0.01).max(level - deep);
            self.slots
                .push(bodies.add(world, solid, Pose::at(at).turned([0., 1., 0.], heading)));
        }
        self.placed += 1;
    }
    fn steer(&mut self, helm: Option<&Helm>, _: f64) {
        self.helm = helm.copied();
    }
    fn act(&mut self, world: &mut Domain, dt: f64) {
        let (Some(bodies), Some(helm), Some(body)) = (&self.bodies, &self.helm, self.first(world))
        else {
            return;
        };
        let c = &helm.controls;
        // Along the view, because it has no front.
        let (sin, cos) = helm.look[0].sin_cos();
        let way = (dvec3(sin, 0., cos) * c.throttle + dvec3(cos, 0., -sin) * c.steer)
            .clamp_length_max(1.);
        let speed = dvec3(body.twist[0], 0., body.twist[2]);
        let left = (1. - speed.dot(way.normalize_or_zero()) / RUN).clamp(0., 1.);
        let hard = if helm.held.has(Key::ShiftLeft) {
            2.
        } else {
            1.
        };
        let mut push = way * PUSH * hard * left * dt;
        if c.brake {
            // No more than stops it.
            push -= (speed * MASS).clamp_length_max(PUSH * dt);
        }
        if helm.tapped.has(Key::B) {
            push.y -= JUMP;
        }
        if push != DVec3::ZERO {
            bodies.push(world, self.slots[0], body.at, push.to_array());
        }
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::World
    }
    fn here(&self, world: &Domain) -> Option<Location> {
        Some(self.first(world)?.at)
    }
    fn show(&self, world: &Domain) -> Shown {
        let card = Card::find(CARD.key).expect("in the fleet");
        let (Some(bodies), Some(body)) = (&self.bodies, self.first(world)) else {
            return Shown::new(card, Location::ZERO);
        };
        let at = body.at;
        let parts = SET
            .iter()
            .zip(&self.slots)
            .filter_map(|((shape, _), slot)| {
                let Pose { at, turn } = bodies.pose(world, *slot)?;
                Some(Part {
                    key: 0,
                    shape: *shape,
                    at,
                    turn,
                })
            });
        let bed = world.sample(at);
        let level = bed.height + bed.water;
        let deep = if bed.water > 0. {
            (level - at.local[1] + HALF.y).clamp(0., 2. * HALF.y)
        } else {
            0.
        };
        let [x, y, z, ..] = body.twist;
        Shown {
            turn: body.turn,
            velocity: [x, y, z],
            placed: self.placed,
            parts: parts.collect(),
            gauges: vec![("Draught", format!("{deep:.2} m"))],
            ..Shown::new(card, at)
        }
    }
}

/// Planks on a frame.
fn planks() -> Shape {
    let mut all = Shape::default();
    let wood = |k: usize| [0.30, 0.185, 0.095].map(|c| c * [1., 0.82, 0.93, 0.76][k % 4]);
    let dark = [0.17, 0.10, 0.05];
    for axis in 0..3 {
        // Two sides of five boards each.
        let [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
        for side in [-1., 1.] {
            for k in 0..5 {
                let mut centre = DVec3::ZERO;
                let mut half = HALF;
                centre[axis] = side * (HALF[axis] - 0.035);
                half[axis] = 0.012;
                half[u] = HALF[u] / 5. - 0.006;
                half[v] = HALF[v] - 0.03;
                centre[u] = (f64::from(k as u32) - 2.) * HALF[u] * 0.4;
                all.block(centre, half, wood(k + axis), 0.85);
            }
        }
        // Four edges along this axis.
        for i in 0..4 {
            let sign = |bit: usize| if i >> bit & 1 == 1 { 1. } else { -1. };
            let mut centre = DVec3::ZERO;
            let mut half = DVec3::splat(0.05);
            half[axis] = HALF[axis];
            centre[u] = sign(0) * (HALF[u] - 0.05);
            centre[v] = sign(1) * (HALF[v] - 0.05);
            all.block(centre, half, dark, 0.7);
        }
    }
    all
}

/// Sheet steel with two hoops to roll it on, and a rim at each end.
fn drum() -> Shape {
    let [radius, half] = DRUM;
    let (wall, paint, bare) = (radius - 0.008, [0.025, 0.11, 0.2], [0.3, 0.3, 0.29]);
    // From the middle of the foot up its side to the middle of the lid.
    let mut line = vec![
        [0., 0.015 - half],
        [wall, 0.015 - half],
        [wall, -half],
        [radius, -half],
        [radius, 0.02 - half],
        [wall, 0.03 - half],
    ];
    for hoop in [-half / 3., half / 3.] {
        line.extend([
            [wall, hoop - 0.025],
            [radius, hoop - 0.008],
            [radius, hoop + 0.008],
            [wall, hoop + 0.025],
        ]);
    }
    for i in (0..6).rev() {
        let [r, y] = line[i];
        line.push([r, -y]);
    }
    let mut all = Shape::default();
    const ROUND: usize = 40;
    for (i, ends) in line.windows(2).enumerate() {
        let [[r0, y0], [r1, y1]] = [ends[0], ends[1]];
        let first = all.corners.len() as u32;
        // To the outside of the line.
        let normal = dvec3(y1 - y0, r0 - r1, 0.).normalize();
        let colour = if i == 0 || i == line.len() - 2 {
            bare
        } else {
            paint
        };
        for k in 0..=ROUND {
            let (sin, cos) = (TAU * k as f64 / ROUND as f64).sin_cos();
            let turned = |v: DVec3| dvec3(v.x * sin, v.y, v.x * cos).as_vec3().to_array();
            for [r, y] in [[r0, y0], [r1, y1]] {
                all.corners.push(SolidVertex {
                    position: turned(dvec3(r, y, 0.)),
                    normal: turned(normal),
                    colour,
                    rough: 0.45,
                    ..Default::default()
                });
            }
            if k < ROUND {
                all.indices
                    .extend([0, 2, 1, 1, 2, 3].map(|c| first + 2 * k as u32 + c));
            }
        }
    }
    all
}
