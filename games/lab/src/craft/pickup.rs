//! The reference pickup. The world steps it, so all it does here is pass the
//! controls on. The lab draws it with its own model and shows its switches.
use super::{
    Camera, Card, Craft, Eye, Helm, Shown, Switch, bumps::Moves, coats::Coated, wheels::engine,
};
use crate::truck;
use egui::Key;
use glam::DVec3;
use oxel_ground::{
    Controls, Domain, Location,
    systems::params::{Params, Tuned},
};
use oxel_vehicle::{fleet, tuning::Tuning};
use std::sync::Arc;

pub const CARD: Card = Card {
    key: "pickup",
    label: "Pickup",
    stick: ["Throttle, reverse", "Steer", "Brake"],
    keys: &[Key::Q, Key::Z, Key::B],
    help: &[
        ("Handbrake", "B"),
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
    eyes: &[
        Eye {
            name: "Bonnet",
            at: [0., 1., 0.75],
            down: 0.,
        },
        Eye {
            name: "Cab",
            // Right before the headrest, and low enough to have the wheel and both hands in
            // the picture.
            at: [0.435, 1.01, -0.075],
            down: 0.25,
        },
    ],
    reach: 5.,
    only: None,
    build: || Box::new(Pickup::new()),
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

struct Pickup {
    controls: Controls,
    /// Somebody sits in it.
    manned: bool,
    /// Its engine has run, or has been stopped before the first look at it.
    settled: bool,
    tuned: Tuned<Tuning>,
    fitted: u64,
}
impl Pickup {
    fn new() -> Self {
        Self {
            controls: Controls::default(),
            manned: false,
            settled: false,
            tuned: Tuned::new(Tuning::of(&fleet::pickup())),
            fitted: 0,
        }
    }
}
impl Craft for Pickup {
    fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        world.relocate(at, heading);
        // A soil bin has a wheel without a coat.
        let wheels = if world.carriage().is_none() { 4 } else { 0 };
        world.body_wears(oxel_vehicle::CoatLoad::default());
        (0..wheels).for_each(|wheel| {
            world.wheel_wears(wheel, oxel_vehicle::CoatLoad::default(), 0.);
        });
    }
    fn recover(&mut self, world: &mut Domain, _: Location, _: f64) {
        world.rescue();
    }
    fn steer(&mut self, helm: Option<&Helm>, _: f64) {
        self.manned = helm.is_some();
        // Whoever gets out pulls the brake.
        self.controls = match helm {
            Some(helm) => helm.controls,
            None => Controls {
                throttle: 0.,
                steer: 0.,
                brake: true,
                handbrake: false,
                engine_off: true,
                ..self.controls
            },
        };
    }
    fn act(&mut self, world: &mut Domain, _: f64) {
        if self.tuned.news(&mut self.fitted) {
            world.rebuild(self.tuned.build());
        }
        if !std::mem::replace(&mut self.settled, true) && !self.manned {
            world.stop_engine();
        }
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::World
    }
    fn params(&mut self) -> Option<&mut dyn Params> {
        Some(&mut self.tuned)
    }
    fn drive(&self) -> Option<Controls> {
        Some(self.controls)
    }
    fn wears(&mut self, world: &mut Domain, coats: &[Option<Arc<Coated>>]) {
        if !world.has_pickup() || world.carriage().is_some() {
            return;
        }
        truck::wears(world, |i| coats.get(i)?.as_ref().map(|coat| coat.weigh()));
    }
    fn source<'a>(&'a self, world: &'a Domain) -> Option<crate::sound::Source<'a>> {
        world.pickup().map(crate::sound::Source::Road)
    }
    fn show(&self, world: &Domain) -> Shown {
        let pose = world.pose();
        Shown {
            engine: Some(engine(world.power())),
            ..show(&pose, self.controls.steer, self.manned, world.placements())
        }
    }
}

/// A passenger is seated with the same joints, gaze and glass from either window.
pub(crate) fn show(pose: &oxel_ground::TruckPose, steer: f64, manned: bool, placed: u64) -> Shown {
    let driver = || truck::driver(pose, steer);
    let hubs = pose.wheels.iter().enumerate();
    let hubs = hubs.map(|(i, w)| (w.position, truck::wheel_turn(i, w.orientation)));
    Shown {
        hubs: hubs.collect(),
        turn: pose.orientation,
        velocity: pose.velocity,
        placed,
        seated: manned.then(driver).into_iter().collect(),
        rolls: DVec3::from_array(pose.velocity).length() > super::STEP_OUT,
        ..Shown::new(&super::FLEET[0], pose.position)
    }
}
