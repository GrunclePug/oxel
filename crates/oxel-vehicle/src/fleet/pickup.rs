//! The off-road pickup: four sprung wheels, a 4.3 L engine, six gears and four driven
//! wheels. Its shape is that of the model in `crates/oxel-scene-render/assets/vehicle`.
use super::mirrored;
use crate::{build::*, rigid::*};
use crate::burn::{gas::Gas, gears::Gears, piston::Make};
use oxel_systems::math::*;
use std::sync::{Arc, LazyLock};

/// [half width, Y, Z], sampled on the measured paint, sills, bumpers and rollbar.
/// Symmetric samples also work on either side or upside down. The centre keel and the
/// roof bar complete the manifold.
const HULL: &[Vec3] = &[
    [0.95, -0.17, -2.49],
    [0.94, -0.25, -2.24],
    [0.98, 0.59, -2.25],
    [1.0, 0.59, -1.25],
    [0.95, -0.31, -0.78],
    [0.95, -0.31, 0.78],
    [0., -0.31, 0.],
    [1., 0.59, -0.60],
    [0.936, 0.65, 0.59],
    [0.836, 1.25, -0.598],
    [0.836, 1.25, 0.384],
    [0.808, 1.31, -0.595],
    [0.808, 1.31, 0.370],
    [0.725, 1.515, -0.572],
    [0.725, 1.515, 0.130],
    [0.73, 1.40, 0.319],
    [0.95, 0.58, 1.60],
    [0.94, 0.58, 2.065],
    [0.95, -0.20, 2.28],
    [0., -0.17, -2.49],
    [0., -0.20, 2.28],
];
/// The tyre, with its rubber and its alloy fitted to the licensed model.
pub const TYRE: Tyre = Tyre {
    design: TreadDesign::Pickup,
    radius: RADIUS,
    width: WIDTH,
    core: 0.420,
    flat: 0.007,
    rim: [[0.2649, 0.0013], [0.0006383083, 0.1459212897]],
    stiffness: TYRE_STIFFNESS,
    damping: 0.35,
    // As the placard of a 2018 half-ton pickup asks for, NHTSA NCAP-TRC-18-002, data
    // sheet 1.
    inflation: 2.4e5,
    presses: 46_000.,
    // Tall soft blocks: most grip at 14 degrees, as light truck tyres have it at 10 to 18.
    corners: 11.,
    pulls: 16.,
    relaxes: 0.5,
    calms: 0.1,
    light: 0.1,
    cambers: 0.1,
    tires: 0.2,
    // Of the flexing tyre itself, on any ground, with that of the shafts. Five pickups
    // lose 0.007 to 0.010 of their weight at 22 mph (EPA, see `areas`).
    loss: 0.01,
};
/// Long-travel coils, 1.28 Hz in ride. Rubber takes over near the end.
pub const SPRING: Spring = Spring {
    carries: SPRUNG_MASS / 4.,
    stands: STATIC_TRAVEL,
    shortest: MIN_TRAVEL,
    longest: MAX_TRAVEL,
    rate: 24_000.,
    // Bilstein Off-Road 2008, 5125 BE5-6248-H5, 255/70. Linearise
    // rebound at 2550 N / 0.52 m/s. Keep the build's firmer compression:
    // it loses less ride height after a bump than the 70 valve.
    damping: Damping([2300., 4900.]),
    rubber: 150_000.,
    cushion: 0.05,
};
/// The one in front to the right.
pub const MOUNT: Mount = Mount {
    at: [-HALF_TRACK, 0., HALF_WHEELBASE],
    way: DOWN,
    pivot: [-HALF_TRACK, 0., HALF_WHEELBASE],
    kingpin: Y,
    steers: 1.,
    spring: SPRING,
    tyre: TYRE,
    mass: HUB_MASS,
    inertia: SPIN_INERTIA,
    brake: 2300.,
    // An estimate: two pads, seals and a share of two axles and a transfer case full of oil.
    drags: 10.,
    arch: 1.,
};

