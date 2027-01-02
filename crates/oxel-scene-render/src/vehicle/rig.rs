//! How the drawn parts of a vehicle hang together. The physics knows where the wheels
//! are and how they turn. Arms, rods, dampers and springs only follow them, and each part
//! of a model says what it hangs on and points at, see `tools/vehicles/convert.py`.
use super::{
    model::{Model, Node},
    seat,
};
use crate::vehicle::Shape;
use glam::{DQuat, DVec3};
use oxel_ground::Location;
use oxel_ground_render::{Gpu, Light, Part, SolidVertex, Solids, WheelPress};
use oxel_vehicle::{Build, Vehicle};
use oxel_walker::skeleton::Pose;
use serde_json::{Value, json};
use std::f64::consts::TAU;

/// A wheel's contact planes and measured turn about its axle. Unwrapped
/// radians distinguish a fast forward turn from a slow backward one.
#[derive(Clone, Copy, Debug)]
pub struct Tread {
    pub part: usize,
    pub press: WheelPress,
    pub spin: f64,
}

/// How somebody sits in it.
#[derive(Clone, Copy)]
pub enum Sits {
    Astride,
    /// Behind a steering wheel.
    Inside,
}

/// What a part moves with.
#[derive(Clone, Copy)]
enum On {
    Body,
    /// A hub without its steering.
    Slides(usize),
    /// A hub.
    Hub(usize),
    /// Turns with a wheel about the axis of its steering and does not slide.
    Steers(usize),
    /// Rolls too.
    Wheel(usize),
    /// Another part.
    Link(usize),
}
#[derive(Clone, Copy)]
enum Lamp {
    Head,
    Brake,
}
impl Lamp {
    fn from_tag(tag: &Value) -> Self {
        match tag.as_str() {
            Some("brake") => Self::Brake,
            Some("head") => Self::Head,
            _ => panic!("unknown vehicle light {tag}"),
        }
    }
    fn lit(self, v: &Vehicle, manned: bool) -> bool {
        manned && (matches!(self, Self::Head) || v.pressed)
    }
}

enum Dial {
    RoadSpeed(f64),
    CrankSpeed(f64),
}
impl Dial {
    fn angle(&self, v: &Vehicle) -> f64 {
        match self {
            Self::RoadSpeed(scale) => v.speed() * scale,
            Self::CrankSpeed(scale) => v.power.drive.crank * scale,
        }
    }
}

/// A spring of round wire, which has the same length of wire however far it is squeezed.
struct Coil {
    radius: f64,
    turns: f64,
    /// How much of the way from joint to joint is no coil, at both ends.
    gaps: [f64; 2],
    pieces: usize,
}
struct Link {
    name: String,
    joint: DVec3,
    on: On,
    /// Its other end, and what that is on. The part turns about its joint to point there.
    aims: Option<(DVec3, On)>,
    coil: Option<Coil>,
    lamp: Option<Lamp>,
    dial: Option<Dial>,
    /// The axis of a steering wheel.
    helm: Option<DVec3>,
    /// This link follows the physical side stand.
    stand: bool,
    /// By its place among the shapes. The second one is that of a lamp that is lit.
    shape: Option<[usize; 2]>,
}

/// How many straight pieces a turn of a coil has.
const PIECES: f64 = 16.;

pub struct Rig {
    links: Vec<Link>,
    sources: Vec<(DVec3, Lamp)>,
    rack: f64,
    shapes: Vec<Shape>,
    /// Where the hubs are while it stands, and where the axes of their steering go through.
    hubs: Vec<DVec3>,
    pivots: Vec<DVec3>,
}
/// What the driver does that shows on the vehicle.
#[derive(Clone, Copy, Default)]
pub struct Shows {
    /// Somebody is in it. The lamps are on.
    pub manned: bool,
}

fn vec(v: [f64; 3]) -> DVec3 {
    DVec3::from_array(v)
}
fn three(v: &Value) -> DVec3 {
    DVec3::from_array(std::array::from_fn(|i| v[i].as_f64().unwrap_or(0.)))
}

impl Rig {
    /// One vehicle in a landscape. For a fleet, upload the shapes once per
    /// kind and combine [Self::parts] with keys unique to each vehicle.
    pub fn solids(&self, gpu: &Gpu) -> Solids {
        let mut solids = Solids::default();
        for shape in &self.shapes {
            shape.upload(gpu, &mut solids);
        }
        solids
    }

    /// Update the shapes returned by [Self::solids] before a draw. The number
    /// of each part stays the same as links move and lamps turn on and off.
    pub fn show(&self, solids: &mut Solids, v: &Vehicle, shows: Shows, at: Location) {
        let mut parts = self.parts(v, shows, at);
        for (i, part) in parts.iter_mut().enumerate() {
            part.key = i as u64 + 1;
        }
        solids.show(parts);
        for (part, load) in self.contacts(v) {
            solids.press(part as u64 + 1, load);
        }
        solids.lights = self.lights(v, at, shows.manned);
    }

