//! An explorer on six wheels, each with a spring of its own: the size of a large van, on
//! tyres of 43 inches with reductions in the hubs. No such car can be bought, so it has
//! the running gear of a Chevrolet Express 3500 (6.0 L V8 with 224 kW at 4400 rev/min and
//! 488 N m, four gears of a 4L80-E, axle 4.1) behind hubs of 1.5 to 1 and a transfer case
//! with 2.72. Mass, springs and inertia are estimates between a Pinzgauer 712 and a
//! Mercedes-Benz G 63 AMG 6×6. Its axles are where the drawn model has them.
use super::{boxes, from, hangs, mirrored};
use crate::build::*;
use crate::burn::{
    gas::Gas,
    gears::{Coupling, Gears},
    piston::{Make, rpm},
};
use oxel_systems::math::*;
use std::sync::{Arc, LazyLock};

/// See [`super`]. The two axles behind count as one there.
pub const MIDDLE: Vec3 = [0., 1.15, -0.337];
/// The axles, from the front.
const AXLES: [f64; 3] = [1.33, -0.71, -1.95];
const TRACK: f64 = 0.94;
/// What each spring carries, kg, and with which rate it does so, N/m: 1.5 Hz.
const CARRIES: [f64; 3] = [560., 470., 470.];
const RATES: [f64; 3] = [49_700., 41_700., 41_700.];

const TYRE: Tyre = Tyre {
    design: TreadDesign::Cargo,
    radius: 0.54,
    width: 0.37,
    core: 0.51,
    flat: 0.01,
    rim: [[0.26, 0.0013], [0.0006, 0.16]],
    stiffness: 4.5e5,
    damping: 0.28,
    inflation: 2e5,
    presses: 1e5,
    // Estimates between those of the pickup and of lorries.
    corners: 9.,
    pulls: 14.,
    relaxes: 0.7,
    calms: 0.1,
    light: 0.1,
    cambers: 0.1,
    tires: 0.2,
    loss: 0.012,
};

pub fn sixwheeler() -> Arc<Build> {
    static ONE: LazyLock<Arc<Build>> = LazyLock::new(|| Arc::new(build()));
    ONE.clone()
}

/// Fit the aired-down set on all three axles. Keep the chosen tread.
pub(crate) fn air_down(mounts: &mut [Mount]) {
    // A comparable 6×6 can air down to 0.5 bar (see docs/GUARDS.md).
    // First estimate for the pneumatic part: scale spring rate with
    // inflation. At 5.54–6.43 kN per wheel this gives 49–57 mm of
    // static compression. Use the pickup's soft casing damping ratio
    // and nominal inflation for the bearing pressure on loose cover.
    let pressure = 50_000.;
    for mount in mounts {
        let tyre = &mut mount.tyre;
        tyre.stiffness = TYRE.stiffness * (pressure / TYRE.inflation);
        tyre.inflation = pressure;
        tyre.presses = pressure;
        tyre.damping = super::pickup::TYRE.damping;
    }
}

fn build() -> Build {
    let place = |p: Vec3| sub(p, MIDDLE);
    let wheel = |axle: usize, side: f64| {
        let spring = Spring {
            carries: CARRIES[axle],
            stands: 0.16,
            shortest: 0.,
            longest: 0.31,
            rate: RATES[axle],
            damping: Damping([2900., 4800.]),
            rubber: 4e5,
            cushion: 0.05,
        };
        let hub = place([side * TRACK, 0.54, AXLES[axle]]);
        let mount = Mount {
            at: hub,
            way: DOWN,
            pivot: hub,
            kingpin: Y,
            steers: if axle == 0 { 1. } else { 0. },
            spring,
            tyre: TYRE,
            mass: 95.,
            inertia: 14.,
            brake: 4000.,
            drags: 25.,
            arch: 0.8,
        };
        hangs(mount, hub, spring)
    };
    let axle = |first: usize, drives: Drives| Axle {
        first,
        wheels: 2,
        drives,
    };
    let engine = Make {
        idle: rpm(650.),
        inertia: 0.32,
        ..Make::petrol(&Gas::nasa(), 5.967e-3, 8., 9.4, rpm(5400.))
    };
    Build {
        name: "Six-wheeler",
        body: Body {
            mass: 2. * CARRIES.iter().sum::<f64>(),
            // As a box of its size with most of its mass in the lower half.
            inertia: Axes([6300., 6700., 1550.]),
            points: from(
                MIDDLE,
                mirrored(&[
                    [0., 0.6, -0.3],
                    [0.9, 0.75, 2.4],
                    [0.95, 1.2, 2.2],
                    [0.5, 0.6, 1.9],
                    [0.5, 0.6, 0.3],
                    [0.5, 0.6, -2.4],
                    [1.05, 0.75, 0.4],
                    [1.1, 1.3, 0.5],
                    [1.1, 1.3, -2.],
                    [1., 0.8, -2.75],
                    [1., 1.6, -2.78],
                    [0.88, 2.32, 0.6],
                    [0.88, 2.32, -2.7],
                    [0.55, 2.72, -0.3],
                    [0.55, 2.72, -1.8],
                    [0.7, 2.6, 0.9],
                ]),
            ),
            shell: boxes(
                MIDDLE,
                &[
                    [[-1.1, 0.7, -2.8], [1.1, 1.6, 2.2]],
                    [[-0.95, 1.6, -2.75], [0.95, 2.36, 1.4]],
                    [[-0.6, 2.36, -2.1], [0.6, 2.73, 0.9]],
                ],
            ),
            belt: 1.6 - MIDDLE[1],
            // A closed body that leaks at its doors, and the engine under the floor.
            floats: [1.4, 0.2, -1., -2.2]
                .map(|z| Float {
                    at: place([0., 1.25, z]),
                    radius: 0.45,
                    width: 1.9,
                })
                .to_vec(),
            pipe: place([-1.05, 2.5, -2.5]),
            // The pipe that goes up beside the windscreen.
            intake: place([1.05, 2.4, 1.1]),
            // Its outlines, and 0.6 of what it shows ahead.
            areas: Sides([11., 11.5, 3.2]),
            middle: place([0., 1.55, -0.3]),
            slides: Shell([0.5, 0.13]),
        },
        mounts: [0, 1, 2]
            .iter()
            .flat_map(|&i| [wheel(i, -1.), wheel(i, 1.)])
            .collect(),
        axles: vec![
            axle(0, Drives::Asked),
            axle(2, Drives::Always),
            axle(4, Drives::Always),
        ],
        bars: vec![
            Bar {
                wheels: [0, 1],
                rate: 18_000.,
            },
            Bar {
                wheels: [4, 5],
                rate: 9000.,
            },
        ],
        grips: Grips::default(),
        steering: Steering {
            lock: 0.58,
            rate: 0.9,
            circles: 1.,
            about: place([0., 0., 0.5 * (AXLES[1] + AXLES[2])])[2],
            walks: [3.5, 11.],
            slips: 0.18,
        },
        aids: Aids {
            limits_spin: true,
            corrects: 0.,
            corner: 2.,
            unhurried: 0.55,
            ..Aids::default()
        },
        gears: Arc::new(Gears {
            ratios: vec![2.48, 1.48, 1., 0.75],
            reverse: 2.07,
            axle: 4.1 * 1.5,
            low: 2.72,
            shifts: [rpm(1500.), rpm(4700.)],
            drops: 0.55,
            takes: 0.35,
            cuts: false,
            coupling: Coupling::converter(),
        }),
        engine: Arc::new(engine.rated(224e3, rpm(4400.))),
        governed: 36.,
        rider: None,
    }
}
