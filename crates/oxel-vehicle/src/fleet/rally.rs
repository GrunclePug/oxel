//! A small car for gravel stages, after those of the class Super 2000 (FIA appendix J,
//! article 254A): 2 L without a turbo, 206 kW at 8250 rev/min, six gears, 1200 kg and all
//! wheels driven without a differential between the axles. Gears, springs and inertia are
//! estimates for such a car. Its axles are where the drawn model has them.
use super::{boxes, from, hangs, mirrored};
use crate::build::*;
use crate::burn::{
    gas::Gas,
    gears::{Coupling, Gears},
    piston::{Make, rpm},
};
use oxel_systems::math::*;
use std::sync::{Arc, LazyLock};

/// See [`super`].
pub const MIDDLE: Vec3 = [0., 0.52, 0.068];
const HALF: f64 = 1.26;
const TRACK: f64 = 0.8;
/// What each spring carries in front and behind with one driver, kg.
const CARRIES: [f64; 2] = [300., 269.];

pub fn rally() -> Arc<Build> {
    static ONE: LazyLock<Arc<Build>> = LazyLock::new(|| Arc::new(build()));
    ONE.clone()
}
fn build() -> Build {
    let place = |p: Vec3| sub(p, MIDDLE);
    let wheel = |side: f64, ahead: bool| {
        let behind = usize::from(!ahead);
        let spring = Spring {
            carries: CARRIES[behind],
            stands: 0.14,
            shortest: 0.,
            longest: 0.27,
            // 1.9 Hz, as they have it for gravel.
            rate: [42_700., 38_300.][behind],
            damping: Damping([[2800., 4300.], [2500., 3900.]][behind]),
            rubber: 3e5,
            cushion: 0.05,
        };
        let hub = [side * TRACK, 0.325, if ahead { HALF } else { -HALF }];
        let mount = Mount {
            at: hub,
            way: DOWN,
            pivot: hub,
            kingpin: Y,
            steers: if ahead { 1. } else { 0. },
            spring,
            tyre: Tyre {
                design: TreadDesign::Rally,
                radius: 0.325,
                width: 0.215,
                core: 0.305,
                flat: 0.03,
                rim: [[0.195, 0.0013], [0.0006, 0.09]],
                stiffness: 2.6e5,
                damping: 0.25,
                inflation: 1.9e5,
                presses: 1.6e5,
                // Estimates for a stiff side with small blocks.
                corners: 15.,
                pulls: 20.,
                relaxes: 0.35,
                calms: 0.1,
                light: 0.1,
                cambers: 0.15,
                tires: 0.15,
                loss: 0.013,
            },
            mass: 38.,
            inertia: 1.2,
            brake: [2200., 1500.][behind],
            drags: 6.,
            arch: 1.,
        };
        hangs(mount, place(hub), spring)
    };
    let engine = Make {
        idle: rpm(1500.),
        inertia: 0.07,
        // Its ducts are made for 8000 rev/min.
        chokes: [0.006, 5.],
        ..Make::petrol(&Gas::nasa(), 1.998e-3, 4., 12.5, rpm(8800.))
    };
    let drives = Drives::Always;
    Build {
        name: "Rally car",
        body: Body {
            mass: 2. * (CARRIES[0] + CARRIES[1]),
            inertia: Axes([1500., 1640., 360.]),
            points: from(
                MIDDLE,
                mirrored(&[
                    [0., 0.2, 0.],
                    [0.75, 0.28, 2.],
                    [0.7, 0.7, 2.],
                    [0.4, 0.2, 1.3],
                    [0.7, 0.2, 0.7],
                    [0.7, 0.2, -0.7],
                    [0.4, 0.22, -1.4],
                    [0.93, 0.55, 0.75],
                    [0.93, 0.6, -0.7],
                    [0.75, 0.35, -1.88],
                    [0.75, 0.9, -1.85],
                    [0.6, 1.6, -1.8],
                    [0.55, 1.4, 0.],
                    [0.55, 1.4, -0.9],
                    [0.7, 0.95, 0.9],
                ]),
            ),
            shell: boxes(
                MIDDLE,
                &[
                    [[-0.94, 0.22, -1.9], [0.94, 0.95, 2.03]],
                    [[-0.65, 0.95, -1.4], [0.65, 1.42, 0.4]],
                    [[-0.62, 1.42, -1.95], [0.62, 1.66, -1.5]],
                ],
            ),
            belt: 0.95 - MIDDLE[1],
            floats: [1.2, 0., -1.2]
                .map(|z| Float {
                    at: place([0., 0.55, z]),
                    radius: 0.27,
                    width: 1.4,
                })
                .to_vec(),
            pipe: place([-0.45, 0.3, -1.95]),
            intake: place([0.3, 0.75, 1.5]),
            // Its outlines, and 0.45 of what it shows ahead, with that wing.
            areas: Sides([4.6, 6.2, 0.95]),
            middle: place([0., 0.7, 0.]),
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
                drives,
            },
            Axle {
                first: 2,
                wheels: 2,
                drives,
            },
        ],
        bars: vec![
            Bar {
                wheels: [0, 1],
                rate: 12_000.,
            },
            Bar {
                wheels: [2, 3],
                rate: 16_000.,
            },
        ],
        grips: Grips::default(),
        steering: Steering {
            lock: 0.6,
            rate: 1.8,
            circles: 0.6,
            about: place([0., 0., -HALF])[2],
            walks: [6., 18.],
            // Its driver lets it slide.
            slips: 0.35,
        },
        aids: Aids {
            limits_spin: true,
            launch: 1.4,
            // Point the front wheels along the slide while running straight.
            corrects: 1.,
            ..Aids::default()
        },
        gears: Arc::new(Gears {
            ratios: vec![2.92, 2.2, 1.74, 1.43, 1.22, 1.07],
            reverse: 2.9,
            axle: 5.,
            low: 1.,
            shifts: [rpm(4800.), rpm(8300.)],
            drops: 0.55,
            takes: 0.08,
            cuts: true,
            coupling: Coupling::clutch(260., rpm(4500.)),
        }),
        engine: Arc::new(engine.rated(206e3, rpm(8250.))),
        governed: 55.,
        rider: None,
    }
}
