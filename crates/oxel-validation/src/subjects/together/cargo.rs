//! A crate on the bed of the pickup, loose and under a strap. The road, the
//! tyres, the springs, the friction on the bed and the webbing all have to be
//! right before it stays where it is.

use crate::{Bench, tick, ticks};
use oxel_ground::Domain;
use oxel_systems::math::*;
use oxel_validation_scenes::cargo::*;
use rayon::prelude::*;

/// From 12 m/s to rest with all brakes on.
struct Stop {
    /// Seconds from the brakes on, both speeds, and how far the crate slid.
    path: Vec<[f64; 4]>,
    slid: f64,
    /// N s along the road that both lost and that the ground got.
    books: [f64; 2],
    /// N s that the bed gave the crate along itself and out of itself while it slid.
    rubs: [f64; 2],
}
fn stop(pull: f64) -> Stop {
    let dt = tick();
    let (mut world, mut cargo) = Cargo::new(|_| 0.);
    if pull > 0. {
        cargo.tie(&world, pull);
    }
    cargo.run(&mut world, 0.5, brake());
    while cargo.speeds(&world)[0] < 12. {
        cargo.step(&mut world, dt, gas());
    }
    let start = cargo.sits(&world);
    let books = |world: &Domain, cargo: &Cargo| {
        let [truck, load] = cargo.speeds(world);
        [
            truck * PICKUP + load * LOAD,
            world.diagnostics().ground_impulse_ns[2],
        ]
    };
    let from = books(&world, &cargo);
    let (mut path, mut slid, mut rubs) = (vec![], 0f64, [0.; 2]);
    let (mut was, mut far) = (cargo.velocity(&world), 0.);
    while cargo.speeds(&world)[0] > 0.1 && path.len() < ticks(5.) as usize {
        cargo.step(&mut world, dt, brake());
        let now = cargo.velocity(&world);
        let gone = std::mem::replace(&mut far, cargo.sits(&world)[2] - start[2]);
        // From where it slides at 1 m/s until shortly before the cab.
        if far - gone > dt && far < 0.5 {
            let push = scale(add(sub(now, was), [0., G * dt, 0.]), LOAD);
            // Along the bed to the back, and out of it.
            let bed = [Z, Y].map(|a| rotate(world.pose().orientation, a));
            rubs = [rubs[0] - dot(push, bed[0]), rubs[1] + dot(push, bed[1])];
        }
        was = now;
        slid = slid.max(far);
        let [truck, load] = cargo.speeds(&world);
        path.push([(path.len() + 1) as f64 * dt, truck, load, far]);
    }
    let to = books(&world, &cargo);
    Stop {
        path,
        slid,
        books: [from[0] - to[0], to[1] - from[1]],
        rubs,
    }
}
impl Stop {
    /// The hardest braking over a tenth of a second, in g.
    fn hardest(&self) -> f64 {
        let some = ticks(0.1) as usize;
        self.path
            .windows(some + 1)
            .map(|w| (w[0][1] - w[some][1]) / (w[some][0] - w[0][0]) / G)
            .fold(0., f64::max)
    }
}
pub fn strapped_crate(bench: &mut Bench) {
    let ((parked, slopes), (loose, tied)) = rayon::join(
        || {
            rayon::join(parked, || {
                let on = [(20.5, 0.), (25.5, 0.), (25.5, 1000.), (33., 1000.)];
                on.into_par_iter()
                    .map(|(angle, pull)| on_a_slope(angle, pull))
                    .collect::<Vec<_>>()
            })
        },
        || {
            // The road says how hard it brakes, and the strap is pulled for that.
            let loose = stop(0.);
            let holds = asked(loose.hardest());
            let tied = [0.3 * holds, holds]
                .into_par_iter()
                .map(stop)
                .collect::<Vec<_>>();
            (loose, tied)
        },
    );
    let [weak, tied] = &tied[..] else {
        unreachable!()
    };
    let [bears, creeps, awake] = parked;
    bench
        .near(
            "parked: weight on the wheels, over that of both",
            "1",
            bears,
            1.,
            5e-3,
        )
        .must();
    bench
        .near("parked: way of the pickup in 5 s", "mm", creeps, 0., 1.)
        .must()
        .gap("the steady push of the load keeps the pickup from parking, so it creeps");
    bench
        .near("parked: bodies awake after 6 s", "1", awake, 0., 0.)
        .must();

    let law = RUB.atan().to_degrees();
    for ([bed, moved], what) in slopes.iter().zip([
        "loose, holds",
        "loose, slides",
        "strapped, holds",
        "strapped, holds",
    ]) {
        // A name must be the same at every step, so no more than whole degrees.
        let what = format!("side slope, bed at {bed:.0}° where {law:.1}° is the law: {what}");
        let range = if what.ends_with("slides") {
            0.1..=1.
        } else {
            0. ..=0.01
        };
        bench.within(&what, "m", *moved, range).must();
    }

    // Good tyres on a dry road. The range is ours.
    bench
        .within(
            "brakes: hardest slowing of the pickup",
            "g",
            loose.hardest(),
            0.7..=1.2,
        )
        .must();
    // It hops with the springs, and all is over in half a second.
    bench
        .near(
            "loose: friction over what it lies on the bed with",
            "1",
            loose.rubs[0] / loose.rubs[1],
            RUB,
            0.06,
        )
        .must();
    bench
        .within("loose: way to the cab", "m", loose.slid, 0.5..=1.)
        .must();
    bench.within(
        "strap with 0.3 of what EN 12195-1 asks for: slides",
        "m",
        weak.slid,
        0.05..=1.,
    );
    // The rule counts with a load that never hops. Here the bed dives as the brakes
    // come on, so 5 cm are let pass. We have read no limit for that.
    bench.within(
        "strap as EN 12195-1 asks for: slides",
        "m",
        tied.slid,
        0. ..=0.05,
    );
    for (name, s) in [("loose", &loose), ("strapped", tied)] {
        let what = format!("{name}: N s that the road got over what both lost");
        bench
            .near(&what, "1", s.books[1] / s.books[0], 1., 0.02)
            .must();
    }
    for (name, s) in [("loose", &loose), ("strapped", tied)] {
        bench.curve(
            &format!("{name} way"),
            ["s", "m"],
            s.path.iter().map(|p| [p[0], p[3]]),
        );
        bench.curve(
            &format!("{name} pickup"),
            ["s", "m/s"],
            s.path.iter().map(|p| [p[0], p[1]]),
        );
        bench.curve(
            &format!("{name} crate"),
            ["s", "m/s"],
            s.path.iter().map(|p| [p[0], p[2]]),
        );
    }
}
/// The share of both weights on the wheels, mm that the pickup creeps, and bodies
/// that are awake.
fn parked() -> [f64; 3] {
    let (mut world, mut cargo) = Cargo::new(|_| 0.);
    cargo.run(&mut world, 1., brake());
    let from = world.pose().position;
    cargo.run(&mut world, 5., brake());
    let pose = world.pose();
    let bears = pose.wheels.iter().map(|w| w.load).sum::<f64>() / (G * (PICKUP + LOAD));
    [
        bears,
        1e3 * norm(pose.position.relative_to(from)),
        cargo.bodies.awake(&world) as f64,
    ]
}
/// Across a slope for three seconds. The angle of the bed, which leans on its
/// springs too, and how far the crate went.
fn on_a_slope(degrees: f64, pull: f64) -> [f64; 2] {
    let steep = degrees.to_radians().tan();
    let (mut world, mut cargo) = Cargo::new(move |[x, _]| x * steep);
    if pull > 0. {
        cargo.tie(&world, pull);
    }
    let start = cargo.sits(&world);
    cargo.run(&mut world, 3., brake());
    let bed = rotate(world.pose().orientation, Y)[1].acos().to_degrees();
    [bed, norm(sub(cargo.sits(&world), start))]
}