    /// `middle` is where the build counts from in the axes of the model.
    pub fn new(build: &Build, middle: [f64; 3], model: Option<&[u8]>) -> Self {
        let middle = vec(middle);
        let hub = |m: &oxel_vehicle::build::Mount| vec(m.at) + vec(m.way) * m.spring.stands;
        let hubs: Vec<_> = build.mounts.iter().map(hub).collect();
        let model = match model {
            Some(file) => Model::read(file).expect("the model came with the program"),
            None => plain(build, &hubs, middle),
        };
        let names: Vec<_> = model.nodes.iter().map(|n| n.name.clone()).collect();
        let on = |word: &Value| {
            let word = word.as_str().unwrap_or("body");
            let at = word.find(|c: char| c.is_ascii_digit());
            let (kind, wheel) = word.split_at(at.unwrap_or(word.len()));
            let wheel = wheel.parse().ok().filter(|&i: &usize| i < hubs.len());
            // These words come first, as a node can have the same name.
            match (kind, wheel) {
                ("slides", Some(i)) => On::Slides(i),
                ("hub", Some(i)) => On::Hub(i),
                ("steer", Some(i)) => On::Steers(i),
                ("wheel", Some(i)) => On::Wheel(i),
                ("body", _) => On::Body,
                _ => On::Link(
                    names
                        .iter()
                        .position(|n| n == word)
                        .expect("a part hangs on another part"),
                ),
            }
        };
        let mut shapes: Vec<Shape> = vec![];
        let mut keep = |shape: Shape| {
            shapes.push(shape);
            shapes.len() - 1
        };
        let mut links = vec![];
        let mut sources = vec![];
        let mut rack = HELM;
        // Coils that are alike share their pieces, so that all are drawn at once.
        let mut wires: Vec<([i64; 3], usize)> = vec![];
        let mut meshes: Vec<(u64, [usize; 2])> = vec![];
        for node in &model.nodes {
            let Node { extras, shape, .. } = node;
            let joint = node.joint - middle;
            let has = |key: &str| extras.get(key).filter(|v| !v.is_null());
            let aims = has("aims").map(|a| (three(&a[0]) - middle, on(&a[1])));
            let number = |v: &Value| v.as_f64().unwrap_or(0.);
            if let Some(turns) = has("lock_turns") {
                rack = number(turns) * TAU / (2. * build.steering.lock);
            }
            if let Some(source) = has("source") {
                sources.push((joint, Lamp::from_tag(source)));
            }
            let mut link = Link {
                name: node.name.clone(),
                joint,
                on: on(&extras["on"]),
                aims,
                coil: None,
                lamp: has("lamp").map(Lamp::from_tag),
                dial: has("scale_end").map(|end| {
                    let scale = number(&extras["sweep"]) / number(end);
                    match node.name.as_str() {
                        "speedometer" => Dial::RoadSpeed(scale * 3.6),
                        "tachometer" => Dial::CrankSpeed(scale * 60. / TAU),
                        other => panic!("unknown dial {other}"),
                    }
                }),
                helm: has("helm").map(three),
                stand: has("stand").is_some(),
                shape: None,
            };
            if let (Some(c), Some((end, _))) = (has("coil"), aims) {
                let [radius, wire, turns, a, b] = std::array::from_fn(|i| number(&c[i]));
                let pieces = (PIECES * turns.abs()).ceil().max(1.);
                // Long enough for a spring that hangs free, a little more than at rest.
                let rise = 1.3 * ((end - joint).length() - a - b) / pieces;
                let long = (TAU * radius * turns / pieces).hypot(rise);
                let same = [radius, wire, long].map(|x| (x * 2e3).round() as i64);
                let found = wires.iter().find(|w| w.0 == same).map(|w| w.1);
                let piece = found.unwrap_or_else(|| {
                    let colour = three(&extras["colour"]).as_vec3().to_array();
                    let look = [&extras["rough"], &extras["metal"]].map(|v| number(v) as f32);
                    let piece = keep(wire_piece(wire, long, colour, look));
                    wires.push((same, piece));
                    piece
                });
                link.shape = Some([piece; 2]);
                link.coil = Some(Coil {
                    radius,
                    turns,
                    gaps: [a, b],
                    pieces: pieces as usize,
                });
            } else if let Some(had) = meshes.iter().find(|m| Some(m.0) == node.mesh) {
                link.shape = Some(had.1);
            } else if !shape.indices.is_empty() {
                let plate = build.stand_plate().filter(|_| link.stand);
                let with = plate.map(|p| plated(shape, p));
                let shape = with.as_ref().unwrap_or(shape);
                let copy = |glow: f32| Shape {
                    corners: shape
                        .corners
                        .iter()
                        .map(|c| SolidVertex { glow, ..*c })
                        .collect(),
                    indices: shape.indices.clone(),
                    glass: has("glass").is_some(),
                    rubber: matches!(link.on, On::Wheel(_)) || has("spare").is_some(),
                    ..Default::default()
                };
                let dark = keep(copy(0.));
                let lit = match link.lamp {
                    None => dark,
                    Some(Lamp::Head) => keep(copy(HEAD)),
                    Some(Lamp::Brake) => keep(copy(BRAKE)),
                };
                link.shape = Some([dark, lit]);
                meshes.extend(node.mesh.map(|m| (m, [dark, lit])));
            }
            links.push(link);
        }
        let pivots = build.mounts.iter().map(|m| vec(m.pivot)).collect();
        Self {
            links,
            sources,
            rack,
            shapes,
            hubs,
            pivots,
        }
    }
    /// The shapes, once for the renderer.
    pub fn shapes(&self) -> Vec<Shape> {
        let copy = |s: &Shape| Shape {
            corners: s.corners.clone(),
            indices: s.indices.clone(),
            ..*s
        };
        self.shapes.iter().map(copy).collect()
    }
    /// Where a place is now that is at `at` while the vehicle stands, and how what it is
    /// on has turned since, in the axes of the body.
    fn now(&self, v: &Vehicle, shows: Shows, on: On, at: DVec3) -> (DVec3, DQuat) {
        let hub = |i: usize| vec(v.wheels[i].local_position());
        let steer = |i: usize| {
            let w = &v.wheels[i];
            DQuat::from_axis_angle(vec(w.mount.kingpin), w.steer)
        };
        let about = |turn: DQuat, was: DVec3, is: DVec3| (is + turn * (at - was), turn);
        match on {
            On::Body => (at, DQuat::IDENTITY),
            On::Slides(i) => about(DQuat::IDENTITY, self.hubs[i], hub(i)),
            On::Hub(i) => about(steer(i), self.hubs[i], hub(i)),
            On::Steers(i) => about(steer(i), self.pivots[i], self.pivots[i]),
            On::Wheel(i) => {
                let turn = steer(i) * DQuat::from_rotation_x(v.wheels[i].spin);
                about(turn, self.hubs[i], hub(i))
            }
            On::Link(i) => {
                let link = &self.links[i];
                let (joint, turn, _) = self.place(v, shows, link);
                about(turn, link.joint, joint)
            }
        }
    }
    /// Where the joint of a part is, how it is turned and the way from there to its other
    /// end, in the axes of the body.
    fn place(&self, v: &Vehicle, shows: Shows, link: &Link) -> (DVec3, DQuat, DVec3) {
        let (joint, mut turn) = self.now(v, shows, link.on, link.joint);
        let mut way = DVec3::ZERO;
        if let Some((at, on)) = link.aims {
            way = self.now(v, shows, on, at).0 - joint;
            // Along with what it hangs on, and then the shortest way round.
            let was = turn * (at - link.joint);
            if let (Some(was), Some(is)) = (was.try_normalize(), way.try_normalize()) {
                turn = DQuat::from_rotation_arc(was, is) * turn;
            }
        }
        if let Some(dial) = &link.dial {
            turn *= DQuat::from_rotation_z(dial.angle(v));
        }
        if let Some(axis) = link.helm {
            turn *= DQuat::from_axis_angle(axis.normalize(), self.rack * steering(v));
        }
        if link.stand {
            turn *= DQuat::from_array(v.stand_turn());
        }
        (joint, turn, way)
    }
    /// A lens can span the whole nose. Each projector behind it has a
    /// separate origin in the model and casts into the shared light list.
    pub fn lights(&self, v: &Vehicle, at: Location, manned: bool) -> Vec<Light> {
        let turn = DQuat::from_array(v.orientation);
        self.sources
            .iter()
            .filter(|(_, lamp)| lamp.lit(v, manned))
            .map(|&(joint, lamp)| {
                let here = at.translated((turn * joint).to_array());
                match lamp {
                    Lamp::Head => {
                        // Aim just below the horizon. Roughly 15 kcd for a dipped beam.
                        let way = turn * DVec3::new(0., -0.035, 1.).normalize();
                        Light::spot(
                            here,
                            [55., 51., 45.],
                            72.,
                            0.07,
                            way.as_vec3().to_array(),
                            0.24,
                        )
                    }
                    Lamp::Brake => Light::point(here, [0.72, 0.015, 0.008], 4., 0.085),
                }
            })
            .collect()
    }
    /// All drawn parts in the world, for a vehicle that is `at` a place.
    pub fn parts(&self, v: &Vehicle, shows: Shows, at: Location) -> Vec<Part> {
        let body = DQuat::from_array(v.orientation);
        let pieces = |l: &Link| l.coil.as_ref().map_or(1, |c| c.pieces);
        let mut parts = Vec::with_capacity(self.links.iter().map(pieces).sum());
        for link in &self.links {
            let Some([dark, lit]) = link.shape else {
                continue;
            };
            let on = link.lamp.is_some_and(|l| l.lit(v, shows.manned));
            let mut put = |here: DVec3, turn: DQuat| {
                parts.push(Part {
                    key: 0,
                    shape: if on { lit } else { dark },
                    at: at.translated((body * here).to_array()),
                    turn: (body * turn).normalize().to_array(),
                });
            };
            let (joint, turn, way) = self.place(v, shows, link);
            let (Some(coil), Some((end, _))) = (&link.coil, link.aims) else {
                put(joint, turn);
                continue;
            };
            coil.bend(joint, way, turn * aside(end - link.joint), put);
        }
        parts
    }
    /// Which of them turn with a wheel, and with which.
    fn rolling(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let mut next = 0;
        let drawn = self.links.iter().filter(|l| l.shape.is_some());
        drawn.filter_map(move |link| {
            let part = next;
            next += link.coil.as_ref().map_or(1, |c| c.pieces);
            match link.on {
                On::Wheel(wheel) => Some((part, wheel)),
                _ => None,
            }
        })
    }
    /// The supports at each hub, in the order of [Self::parts]. Each
    /// plane goes through the witness on the rubber, also in a banked turn.
    pub fn contacts<'a>(
        &'a self,
        v: &'a Vehicle,
    ) -> impl Iterator<Item = (usize, WheelPress)> + 'a {
        self.treads(v).map(|t| (t.part, t.press))
    }
    /// Supports and wheel rotation, in the same order as [`Self::parts`].
    pub fn treads<'a>(&'a self, v: &'a Vehicle) -> impl Iterator<Item = Tread> + 'a {
        self.rolling().map(|(part, i)| {
            let w = &v.wheels[i];
            let rim = w.mount.tyre.rim;
            let plane = |out, point| {
                let normal = vec(out).normalize_or(DVec3::Y);
                let distance = normal.dot(vec(w.position) - vec(point));
                let axis = normal * (rim[0][0] + rim[1][0]);
                axis.extend(distance).as_vec4().to_array()
            };
            let pair = [0, 1].map(|i| {
                let p = &w.patches[i];
                if p.load > 0. || p.compression > 0. {
                    plane(p.normal, p.point)
                } else if i == 0 && w.grounded {
                    plane(w.normal, w.point)
                } else {
                    [0.; 4]
                }
            });
            Tread {
                part,
                press: WheelPress::new(pair),
                spin: w.spin,
            }
        })
    }
    /// Walk every drawn part in order and fold its coat load into body or wheel axes.
    pub fn weigh_parts(
        &self,
        v: &Vehicle,
        shows: Shows,
        coat: impl Fn(usize) -> Option<(oxel_coat::Load, f64)>,
    ) -> (oxel_coat::Load, [(oxel_coat::Load, f64); 8]) {
        let mut body = oxel_coat::Load::default();
        let mut wheels = [(oxel_coat::Load::default(), 0f64); 8];
        let mut next = 0usize;
        for link in self.links.iter().filter(|l| l.shape.is_some()) {
            let count = link.coil.as_ref().map_or(1, |c| c.pieces);
            for k in 0..count {
                let part = next + k;
                let Some((load, depth)) = coat(part) else {
                    continue;
                };
                if load.kg <= 0. && depth <= 0. {
                    continue;
                }
                match link.on {
                    On::Wheel(wheel) if wheel < wheels.len() => {
                        let off = (link.joint - self.hubs[wheel]).to_array();
                        wheels[wheel].0.add(&load.in_frame(off, [0., 0., 0., 1.]));
                        let full = crate::vehicle::coats::filled(v, wheel, depth);
                        wheels[wheel].1 = wheels[wheel].1.max(full);
                    }
                    _ => {
                        let (joint, turn, _) = self.place(v, shows, link);
                        body.add(&load.in_frame(joint.to_array(), turn.to_array()));
                    }
                }
            }
            next += count;
        }
        (body, wheels)
    }
    fn find(&self, name: &str) -> Option<&Link> {
        self.links.iter().find(|l| l.name == name)
    }
    /// Whoever drives it.
    pub fn driver(&self, v: &Vehicle, at: Location, sits: Sits) -> Pose {
        let body = DQuat::from_array(v.orientation);
        seat::fit(at, body, &self.seat(v, sits), Some(v))
    }
    fn seat(&self, v: &Vehicle, sits: Sits) -> seat::Seat {
        let steer = steering(v);
        let joint = |name: &str| self.find(name).map(|l| l.joint);
        let find = |name: &str, else_at: [f64; 3]| joint(name).unwrap_or(vec(else_at));
        // The right one is as far on the other side of a middle.
        let pair = |left: &str, else_at: [f64; 3], middle: f64| {
            let [x, y, z] = else_at;
            let right = left.replace("left", "right");
            [find(left, else_at), find(&right, [2. * middle - x, y, z])]
        };
        match sits {
            Sits::Astride => oxel_walker::motorcycle::astride(v),
            Sits::Inside => {
                let hub = find("steering_wheel", [0.35, 0.35, 0.45]);
                let axis = self.links.iter().find_map(|l| l.helm);
                let axis = axis.unwrap_or(DVec3::new(0., 0.45, -0.9)).normalize();
                // Nobody crosses their arms: they let the rim slip through further on.
                let turn = DQuat::from_axis_angle(axis, (self.rack * steer).clamp(-1.1, 1.1));
                let held = |p: DVec3| hub + turn * (p - hub);
                let hips = find("seat_driver", [hub.x, -0.1, hub.z - 0.55]);
                let [x, y, z] = (hub - hips).to_array();
                let gas = v.power.drive.motor.pedal.gas.clamp(0., 1.);
                seat::Seat {
                    hips,
                    leans: [-0.2, 0.],
                    hands: pair("grip_left", [hub.x + 0.18, hub.y, hub.z], hub.x).map(held),
                    palms: [turn * -DVec3::X, turn * DVec3::X],
                    feet: [
                        find(
                            "pedal_left",
                            [hips.x + 0.12, hips.y - 0.2, hips.z + z + 0.35],
                        ),
                        find(
                            "pedal_right",
                            [hips.x + x - 0.1, hips.y - y.abs() * 0.4, hips.z + z + 0.35],
                        ),
                    ],
                    toes: [-0.7, -0.7 + 0.3 * gas],
                    gaze: DQuat::from_rotation_y(0.8 * steer) * DVec3::Z,
                }
            }
        }
    }
}