pub fn pickup() -> Arc<Build> {
    static ONE: LazyLock<Arc<Build>> = LazyLock::new(|| Arc::new(build()));
    ONE.clone()
}
fn build() -> Build {
    let engine = Make::v6(&Gas::nasa());
    let corner = |side: f64, end: f64| {
        let at = [side * HALF_TRACK, 0., end * HALF_WHEELBASE];
        Mount {
            at,
            pivot: at,
            steers: if end > 0. { 1. } else { 0. },
            ..MOUNT
        }
    };
    Build {
        name: "Pickup",
        body: Body {
            mass: SPRUNG_MASS,
            inertia: Axes(INERTIA),
            points: mirrored(HULL),
            shell: HULL_BOXES.to_vec(),
            belt: 0.58,
            // Seven sealed equivalent cylinders. Their total volume is 1.99 m³.
            floats: [
                [-0.48, -0.10, 1.05],
                [0.48, -0.10, 1.05],
                [-0.65, -0.10, 0.],
                [0., -0.10, 0.],
                [0.65, -0.10, 0.],
                [-0.48, -0.10, -1.05],
                [0.48, -0.10, -1.05],
            ]
            .map(|at| Float {
                at,
                radius: 0.35,
                width: 0.74,
            })
            .to_vec(),
            // Below the rear bumper. By assumption, the model of the body has none.
            pipe: [0.6, -0.24, -2.35],
            // Lower lip of the duct behind the left projector. The lens on
            // the model spans y = 0.218..0.310 m, z = 1.986..2.029 m.
            intake: [0.6, 0.23, 1.90],
            // Ahead: with `loss` fitted from 22 to 100 mph to how five pickups with four
            // driven wheels roll out (Chevrolet Colorado and Toyota Tacoma, EPA, test
            // cars of 2012 and 2016). What their tyres lose more at speed is in it. The
            // other two are the outlines of the hull, 4.6 and 9.4 m², times the 1.05 of
            // a cube, for we found nobody who measured a pickup that way.
            areas: Sides([4.9, 9.8, 1.3]),
            // The middle of the outlines. Air that comes a little from one side also
            // turns a real car away from the wind, which is missing here.
            middle: [0., 0.43, 0.],
            // Painted steel slides far more easily over snow than over soil.
            slides: Shell([0.58, 0.15]),
        },
        mounts: vec![
            corner(-1., 1.),
            corner(1., 1.),
            corner(-1., -1.),
            corner(1., -1.),
        ],
        // Part-time 4H/4L connects the two carrier averages. Each axle can still turn
        // its half-shafts at different speeds in a corner.
        axles: vec![
            Axle {
                first: 0,
                wheels: 2,
                drives: Drives::Asked,
            },
            Axle {
                first: 2,
                wheels: 2,
                drives: Drives::Always,
            },
        ],
        // Such trucks roll 5 to 7.5 degrees for each g. Without bars this one rolled 9.
        bars: [(0, 6500.), (2, 2500.)]
            .map(|(right, rate)| Bar {
                wheels: [right, right + 1],
                rate,
            })
            .to_vec(),
        grips: Grips {
            // Preserve the reference pickup's rigid contact and measured losses.
            compliant: false,
            road: 0.92,
            drag: Grounds([0.04, 0.11, 0.045, 0.13, 0.04 - TYRE.loss]),
            ..Grips::default()
        },
        steering: Steering {
            lock: 0.56,
            // Drivers of cars reach 500 to 1000 degrees a second at the steering wheel, and
            // it turns some 16 times as far as the road wheels.
            rate: 1.,
            circles: 1.,
            about: -HALF_WHEELBASE,
            walks: [4., 12.],
            slips: 0.22,
        },
        aids: Aids {
            fitted: Equipment::Traction,
            // At 3800 rev/min instead of 5500.
            unhurried: 0.55,
            ..Aids::default()
        },
        gears: Arc::new(Gears {
            // From one gear to the next, as the 6L80 does it under load.
            takes: 0.3,
            ..Gears::six(engine.limit)
        }),
        engine: Arc::new(engine),
        // 100 mph, as in a Chevrolet Colorado (Car and Driver, test of 2017).
        governed: 44.7,
        rider: None,
    }
}
