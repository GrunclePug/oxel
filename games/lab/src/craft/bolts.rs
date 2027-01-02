//! The benches of `oxel_bodies::bolts`: a wheel of the pickup with five nuts, and two
//! flanges with a gasket. The bolts, the tools and the hands are all there. Here
//! they get keys, a place and gauges.
use super::{Camera, Card, Craft, Dot, Helm, Shape, Shown, bumps::Moves};
use egui::Key;
use glam::DQuat;
use oxel_bodies::Bodies;
use oxel_bodies::bolts::{Exhibit, Hands, Works, mesh, scene::Thing};
use oxel_ground::{Domain, Location, systems::params::Params};
use oxel_ground_render::{Part, SolidVertex};
use std::f64::consts::PI;

pub const WHEEL: Card = Card {
    key: "wheel",
    label: "Wheel, nuts",
    stick: ["Tighten, loosen", "Next nut", "Fit nut or wheel"],
    keys: &[Key::Q, Key::G, Key::ShiftLeft],
    help: &[
        ("Next tool", "Q"),
        ("With both arms", "Shift"),
        ("Pull off when free", "G"),
    ],
    camera: Camera {
        range: 1.6,
        lift: 0.3,
        behind: false,
    },
    eyes: &[],
    reach: 2.,
    only: None,
    build: || bench(Exhibit::Wheel),
    shapes: || shapes(Exhibit::Wheel),
    hooks: &[],
    switches: &[],
    bench: true,
};
pub const FLANGE: Card = Card {
    key: "flange",
    label: "Pipe flange",
    stick: ["Tighten, loosen", "Next nut", "Fit nut or flange"],
    camera: Camera {
        range: 1.15,
        lift: 0.72,
        behind: false,
    },
    eyes: &[],
    build: || bench(Exhibit::Flange),
    shapes: || shapes(Exhibit::Flange),
    ..WHEEL
};

struct Bench {
    kind: Exhibit,
    bodies: Option<Bodies>,
    /// Once it stands somewhere.
    works: Option<Works>,
    hands: Hands,
    /// What the hands did in the last tick, since a nut and a push count once.
    aside: f64,
    puts: bool,
}
fn bench(kind: Exhibit) -> Box<dyn Craft> {
    Box::new(Bench {
        kind,
        bodies: None,
        works: None,
        hands: Hands::default(),
        aside: 0.,
        puts: false,
    })
}
/// The first of this kind's shapes among those of both.
fn first(kind: Exhibit) -> usize {
    Thing::Stand.shape(kind)
}

impl Craft for Bench {
    fn launch(&mut self, _: &mut Domain, bodies: &Bodies) {
        self.bodies = Some(bodies.clone());
    }
    /// Everything as new. It turns its front to whoever comes from behind.
    fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        let heading = heading + PI;
        if let Some(works) = &mut self.works {
            works.place(world, at, heading);
        } else if let Some(bodies) = &self.bodies {
            self.works = Some(Works::new(world, bodies, self.kind, at, heading));
        }
    }
    fn steer(&mut self, helm: Option<&Helm>, _: f64) {
        let Some(helm) = helm else {
            (self.hands, self.aside, self.puts) = (Hands::default(), 0., false);
            return;
        };
        let c = &helm.controls;
        let aside = if c.steer.abs() > 0.5 {
            c.steer.signum()
        } else {
            0.
        };
        self.hands = Hands {
            there: true,
            turn: c.throttle,
            hard: helm.held.has(Key::ShiftLeft),
            pull: helm.held.has(Key::G),
            next: if aside == self.aside { 0 } else { aside as i32 },
            tool: i32::from(helm.tapped.has(Key::Q)),
            put: c.brake && !self.puts,
            lean: [0.; 2],
        };
        (self.aside, self.puts) = (aside, c.brake);
    }
    fn act(&mut self, world: &mut Domain, _: f64) {
        if let Some(works) = &mut self.works {
            works.hands(world, self.hands);
        }
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::World
    }
    fn params(&mut self) -> Option<&mut dyn Params> {
        self.works.as_mut().map(|w| w as &mut dyn Params)
    }
    fn here(&self, world: &Domain) -> Option<Location> {
        Some(self.works.as_ref()?.body(world)?.at)
    }
    fn source<'a>(&'a self, world: &'a Domain) -> Option<crate::sound::Source<'a>> {
        let bench = self.works.as_ref()?.bench(world);
        let all = &bench.on.all;
        Some(crate::sound::Source::Bench(
            oxel_machine_sound::tools::Wrench {
                nut: bench.nut,
                tool: bench.tool,
                radians: all.nuts[bench.nut].turned,
                torque: all.torque(),
                blows: all.blows(),
                held: all.tool().is_some(),
            },
        ))
    }
    fn bench_worker(&self, world: &Domain) -> Option<oxel_bodies::bolts::Worker> {
        self.works.as_ref()?.worker(world)
    }
    fn show(&self, world: &Domain) -> Shown {
        let key = if self.kind == Exhibit::Wheel {
            WHEEL.key
        } else {
            FLANGE.key
        };
        let card = Card::find(key).expect("in the fleet");
        let Some((works, body)) = self.works.as_ref().and_then(|w| Some((w, w.body(world)?)))
        else {
            return Shown::new(card, Location::ZERO);
        };
        let pieces = works.pieces(world);
        let bench = works.bench(world);
        let all = &bench.on.all;
        let [x, y, z, ..] = body.twist;
        Shown {
            turn: (DQuat::from_array(body.turn) * DQuat::from_rotation_y(PI)).to_array(),
            velocity: [x, y, z],
            placed: works.placed,
            parts: pieces
                .iter()
                .map(|p| Part {
                    key: 0,
                    shape: p.shape - first(self.kind),
                    at: p.at,
                    turn: p.turn,
                })
                .collect(),
            // Name the selected tool even when the hand is at rest.
            title: Some(self.kind.tools()[bench.tool].0),
            gauges: bench.gauges(),
            // Look square at the wheel or down on the flange from the worker's side.
            dots: all
                .nuts
                .iter()
                .enumerate()
                .map(|(i, nut)| {
                    let (s, c) = self.kind.angle(i).sin_cos();
                    let at = match self.kind {
                        Exhibit::Wheel => [c, s],
                        Exhibit::Flange => [s, -c],
                    };
                    let joint = &nut.joint;
                    let limit = (joint.steel[0] * joint.area()).min(joint.strip());
                    Dot {
                        at: at.map(|v| (0.75 * v) as f32),
                        chosen: i == bench.nut,
                        fill: (all.tension(i).max(0.) / limit) as f32,
                    }
                })
                .collect(),
            ..Shown::new(card, body.at)
        }
    }
}

fn shapes(kind: Exhibit) -> Vec<Shape> {
    let corner = |c: &mesh::Corner| SolidVertex {
        position: c.at,
        normal: c.normal,
        colour: c.look.colour,
        rough: c.look.rough,
        metal: c.look.metal,
        ..Default::default()
    };
    let shape = |s: mesh::Shape| Shape {
        corners: s.corners.iter().map(corner).collect(),
        indices: s.indices,
        ..Default::default()
    };
    let each = first(Exhibit::Flange);
    oxel_bodies::bolts::shapes()
        .into_iter()
        .skip(first(kind))
        .take(each)
        .map(shape)
        .collect()
}