/// Lamps as multiples of the colour of their glass.
const HEAD: f32 = 12.;
const BRAKE: f32 = 8.;
/// How many times as far as the wheels a steering wheel turns.
const HELM: f64 = 8.;

/// How far the steering is turned: the mean of the wheels that follow it, as the inner one
/// turns further.
fn steering(v: &Vehicle) -> f64 {
    let turns = v.wheels.iter().filter(|w| w.mount.steers > 0.);
    let (sum, count) = turns.fold((0., 0.), |(s, n), w| (s + w.steer, n + w.mount.steers));
    if count > 0. { sum / count } else { 0. }
}
/// A direction across another one, always the same.
fn aside(way: DVec3) -> DVec3 {
    way.cross(DVec3::new(0.3, 0.5, 0.8)).normalize()
}
impl Coil {
    /// Where its pieces are when it goes from a joint along `way`, beginning at `side`.
    fn bend(&self, joint: DVec3, way: DVec3, side: DVec3, mut put: impl FnMut(DVec3, DQuat)) {
        let long = (way.length() - self.gaps[0] - self.gaps[1]).max(1e-3);
        let way = way.normalize_or(DVec3::Y);
        let (x, y) = (side, way.cross(side));
        let whole = TAU * self.turns;
        for k in 0..self.pieces {
            let share = (k as f64 + 0.5) / self.pieces as f64;
            let (sin, cos) = (whole * share).sin_cos();
            let here = way * (self.gaps[0] + long * share) + (x * cos + y * sin) * self.radius;
            let along = way * long + (y * cos - x * sin) * (self.radius * whole);
            let turn = DQuat::from_rotation_arc(DVec3::Z, along.normalize_or(DVec3::Z));
            put(joint + here, turn);
        }
    }
}
/// A straight piece of round wire along Z, with round ends that hide in the next pieces.
fn wire_piece(thick: f64, long: f64, colour: [f32; 3], [rough, metal]: [f32; 2]) -> Shape {
    const AROUND: u32 = 10;
    let mut shape = Shape::default();
    let half = 0.5 * long;
    // How far along, how far out, and how far the surface looks along.
    let rings = [
        (-half - 0.8 * thick, 0.6 * thick, -0.8),
        (-half, thick, 0.),
        (half, thick, 0.),
        (half + 0.8 * thick, 0.6 * thick, 0.8),
    ];
    for (z, far, along) in rings {
        for i in 0..AROUND {
            let (sin, cos) = (TAU * f64::from(i) / f64::from(AROUND)).sin_cos();
            let out = (1_f64 - along * along).sqrt();
            shape.corners.push(SolidVertex {
                position: [far * cos, far * sin, z].map(|x| x as f32),
                normal: [out * cos, out * sin, along].map(|x| x as f32),
                colour,
                rough: rough.max(0.06),
                metal,
                ..Default::default()
            });
        }
    }
    for ring in 0..rings.len() as u32 - 1 {
        for i in 0..AROUND {
            let (a, b) = (ring * AROUND + i, ring * AROUND + (i + 1) % AROUND);
            let (c, d) = (a + AROUND, b + AROUND);
            shape.indices.extend([a, b, c, b, d, c]);
        }
    }
    shape
}

