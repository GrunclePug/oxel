//! An adventure motorcycle of the middle class with its rider, after the Yamaha Ténéré
//! 700 of 2019 to 2024: 204 kg ready to ride, ways of its springs of 210 and 200 mm, 689 cm³ with 54 kW at 9000 rev/min and the ratios of its six
//! gears (data sheet and service manual). Its frame is that of the drawn model: wheelbase
//! 1.55 m, rake 26.5°, trail 139 mm. What nobody publishes is marked as an estimate.
use super::{boxes, from, mirrored};
use crate::build::*;
use oxel_burn::{
    gas::Gas,
    gears::{Coupling, Gears},
    piston::{Make, rpm},
};
use oxel_systems::math::*;
use std::sync::{Arc, LazyLock};

/// See [`super`]. All of it with a rider of 80 kg is 0.78 m high, an estimate from bikes
/// that somebody weighed, and bears on its wheels with 47 and 53 %.
pub const MIDDLE: Vec3 = [0., 0.853, -0.029];
/// Pelvis at the saddle, from the seat marker in the model.
pub const SEAT: Vec3 = [0., 0.985 - MIDDLE[1], -0.32 - MIDDLE[2]];
/// Half the wheelbase.
const HALF: f64 = 0.775;
/// Of the machine without wheels, 164 kg, and the rider.
const MASS: f64 = 164. + RIDER;
/// The same clothed adult as the walker beside it.
const RIDER: f64 = 80.;
/// The steering axis leans back by this, and meets the ground so far ahead of the tyre.
const RAKE: f64 = 26.5;
const TRAIL: f64 = 0.139;

const FRONT: Tyre = Tyre {
    design: TreadDesign::AdventureFront,
    radius: 0.345,
    width: 0.09,
    // The crown is a circle of 5 cm, so it rolls over from one side to the other.
    core: 0.295,
    flat: 0.002,
    rim: [[0.279, 0.0013], [0.0006, 0.025]],
    // 100 to 250 N/mm at road pressures (Cossalter 2006).
    stiffness: 1.2e5,
    damping: 0.3,
    inflation: 2.25e5,
    presses: 1.2e5,
    // Sideslip and camber stiffness of motorcycle tyres (Cossalter, Motorcycle Dynamics, 2006).
    corners: 15.,
    pulls: 20.,
    relaxes: 0.2,
    calms: 0.1,
    light: 0.1,
    cambers: 0.95,
    tires: 0.05,
    // 0.015 to 0.03 on asphalt (Cossalter 2006).
    loss: 0.02,
};
const REAR: Tyre = Tyre {
    design: TreadDesign::AdventureRear,
    radius: 0.335,
    width: 0.15,
    core: 0.26,
    flat: 0.002,
    rim: [[0.241, 0.0013], [0.0006, 0.045]],
    stiffness: 1.4e5,
    inflation: 2.5e5,
    ..FRONT
};

// Each guard or rail on the left has a matching one on the right.
// Position on the model and estimated bearing length and width, metres.
// The patch that stops the frame is also what marks and ploughs the bed.
const GUARDS: [(Vec3, [f64; 2]); 12] = [
    ([0.46, 1.24, 0.33], [0.1, 0.085]),   // hand guard
    ([0.20, 0.375, -0.12], [0.11, 0.05]), // peg
    ([0.10, 0.23, 0.12], [0.21, 0.13]),   // skid plate
    ([0.12, 0.25, -0.1], [0.17, 0.14]),
    ([0.27, 0.51, 0.29], [0.08, 0.15]), // engine guards
    ([0.20, 0.45, -0.06], [0.17, 0.12]),
    ([0.12, 0.98, -1.02], [0.09, 0.07]), // tail
    ([0.18, 1.1, 0.65], [0.12, 0.09]),   // lamp
    ([0.05, 0.92, 1.02], [0.08, 0.055]), // nose
    ([0.2, 1.05, 0.2], [0.20, 0.14]),    // tank
    ([0.23, 0.55, -0.98], [0.11, 0.09]), // rear rack
    ([0.21, 0.85, -0.62], [0.12, 0.075]),
];

pub(crate) fn guard(spot: usize) -> Option<[f64; 2]> {
    GUARDS.get(spot / 2).map(|&(_, shape)| shape)
}

