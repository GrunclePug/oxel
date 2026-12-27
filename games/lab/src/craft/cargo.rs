//! Wooden crates, small boxes, a drum and a football. `oxel-bodies` moves them, with the
//! ground, the water and all that they run into. Here the player gets hands to push the
//! first crate with. On foot they have [their own](super::hands).
use super::{Camera, Card, Craft, Helm, Shape, Shown, bumps::Moves, coats::Coated};
use egui::Key;
use glam::{DVec3, dvec3};
use oxel_bodies::{Bodies, Part as Piece, Pose, Shape as Form, Solid, Surface};
use oxel_ground::{
    Domain, Location,
    systems::{Body, Slot},
};
use oxel_ground_render::{Part, SolidVertex};
use std::{f64::consts::TAU, sync::Arc};

pub const CARD: Card = Card {
    key: "crate",
    label: "Crates, drum",
    stick: [
        "Push away, pull back",
        "Push aside",
        "Hold against the water",
    ],
    keys: &[Key::ShiftLeft, Key::B],
    help: &[("Push harder, heave or bob", "Shift    B")],
    camera: Camera {
        range: 6.5,
        lift: 0.5,
        behind: true,
    },
    eyes: &[],
    reach: 3.5,
    only: None,
    build: || Box::<Cargo>::default(),
    shapes: || {
        vec![
            planks(HALF, OLD_WOOD),
            drum(),
            planks(SMALL, OLD_WOOD),
            planks(BOX, OLD_WOOD),
            ball(),
            planks(HALF, [0.53, 0.38, 0.21]),
        ]
    },
    hooks: &[],
    switches: &[],
    bench: false,
};

/// Half the size of a crate and its mass: planks and air, a seventh as heavy as
/// water.
const HALF: DVec3 = dvec3(0.75, 0.55, 0.75);
const MASS: f64 = 350.;
/// The same with nothing in it: 11 m² of pine planks, 15 mm thick. One person drags it.
const BARE: f64 = 80.;
const OLD_WOOD: [f32; 3] = [0.30, 0.185, 0.095];
/// The same of one that goes onto the bed of the pickup, between the wheels.
const SMALL: DVec3 = dvec3(0.4, 0.25, 0.4);
const LIGHT: f64 = 45.;
/// A box of apples, which one person carries and throws.
const BOX: DVec3 = dvec3(0.25, 0.14, 0.18);
const APPLES: f64 = 12.;
/// Radius, mass and bounce of a football: the middle of what law 2 of the game allows,
/// 0.68 to 0.70 m round, 410 to 450 g, and back up to 1.35 to 1.55 m from 2 m on steel.
const BALL: [f64; 3] = [0.11, 0.43, 0.88];
/// Radius and half the height of a steel drum of 200 l, and its mass with a
/// quarter of that in it. These are usual sizes, not from a standard.
const DRUM: [f64; 2] = [0.29, 0.44];
const EMPTY: f64 = 20.;
const WATER: f64 = 50.;
/// Which shape, how many metres to the left of the first crate, and how high on others.
const SET: [(usize, f64, f64); 8] = [
    (0, 0., 0.),
    (0, 2.1, 0.),
    (1, -1.7, 0.),
    (2, 2.1, 2. * HALF.y + 0.005),
    (3, 3.5, 0.),
    (3, 3.52, 2. * BOX.y + 0.005),
    (4, -2.6, 0.),
    (5, -4.4, 0.),
];
/// A few people against it, N, enough to slide it over dry ground. Nobody pushes
/// what runs from them this fast, m/s. And one of them jumping onto it, N s. All
/// three are guesses.
const PUSH: f64 = 2000.;
const RUN: f64 = 4.;
const JUMP: f64 = 500.;
/// Where they push it, over its middle, m: at the height of a chest.
const CHEST: f64 = 0.35;

