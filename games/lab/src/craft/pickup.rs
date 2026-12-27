//! The reference pickup. The world steps it, so all it does here is pass the
//! controls on. The lab draws it with its own model and shows its switches.
use super::{
    Camera, Card, Craft, Eye, Helm, Shown, Switch,
    bumps::Moves,
    coats::Coated,
    wheels::{
        engine,
        seat::{Seat, sit},
    },
};
use crate::truck;
use egui::Key;
use glam::{DQuat, DVec3};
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

/// Its driver, in the axes of its drawn body. The steering wheel is part of that and does
/// not turn yet, so they hold it still and look where they steer.
pub(super) const SEAT: Seat = Seat {
    hips: DVec3::new(0.435, 0.33, -0.04),
    leans: [-0.2, 0.],
    // At ten to two on the rim.
    hands: [DVec3::new(0.62, 0.603, 0.4), DVec3::new(0.262, 0.603, 0.4)],
    palms: [
        DVec3::new(-0.87, -0.46, -0.18),
        DVec3::new(0.87, -0.46, -0.18),
    ],
    feet: [DVec3::new(0.54, 0.06, 0.62), DVec3::new(0.35, 0.1, 0.66)],
    toes: [-0.6, -0.7],
    gaze: DVec3::Z,
};

struct Pickup {
    controls: Controls,
    /// Somebody sits in it.
    manned: bool,
    tuned: Tuned<Tuning>,
    fitted: u64,
}
impl Pickup {
    fn new() -> Self {
        Self {
            controls: Controls::default(),
            manned: false,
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
                ..self.controls
            },
        };
    }
    fn act(&mut self, world: &mut Domain, _: f64) {
        if self.tuned.news(&mut self.fitted) {
            world.rebuild(self.tuned.build());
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
        let body = coats
            .first()
            .and_then(Option::as_ref)
            .map(|coat| {
                let (load, _) = coat.weigh();
                oxel_vehicle::CoatLoad {
                    kg: load.kg,
                    first: load.first,
                    second: load.second,
                }
            })
            .unwrap_or_default();
        world.body_wears(body);
        for wheel in 0..4 {
            let (coat, full) = match coats.get(wheel + 1).and_then(Option::as_ref) {
                Some(coat) => {
                    let (load, full) = coat.weigh();
                    // Even wheels flip around Y in `truck::wheel_turn` (x -> -x, z -> -z).
                    let [x, y, z] = load.first;
                    let [xx, yy, zz, xy, yz, zx] = load.second;
                    let (first, second) = if wheel % 2 == 0 {
                        ([-x, y, -z], [xx, yy, zz, -xy, -yz, zx])
                    } else {
                        (load.first, load.second)
                    };
                    (
                        oxel_vehicle::CoatLoad {
                            kg: load.kg,
                            first,
                            second,
                        },
                        full,
                    )
                }
                None => (oxel_vehicle::CoatLoad::default(), 0.),
            };
            world.wheel_wears(wheel, coat, full);
        }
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
    let seat = Seat {
        gaze: DQuat::from_rotation_y(0.5 * steer) * DVec3::Z,
        ..SEAT
    };
    let driver = || sit(pose.position, DQuat::from_array(pose.orientation), &seat);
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
