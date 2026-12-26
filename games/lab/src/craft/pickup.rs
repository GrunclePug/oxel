//! The reference pickup. The world steps it, so all it does here is pass the
//! controls on. The lab draws it with its own model and shows its switches.
use super::{Camera, Card, Craft, Engine, Helm, Shown, Switch, bumps::Moves};
use egui::Key;
use oxel_ground::{Controls, Domain, Location};

pub const CARD: Card = Card {
    key: "pickup",
    label: "Pickup",
    stick: ["Throttle, reverse", "Steer", "Brake"],
    keys: &[Key::Q, Key::Z],
    help: &[
        ("4WD, low range, lock", "F    L    X"),
        ("Cycle tyres", "T"),
        ("Cable to a tree, let go", "G"),
        ("Winch in, out", "Q    Z"),
    ],
    camera: Camera {
        range: 8.4,
        lift: 0.38,
        behind: true,
    },
    reach: 5.,
    only: None,
    build: || Box::<Pickup>::default(),
    shapes: Vec::new,
    hooks: &[[0., -0.12, 2.3], [0., -0.12, -2.45]],
    switches: &[
        Switch::FourWheels,
        Switch::LowRange,
        Switch::Lock,
        Switch::Tyres,
    ],
    bench: false,
};

#[derive(Default)]
struct Pickup {
    controls: Controls,
}
impl Craft for Pickup {
    fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        world.relocate(at, heading);
    }
    fn recover(&mut self, world: &mut Domain, _: Location, _: f64) {
        world.rescue();
    }
    fn steer(&mut self, helm: Option<&Helm>, _: f64) {
        // Whoever gets out pulls the brake.
        self.controls = match helm {
            Some(helm) => helm.controls,
            None => Controls {
                throttle: 0.,
                steer: 0.,
                brake: true,
                ..self.controls
            },
        };
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::World
    }
    fn drive(&self) -> Option<Controls> {
        Some(self.controls)
    }
    fn show(&self, world: &Domain) -> Shown {
        let pose = world.pose();
        Shown {
            turn: pose.orientation,
            velocity: pose.velocity,
            placed: world.placements(),
            engine: Some(Engine {
                turns: world.power().drive.crank,
                limit: world.power().make.limit,
                gear: Some(world.power().drive.gear),
                stalled: false,
            }),
            ..Shown::new(&super::FLEET[0], pose.position)
        }
    }
}
