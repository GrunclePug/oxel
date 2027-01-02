//! An open buggy for two with a frame of tubes, long ways of its springs and the engine
//! behind the seats, on tyres of 33 and 36 inches: the 2.5 L boxer of a Subaru (EJ253:
//! 129 kW at 5600 rev/min, 226 N m) and the four gears of a VW bus (091). Such cars are
//! built one by one, so masses, ways and springs are those of their class: a tonne ready
//! to drive, with a driver here, and 15 to 16 inches of way. Its axles are where the
//! drawn model has them.
use super::{boxes, from, hangs, mirrored};
use crate::build::*;
use crate::burn::{
    gas::Gas,
    gears::{Coupling, Gears},
    piston::{Make, rpm},
};
use oxel_systems::math::*;
use std::sync::{Arc, LazyLock};

/// See [`super`]. The whole car bears 38 % on its front wheels.
pub const MIDDLE: Vec3 = [0., 0.65, -0.35];
const HALF: f64 = 1.46;
const TRACK: f64 = 0.98;
/// What each spring carries in front and behind, kg.
const CARRIES: [f64; 2] = [167., 273.];

pub fn buggy() -> Arc<Build> {
    static ONE: LazyLock<Arc<Build>> = LazyLock::new(|| Arc::new(build()));
    ONE.clone()
}
fn build() -> Build {
    let place = |p: Vec3| sub(p, MIDDLE);
    let front = Tyre {
        design: TreadDesign::BuggyFront,
        radius: 0.42,
        width: 0.27,
        core: 0.39,
        flat: 0.007,
        rim: [[0.22, 0.0013], [0.0006, 0.11]],
        stiffness: 1.6e5,
        damping: 0.3,
        // Off the road they run with a bar or less.
        inflation: 1e5,
        presses: 3.5e4,
        // Estimates for paddles with little air.
        corners: 8.,
        pulls: 12.,
        relaxes: 0.6,
        calms: 0.1,
        light: 0.1,
        cambers: 0.2,
        tires: 0.15,
        loss: 0.014,
    };
    let rear = Tyre {
        design: TreadDesign::BuggyRear,
        radius: 0.46,
        width: 0.37,
        core: 0.43,
        rim: [[0.23, 0.0013], [0.0006, 0.16]],
        stiffness: 2e5,
        ..front
    };
    let wheel = |side: f64, ahead: bool| {
        let (tyre, spring, mass, inertia, brake, hub) = if ahead {
            let spring = Spring {
                carries: CARRIES[0],
                stands: 0.22,
                shortest: 0.,
                longest: 0.38,
                // 1.3 Hz, as cars for the desert have it.
                rate: 11_100.,
                damping: Damping([900., 1500.]),
                rubber: 1e5,
                cushion: 0.06,
            };
            (front, spring, 35., 3.2, 1200., [side * TRACK, 0.42, HALF])
        } else {
            let spring = Spring {
                carries: CARRIES[1],
                stands: 0.24,
                shortest: 0.,
                longest: 0.41,
                rate: 18_200.,
                damping: Damping([1500., 2600.]),
                rubber: 1.5e5,
                cushion: 0.07,
            };
            (rear, spring, 50., 5.5, 1500., [side * TRACK, 0.46, -HALF])
        };
        let mount = Mount {
            at: hub,
            way: DOWN,
            pivot: hub,
            kingpin: Y,
            steers: if ahead { 1. } else { 0. },
            spring,
            tyre,
            mass,
            inertia,
            brake,
            // An estimate: the gearbox turns with the rear ones.
            drags: if ahead { 4. } else { 10. },
            arch: 0.,
        };
        hangs(mount, place(hub), spring)
    };
    let engine = Make {
        idle: rpm(800.),
        inertia: 0.15,
        ..Make::petrol(&Gas::nasa(), 2.457e-3, 4., 10., rpm(6500.))
    };
    Build {
        name: "Buggy",
        body: Body {
            mass: 2. * (CARRIES[0] + CARRIES[1]),
            // Estimates from the radii of its class: 0.37 of the wheelbase to turn it
            // over the nose, 0.4 to turn it round and 0.29 of the track to roll it.
            inertia: Axes([1050., 1140., 285.]),
            points: from(
                MIDDLE,
                mirrored(&[
                    [0., 0.38, -0.1],
                    [0.35, 0.62, 2.],
                    [0.35, 0.85, 1.95],
                    [0.3, 0.4, 1.2],
                    [0.5, 0.38, 0.7],
                    [0.5, 0.38, -0.8],
                    [0.74, 0.45, 0.5],
                    [0.74, 0.45, -0.7],
                    [0.76, 0.95, 0.4],
                    [0.76, 0.98, -0.8],
                    [0.35, 0.55, -2.],
                    [0.5, 0.75, -2.2],
                    [0.5, 1.3, -2.],
                    [0.5, 1.72, 0.1],
                    [0.55, 1.72, -0.7],
                ]),
            ),
            shell: boxes(
                MIDDLE,
                &[
                    [[-0.76, 0.38, -0.8], [0.76, 1., 0.9]],
                    [[-0.45, 0.42, 0.9], [0.45, 0.95, 2.]],
                    [[-0.7, 0.5, -2.2], [0.7, 1.3, -0.8]],
                    [[-0.6, 1., -0.8], [0.6, 1.72, 0.3]],
                ],
            ),
            belt: 1. - MIDDLE[1],
            // An open frame holds little air: engine, tank and seats.
            floats: [[0., 0.75, -1.4], [0., 0.65, 0.], [0., 0.65, 1.3]]
                .map(|at| Float {
                    at: place(at),
                    radius: 0.24,
                    width: 0.9,
                })
                .to_vec(),
            pipe: place([0.25, 0.85, -2.35]),
            intake: place([0., 1.25, -1.6]),
            // Estimates: wide wheels and tubes in the open.
            areas: Sides([2.6, 4., 1.2]),
            middle: place([0., 0.95, -0.35]),
            slides: Shell([0.5, 0.15]),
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
                drives: Drives::Never,
            },
            Axle {
                first: 2,
                wheels: 2,
                drives: Drives::Always,
            },
        ],
        bars: vec![],
        grips: Grips::default(),
        steering: Steering {
            lock: 0.6,
            rate: 1.6,
            circles: 1.,
            about: place([0., 0., -HALF])[2],
            walks: [4., 14.],
            slips: 0.3,
        },
        aids: Aids {
            limits_spin: true,
            corrects: 0.,
            ..Aids::default()
        },
        gears: Arc::new(Gears {
            ratios: vec![3.78, 2.06, 1.26, 0.85],
            reverse: 3.28,
            axle: 4.57,
            low: 1.,
            shifts: [rpm(2600.), rpm(6100.)],
            drops: 0.45,
            takes: 0.25,
            cuts: true,
            coupling: Coupling::clutch(170., rpm(2600.)),
        }),
        engine: Arc::new(engine.rated(129e3, rpm(5600.))),
        governed: 41.7,
        rider: None,
    }
}