/// The side stand with the wide plate that somebody bolted under it.
fn plated(stand: &Shape, (at, lies, half): ([f64; 3], [f64; 4], [f64; 3])) -> Shape {
    const STEEL: ([f32; 3], f32, f32) = ([0.32, 0.32, 0.31], 0.45, 0.9);
    let mut plate = Shape::default();
    plate.block(DVec3::ZERO, vec(half), STEEL.0, STEEL.1);
    let turn = DQuat::from_array(lies);
    for c in &mut plate.corners {
        c.position = (vec(at) + turn * DVec3::from(c.position.map(f64::from)))
            .as_vec3()
            .to_array();
        c.normal = (turn * DVec3::from(c.normal.map(f64::from)))
            .as_vec3()
            .to_array();
        c.metal = STEEL.2;
    }
    let first = stand.corners.len() as u32;
    Shape {
        corners: [&stand.corners[..], &plate.corners].concat(),
        indices: stand
            .indices
            .iter()
            .copied()
            .chain(plate.indices.iter().map(|i| first + i))
            .collect(),
        ..*stand
    }
}

/// A vehicle without a model, from its numbers alone: its shell and its wheels.
fn plain(build: &Build, hubs: &[DVec3], middle: DVec3) -> Model {
    let mut body = Shape::default();
    for [low, high] in &build.body.shell {
        let (low, high) = (vec(*low), vec(*high));
        body.block(
            0.5 * (low + high),
            0.5 * (high - low),
            [0.35, 0.07, 0.03],
            0.4,
        );
    }
    let node = |name: String, joint: DVec3, shape: Shape| Node {
        extras: json!({ "on": name }),
        mesh: None,
        name,
        joint: joint + middle,
        shape,
    };
    let mut nodes = vec![node("body".into(), DVec3::ZERO, body)];
    for (i, (mount, hub)) in build.mounts.iter().zip(hubs).enumerate() {
        nodes.push(node(format!("wheel{i}"), *hub, round(&mount.tyre)));
    }
    Model { nodes }
}
/// A tyre with its outline, and five spokes.
fn round(tyre: &oxel_vehicle::build::Tyre) -> Shape {
    const AROUND: u32 = 96;
    const ACROSS: u32 = 16;
    let mut shape = Shape::default();
    let (inner, half) = (tyre.rim[0][0], 0.5 * tyre.width);
    for i in 0..=AROUND {
        let (sin, cos) = (TAU * f64::from(i) / f64::from(AROUND)).sin_cos();
        for k in 0..=ACROSS {
            let (s, c) = (std::f64::consts::PI * f64::from(k) / f64::from(ACROSS)).sin_cos();
            let far = inner + (tyre.radius - inner) * s.powf(0.4);
            let normal = DVec3::new(-c, s * cos, s * sin);
            shape.corners.push(SolidVertex {
                position: DVec3::new(-c * half, far * cos, far * sin)
                    .as_vec3()
                    .to_array(),
                normal: normal.as_vec3().to_array(),
                colour: [0.02; 3],
                rough: 0.9,
                ..Default::default()
            });
        }
    }
    for i in 0..AROUND {
        for k in 0..ACROSS {
            let a = i * (ACROSS + 1) + k;
            let b = a + ACROSS + 1;
            shape.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    let mut spokes = Shape::default();
    spokes.block(
        DVec3::ZERO,
        DVec3::new(0.3 * half, inner, 0.05),
        [0.5; 3],
        0.3,
    );
    let first = shape.corners.len() as u32;
    for n in 0..3 {
        let turn = DQuat::from_rotation_x(TAU * f64::from(n) / 6.).as_quat();
        let base = first + n * spokes.corners.len() as u32;
        shape
            .corners
            .extend(spokes.corners.iter().map(|c| SolidVertex {
                position: (turn * glam::Vec3::from(c.position)).to_array(),
                normal: (turn * glam::Vec3::from(c.normal)).to_array(),
                metal: 1.,
                ..*c
            }));
        shape
            .indices
            .extend(spokes.indices.iter().map(|i| base + i));
    }
    shape
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_vehicle::fleet;

    #[test]
    fn a_vehicle_at_rest_is_drawn_as_its_model_was_made() {
        for kind in crate::vehicle::kinds() {
            let build = kind.build();
            let rig = &kind.rig;
            let v = Vehicle::new(build);
            let manned = Shows { manned: true };
            for link in &rig.links {
                let (joint, turn, _) = rig.place(&v, manned, link);
                let off = (joint - link.joint).length();
                assert!(off < 0.012, "{}: {off} m", link.name);
                let dial = link.dial.as_ref().map_or(0., |d| d.angle(&v));
                let turned = turn.angle_between(DQuat::from_rotation_z(dial));
                assert!(turned < 0.05, "{}: {turned} rad", link.name);
            }
            assert!(!rig.parts(&v, manned, Location::ZERO).is_empty());
        }
    }
    #[test]
    fn rubber_clears_a_kerb_while_the_tyre_unloads() {
        for kind in crate::vehicle::kinds() {
            let rig = kind.rig();
            let mut v = Vehicle::new(kind.build());
            for w in &mut v.wheels {
                w.grounded = false;
                w.patches[0] = oxel_vehicle::PatchPlane {
                    normal: [0., 0.8, -0.6],
                    point: (vec(w.position)
                        - DVec3::new(0., 0.8, -0.6) * (w.mount.tyre.radius - 0.012))
                        .to_array(),
                    compression: 0.012,
                    ..Default::default()
                };
            }
            for ((_, i), (_, press)) in rig.rolling().zip(rig.contacts(&v)) {
                let wheel = &v.wheels[i];
                let [x, y, z, d] = press.planes()[0].map(f64::from);
                let n = DVec3::new(x, y, z).normalize_or_zero();
                assert!(
                    n.distance(DVec3::new(0., 0.8, -0.6)) < 1e-3
                        && (d - wheel.mount.tyre.radius + 0.012).abs() < 0.001,
                    "{} wheel {i}: {press:?}",
                    kind.key
                );
            }
        }
    }

    #[test]
    fn the_loaded_tread_meets_the_ground_without_moving_the_rim() {
        use oxel_ground::systems::ground::{Ground, Surface};
        use oxel_vehicle::{Controls, Road, TyreKind};
        struct Level;
        impl Ground for Level {
            fn sample(&self, _: f64, _: f64) -> Surface {
                Surface::default()
            }
        }
        impl Road for Level {}

        let mut misses = vec![];
        for kind in crate::vehicle::kinds() {
            let rig = kind.rig();
            let mut v = Vehicle::new(kind.build()).put(0., 0., 0., &Level);
            let input = Controls {
                brake: true,
                tyre: TyreKind::AllTerrain,
                ..Default::default()
            };
            for _ in 0..90 {
                v.step(1. / 60., input, &mut Level);
            }
            let at = Location::ZERO.translated(v.position);
            let parts = rig.parts(&v, Shows { manned: true }, at);
            for ((part, i), (loaded, press)) in rig.rolling().zip(rig.contacts(&v)) {
                assert_eq!(part, loaded);
                let wheel = &v.wheels[i];
                assert!(wheel.grounded);
                let rim = wheel.mount.tyre.rim[0][0];
                let at = parts[part].at.relative_to(Location::ZERO);
                let turn = DQuat::from_array(parts[part].turn);
                let shape = &rig.shapes[parts[part].shape];
                assert!(shape.rubber);
                let mut low = f64::INFINITY;
                for vertex in &shape.corners {
                    let local = vec(vertex.position.map(f64::from));
                    let arm = turn * local;
                    let [x, y, z, d] = press.planes()[0].map(f64::from);
                    let plane = DVec3::new(x, y, z);
                    let n = plane.normalize();
                    let stroke = (local.y.hypot(local.z) - plane.length()).max(0.);
                    let bent = arm + n * (-arm.dot(n) - d).clamp(0., stroke);
                    if local.y.hypot(local.z) <= rim {
                        assert_eq!(arm, bent);
                    }
                    low = low.min(at[1] + bent.y);
                }
                if low.abs() > 0.002 {
                    misses.push((kind.key, i, (low * 1e3).round()));
                }
            }
        }
        assert!(misses.is_empty(), "clearance in mm {misses:?}");
    }

    #[test]
    fn sedan_lenses_instruments_and_wheels_follow_the_chassis() {
        let rig = &crate::vehicle::SEDAN.rig;
        let mut car = Vehicle::new(fleet::sedan());
        assert!((rig.rack - 14.).abs() < 1e-5);
        car.orientation = DQuat::from_rotation_y(TAU / 4.).to_array();
        let at = Location::new(200., 5., -300.);
        assert!(rig.lights(&car, at, false).is_empty());
        let beams = rig.lights(&car, at, true);
        assert_eq!(beams.len(), 2);
        for beam in beams {
            assert!(beam.way[0] > 0.99 && beam.way[1] < 0.);
            assert!(beam.at.relative_to(at)[0] > 1.7);
        }
        car.pressed = true;
        assert_eq!(rig.lights(&car, at, true).len(), 4);
        assert_eq!(
            rig.rolling().map(|(_, i)| i).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        assert!(rig.shapes.iter().any(|s| s.glass));
        car.velocity = [100. / 3.6, 0., 0.];
        car.power.drive.crank = 4000. * TAU / 60.;
        for needle in ["tachometer", "speedometer"] {
            let link = rig.find(needle).unwrap();
            let (_, turn, _) = rig.place(&car, Shows { manned: true }, link);
            assert!(turn.angle_between(DQuat::from_rotation_z(TAU * 0.36)) < 0.0001);
        }
    }
    #[test]
    fn braking_on_both_wheels_brings_the_boot_smoothly_to_the_road() {
        use oxel_ground::{Ground, Road, systems::ground::Surface};
        use oxel_vehicle::Controls;
        use oxel_walker::skeleton::Joint;

        struct Slope(f64);
        impl Ground for Slope {
            fn sample(&self, x: f64, _: f64) -> Surface {
                Surface {
                    height: -self.0 * x,
                    normal: DVec3::new(self.0, 1., 0.).normalize().to_array(),
                    ..Default::default()
                }
            }
        }
        impl Road for Slope {}
        let kind = &crate::vehicle::MOTORCYCLE;
        // The quickest step catches a fall, half a metre from the peg at the most. It starts and
        // ends gently, so its peak is one and a half times the mean.
        let build = kind.build();
        let quick = build.rider.expect("a rider").ways.feet.reaches[1];
        let most = 1.5 * 0.5 / quick;
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            for grade in [-0.12, 0., 0.12] {
                let mut road = Slope(grade);
                let mut v = Vehicle::new(kind.build()).put(0., 0., 0., &road);
                v.velocity = [0., 0., 3.];
                for w in &mut v.wheels {
                    w.omega = v.velocity[2] / (w.mount.tyre.radius - w.deflection);
                }
                v.sync_wheels();
                let toes = |v: &Vehicle| {
                    let pose = kind.rig().driver(v, Location::ZERO, kind.sits);
                    [Joint::ToesL, Joint::ToesR].map(|joint| vec(pose.joints[joint as usize].at))
                };
                let pegs = toes(&v);
                let mut previous = pegs;
                let turn = |v: &Vehicle| DQuat::from_array(v.orientation);
                let mut turned = turn(&v);
                for i in 0..4 * hz {
                    v.step(
                        dt,
                        Controls {
                            brake: true,
                            handbrake: true,
                            ..Controls::default()
                        },
                        &mut road,
                    );
                    let now = toes(&v);
                    for ((a, b), peg) in previous.into_iter().zip(now).zip(pegs) {
                        let speed = (a - b).length() / dt;
                        let way = peg.distance(b);
                        assert!(
                            way < 0.5,
                            "{hz} Hz, grade {grade}, frame {i}: {way} m from the peg"
                        );
                        // A boot over the ground also moves as the machine turns above it.
                        let turns = turned.angle_between(turn(&v)) * b.length() / dt;
                        assert!(
                            speed < most + turns,
                            "{hz} Hz, grade {grade}, frame {i}: boot jumped at {speed} m/s"
                        );
                    }
                    previous = now;
                    turned = turn(&v);
                }
            }
        }
    }

    #[test]
    fn the_host_and_the_drawn_motorcycle_share_seat_bars_and_pegs() {
        let kind = &crate::vehicle::MOTORCYCLE;
        let rig = kind.rig();
        let mut v = Vehicle::new(kind.build());
        let walking = oxel_walker::Person::new(oxel_ground::Location::ZERO, 0.);
        assert!((v.mass() - 204. - walking.mass()).abs() < 1e-6);
        for steer in [-0.65, -0.2, 0., 0.2, 0.65] {
            v.wheels[0].steer = steer;
            for (n, (name, at)) in ["seat", "grip_left", "grip_right", "peg_left", "peg_right"]
                .into_iter()
                .zip(v.saddle())
                .enumerate()
            {
                let marker = rig.find(name).expect("motorcycle attachment").joint;
                let expected = if (1..=2).contains(&n) {
                    rig.now(&v, Shows { manned: true }, On::Steers(0), marker).0
                } else {
                    marker
                };
                let error = expected.distance(vec(at));
                assert!(
                    error < 0.0001,
                    "{name} at steer {steer} misses by {error} m"
                );
            }
        }
    }

    /// What bears on the ground is what one sees there.
    #[test]
    fn the_plate_under_the_stand_is_drawn_where_it_bears() {
        let kind = &crate::vehicle::MOTORCYCLE;
        let rig = kind.rig();
        let mut v = Vehicle::new(kind.build());
        v.rest_on_stand();
        let i = rig.links.iter().position(|l| l.stand).expect("a stand");
        let shape = rig.links[i].shape.expect("a drawn stand")[0];
        let (turn, body) = (
            DQuat::from_array(v.stand_turn()),
            DQuat::from_array(v.orientation),
        );
        let world = |c: &SolidVertex| {
            let at = DVec3::from(c.position.map(f64::from));
            vec(v.position) + body * (rig.links[i].joint + turn * at)
        };
        let shoe = v.stand_shoe().expect("the stand is down");
        let low: Vec<DVec3> = rig.shapes[shape]
            .corners
            .iter()
            .map(world)
            .filter(|p| p.y < shoe[1] + 0.002)
            .collect();
        let wide = |k: usize| {
            let along = low.iter().map(|p| p[k]);
            along.clone().fold(f64::MIN, f64::max) - along.fold(f64::MAX, f64::min)
        };
        assert!((wide(0) - 0.08).abs() < 0.01, "{} m wide", wide(0));
        assert!((wide(2) - 0.1).abs() < 0.01, "{} m long", wide(2));
    }

    #[test]
    fn the_visible_boot_bears_where_the_rider_puts_it() {
        use oxel_ground::{Ground, Road, systems::ground::Surface};
        use oxel_walker::skeleton::Joint;
        struct Level;
        impl Ground for Level {
            fn sample(&self, _: f64, _: f64) -> Surface {
                Surface::default()
            }
        }
        impl Road for Level {}
        let mut missed = Vec::new();
        let kind = &crate::vehicle::MOTORCYCLE;
        for height in [1.50, 1.60, 1.76, 1.92, 2.05] {
            // Turned far enough that they change to the foot of that side.
            for steer in [0., -0.35, 0.35] {
                let mut v = Vehicle::new(kind.build()).put(0., 0., 0., &Level);
                v.stance.as_mut().unwrap().person.height = height;
                for _ in 0..180 {
                    v.step(
                        1. / 60.,
                        oxel_vehicle::Controls {
                            steer,
                            brake: true,
                            ..Default::default()
                        },
                        &mut Level,
                    );
                }
                // With straight bars they pick either.
                let side = usize::from(v.feels.soles[0].is_none());
                if steer != 0. {
                    assert_eq!(side, usize::from(steer < 0.), "{height} m, bars {steer}");
                }
                let target = vec(v.feels.soles[side].expect("foot on the road"));
                let seat = kind.rig().seat(&v, kind.sits);
                let pose = seat::fit(Location::ZERO, DQuat::IDENTITY, &seat, Some(&v));
                let toe = pose.joints[Joint::ToesL as usize + side];
                let sole = vec(toe.at) - DQuat::from_array(toe.turn) * DVec3::Y * 0.045;
                let hands = seat.gaps_in(&pose);
                let gap = sole.distance(target);
                // Somebody of 1.5 m leans 21° to stand with the bars turned, and holds the far grip
                // by its end.
                let reach = if height < 1.6 { 0.025 } else { 0.015 };
                if gap > 0.015 || hands.iter().any(|&h| h > reach) {
                    missed.push((height, steer, gap, hands));
                }
            }
        }
        assert!(
            missed.is_empty(),
            "height, bars, foot and hand gaps {missed:?}"
        );
    }

    /// Compare a load in the ground with the boot that the player sees
    /// in that very frame. A hollow can be out of reach altogether.
    #[test]
    fn a_boot_cannot_press_the_road_from_the_air() {
        use oxel_ground::{Contact, Ground, Road, Underside, systems::ground::Surface};
        use oxel_vehicle::Controls;
        use oxel_walker::skeleton::Joint;

        struct Verge {
            drop: f64,
            load: Option<Contact>,
        }
        impl Ground for Verge {
            fn sample(&self, x: f64, _: f64) -> Surface {
                let height = if x.abs() > 0.2 { -self.drop } else { 0. };
                Surface {
                    height,
                    ..Default::default()
                }
            }
            fn apply_shape(&mut self, c: Contact, _: &Underside) {
                if c.normal_load > 1. {
                    self.load = Some(c);
                }
            }
        }
        impl Road for Verge {}

        let kind = &crate::vehicle::MOTORCYCLE;
        let mut misses = Vec::new();
        for hz in [30, 60, 144] {
            for height in [1.60, 1.76, 1.92] {
                for drop in [0., 0.12] {
                    let mut bed = Verge { drop, load: None };
                    let mut v = Vehicle::new(kind.build()).put(0., 0., 0., &bed);
                    v.stance.as_mut().unwrap().person.height = height;
                    v.velocity = [0., 0., 1.8];
                    for wheel in &mut v.wheels {
                        wheel.omega = 1.8 / (wheel.mount.tyre.radius - wheel.deflection);
                    }
                    v.sync_wheels();
                    let mut largest = 0_f64;
                    let mut contacts = 0;
                    for _ in 0..3 * hz {
                        bed.load = None;
                        v.step(
                            1. / f64::from(hz),
                            Controls {
                                brake: true,
                                handbrake: true,
                                ..Default::default()
                            },
                            &mut bed,
                        );
                        if v.lean()[0].abs() > 0.35 {
                            break;
                        }
                        if let Some(c) = bed.load {
                            let side = usize::from(c.point[0] < v.position[0]);
                            let pose = kind.rig().driver(&v, Location::ZERO, kind.sits);
                            let toe = pose.joints[Joint::ToesL as usize + side];
                            let sole = vec(toe.at) - DQuat::from_array(toe.turn) * DVec3::Y * 0.045;
                            largest = largest.max(v.position[1] + sole.y - c.point[1]);
                            contacts += 1;
                        }
                    }
                    if largest > 0.015 || (drop == 0. && contacts == 0) {
                        misses.push((hz, height, drop, largest, contacts));
                    }
                }
            }
        }
        assert!(
            misses.is_empty(),
            "Hz, height, drop, gap and contacts {misses:?}"
        );
    }

    #[test]
    fn the_rider_looks_into_the_bend_while_pressing_the_inside_bar() {
        let kind = &crate::vehicle::MOTORCYCLE;
        let mut v = Vehicle::new(kind.build());
        for side in [-1., 1.] {
            v.feels.aims = side;
            for bar in [-0.07, 0., 0.11, 0.3, v.build.steering.lock] {
                v.wheels[0].steer = side * bar;
                let seat = kind.rig().seat(&v, kind.sits);
                assert!(side * seat.gaze.x > 0.);
                if bar <= 0. {
                    assert!(side * seat.leans[1] > 0.);
                }
                assert!(
                    seat.gaps().into_iter().all(|gap| gap < 0.01),
                    "{bar}: {:?}",
                    seat.gaps()
                );
            }
        }
    }

    /// Lean and steering do not take the bars or the wheel out of the hands of anybody.
    #[test]
    fn every_driver_holds_on_to_the_wheel_however_it_is_turned() {
        let mut seats = vec![("pickup", crate::vehicle::truck::SEAT)];
        for kind in crate::vehicle::kinds() {
            let build = kind.build();
            let rig = &kind.rig;
            let most = build.steering.lock;
            let name = build.name;
            let mut v = Vehicle::new(build);
            for share in [-1., -0.5, 0., 0.5, 1.] {
                for w in &mut v.wheels {
                    w.steer = share * most * w.mount.steers;
                }
                seats.push((name, rig.seat(&v, kind.sits)));
            }
        }
        for (name, seat) in seats {
            let gaps = seat.gaps();
            assert!(gaps.into_iter().all(|gap| gap < 0.01), "{name}: {gaps:?} m");
        }
    }
    #[test]
    fn a_vehicle_without_a_model_is_drawn_from_its_numbers() {
        let build = fleet::pickup();
        let rig = Rig::new(&build, [0.; 3], None);
        let v = Vehicle::new(build);
        assert_eq!(rig.parts(&v, Shows::default(), Location::ZERO).len(), 5);
    }
    /// The wire of a real spring gets no longer when it is squeezed, so its pieces have to
    /// touch at every length.
    #[test]
    fn the_pieces_of_a_coil_touch_however_far_it_is_squeezed() {
        let (radius, turns, wire) = (0.06, 8.3, 0.007);
        let pieces = (PIECES * turns).ceil() as usize;
        let coil = Coil {
            radius,
            turns,
            gaps: [0.05, 0.03],
            pieces,
        };
        for long in [0.3, 0.45, 0.6] {
            let mut middles = vec![];
            coil.bend(DVec3::ZERO, -DVec3::Y * long, DVec3::X, |at, _| {
                middles.push(at)
            });
            assert_eq!(middles.len(), pieces);
            let piece = (TAU * radius * turns / pieces as f64).hypot(0.52 / pieces as f64);
            for two in middles.windows(2) {
                assert!((two[1] - two[0]).length() < piece + wire);
            }
            let ends = [middles[0], middles[pieces - 1]].map(|p| -p.y);
            assert!((ends[0] - 0.05).abs() < 0.01 && (long - ends[1] - 0.03).abs() < 0.01);
        }
    }
}
