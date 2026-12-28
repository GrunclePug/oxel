//! Water that tyres throw out of a pool, over a drive with bends and stops.
use oxel_ground::{Column, Controls, Domain, Location, Medium};

const DT: f64 = 1. / 60.;

/// Firm ground under `depth` metres of water.
fn pool(depth: f64) -> Domain {
    Domain::new_with_pickup(move |[x, z]: [f64; 2]| Column {
        height: -depth + 0.004 * ((3.1 * x).sin() + (2.7 * z).cos()),
        soil: [0.12, 0.03, 0., 0.],
        compaction: 0.9,
        moisture: 0.6,
        water_level: Some(0.),
        ..Default::default()
    })
}
fn speed(w: &Domain) -> f64 {
    let v = w.pose().velocity;
    v[0].hypot(v[2])
}
/// Drops in the air, m³. Mist hangs far longer, and bubbles are in the water.
fn aloft(w: &Domain) -> f64 {
    let ball = |r: f32| 4. / 3. * std::f64::consts::PI * f64::from(r).powi(3);
    w.particles()
        .iter()
        .filter(|p| p.water && !p.haze && p.within == Medium::Air)
        .map(|p| ball(p.radius))
        .sum()
}
fn bends_and_stops(w: &mut Domain, tick: usize) {
    let throttle = ((9. - speed(w)) * 1.5).clamp(0., 1.);
    let steer = if tick % 300 > 130 { 0.4 } else { 0. };
    let brake = tick % 450 > 410;
    w.step(
        DT,
        Controls {
            throttle,
            steer,
            brake,
            ..Default::default()
        },
    );
}

#[test]
fn a_long_ford_keeps_its_water_and_does_not_grow() {
    let mut w = pool(0.08);
    let start = w.inventory().water_equivalent_m3();
    let mut most = [0; 2];
    let mut wettest = 0_f64;
    for tick in 0..900 {
        bends_and_stops(&mut w, tick);
        wettest = wettest.max(aloft(&w));
        let half = usize::from(tick >= 450);
        most[half] = most[half].max(w.particles().len());
    }
    let error = w.inventory().water_equivalent_m3() - start;
    assert!(error.abs() < 1e-9, "{error} m3 made or lost");
    assert!(wettest > 0.05, "at most {wettest} m3 in the air");
    assert!(
        most[1] < most[0] * 5 / 4,
        "{most:?} parcels in each half of the drive"
    );
    // All that was thrown lands again. The pickup may still drip.
    for _ in 0..400 {
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    let flies = |p: &&oxel_ground::Particle| p.water && !p.haze && p.within == Medium::Air;
    let oldest = w
        .particles()
        .iter()
        .filter(flies)
        .map(|p| p.age_s)
        .fold(0., f32::max);
    assert!(oldest < 2., "a drop hangs in the air for {oldest} s");
    let drips = aloft(&w);
    assert!(drips < 5e-5, "{drips} m3 still fall off the pickup");
}

/// However long a step is, all water is somewhere, and what the tyres throw and what it
/// costs the pickup are the same.
#[test]
fn a_ford_closes_at_15_60_and_240_steps_a_second() {
    let runs = [15, 60, 240].map(|rate| {
        let mut w = pool(0.15);
        let start = w.inventory().water_equivalent_m3();
        let (mut thrown, mut worst) = (0., 0_f64);
        for _ in 0..4 * rate {
            let throttle = ((9. - speed(&w)) * 1.5).clamp(0., 1.);
            w.step(1. / f64::from(rate), Controls { throttle, steer: 0.2, ..Default::default() });
            thrown += aloft(&w) / f64::from(rate);
            worst = worst.max((w.inventory().water_equivalent_m3() - start).abs());
        }
        let d = w.diagnostics();
        println!(
            "{rate}: {worst:.1e} m3 made or lost, {thrown:.4} m3 s in the air, {:.2} m/s, spray {:.0?} N s in {} hits, water {:.0?} N s",
            speed(&w), d.spray_impulse_ns, d.spray_hits, d.immersion_impulse_ns,
        );
        assert!(worst < 1e-9, "{worst} m3 made or lost at {rate} steps a second");
        [thrown, speed(&w)]
    });
    for run in runs {
        for (a, b) in run.into_iter().zip(runs[1]) {
            assert!((a / b - 1.).abs() < 0.15, "{runs:?}");
        }
    }
}

#[test]
fn the_splash_is_the_same_from_every_camera() {
    let mut near = pool(0.05);
    let mut far = pool(0.05);
    for tick in 0..300 {
        if tick == 60 {
            far.set_observer(Location::new(400., 0., -300.));
        }
        bends_and_stops(&mut near, tick);
        bends_and_stops(&mut far, tick);
    }
    assert!(aloft(&near) > 0.02);
    assert_eq!(near.particles().len(), far.particles().len());
    for (a, b) in near.particles().iter().zip(far.particles()) {
        assert_eq!(
            (a.position, a.velocity, a.radius),
            (b.position, b.velocity, b.radius)
        );
    }
}

#[test]
fn rear_tyres_find_what_has_flowed_back() {
    // Water flowing back into an emptied track refills it on average to
    // 16/27 sqrt(g h) L/(V W) of its depth: half in 8 cm at 8 m/s, a fifth in
    // 5 cm at 17 m/s and more where the first tyre leaves some behind. The wave also
    // takes along what lies beside the track. More is left there, and a thinner layer
    // is torn up more easily, but there is never as much as for the first tyre.
    for (depth, pace, low, high) in [(0.08, 8., 0.4, 0.9), (0.05, 14., 0.15, 0.45)] {
        let mut w = pool(depth);
        let mut thrown = [0.; 2];
        for tick in 0..900 {
            let throttle = ((pace - speed(&w)) * 1.5).clamp(0., 1.);
            w.step(
                DT,
                Controls {
                    throttle,
                    ..Default::default()
                },
            );
            if tick < 700 {
                continue;
            }
            let wheels = w.pose().wheels.map(|k| k.position);
            let forward = wheels[0].relative_to(wheels[2])[2].signum();
            let fresh = w.particles().iter().filter(|p| {
                // Sheets leave with an edge as long as a row of the wave.
                p.water && p.within == Medium::Air && f64::from(p.age_s) < DT && p.radius > 0.012
            });
            for p in fresh {
                // A wave runs outward at 0.36 of the speed of its tyre and so falls behind.
                // That of a rear tyre crosses the line of the front one on the other
                // side, but comes towards it.
                let ahead = |k: usize| {
                    let d = p.position.relative_to(wheels[k]);
                    if d[0] * p.velocity[0] < 0. {
                        return f64::INFINITY;
                    }
                    (forward * d[2] + d[0].abs() / 0.36).abs()
                };
                let rear = usize::from(ahead(2).min(ahead(3)) < ahead(0).min(ahead(1)));
                thrown[rear] += f64::from(p.radius).powi(3);
            }
        }
        let share = thrown[1] / thrown[0];
        println!("{share:.2} of the front wave at {pace} m/s");
        assert!(
            (low..high).contains(&share),
            "{share} of the front wave at {pace} m/s"
        );
    }
}