#[derive(Default)]
struct Cargo {
    bodies: Option<Bodies>,
    /// Those of [`SET`], once they are somewhere.
    slots: Vec<Slot>,
    helm: Option<Helm>,
    placed: u64,
}
/// What it is made of, half its size, and how deep it floats upright.
fn thing(shape: usize) -> (Solid, DVec3, f64) {
    let block = |half: DVec3, mass: f64| {
        let solid = Solid::new(Form::cuboid(half.to_array()), 1.)
            .weighing(mass)
            .surface(Surface::Wood);
        (solid, half, mass / (4000. * half.x * half.z))
    };
    match shape {
        0 => block(HALF, MASS),
        2 => block(SMALL, LIGHT),
        3 => block(BOX, APPLES),
        5 => block(HALF, BARE),
        4 => {
            let [radius, mass, bounce] = BALL;
            let ball = Solid::new(Form::ball(radius), 1.)
                .weighing(mass)
                .surface(Surface::Rubber);
            (ball.bouncing(bounce), DVec3::splat(radius), 0.2 * radius)
        }
        _ => {
            let [radius, half] = DRUM;
            let area = 0.5 * TAU * radius * radius;
            let steel = Solid::new(Form::Cylinder { radius, half }, 1.)
                .weighing(EMPTY)
                .surface(Surface::Steel);
            // What is in it lies at its bottom, or it would not float upright.
            let high = 0.5 * WATER / (1000. * area);
            let water = Form::Cylinder { radius, half: high };
            let water = Piece::new(water, 1000.).at([0., high - half, 0.]).ballast();
            let deep = (EMPTY + WATER) / (1000. * area);
            (steel.with(water), dvec3(radius, half, radius), deep)
        }
    }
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
        for (shape, left, on) in SET {
            let mut at = at.translated([left * cos, 0., -left * sin]);
            let (solid, half, deep) = thing(shape);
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
            // One that lies on another goes as deep as that.
            let deep = if on > HALF.y { thing(0).2 } else { deep };
            at.local[1] = half.y + on + (floor + 0.01).max(level - deep);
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
        let swims = world.sample(body.at).water > 0.3;
        if helm.tapped.has(Key::B) {
            if swims {
                push.y -= JUMP;
            } else {
                // They take hold of the edge before them and heave.
                let near = body.at.translated([-HALF.x * sin, 0., -HALF.z * cos]);
                bodies.push(world, self.slots[0], near, [0., JUMP, 0.]);
            }
        }
        if push != DVec3::ZERO {
            let hands = if swims { 0. } else { CHEST };
            let hands = body.at.translated([0., hands, 0.]);
            bodies.push(world, self.slots[0], hands, push.to_array());
        }
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::World
    }
    fn wears(&mut self, world: &mut Domain, coats: &[Option<Arc<Coated>>]) {
        let Some(bodies) = &self.bodies else { return };
        for (i, &slot) in self.slots.iter().enumerate() {
            let load = coats
                .get(i)
                .and_then(Option::as_ref)
                .map(|c| c.weigh().0)
                .unwrap_or_default();
            bodies.weigh(world, slot, load.kg, load.first, load.second);
        }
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
            .filter_map(|((shape, ..), slot)| {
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
            slots: self.slots.clone(),
            gauges: vec![("Draught", format!("{deep:.2} m"))],
            ..Shown::new(card, at)
        }
    }
}

/// Planks on a frame, with a brace across each side and steel on the corners.
fn planks(size: DVec3, colour: [f32; 3]) -> Shape {
    let mut all = Shape::default();
    let wood = |k: usize| colour.map(|c| c * [1., 0.82, 0.93, 0.76][k % 4]);
    let (dark, steel) = ([0.2, 0.12, 0.06], [0.24, 0.24, 0.25]);
    // Thickness of the frame.
    let beam = 0.09 * size.y;
    for axis in 0..3 {
        // Boards of a side run along the floor, those of the lid across it.
        let [u, v] = [[1, 2], [2, 0], [1, 0]][axis];
        let count = (2. * size[u] / 0.2).round().max(3.) as usize;
        for side in [-1., 1.] {
            for k in 0..count {
                let mut centre = DVec3::ZERO;
                let mut half = size;
                centre[axis] = side * (size[axis] - 0.6 * beam);
                half[axis] = 0.012;
                half[u] = size[u] / count as f64 - 0.004;
                half[v] = size[v] - 0.5 * beam;
                centre[u] = (2. * k as f64 + 1. - count as f64) * size[u] / count as f64;
                all.block(centre, half, wood(3 * k + axis), 0.85);
            }
            if axis == 1 {
                continue;
            }
            // From one corner of the frame to the other.
            let long = dvec3(0., size.y - beam, size[v] - beam);
            let turn = long.y.atan2(side * long.z);
            let first = all.corners.len();
            all.block(
                DVec3::ZERO,
                dvec3(0.3 * beam, 0.8 * beam, long.length()),
                dark,
                0.75,
            );
            let (sin, cos) = turn.sin_cos();
            for corner in &mut all.corners[first..] {
                let lay = |p: [f32; 3], off: f64| {
                    let [x, y, z] = p.map(f64::from);
                    let (y, z) = (y * cos + z * sin, z * cos - y * sin);
                    let mut out = DVec3::ZERO;
                    // Turned and not mirrored, or one would see its inner side.
                    let z = if axis == 2 { -z } else { z };
                    (out[axis], out.y, out[v]) = (x + off, y, z);
                    out.as_vec3().to_array()
                };
                corner.position = lay(corner.position, side * (size[axis] - 0.35 * beam));
                corner.normal = lay(corner.normal, 0.);
            }
        }
        // Four edges along this axis.
        for i in 0..4 {
            let sign = |bit: usize| if i >> bit & 1 == 1 { 1. } else { -1. };
            let mut centre = DVec3::ZERO;
            let mut half = DVec3::splat(beam);
            half[axis] = size[axis] - 0.002 * axis as f64;
            centre[u] = sign(0) * (size[u] - beam);
            centre[v] = sign(1) * (size[v] - beam);
            all.block(centre, half, dark, 0.75);
        }
    }
    for i in 0..8 {
        let sign = |bit: usize| if i >> bit & 1 == 1 { 1. } else { -1. };
        let sign = dvec3(sign(0), sign(1), sign(2));
        let half = DVec3::splat(1.5 * beam);
        let first = all.corners.len();
        all.block(sign * (size + 0.003 - half), half, steel, 0.42);
        for corner in &mut all.corners[first..] {
            corner.metal = 0.85;
        }
    }
    all
}

/// White leather with twelve dark patches, one around each corner of an icosahedron.
fn ball() -> Shape {
    const ROUND: usize = 48;
    let golden = 0.5 * (1. + 5_f64.sqrt());
    let corners: Vec<DVec3> = (0..12)
        .map(|i| {
            let sign = |bit: usize| if i >> bit & 1 == 1 { 1. } else { -1. };
            let [a, b] = [sign(0), golden * sign(1)];
            [dvec3(0., a, b), dvec3(a, b, 0.), dvec3(b, 0., a)][i / 4].normalize()
        })
        .collect();
    let mut all = Shape::default();
    for i in 0..=ROUND / 2 {
        for k in 0..=ROUND {
            let (up, round) = (TAU * i as f64 / ROUND as f64, TAU * k as f64 / ROUND as f64);
            let out = dvec3(up.sin() * round.sin(), up.cos(), up.sin() * round.cos());
            let near = corners.iter().map(|c| c.dot(out)).fold(-1., f64::max);
            let dark = near > 0.93;
            all.corners.push(SolidVertex {
                position: (out * BALL[0]).as_vec3().to_array(),
                normal: out.as_vec3().to_array(),
                colour: if dark { [0.02; 3] } else { [0.78, 0.78, 0.76] },
                rough: 0.45,
                ..Default::default()
            });
            if i < ROUND / 2 && k < ROUND {
                let (here, below) = ((i * (ROUND + 1) + k) as u32, (ROUND + 1) as u32);
                all.indices
                    .extend([0, below, 1, 1, below, below + 1].map(|c| here + c));
            }
        }
    }
    all
}
/// Sheet steel with two hoops to roll it on, and a rim at each end.
fn drum() -> Shape {
    let [radius, half] = DRUM;
    let (wall, paint, bare) = (radius - 0.008, [0.025, 0.11, 0.2], [0.5, 0.5, 0.49]);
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
                    rough: 0.38,
                    // Paint hides the steel.
                    metal: if colour == bare { 0.85 } else { 0. },
                    ..Default::default()
                });
            }
            if k < ROUND {
                all.indices
                    .extend([0, 2, 1, 1, 2, 3].map(|c| first + 2 * k as u32 + c));
            }
        }
    }
    // The two plugs in its lid.
    for (at, wide) in [(-0.68, 0.035), (0.68, 0.02)] {
        let first = all.corners.len();
        let place = dvec3(at * wall, half - 0.012, 0.);
        all.block(place, dvec3(wide, 0.008, wide), bare, 0.35);
        for corner in &mut all.corners[first..] {
            corner.metal = 0.85;
        }
    }
    all
}