pub fn motorcycle() -> Arc<Build> {
    static ONE: LazyLock<Arc<Build>> = LazyLock::new(|| Arc::new(build()));
    ONE.clone()
}
fn build() -> Build {
    let place = |p: Vec3| sub(p, MIDDLE);
    let (sin, cos) = RAKE.to_radians().sin_cos();
    // What the wheels bear of the sprung mass.
    let ahead = MASS * (HALF + MIDDLE[2]) / (2. * HALF);
    // The fork slides along the steering axis.
    let fork = [0., -cos, sin];
    let spring = Spring {
        // Of what stands on it a fork that leans takes less along its way.
        carries: ahead * cos,
        stands: 0.14,
        shortest: 0.,
        longest: 0.21,
        rate: 11_600.,
        // Estimates: 0.3 and 0.6 of what lets it come back without a swing.
        damping: Damping([750., 1500.]),
        // Oil that is locked in on the last centimetres.
        rubber: 1.2e5,
        cushion: 0.04,
    };
    let hub = place([0., 0.345, HALF]);
    let front = Mount {
        at: sub(hub, scale(fork, spring.stands)),
        way: fork,
        pivot: place([0., 0., HALF + TRAIL]),
        kingpin: scale(fork, -1.),
        steers: 1.,
        spring,
        tyre: FRONT,
        // With the lower legs of the fork, the brakes and the axle.
        // Sized to the Cycle World Ténéré 700 60–0 mph stop (44.07 m) without
        // flipping over the front when both brakes are held.
        mass: 16.,
        inertia: 0.75,
        brake: 700.,
        // Estimates: two discs at the front, a disc, the chain and the gearbox at the rear.
        drags: 1.8,
        arch: 0.,
    };
    // The end of the swingarm goes down and a little ahead.
    let (sin, cos) = 10_f64.to_radians().sin_cos();
    let arm = [0., -cos, sin];
    let spring = Spring {
        carries: (MASS - ahead) * cos,
        stands: 0.13,
        shortest: 0.,
        longest: 0.2,
        // 70 N/mm over a lever of 2.13 to 1.
        rate: 15_400.,
        damping: Damping([1000., 2200.]),
        rubber: 1.5e5,
        cushion: 0.04,
    };
    let at = sub(place([0., 0.335, -HALF]), scale(arm, spring.stands));
    let rear = Mount {
        at,
        way: arm,
        pivot: at,
        kingpin: Y,
        steers: 0.,
        spring,
        tyre: REAR,
        mass: 24.,
        inertia: 1.15,
        brake: 350.,
        drags: 2.6,
        arch: 0.,
    };
    let engine = Make {
        idle: rpm(1300.),
        // An estimate: with a closed throttle it falls by 3000 rev/min in a second.
        inertia: 0.035,
        // Four valves for each of two small cylinders: most torque at 6500 rev/min.
        chokes: [0.0075, 3.],
        ..Make::petrol(&Gas::nasa(), 6.89e-4, 2., 11.5, rpm(10_000.))
    };
    Build {
        name: "Motorcycle",
        body: Body {
            mass: MASS,
            // Estimates from 11 to 12.5, 22 to 25 and 15 to 17 kg m² of such machines
            // (Sharp and others 2004), without wheels, and a rider half a metre above.
            inertia: Axes([36., 20., 23.]),
            points: from(MIDDLE, mirrored(&GUARDS.map(|(at, _)| at))),
            shell: boxes(
                MIDDLE,
                &[
                    [[-0.25, 0.25, -0.5], [0.25, 1.05, 0.5]],
                    [[-0.2, 0.55, -1.05], [0.2, 0.95, -0.5]],
                    [[-0.45, 1.05, 0.2], [0.45, 1.3, 0.65]],
                    [[-0.25, 0.9, -0.35], [0.25, 1.6, 0.15]],
                ],
            ),
            belt: 0.8 - MIDDLE[1],
            // The tank with the engine, and the rider.
            floats: vec![
                Float {
                    at: place([0., 0.55, 0.1]),
                    radius: 0.2,
                    width: 0.3,
                },
                Float {
                    at: place([0., 1.1, -0.15]),
                    radius: 0.25,
                    width: 0.38,
                },
            ],
            pipe: place([-0.22, 0.75, -0.85]),
            // Under the tank.
            intake: place([0., 0.85, 0.1]),
            // Ahead 0.5 to 0.7 m² for somebody who sits upright (Cossalter 2006). It
            // fits 185 km/h with 54 kW. The others are its outlines.
            areas: Sides([1., 0.9, 0.6]),
            middle: place([0., 1.05, -0.029]),
            slides: Shell([0.45, 0.12]),
        },
        mounts: vec![front, rear],
        axles: vec![
            Axle {
                first: 0,
                wheels: 1,
                drives: Drives::Never,
            },
            Axle {
                first: 1,
                wheels: 1,
                drives: Drives::Always,
            },
        ],
        bars: vec![],
        grips: Grips {
            // It leans 45 to 48 degrees on a dry road before something slides.
            road: 1.05,
            ..Grips::default()
        },
        steering: Steering {
            lock: 0.66,
            rate: 5.,
            circles: 0.,
            about: place([0., 0., -HALF])[2],
            // Its rider turns the bars themselves.
            walks: [1e3, 2e3],
            slips: 1.,
        },
        aids: Aids {
            fitted: Equipment::Abs,
            ..Aids::default()
        },
        gears: Arc::new(Gears {
            ratios: vec![2.846, 2.125, 1.632, 1.3, 1.091, 0.964],
            // It has none. This is somebody who pushes it back with their feet.
            reverse: 2.846,
            axle: 1.925 * 3.067,
            low: 1.,
            shifts: [rpm(3600.), rpm(9300.)],
            drops: 0.45,
            takes: 0.15,
            cuts: true,
            coupling: Coupling::clutch(45., rpm(4000.)),
        }),
        engine: Arc::new(engine.rated(54e3, rpm(9000.))),
        // 184 to 190 km/h, as testers found.
        governed: 52.,
        rider: Some(Rider {
            // From upright to 30 degrees in 0.5 to 1 s (Cossalter 2006).
            quick: 6.5,
            stops: 0.48,
            trail: 0.82,
            pulls: 0.96,
            calm: 0.9,
            lifts: 0.25,
            // Judge launch slip at walking pace. Using twice that speed let
            // the tread run a metre per second faster than a buried hub.
            rolls: 1.5,
            // Keep pushing until both feet have to come up at a brisk walk.
            pace: 2.,
            spins: [0.15, 0.6],
            minds: 1.,
            throws: 15.,
            stands: 2.5,
            // A leg can catch a slow tip. Keep it clear of a moving slide.
            dabs: 2.8,
            foot: place([0.38, 0., -0.1]),
            // Peak force in a catch, about twice the rider's weight.
            leg: 1600.,
            weighs: RIDER,
            // One boot at a time. The sole's pressure and the ground
            // still limit this to what that supporting leg can transmit.
            paddles: 560.,
            falls: 1.1,
            backs: 1.,
            ..Rider::default()
        }),
    }
}
