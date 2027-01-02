//! Four-door compact with a 75 kg driver. Dimensions, mass, tyres, engine and
//! ratios follow a 2016 US-spec 2 L automatic on 16-inch wheels.
//! Estimates include 60% front load, inertia, suspension, brakes, shift points
//! and body envelopes. The converter uses the measured family in oxel-vehicle.
use super::{boxes, from, hangs, mirrored};
use crate::build::*;
use crate::burn::{
    gas::Gas,
    gears::{Coupling, Gears},
    piston::{Make, rpm},
};
use oxel_systems::math::*;
use std::sync::{Arc, LazyLock};

const BASE: f64 = 2.7;
const MASS: f64 = 2930. * 0.45359237 + 75.;
const HUB: f64 = 36.;
const SPRUNG: f64 = MASS - 4. * HUB;
/// Sprung centre from the midpoint of the axles. The hubs each carry themselves.
pub const MIDDLE: Vec3 = [0., 0.56, 0.1 * MASS * BASE / SPRUNG];

pub fn sedan() -> Arc<Build> {
    static ONE: LazyLock<Arc<Build>> = LazyLock::new(|| Arc::new(build()));
    ONE.clone()
}

fn build() -> Build {
    let place = |p: Vec3| sub(p, MIDDLE);
    let wheel = |side: f64, front: bool| {
        let i = usize::from(!front);
        let carries = [0.3, 0.2][i] * MASS - HUB;
        // Ride frequencies of a road car, the rear slightly faster.
        let spring = Spring {
            carries,
            stands: 0.11,
            shortest: 0.,
            longest: 0.2,
            rate: carries * (std::f64::consts::TAU * [1.25, 1.4][i]).powi(2),
            damping: Damping([[1700., 2850.], [1350., 2200.]][i]),
            rubber: 3e5,
            cushion: 0.035,
        };
        let tyre = Tyre {
            design: TreadDesign::Sedan,
            radius: 0.2032 + 0.205 * 0.6,
            width: 0.205,
            core: 0.31,
            flat: 0.035,
            rim: [[0.2032, 0.0013], [0.0006, 0.083]],
            stiffness: 2.2e5,
            damping: 0.25,
            inflation: 2.5e5,
            presses: 2e5,
            corners: 14.,
            pulls: 19.,
            relaxes: 0.35,
            calms: 0.1,
            light: 0.1,
            cambers: 0.15,
            tires: 0.15,
            loss: 0.011,
        };
        let hub = [
            side * [0.777, 0.78][i],
            tyre.radius,
            if front { BASE / 2. } else { -BASE / 2. },
        ];
        let mount = Mount {
            at: hub,
            way: DOWN,
            pivot: hub,
            kingpin: Y,
            steers: if front { 1. } else { 0. },
            spring,
            tyre,
            mass: HUB,
            inertia: 1.05,
            brake: [2050., 1150.][i],
            drags: 4.,
            arch: 1.,
        };
        hangs(mount, place(hub), spring)
    };
    let engine = Make {
        idle: rpm(700.),
        inertia: 0.16,
        ..Make::petrol(&Gas::nasa(), 1.998e-3, 4., 13., rpm(6800.))
    };
    Build {
        name: "Sedan",
        body: Body {
            mass: SPRUNG,
            inertia: Axes([1880., 2090., 460.]),
            points: from(
                MIDDLE,
                mirrored(&[
                    [0., 0.155, 0.],
                    [0.7, 0.19, 0.86],
                    [0.7, 0.19, -0.86],
                    [0.62, 0.24, 2.23],
                    [0.7, 0.75, 2.23],
                    [0.62, 0.27, -2.35],
                    [0.7, 0.88, -2.35],
                    [0.898, 0.45, 0.86],
                    [0.898, 0.83, -0.86],
                    [0.61, 1.455, 0.35],
                    [0.61, 1.455, -0.9],
                    [0.69, 1.02, -1.58],
                    [0.69, 0.9, 1.05],
                ]),
            ),
            shell: boxes(
                MIDDLE,
                &[
                    [[-0.898, 0.16, -2.35], [0.898, 0.87, 2.23]],
                    [[-0.75, 0.87, -1.6], [0.75, 1.1, 0.98]],
                    [[-0.66, 1.1, -1.14], [0.66, 1.455, 0.48]],
                ],
            ),
            belt: 0.87 - MIDDLE[1],
            floats: [1.5, 0., -1.5]
                .map(|z| Float {
                    at: place([0., 0.52, z]),
                    radius: 0.29,
                    width: 1.45,
                })
                .to_vec(),
            pipe: place([-0.46, 0.26, -2.35]),
            intake: place([0.3, 0.67, 1.8]),
            areas: Sides([5., 6.6, 0.58]),
            middle: place([0., 0.71, -0.08]),
            slides: Shell([0.4, 0.1]),
        },
        mounts: vec![
            wheel(-1., true),
            wheel(1., true),
            wheel(-1., false),
            wheel(1., false),
        ],
        axles: vec![
            Axle {
                first: 0,
                wheels: 2,
                drives: Drives::Always,
            },
            Axle {
                first: 2,
                wheels: 2,
                drives: Drives::Never,
            },
        ],
        bars: vec![
            Bar {
                wheels: [0, 1],
                rate: 9500.,
            },
            Bar {
                wheels: [2, 3],
                rate: 5500.,
            },
        ],
        grips: Grips::default(),
        steering: Steering {
            lock: 2.57 * std::f64::consts::PI / 14.,
            about: place([0., 0., -BASE / 2.])[2],
            ..Steering::default()
        },
        aids: Aids {
            fitted: Equipment::Traction,
            // Road ABS still lets the wheel roll on loose ground. The pickup
            // allows much more slip so the tread can push a wedge of soil.
            slip: Slip([0.15, 0.02]),
            limits_spin: true,
            corrects: 0.,
            unhurried: 0.55,
            ..Aids::default()
        },
        gears: Arc::new(Gears {
            ratios: vec![3.552, 2.022, 1.452, 1., 0.708, 0.599],
            reverse: 3.893,
            axle: 3.591,
            low: 1.,
            shifts: [rpm(1800.), rpm(6300.)],
            drops: 0.48,
            takes: 0.3,
            cuts: false,
            coupling: Coupling::converter(),
        }),
        engine: Arc::new(engine.rated(115.6e3, rpm(6000.))),
        governed: 55.,
        rider: None,
    }
}
