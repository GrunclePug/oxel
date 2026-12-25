//! The person of `terrain-walker`: what the player is between two crafts. They
//! stand beside a craft once the player gets out, and are gone when the player
//! gets into the next.
use super::{
    Camera, Card, Craft, Helm, Shown,
    bumps::{Floor, Hull, Mover, Moves},
};
use egui::Key;
use glam::DVec3;
use std::sync::{Arc, LazyLock};
use terrain::{
    Domain, Ground, Guest, Location,
    systems::{Body, Push, Slot},
};
use terrain_bodies::{Part as Block, Shape, Solid};
use terrain_plants::around::Shape as Bark;
use terrain_walker::{Intent, Person};

pub const CARD: Card = Card {
    key: "person",
    label: "On foot",
    stick: ["Walk", "Aside", "Jump, swim up"],
    keys: &[Key::ShiftLeft, Key::Q],
    help: &[
        ("Run, crouch or dive", "Shift    Q"),
        ("First person", "Scroll in"),
        ("Saw through a tree", "G"),
        ("Clothes by Mindfront", "CC BY 4.0"),
    ],
    camera: Camera {
        range: 3.6,
        lift: 1.25,
        behind: false,
    },
    // They have to come close.
    reach: -1.2,
    only: None,
    build: || {
        Box::new(Walk {
            who: Person::new(Location::ZERO, 0.),
            floors: vec![],
            placed: 0,
        })
    },
    // `terrain-walker` draws them.
    shapes: Vec::new,
    hooks: &[],
};

/// A block of so much to each side, so far over the hips. A chest gives way by a metre
/// for each 26 kN, from memory of tests on the dead by Kroell.
fn block(half: [f64; 3], above: f64) -> Hull {
    let solid = Solid::of([Block::new(Shape::cuboid(half), 1.).at([0., above, 0.])]);
    Hull::new(solid, |form| Bark {
        stiff: 26e3,
        springs: 0.3,
        grip: 0.4,
        ..Bark::hard(form)
    })
}
/// The hips are 0.95 m over the soles. What is lower than half a metre their feet step
/// onto, so for bodies they begin there. Nobody can stand on a trunk.
static UPRIGHT: LazyLock<Arc<Hull>> = LazyLock::new(|| {
    Arc::new(Hull {
        solid: block([0.2, 0.625, 0.2], 0.175).solid,
        ..block([0.2, 0.825, 0.2], -0.025)
    })
});
static LYING: LazyLock<Arc<Hull>> = LazyLock::new(|| Arc::new(block([0.3, 0.15, 0.3], 0.)));

struct Walk {
    who: Person,
    /// Whose each of their decks is. One stays at its place in the list, because a
    /// foot on it goes by that.
    floors: Vec<Floor>,
    placed: u64,
}
impl Craft for Walk {
    fn place(&mut self, world: &mut Domain, mut at: Location, heading: f64) {
        at.local[1] = world.sample(at).height;
        self.who.relocate(at, heading);
        self.placed += 1;
    }
    fn steer(&mut self, helm: Option<&Helm>, _: f64) {
        let Some(helm) = helm else {
            self.who.intent = Intent::default();
            return;
        };
        let c = &helm.controls;
        self.who.intent = Intent {
            run: helm.held.has(Key::ShiftLeft),
            crouch: helm.held.has(Key::Q),
            jump: c.brake,
            face: helm.own_eyes.then_some(helm.look[0]),
            ..Intent::from_view(c.throttle, c.steer, helm.look)
        };
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::Itself(self)
    }
    fn show(&self, world: &Domain) -> Shown {
        let who = &self.who;
        let (sin, cos) = (0.5 * who.yaw()).sin_cos();
        let does = match () {
            () if who.lies() => "down",
            () if who.swims() => "swims",
            () if who.runs() => "runs",
            () => "walks",
        };
        let ground = world.sample(who.at());
        let mut below = who.at();
        below.local[1] = ground.height;
        Shown {
            turn: [0., sin, 0., cos],
            velocity: who.velocity(),
            placed: self.placed,
            gauges: vec![
                ("Breath", format!("{:.0} %", 100. * who.stamina())),
                ("Gait", does.into()),
            ],
            person: Some(who.shown()),
            ground: (ground.water <= 0.).then_some((below, ground.normal)),
            ..Shown::new(&super::FLEET[1], who.at())
        }
    }
}
impl Guest for Walk {
    fn at(&self) -> Location {
        self.who.at()
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.who.meet(ground, origin, dt);
    }
}
impl Mover for Walk {
    fn pieces(&mut self) -> Vec<(Body, Arc<Hull>)> {
        let who = &self.who;
        let [x, y, z] = who.velocity();
        // Only their feet turn them.
        let mut mobility = [[0.; 6]; 6];
        (0..3).for_each(|i| mobility[i][i] = 1. / who.mass());
        let body = Body {
            at: who.hips(),
            turn: [0., 0., 0., 1.],
            twist: [x, y, z, 0., 0., 0.],
            mobility,
            free: [0.; 6],
        };
        vec![(
            body,
            if who.lies() {
                LYING.clone()
            } else {
                UPRIGHT.clone()
            },
        )]
    }
    fn shove(&mut self, _: usize, push: Push) {
        let [x, y, z, a, _, c] = push.six;
        // The height over the hips at which a push from the side has this moment.
        let height = (a * z - c * x) / (x * x + z * z).max(1e-9);
        self.who.shove([x, y, z], height.clamp(-0.9, 0.9));
    }
    fn stand(&mut self, around: &dyn Fn(Location) -> Vec<Floor>) -> Vec<(Slot, Push)> {
        let mut gave = vec![];
        for (floor, deck) in self.floors.iter().zip(&mut self.who.decks) {
            let [push, moment] = deck.take().map(DVec3::from_array);
            if push != DVec3::ZERO {
                let [x, y, z] = push.to_array();
                let [a, b, c] = (moment + floor.arm.cross(push)).to_array();
                gave.push((
                    floor.on.0,
                    Push {
                        axes: 0,
                        six: [x, y, z, a, b, c],
                    },
                ));
            }
            // It stays where it is, with nothing to stand on, until it is near again.
            deck.boxes.clear();
            (deck.velocity, deck.spin) = ([0.; 3], [0.; 3]);
        }
        for floor in around(self.who.at()) {
            let place = self
                .floors
                .iter()
                .position(|f| f.on == floor.on)
                .unwrap_or(self.floors.len());
            if place == self.floors.len() {
                self.who.decks.push(floor.deck.clone());
                self.floors.push(floor);
            } else {
                self.who.decks[place] = floor.deck.clone();
                self.floors[place] = floor;
            }
        }
        gave
    }
}
