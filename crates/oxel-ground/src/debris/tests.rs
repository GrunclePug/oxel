//! What a player sees of thrown matter: how it falls, when it is gone and
//! that none of it is lost.
use super::*;
use crate::divide::Scenario;
use crate::{Controls, Domain};
use oxel_systems::GRAVITY;
use oxel_systems::math::{inverse, norm, rotate};
use oxel_vehicle::rigid::{HULL_BOXES, RADIUS};

const DT: f64 = 1. / 60.;

/// A world whose truck stands far away from what is thrown at `at`.
fn field() -> (Domain, Location) {
    let mut w = crate::divide::open(Scenario::ProvingGround, 42);
    w.step(DT, Controls::default());
    let mut at = w.bed.origin.translated([14., 0., 6.]);
    at.local[1] = w.bed.map.height(at);
    (w, at)
}
fn tick(w: &mut Domain) {
    tick_at(w, DT);
}
fn tick_at(w: &mut Domain, dt: f64) {
    let centre = (!w.has_pickup()).then_some(w.bed.origin);
    let bed = &mut w.bed;
    bed.debris.step(
        &mut bed.map,
        dt,
        bed.origin,
        &mut w.truck,
        &mut bed.trace,
        centre,
    );
}
fn tyre(speed: f64) -> TreadRelease {
    TreadRelease {
        omega: speed / RADIUS,
        radius: RADIUS,
        extent: [0.1, 0.2],
        axle: [1., 0., 0.],
        tangent: [0., 0.7, 0.7],
        ..Default::default()
    }
}
fn mud(position: [f64; 3], velocity: [f64; 3]) -> Grain {
    let mut g = Grain::new(position, velocity, [0., 0., 0., 4e-4]);
    g.moisture = 0.8;
    g
}

#[test]
fn still_air_skips_sweeps_until_a_puff_forms() {
    let (mut w, at) = field();
    w.bed.debris = Debris::default();
    w.bed.debris.flow.set(crate::wind::Wind {
        speed: 7.,
        ..Default::default()
    });
    w.bed.debris.laid.push(Laid::new(Particle {
        position: at,
        ..Particle::default()
    }));
    let mut reference = Haze::default();
    for dt in [DT, DT / 2., 4.1 * DT] {
        let chart = w.bed.origin;
        let sky = haze::Weather {
            flow: w.bed.debris.flow,
            chart,
            truck: &w.truck,
            gusts: &[],
            shell: &Shell::new(&w.truck, chart, dt),
            sweep: &Sweep::new(&w.truck),
        };
        reference.step(
            &mut w.bed.map,
            dt,
            &sky,
            &mut Reactions::default(),
            &mut vec![],
        );
        tick_at(&mut w, dt);
        assert_eq!(w.bed.debris.sweeps, 0);
        assert_eq!(w.bed.debris.particles.len(), 1);
        assert_eq!(
            postcard::to_allocvec(&reference).unwrap(),
            postcard::to_allocvec(&w.bed.debris.haze).unwrap()
        );
    }
    w.bed
        .debris
        .haze
        .add(puff(at, 0.25, 1e-5, [0., 0., 1e-5, 0.], 1), 0.);
    tick(&mut w);
    assert_eq!(w.bed.debris.sweeps, 1);
    assert_eq!(w.bed.debris.aloft.puffs, 1);
}

#[test]
fn restart_in_flight_keeps_the_picture_and_the_next_throws() {
    let (mut live, at) = field();
    let (mut back, _) = field();
    let spray = Spray {
        position: [0., 3., 0.],
        velocity: [-0., 1., 3.],
        volume: 1e-4,
        diameter: 0.003,
        spray_velocity_spread: [0., 1.5, 0.],
        ..Default::default()
    };
    live.bed.debris.splash(at, spray);
    live.bed
        .debris
        .tear(at, mud([0., 2., 0.], [0., 4., 2.]), tyre(5.), 0.02);
    tick(&mut live);
    assert!(!live.bed.debris.drops.is_empty() && live.bed.debris.soil_in_flight() > 0);
    // A fresh clod uses NaN until it has sampled the bed.
    live.bed.debris.laid.push(Laid::new(Particle {
        position: at,
        ..Particle::default()
    }));
    let saved = postcard::to_allocvec(&live.bed.debris).unwrap();
    back.bed.debris = postcard::from_bytes(&saved).unwrap();
    assert!(back.bed.debris.laid.last().unwrap().bed.is_nan());
    assert!(!back.particles().is_empty());
    assert!(saved == postcard::to_allocvec(&back.bed.debris).unwrap());
    for world in [&mut live, &mut back] {
        world.bed.debris.splash(at, spray);
        tick(world);
    }
    assert!(
        postcard::to_allocvec(&live.bed.debris).unwrap()
            == postcard::to_allocvec(&back.bed.debris).unwrap()
    );
}

#[test]
fn restart_between_wave_beats_keeps_the_shore_and_drifting_foam() {
    use crate::{
        foam::Foam,
        swell::{Gift, Swell, Waves},
    };
    let mut sea = (Swell::default(), Foam::default());
    let gift = Gift {
        chart: 0,
        corner: [-1; 2],
        size: [2; 2],
        cells: &[[0.1, -0.02]; 4],
    };
    sea.0.give(&gift);
    sea.0.follow(DT, &|_| 0.4);
    sea.0.give(&gift);
    sea.1.add(
        Location::ZERO,
        Location::ZERO,
        0.3,
        crate::foam::risen(0.001, 0.002),
    );
    sea.1.follow(DT, &|_| [0.1, 0., 0.4]);
    assert!(!sea.0.is_empty() && !sea.1.is_empty());
    let saved = postcard::to_allocvec(&sea).unwrap();
    let mut back: (Swell, Foam) = postcard::from_bytes(&saved).unwrap();
    assert!(saved == postcard::to_allocvec(&back).unwrap());
    // The bed has changed since the last sounding. Both must use the old depths.
    for (waves, foam) in [&mut sea, &mut back] {
        for dt in [0.03, 0.027, 0.05] {
            waves.follow(dt, &|_| 1.5);
            foam.follow(dt, &|_| [0.1, 0., 1.5]);
        }
    }
    assert!(postcard::to_allocvec(&sea).unwrap() == postcard::to_allocvec(&back).unwrap());
}

#[test]
fn a_clod_gives_a_trace_of_rubble_no_more_than_a_walking_pace() {
    // Its momentum goes to the whole column, of which the rubble takes all. A tick
    // had to be cut into ever more steps for that, and at last it gave up.
    let mut w = Domain::new_box(
        |_: [f64; 2]| crate::Column {
            soil: [0., 0., 0., 0.4],
            moisture: 0.8,
            ..Default::default()
        },
        [[-0.7; 2], [0.7; 2]],
    );
    let at = Location::new(0.1, 0., 0.1);
    for trace in [0., 1e-20, 1e-9, 1e-4] {
        let map = &mut w.bed.map;
        let spot = map.open(at).unwrap();
        map.sheet_mut(spot.sheet).rubble.set(spot.cell, trace);
        settle(&mut mud([0.; 3], [0., 0., -20.]), at, map);
        let tile = map.sheet(spot.sheet);
        assert!(tile.rubble.runs(spot.cell) > trace);
        let speed = tile.rubble_speed(spot.cell);
        assert!(
            speed > 0.5 && speed < 1.0 + 1e-9,
            "{trace} m of rubble runs at {speed} m/s"
        );
        map.sheet_mut(spot.sheet).data[spot.cell].layer.velocity = [0.; 2];
    }
}
fn ground(w: &Domain, at: Location) -> f64 {
    let mut sum = 0.;
    for x in -20..=20 {
        for z in -20..=20 {
            sum += w
                .bed
                .map
                .full(
                    at.translated([x as f64 * crate::CELL, 0., z as f64 * crate::CELL])
                        .cell,
                )
                .layer
                .soil[3];
        }
    }
    sum * crate::CELL * crate::CELL
}

#[test]
fn thrown_mud_falls_like_a_thrown_stone() {
    // Saturated soil used to leave as separate grains of 4 µm, which air
    // stopped 6 m short of this point.
    let (mut w, at) = field();
    let v = [0., 5., 12.];
    let mut lump = mud([0., 0.3, 0.], v);
    lump.moisture = 1.;
    w.bed.debris.tear(at, lump, tyre(20.), 0.02);
    for _ in 0..30 {
        tick(&mut w);
    }
    let t = 30. * DT;
    let free = [0., 0.3 + v[1] * t - 0.5 * G * t * t, v[2] * t];
    let (mut mass, mut miss) = (0., 0.);
    for c in &w.bed.debris.clouds {
        for g in &c.grains {
            let p = c.origin.translated(g.position).relative_to(at);
            mass += g.mass();
            miss += g.mass() * norm(sub(p, free));
        }
    }
    assert!(mass > 0.4, "{mass} kg still flies");
    assert!(
        miss / mass < 1.5,
        "half a second of flight ends {} m off",
        miss / mass
    );
}

/// Mud and water that fly at somebody who stands there, and at a boat that comes the other
/// way at 40 m/s. None of it is behind them afterwards, and what it lost they got.
#[test]
fn a_person_and_a_boat_stop_what_is_thrown_at_them() {
    use oxel_systems::{
        Body, Io, Linear, Next, Push, Span, Step,
        pieces::{Piece, Pieces, Shape},
    };
    let person = Pieces::new([Piece::new(Shape::Capsule {
        radius: 0.25,
        half: 0.7,
    })]);
    let boat = Pieces::new([Piece::block([[-1., -0.9, -2.], [1., 0.9, 2.]])]);
    for (pieces, speed, dt) in [
        (&person, 0., DT),
        (&boat, -40., DT),
        (&boat, -40., 1. / 15.),
        (&boat, 0., 1. / 240.),
    ] {
        let level = |_: [f64; 2]| crate::Column {
            soil: [0., 0.5, 0., 0.],
            ..Default::default()
        };
        let mut w = Domain::new_box(level, [[-4.5, -2.25], [4.5, 11.25]]);
        let at = Location::ZERO;
        let ports = w.ports();
        let there = |t: f64| Body {
            at: at.translated([0., 1., 6. + speed * t]),
            twist: [0., 0., speed, 0., 0., 0.],
            ..Body::default()
        };
        let slot = w.graph_mut().edit(&ports.bodies).enter(vec![there(0.)]);
        w.graph_mut().edit(&ports.pieces).set(slot, pieces.clone());
        let got = std::sync::Arc::new(std::sync::Mutex::new(Push::default()));
        let sum = got.clone();
        w.graph_mut().add("takes", Step::new(0), |g| {
            let pushes = g.takes(&ports.pushes);
            move |io: &Io, over: Span| {
                io.take(&pushes).take(slot, over, |_, more| {
                    let mut sum = sum.lock().unwrap();
                    *sum = sum.plus(more);
                });
                Next::Again
            }
        });
        // Dry stones, which do not come apart, side by side within what stands there.
        let v = [0., 1., 25.];
        let mut kg = 0.;
        for i in 0..40 {
            let from = [
                0.01 * f64::from(i % 5 - 2),
                0.75 + 0.05 * f64::from(i / 5),
                0.,
            ];
            let stone = Grain::new(from, v, [0., 4e-6, 0., 0.]);
            kg += stone.mass();
            w.bed.debris.throw_at(at, stone, 0.);
        }
        let mut t = 0.;
        let mut behind = 0;
        while t < 0.4 {
            w.graph_mut().edit(&ports.bodies).set(slot, vec![there(t)]);
            w.step_empty(dt, at);
            t += dt;
            let z = there(t).at.local[2] + (there(t).at.cell[1] - at.cell[1]) as f64 * crate::CELL
                - at.local[2];
            for c in &w.bed.debris.clouds {
                for g in &c.grains {
                    let p = c.origin.translated(g.position).relative_to(at);
                    behind += usize::from(p[2] > z + 1e-3 && p[1] < 1.9);
                }
            }
        }
        let got = got.lock().unwrap().six[2];
        assert_eq!(behind, 0, "at {speed} m/s in ticks of {dt} s");
        // They come back with up to half of their speed.
        let share = got / (kg * (v[2] - speed));
        assert!(
            share > 1. && share < 1.6,
            "{share} of what they had at {speed} m/s"
        );
    }
}

#[test]
fn what_has_landed_is_ground_and_no_longer_in_the_air() {
    // Clouds of crumbs used to slide and roll on as sprites.
    let (mut w, at) = field();
    let before = ground(&w, at);
    let lump = mud([0., 0.05, 0.], [0., 1.5, 0.5]);
    w.bed.debris.tear(at, lump, tyre(3.), 0.02);
    let mut ticks = 0;
    while w.bed.debris.minerals()[3] > 0. {
        tick(&mut w);
        ticks += 1;
        assert!(
            ticks < 36,
            "{:?} m3 hang on after {ticks} ticks",
            w.bed.debris.minerals()
        );
    }
    let gained = ground(&w, at) - before;
    assert!(
        (gained / 4e-4 - 1.).abs() < 1e-6,
        "the ground gained {gained} m3"
    );
    // A thrown cloud leaves no bodies above the ground either.
    for _ in 0..12 {
        tick(&mut w);
    }
    for p in w.particles() {
        let over = p.position.local[1] - w.bed.map.height(p.position);
        assert!(
            over < 2.1 * f64::from(p.solid_radius) + 0.02,
            "{over} m above the ground"
        );
    }
    for _ in 0..300 {
        tick(&mut w);
    }
    assert!(
        w.particles().is_empty(),
        "{} pieces never go",
        w.particles().len()
    );
}

#[test]
fn the_air_takes_all_that_is_thrown() {
    // Beyond 2048 grains or 8192 drops, wheels used to stop throwing.
    let (mut w, at) = field();
    for k in 0..12_000 {
        let s = Spray {
            position: [0.001 * k as f64, 3., 0.],
            velocity: [0., 4., 0.],
            volume: 1e-6,
            diameter: 0.002,
            ..Default::default()
        };
        assert!(w.bed.debris.splash(at, s));
    }
    for k in 0..3_000 {
        w.bed.debris.throw(
            at,
            Grain::new([0.2 * k as f64, 3., 3.], [0., 4., 0.], [0., 0., 1e-6, 0.]),
        );
    }
    tick(&mut w);
    assert_eq!(w.particles().iter().filter(|p| p.water).count(), 12_000);
    assert_eq!(w.particles().iter().filter(|p| !p.water).count(), 3_000);
    assert!((w.bed.debris.water() - 0.012).abs() < 1e-12);
}

#[test]
fn half_a_parcel_flies_on_undisturbed_when_the_other_half_lands() {
    // The two used to be drawn as one body, which jumped to the survivor.
    let (mut w, at) = field();
    let s = Spray {
        position: [0., 0.5, 0.],
        velocity: [0., 0., 3.],
        volume: 1e-4,
        diameter: 0.003,
        spray_velocity_spread: [0., 1.5, 0.],
        ..Default::default()
    };
    assert!(w.bed.debris.splash(at, s));
    let upper = |w: &Domain| {
        let high =
            |a: &&Particle, b: &&Particle| a.position.local[1].total_cmp(&b.position.local[1]);
        w.particles()
            .iter()
            .filter(|p| p.water)
            .max_by(high)
            .copied()
    };
    tick(&mut w);
    let mut last = upper(&w).unwrap();
    let mut alone = 0;
    for _ in 0..40 {
        tick(&mut w);
        let Some(p) = upper(&w) else { break };
        if w.bed
            .debris
            .drops
            .iter()
            .any(|d| d.copies() == 1. && w.particles().len() == 1)
        {
            alone += 1;
        }
        let step = p.position.relative_to(last.position);
        assert_eq!(p.id, last.id);
        for (moved, v) in step.into_iter().zip(last.velocity) {
            assert!(
                (moved - v * DT).abs() < 0.004,
                "{step:?} in one tick at {:?}",
                last.velocity
            );
        }
        last = p;
    }
    assert!(alone > 5);
}

#[test]
fn powder_snow_is_held_back_and_a_lump_is_not() {
    // Snow used to fly as if there were no air.
    let (mut w, at) = field();
    let snow = |kg: f64, density: f64| oxel_vehicle::Cargo {
        snow_kg: kg,
        snow_density: density,
        snow_temperature: -10.,
        snow_bond: 1.,
        point: [0., 2.5, 0.],
        velocity: [0., 0., 12.],
        source_area: 0.02,
        source_extent: [0.1, 0.2],
        source_axle: [1., 0., 0.],
        source_tangent: [0., 1., 0.],
        source_omega: 27.,
        ..Default::default()
    };
    w.bed.debris.shed_snow(at, snow(0.3, 300.));
    for _ in 0..24 {
        tick(&mut w);
    }
    let kg: f64 = w.bed.debris.airborne_snow() * 1000.;
    let speed = |many: bool| {
        w.bed
            .debris
            .flakes
            .iter()
            .map(|f| f.picture(at))
            .filter(|p| (p.solid_count > 1.) == many)
            .map(|p| p.velocity[2])
            .fold([f64::INFINITY, 0_f64], |[a, b], v| [a.min(v), b.max(v)])
    };
    assert!((kg - 0.3).abs() < 1e-12, "{kg} kg");
    assert!(speed(true)[0] < 4., "powder still at {:?} m/s", speed(true));
    assert!(speed(false)[1] > 8., "lumps down to {:?} m/s", speed(false));
}

#[test]
fn a_rolling_wheel_throws_no_soil_and_a_spinning_one_does() {
    let thrown = |throttle: f64, fastest: f64, ticks: usize| {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let mut most = 0_f64;
        for t in 0..ticks {
            w.step(
                DT,
                Controls {
                    throttle,
                    ..Default::default()
                },
            );
            // Sand the tyre carried up may drop off it. Thrown is what the
            // wheel sends up by more than a lug and a half. Its rear wheels
            // slip by up to 0.18 here.
            let up = (2_f64 * GRAVITY * 0.03).sqrt();
            let flying = w.bed.debris.clouds.iter().flat_map(|c| &c.grains);
            let thrown = flying.filter(|g| g.velocity[1] > up);
            let m = thrown.map(|g| g.volume()).sum();
            // The truck starts with a small drop onto its wheels.
            if t > 30 {
                most = f64::max(most, m);
            }
            if norm(w.truck.velocity) > fastest {
                break;
            }
        }
        (most, norm(w.truck.velocity))
    };
    // From 2.1 m/s on a tyre flings off what sits between its lugs.
    let (gentle, speed) = thrown(0.17, 1.8, 300);
    assert!(speed > 1.4, "{speed} m/s");
    assert_eq!(gentle, 0., "m3 thrown at {speed} m/s");
    assert!(thrown(1., f64::MAX, 90).0 > 1e-4);
}

#[test]
fn mist_dries_or_settles_and_no_drop_is_lost() {
    let (mut w, at) = field();
    for k in 0..20 {
        let s = Spray {
            position: [0.2 * k as f64, 0.6, 0.],
            velocity: [0., 1., 6.],
            volume: 2e-7,
            diameter: 9e-5,
            ..Default::default()
        };
        w.bed.debris.splash(at, s);
    }
    let start = w.inventory().water_equivalent_m3();
    assert!((w.bed.debris.water() - 4e-6).abs() < 1e-18);
    for _ in 0..900 {
        tick(&mut w);
    }
    assert_eq!(w.bed.debris.water(), 0.);
    let dried = w.bed.debris.haze.vapour_m3;
    assert!(dried > 0.2e-6 && dried < 4e-6, "{dried} m3 dried");
    assert!((w.inventory().water_equivalent_m3() - start).abs() < 1e-9);
}

/// Soil in kg that is new in the haze after each step of a drive over endless
/// ground of one kind, and the metres driven, once the truck has its speed.
fn raised(ground: crate::Column, speed: f64, seconds: f64) -> (f64, f64) {
    let mut w = Domain::new_with_pickup(move |_: [f64; 2]| ground);
    let (mut kg, mut metres, mut before) = (0., 0., 0.);
    for t in 0..(seconds / DT) as usize {
        let throttle = (0.6 * (speed - w.truck.speed()) + 0.15).clamp(-1., 1.);
        w.step(
            DT,
            Controls {
                throttle,
                ..Default::default()
            },
        );
        let all = w.bed.debris.aloft.hazed_kg[0];
        if t as f64 * DT > 0.5 * seconds {
            kg += all - before;
            metres += w.truck.speed() * DT;
        }
        before = all;
    }
    (kg, metres)
}

/// Dirt that traffic has packed, or loose, with 0.5 % of water by mass.
fn dry_dirt(compaction: f64) -> crate::Column {
    let bulk = |c: f64| {
        oxel_soil::Layer {
            soil: [0., 0., 0.4, 0.],
            compaction: c,
            ..Default::default()
        }
        .density()
    };
    let pores = 1000. * (1. / bulk(compaction) - 1. / 2650.);
    crate::Column {
        soil: [0., 0., 0.4, 0.],
        compaction,
        moisture: 0.005 / pores,
        ..Default::default()
    }
}

#[test]
fn a_rolling_truck_raises_the_dust_of_its_weight() {
    let (kg, metres) = raised(dry_dirt(1.), 13.41, 40.);
    let law = 1.5 * crate::road_dust(0.24, 0.005, 13.41, 1650.);
    let share = kg / metres / law;
    assert!(
        (share - 1.).abs() < 0.15,
        "{share} of what its weight raises"
    );
}

#[test]
fn loose_dirt_gives_the_dust_measured_off_the_road() {
    // Goossens and Buck (2009): a quad at 50 km/h raised 3.2 g/m of dust where
    // 48 % of the desert soil was silt. Ours has 24 %, and the truck weighs
    // 1650 kg and not the 350 of a quad and its rider. Dust grows with at least
    // the power 0.45 of the weight (AP-42) and at most in proportion to it.
    let (kg, metres) = raised(dry_dirt(0.), 13.89, 40.);
    let quad = 3.2e-3 * 24. / 48.;
    let heavier: f64 = 1650. / 350.;
    let (least, most) = (quad * heavier.powf(0.45), quad * heavier);
    let ours = kg / metres;
    assert!(
        (least..most).contains(&ours),
        "{ours} kg/m, measured {least} to {most}"
    );
}

#[test]
fn a_wheel_that_spins_in_place_runs_out_of_fines() {
    // It used to raise as much each second as a car that finds new ground
    // under its tyres all the way.
    let mut w = Domain::new_with_pickup(|_: [f64; 2]| crate::Column {
        soil: [0.4, 0., 0., 0.],
        moisture: 0.03,
        ..Default::default()
    });
    let still = w.truck.position;
    let spin = |w: &mut Domain, seconds: f64| {
        let before = w.bed.debris.aloft.hazed_kg[0];
        for _ in 0..(seconds / DT) as usize {
            w.step(
                DT,
                Controls {
                    throttle: 1.,
                    four_wheel_drive: false,
                    ..Default::default()
                },
            );
            // Hold the truck by its hitch.
            w.truck.position[2] = still[2];
            w.truck.velocity[2] = 0.;
        }
        (w.bed.debris.aloft.hazed_kg[0] - before) / seconds
    };
    // It digs for ten seconds, which keeps bringing up new ground. After that the walls of
    // its hole fall in now and then, so two seconds alone say little.
    let (first, later) = (spin(&mut w, 2.), {
        spin(&mut w, 14.);
        spin(&mut w, 8.)
    });
    assert!(
        first > 1e-3 && later < 0.5 * first,
        "{first} kg/s, then {later}"
    );
}

#[test]
fn a_spinning_wheel_blows_its_cloud_backwards() {
    // The cloud used to grow in all directions from where the wheel stood
    // and to hide the cab.
    for (material, density) in [(crate::Material::Snow, 120.), (crate::Material::Gravel, 0.)] {
        let bed = crate::TestBed {
            material,
            depth: 0.3,
            moisture: 0.03,
            snow_density: density,
            ..Default::default()
        };
        let mut w = Domain::on_test_bed(crate::TestBed {
            step_z: f64::INFINITY,
            ..bed
        });
        for _ in 0..90 {
            w.step(
                DT,
                Controls {
                    throttle: 1.,
                    tyre: crate::TyreKind::Highway,
                    four_wheel_drive: false,
                    ..Default::default()
                },
            );
        }
        let axle = w.truck.wheels[2].position[2];
        let chart = w.pose().position;
        let hull = w.truck.position[2];
        let puffs: Vec<_> = w
            .particles()
            .iter()
            .filter(|p| p.haze)
            .map(|p| {
                let shade = f64::from(p.radius).powi(3) / f64::from(p.drop_diameter);
                (
                    shade,
                    p.position.relative_to(chart)[2] + hull - axle,
                    f64::from(p.scatter),
                )
            })
            .collect();
        let all: f64 = puffs.iter().map(|p| p.0).sum();
        let mean = |f: &dyn Fn(f64, f64) -> f64| {
            puffs.iter().map(|p| p.0 * f(p.1, p.2)).sum::<f64>() / all
        };
        let behind = -mean(&|z, _| z);
        let wide = mean(&|_, s| s);
        assert!(
            behind > 1.5 * wide && behind > 1.,
            "{material:?} {behind} m behind, {wide} m wide"
        );
    }
}

#[test]
fn what_spinning_lugs_dig_out_flies_off_behind_the_truck() {
    // Dug ground used to appear a metre behind the wheel in the same step.
    let mut w = Domain::on_test_bed(crate::TestBed {
        material: crate::Material::Sand,
        depth: 1.,
        moisture: 0.03,
        grade: 0.3,
        step_z: f64::INFINITY,
        ..Default::default()
    });
    let sand = |w: &Domain| w.inventory().minerals_m3[1];
    for _ in 0..30 {
        w.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    let start = sand(&w);
    let mut aloft = 0_f64;
    for _ in 0..90 {
        w.step(
            DT,
            Controls {
                throttle: 1.,
                four_wheel_drive: false,
                ..Default::default()
            },
        );
        aloft = aloft.max(w.bed.debris.minerals()[1]);
        assert!((sand(&w) - start).abs() < 1e-9);
    }
    let d = w.diagnostics();
    assert!(aloft > 1e-4, "{aloft} m3 of {} dug in the air", d.dug_m3);
    assert!(
        d.thrown_ns[2] < 0. && d.thrown_ns[1] > 0.,
        "thrown {:?} N s",
        d.thrown_ns
    );
    // The tyres gave the ground at least what the thrown part took along.
    let along = d.ground_impulse_ns[2] - d.ground_normal_ns[2];
    assert!(
        along < 1.5 * d.thrown_ns[2],
        "{along} N s against {:?} thrown",
        d.thrown_ns
    );
}

/// Dust at rest just above a place.
fn puff(at: Location, sigma: f64, diameter: f64, minerals: [f64; 4], id: u32) -> haze::Puff {
    haze::Puff {
        sigma,
        diameter,
        minerals,
        ..haze::Puff::new(at, [0., 0.3, 0.], [0.; 3], id)
    }
}

/// A drive at `speed` over endless ground of one kind, on a pedal that a road needs.
fn drive(bed: crate::TestBed, speed: f64, seconds: f64, mut see: impl FnMut(usize, &mut Domain)) {
    let mut w = Domain::on_test_bed(crate::TestBed {
        step_z: f64::INFINITY,
        ..bed
    });
    for t in 0..(seconds / DT) as usize {
        let throttle = (0.6 * (speed - w.truck.speed()) + 0.15).clamp(-1., 0.4);
        w.step(
            DT,
            Controls {
                throttle,
                ..Default::default()
            },
        );
        see(t, &mut w);
    }
}

/// Soil in kg that left the wheels since piece number `last` did, and the newest one.
fn launched(w: &Domain, last: &mut u32) -> f64 {
    let clouds = w.bed.debris.clouds.iter();
    let grains = clouds.flat_map(|c| c.grains.iter().zip(&c.tags));
    let since = std::mem::replace(last, w.bed.debris.serial);
    grains
        .filter(|(_, t)| t.id > since)
        .map(|(g, _)| g.mass())
        .sum()
}

#[test]
fn a_rolling_car_loses_little_gravel_and_a_spinning_wheel_throws_it() {
    // Slipping lugs used to fling a fixed share, 15 %, at any speed.
    let bed = crate::TestBed {
        material: crate::Material::Gravel,
        depth: 0.4,
        moisture: 0.03,
        ..Default::default()
    };
    let (mut rolling, mut metres, mut last) = (0., 0., 0);
    drive(bed, 16., 48., |t, w| {
        let kg = launched(w, &mut last);
        if t > 480 {
            rolling += kg;
            metres += w.truck.speed() * DT;
        }
    });
    let lost = 1000. * rolling / metres;
    // 1 to 3 g per metre and vehicle (Paige-Green 1989, Indiana 1960).
    assert!((1. ..3.).contains(&lost), "{lost} g per metre");
    let mut w = Domain::on_test_bed(crate::TestBed {
        step_z: f64::INFINITY,
        ..bed
    });
    let (mut spinning, mut last) = (0., 0);
    for _ in 0..90 {
        let controls = Controls {
            throttle: 1.,
            four_wheel_drive: false,
            ..Default::default()
        };
        w.step(DT, controls);
        spinning += launched(&w, &mut last) / 1.5;
    }
    // Two wheels cannot carry more than 64 kg/s in their lugs.
    assert!((5. ..64.).contains(&spinning), "{spinning} kg/s");
}

#[test]
fn a_gravel_road_is_dusty_and_a_wet_one_is_not() {
    let raised = |moisture: f64| {
        let bed = crate::TestBed {
            material: crate::Material::Gravel,
            depth: 0.4,
            moisture,
            ..Default::default()
        };
        let mut most = 0_f64;
        drive(bed, 14., 6., |_, w| {
            most = most.max(w.bed.debris.haze.minerals()[0]);
        });
        most
    };
    assert!(raised(0.03) > 1e-6, "{} m3", raised(0.03));
    assert_eq!(raised(0.9), 0.);
}

/// Metres from a place in the chart to the nearest panel or tyre of the truck.
fn off_the_truck(w: &Domain, at: [f64; 3]) -> f64 {
    let p = inverse(w.truck.orientation, sub(at, w.truck.position));
    let gap =
        |[lo, hi]: &[[f64; 3]; 2]| norm(std::array::from_fn(|k| p[k] - p[k].clamp(lo[k], hi[k])));
    HULL_BOXES
        .iter()
        .map(gap)
        .fold(Sweep::new(&w.truck).tyre_gap(at), f64::min)
}

#[test]
fn crumbs_in_the_back_of_a_pickup_show_where_they_lie_and_run_off() {
    // They stayed there for good, and what drag had held them back since the launch was
    // drawn with them: 7 m of specks in a row, straight through the truck.
    for snow in [true, false] {
        let (mut w, _) = field();
        w.set_wind(crate::Wind::default());
        (w.truck.velocity, w.truck.angular_velocity) = ([0.; 3], [0.; 3]);
        let turned = |v| rotate(w.truck.orientation, v);
        let from = add(w.truck.position, turned([0.1, 1.7, -2.4]));
        let velocity = turned([0., 1., 8.]);
        let origin = w.bed.origin;
        if snow {
            let r = oxel_vehicle::Cargo {
                snow_kg: 0.02,
                snow_density: 300.,
                snow_temperature: -5.,
                point: from,
                velocity,
                source_extent: [0.2, 0.2],
                source_axle: [1., 0., 0.],
                source_tangent: [0., 0., 1.],
                ..Default::default()
            };
            w.bed.debris.flakes.push(Flakes::crumbs(
                origin,
                r,
                1,
                0.,
                0.3,
                &oxel_soil::snow::SnowLoftParams::default(),
            ));
        } else {
            let mut g = Grain::new(from, velocity, [0., 1e-5, 0., 0.]);
            g.crumble(GRAIN_M, g.mass() / g.volume());
            w.bed
                .debris
                .throw(origin, g.over([0.2, 0., 0.], [0., 0., 0.2], 0.3));
        }
        let books = |w: &Domain| {
            let i = w.inventory();
            [i.water_equivalent_m3(), i.minerals_m3[1]]
        };
        let (before, mut lay) = (books(&w), 0);
        for _ in 0..60 * 5 {
            tick(&mut w);
            let Some(p) = w.particles().iter().find(|p| !p.haze) else {
                break;
            };
            let at = p.position.relative_to(origin);
            let long = norm(p.drift.map(f64::from));
            let way = norm(sub(at, from));
            assert!(long <= way + 1e-3, "{long} m long after {way} m");
            if norm(p.pace.map(f64::from)) < 0.1 && off_the_truck(&w, at) < 0.01 {
                lay += 1;
                assert!(long < 0.01, "{long} m long where it lies");
            }
        }
        let left = w.particles().iter().filter(|p| !p.haze).count();
        assert!(
            (30..90).contains(&lay) && left == 0,
            "it lay there for {lay} ticks, {left} left"
        );
        for (a, b) in books(&w).into_iter().zip(before) {
            assert!((a - b).abs() < 1e-9, "{} m³ lost", b - a);
        }
    }
}

#[test]
fn small_and_large_crumbs_of_a_crowd_are_drawn_where_they_would_fly_alone() {
    // They used to be drawn metres away, for powder up to 12 m after a second.
    let (mut w, at) = field();
    w.set_wind(crate::Wind {
        speed: 3.,
        towards: 1.2,
        ..Default::default()
    });
    let sizes = [1., 0.8, 1.25];
    for (k, size) in sizes.into_iter().enumerate() {
        let mut g = Grain::new([3. * k as f64, 1., 0.], [0., 6., -10.], [0., 1e-5, 0., 0.]);
        g.crumble(size * GRAIN_M, g.mass() / g.volume());
        w.bed
            .debris
            .throw(at, g.over([0.2, 0., 0.], [0., 0., 0.2], 0.));
    }
    for t in 0..36 {
        tick(&mut w);
        let [mean, others @ ..] = [0, 1, 2].map(|k| {
            let radius = 0.5 * sizes[k] * GRAIN_M;
            let of_size = |p: &&Particle| (f64::from(p.solid_radius) / radius - 1.).abs() < 1e-3;
            let p = *w.particles().iter().find(of_size).unwrap();
            Particle {
                position: p.position.translated([-3. * k as f64, 0., 0.]),
                ..p
            }
        });
        for (alone, size) in others.iter().zip(&sizes[1..]) {
            // How the shaders sort bodies by their size.
            let sorted = (size.powf(-1.3) - 1.).clamp(-0.6, 0.8);
            let drawn = mean
                .position
                .translated(mean.drift.map(|v| sorted * f64::from(v)));
            let off = norm(drawn.relative_to(alone.position));
            assert!(
                off < 0.25,
                "{off} m off after {t} ticks, {size} times as large"
            );
        }
    }
}

#[test]
fn nothing_thrown_in_a_spin_hangs_in_the_air() {
    // Rows of white specks stood in the air beside a wheel that had dug itself in.
    let mut w = Domain::on_test_bed(crate::TestBed {
        material: crate::Material::Snow,
        depth: 0.6,
        snow_density: 150.,
        step_z: f64::INFINITY,
        ..Default::default()
    });
    let wind = 2.5;
    w.set_wind(crate::Wind {
        speed: wind,
        towards: 1.2,
        ..Default::default()
    });
    let top = w.bed.map.height(w.pose().position);
    let (mut deep, mut seen) = (0_f64, 0);
    // The way of each crowd or piece so far, and for how long it has stood in the air.
    let mut known = std::collections::HashMap::<u32, (f64, f64)>::new();
    for t in 0..60 * 8 {
        let controls = Controls {
            tyre: crate::TyreKind::OffRoad,
            throttle: if t < 240 {
                1.
            } else if t < 270 {
                0.
            } else {
                0.35
            },
            four_wheel_drive: t >= 270,
            ..Default::default()
        };
        w.step(DT, controls);
        let hub = w.bed.origin.translated(w.truck.wheels[3].position);
        deep = deep.max(top - (hub.local[1] - RADIUS));
        let mut now = std::collections::HashMap::new();
        for p in w.particles().iter().filter(|p| !p.haze && !p.water) {
            let (way, stood) = known.get(&p.id).copied().unwrap_or_default();
            let pace = norm(p.pace.map(f64::from));
            let way = way + pace * DT;
            let radius = f64::from(p.solid_radius);
            let over = p.position.local[1] - radius - w.bed.map.height(p.position);
            let gap = off_the_truck(&w, p.position.relative_to(w.bed.origin)) - radius;
            // A piece may lie on the truck, where one sees it lie.
            let (crowd, long) = (p.solid_count > 1., norm(p.drift.map(f64::from)));
            let lies = over < 0.05 || !crowd && gap < 0.03;
            let stood = if lies || pace > 0.02 { 0. } else { stood + DT };
            let told =
                || format!("tick {t}, {over} m over the ground, {gap} m from the truck, {p:?}");
            assert!(stood < 1.5, "stands in the air: {}", told());
            let flown = way + wind * f64::from(p.age_s) + 0.3;
            assert!(
                !crowd || long < flown,
                "{long} m long after {flown} m: {}",
                told()
            );
            now.insert(p.id, (way, stood));
            seen += 1;
        }
        known = now;
    }
    assert!(deep > 0.2 && seen > 10_000, "{deep} m deep, {seen} seen");
}

#[test]
fn what_lies_on_snow_lies_on_its_surface() {
    // The depth of the snow used to count twice. A lump hung as high in the air as the
    // snow is deep once a wheel had dug the snow away under it.
    let w = Domain::on_test_bed(crate::TestBed {
        material: crate::Material::Snow,
        depth: 0.3,
        snow_density: 200.,
        ..Default::default()
    });
    let mut at = w.bed.origin.translated([3., 0., 3.]);
    let top = w.bed.map.height(at);
    at.local[1] = top + 0.25;
    let mut lump = Laid::new(Particle {
        position: at,
        solid_radius: 0.01,
        ..Default::default()
    });
    for _ in 0..60 {
        lump.lie(&w.bed.map, DT);
    }
    let (bottom, _) =
        crate::stone::vertical_span(lump.seen.id, lump.seen.solid_radius, lump.seen.orientation);
    let expected = bottom * (1. - Laid::EMBED_SHARE);
    let over = lump.seen.position.local[1] - top;
    assert!(
        (over - expected).abs() < 1e-3,
        "{over} m above the snow (expected {expected})"
    );
}

#[test]
fn landed_stones_rest_on_their_drawn_bottom_without_hovering() {
    use glam::{EulerRot, Quat};
    let hard = Domain::on_test_bed(crate::TestBed {
        material: crate::Material::Asphalt,
        depth: 0.,
        ..Default::default()
    });
    let loose = Domain::on_test_bed(crate::TestBed {
        material: crate::Material::Gravel,
        depth: 0.2,
        ..Default::default()
    });
    let thin = Domain::on_test_bed(crate::TestBed {
        material: crate::Material::Gravel,
        depth: 0.001,
        ..Default::default()
    });
    let turns = [
        [0., 0., 0., 1.],
        Quat::from_rotation_x(std::f32::consts::FRAC_PI_4)
            .to_array()
            .map(f64::from),
        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)
            .to_array()
            .map(f64::from),
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)
            .to_array()
            .map(f64::from),
        Quat::from_euler(EulerRot::XYZ, 0.9, -0.7, 1.4)
            .to_array()
            .map(f64::from),
        Quat::from_rotation_z(std::f32::consts::PI)
            .to_array()
            .map(f64::from),
    ];
    let sizes = [0.03_f32, 0.005, 0.015, 0.05];
    let ids = [137_u32, 0, 1, 7, 42];
    let mut max_hard_gap = f64::NEG_INFINITY;
    let mut max_loose_gap = f64::NEG_INFINITY;
    for &radius in &sizes {
        for &id in &ids {
            for &orientation in &turns {
                let (bottom, _) = crate::stone::vertical_span(id, radius, orientation);
                let mut at_hard = hard.bed.origin.translated([3., 0., 3.]);
                let bed_hard = hard.bed.map.height(at_hard);
                at_hard.local[1] = bed_hard + f64::from(radius);
                let mut on_hard = Laid::new(Particle {
                    id,
                    position: at_hard,
                    orientation,
                    solid_radius: radius,
                    solid_count: 1.,
                    ..Default::default()
                });
                let mut at_loose = loose.bed.origin.translated([3., 0., 3.]);
                let bed_loose = loose.bed.map.height(at_loose);
                at_loose.local[1] = bed_loose + f64::from(radius);
                let mut on_loose = Laid::new(Particle {
                    id,
                    position: at_loose,
                    orientation,
                    solid_radius: radius,
                    solid_count: 1.,
                    ..Default::default()
                });
                for _ in 0..30 {
                    on_hard.lie(&hard.bed.map, DT);
                    on_loose.lie(&loose.bed.map, DT);
                }
                let gap_hard = crate::stone::lowest_corner_y(
                    on_hard.seen.position.local[1],
                    id,
                    radius,
                    orientation,
                ) - bed_hard;
                let gap_loose = crate::stone::lowest_corner_y(
                    on_loose.seen.position.local[1],
                    id,
                    radius,
                    orientation,
                ) - bed_loose;
                max_hard_gap = max_hard_gap.max(gap_hard);
                max_loose_gap = max_loose_gap.max(gap_loose);
                assert!(
                    gap_hard.abs() < 1e-4,
                    "stone id={id} r={radius} hovered {:.2} mm over flat hard ground (bottom={:.2} mm)",
                    gap_hard * 1e3,
                    bottom * 1e3,
                );
                assert!(
                    (-0.4 * bottom..=-0.1 * bottom).contains(&gap_loose),
                    "stone id={id} r={radius} sat {:.2} mm relative to flat loose gravel (bottom={:.2} mm)",
                    gap_loose * 1e3,
                    bottom * 1e3,
                );
            }
        }
    }
    // Thin loose cover must clamp embedding so the stone never sinks below the loose layer.
    let (thin_bottom, _) = crate::stone::vertical_span(7, 0.03, turns[0]);
    let mut at_thin = thin.bed.origin.translated([3., 0., 3.]);
    let bed_thin = thin.bed.map.height(at_thin);
    at_thin.local[1] = bed_thin + 0.03;
    let mut on_thin = Laid::new(Particle {
        id: 7,
        position: at_thin,
        orientation: turns[0],
        solid_radius: 0.03,
        solid_count: 1.,
        ..Default::default()
    });
    for _ in 0..30 {
        on_thin.lie(&thin.bed.map, DT);
    }
    let gap_thin =
        crate::stone::lowest_corner_y(on_thin.seen.position.local[1], 7, 0.03, turns[0]) - bed_thin;
    assert!(
        (gap_thin + 0.001).abs() < 1e-4 && thin_bottom * 0.25 > 0.001,
        "thin loose cover embed {:.3} mm should clamp to -1.000 mm",
        gap_thin * 1e3,
    );
    // Round-tripping through serde skips cached bed/span fields; reloading must keep loose embed.
    let saved = postcard::to_allocvec(&on_thin).unwrap();
    let mut loaded: Laid = postcard::from_bytes(&saved).unwrap();
    loaded.lie(&thin.bed.map, DT);
    let gap_loaded =
        crate::stone::lowest_corner_y(loaded.seen.position.local[1], 7, 0.03, turns[0]) - bed_thin;
    assert!(
        (gap_loaded - gap_thin).abs() < 1e-6,
        "reloaded stone shifted by {:.3} mm",
        (gap_loaded - gap_thin) * 1e3,
    );
    eprintln!(
        "landed stones: max hard gap {:.3} mm, max loose gap {:.3} mm",
        max_hard_gap * 1e3,
        max_loose_gap * 1e3,
    );
}

/// Independent check of minimum vertical clearance between all 240 drawn `FINE` mesh corners
/// (reconstructed directly from `shapes()`, PCG4D, cut planes, axial scale and `upright`) and
/// `map.height` under each corner's world XZ position.
fn min_drawn_corner_clearance(laid: &Laid, map: &crate::atlas::Atlas) -> f64 {
    use glam::{Quat, Vec3};
    let mesh = crate::stone::shapes();
    let fine = &mesh[crate::stone::ROUGH as usize..];
    let a = laid.seen.id.wrapping_mul(31).wrapping_add(7);
    let b = 0_u32;
    let mut v = [a, b, a ^ 0x5bd1_e995, b.wrapping_add(0x27d4_eb2f)];
    for x in &mut v {
        *x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    }
    let mix = |v: &mut [u32; 4]| {
        let yzxy = [v[1], v[2], v[0], v[1]];
        let wxyz = [v[3], v[0], v[1], v[2]];
        for i in 0..4 {
            v[i] = v[i].wrapping_add(yzxy[i].wrapping_mul(wxyz[i]));
        }
    };
    mix(&mut v);
    for x in &mut v {
        *x ^= *x >> 16;
    }
    mix(&mut v);
    let f = v.map(|x| (x >> 8) as f32 / 16_777_216.);
    let cuts = [
        (Vec3::new(f[0], f[1], f[2]) - Vec3::splat(0.5) + Vec3::splat(0.01)).normalize(),
        (Vec3::new(f[2], f[0], f[1]) - Vec3::splat(0.35)).normalize(),
        (Vec3::splat(0.55) - Vec3::new(f[1], f[2], f[0])).normalize(),
        Vec3::new(0.5 - f[1], f[0] - 0.4, 0.6 - f[2]).normalize(),
    ];
    let scale = Vec3::new(1.05 + 0.4 * f[3], 0.62 + 0.35 * f[0], 0.92 + 0.2 * f[1])
        * laid.seen.solid_radius;
    let q = crate::stone::upright(Quat::from_array(laid.seen.orientation.map(|c| c as f32)));
    let p = laid.seen.position;
    let mut min_gap = f64::INFINITY;
    for &[x, y, z, _] in fine {
        let at = Vec3::new(x, y, z);
        let mut r = 1.12_f32;
        for (i, &cut) in cuts.iter().enumerate() {
            let c = at.dot(cut);
            if c > 0.05 {
                r = r.min((0.58 + 0.11 * i as f32) / c);
            }
        }
        let world = q * (at * r * scale);
        let corner_y = p.local[1] + f64::from(world.y);
        let ground_y = map.height(p.translated([f64::from(world.x), 0., f64::from(world.z)]));
        min_gap = min_gap.min(corner_y - ground_y);
    }
    min_gap
}

/// Independent check of minimum vertical clearance over the entire drawn `FINE` triangle mesh
/// (vertices, edges including grid-line crossings, and triangle interiors including cell-centre
/// grid vertices) against `map.height`, without reusing `Laid`'s support implementation.
fn min_drawn_mesh_clearance(laid: &Laid, map: &crate::atlas::Atlas) -> f64 {
    use glam::{Quat, Vec3};
    let mesh = crate::stone::shapes();
    let fine = &mesh[crate::stone::ROUGH as usize..];
    let a = laid.seen.id.wrapping_mul(31).wrapping_add(7);
    let b = 0_u32;
    let mut v = [a, b, a ^ 0x5bd1_e995, b.wrapping_add(0x27d4_eb2f)];
    for x in &mut v {
        *x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    }
    let mix = |v: &mut [u32; 4]| {
        let yzxy = [v[1], v[2], v[0], v[1]];
        let wxyz = [v[3], v[0], v[1], v[2]];
        for i in 0..4 {
            v[i] = v[i].wrapping_add(yzxy[i].wrapping_mul(wxyz[i]));
        }
    };
    mix(&mut v);
    for x in &mut v {
        *x ^= *x >> 16;
    }
    mix(&mut v);
    let f = v.map(|x| (x >> 8) as f32 / 16_777_216.);
    let cuts = [
        (Vec3::new(f[0], f[1], f[2]) - Vec3::splat(0.5) + Vec3::splat(0.01)).normalize(),
        (Vec3::new(f[2], f[0], f[1]) - Vec3::splat(0.35)).normalize(),
        (Vec3::splat(0.55) - Vec3::new(f[1], f[2], f[0])).normalize(),
        Vec3::new(0.5 - f[1], f[0] - 0.4, 0.6 - f[2]).normalize(),
    ];
    let scale = Vec3::new(1.05 + 0.4 * f[3], 0.62 + 0.35 * f[0], 0.92 + 0.2 * f[1])
        * laid.seen.solid_radius;
    let q = crate::stone::upright(Quat::from_array(laid.seen.orientation.map(|c| c as f32)));
    let corner = |[x, y, z, _]: [f32; 4]| {
        let at = Vec3::new(x, y, z);
        let mut r = 1.12_f32;
        for (i, &cut) in cuts.iter().enumerate() {
            let c = at.dot(cut);
            if c > 0.05 {
                r = r.min((0.58 + 0.11 * i as f32) / c);
            }
        }
        q * (at * r * scale)
    };
    let p = laid.seen.position;
    let base = crate::atlas::lower(p);
    let mut min_gap = f64::INFINITY;
    let mut sample_pt = |dx: f64, dy: f64, dz: f64| {
        let ground_y = map.height(p.translated([dx, 0., dz]));
        min_gap = min_gap.min(p.local[1] + dy - ground_y);
    };
    for tri in fine.as_chunks::<3>().0 {
        let pts = [corner(tri[0]), corner(tri[1]), corner(tri[2])];
        // Dense barycentric sampling over vertices, edges, and triangle interior.
        const N: usize = 8;
        for i in 0..=N {
            for j in 0..=(N - i) {
                let k = N - i - j;
                let (wi, wj, wk) = (
                    i as f64 / N as f64,
                    j as f64 / N as f64,
                    k as f64 / N as f64,
                );
                let dx =
                    wi * f64::from(pts[0].x) + wj * f64::from(pts[1].x) + wk * f64::from(pts[2].x);
                let dy =
                    wi * f64::from(pts[0].y) + wj * f64::from(pts[1].y) + wk * f64::from(pts[2].y);
                let dz =
                    wi * f64::from(pts[0].z) + wj * f64::from(pts[1].z) + wk * f64::from(pts[2].z);
                sample_pt(dx, dy, dz);
            }
        }
        // Exact edge intersections with cell-centre grid lines and dense interior edge samples.
        for [e0, e1] in [[pts[0], pts[1]], [pts[1], pts[2]], [pts[2], pts[0]]] {
            const EDGE_N: usize = 64;
            for step in 1..EDGE_N {
                let t = step as f64 / EDGE_N as f64;
                sample_pt(
                    f64::from(e0.x) + t * f64::from(e1.x - e0.x),
                    f64::from(e0.y) + t * f64::from(e1.y - e0.y),
                    f64::from(e0.z) + t * f64::from(e1.z - e0.z),
                );
            }
            let (ua, va) = (
                (base.local[0] + f64::from(e0.x)) / crate::CELL,
                (base.local[2] + f64::from(e0.z)) / crate::CELL,
            );
            let (ub, vb) = (
                (base.local[0] + f64::from(e1.x)) / crate::CELL,
                (base.local[2] + f64::from(e1.z)) / crate::CELL,
            );
            let x_lo = ua.min(ub).ceil() as i128;
            let x_hi = ua.max(ub).floor() as i128;
            for kx in x_lo..=x_hi {
                let line = kx as f64;
                if (ub - ua).abs() > 1e-12 {
                    let t = (line - ua) / (ub - ua);
                    if (0. ..=1.).contains(&t) {
                        let dx = f64::from(e0.x) + t * f64::from(e1.x - e0.x);
                        let dy = f64::from(e0.y) + t * f64::from(e1.y - e0.y);
                        let dz = f64::from(e0.z) + t * f64::from(e1.z - e0.z);
                        sample_pt(dx, dy, dz);
                    }
                }
            }
            let z_lo = va.min(vb).ceil() as i128;
            let z_hi = va.max(vb).floor() as i128;
            for kz in z_lo..=z_hi {
                let line = kz as f64;
                if (vb - va).abs() > 1e-12 {
                    let t = (line - va) / (vb - va);
                    if (0. ..=1.).contains(&t) {
                        let dx = f64::from(e0.x) + t * f64::from(e1.x - e0.x);
                        let dy = f64::from(e0.y) + t * f64::from(e1.y - e0.y);
                        let dz = f64::from(e0.z) + t * f64::from(e1.z - e0.z);
                        sample_pt(dx, dy, dz);
                    }
                }
            }
        }
        // Exact cell-centre grid vertices inside the triangle's XZ projection.
        let (ax, az) = (f64::from(pts[0].x), f64::from(pts[0].z));
        let (bx, bz) = (f64::from(pts[1].x), f64::from(pts[1].z));
        let (cx, cz) = (f64::from(pts[2].x), f64::from(pts[2].z));
        let det = (bx - ax) * (cz - az) - (cx - ax) * (bz - az);
        if det.abs() > 1e-12 {
            let u_min = ((base.local[0] + ax.min(bx).min(cx)) / crate::CELL).ceil() as i128;
            let u_max = ((base.local[0] + ax.max(bx).max(cx)) / crate::CELL).floor() as i128;
            let v_min = ((base.local[2] + az.min(bz).min(cz)) / crate::CELL).ceil() as i128;
            let v_max = ((base.local[2] + az.max(bz).max(cz)) / crate::CELL).floor() as i128;
            for gx in u_min..=u_max {
                for gz in v_min..=v_max {
                    let px = gx as f64 * crate::CELL - base.local[0];
                    let pz = gz as f64 * crate::CELL - base.local[2];
                    let w1 = ((px - ax) * (cz - az) - (cx - ax) * (pz - az)) / det;
                    let w2 = ((bx - ax) * (pz - az) - (px - ax) * (bz - az)) / det;
                    let w0 = 1. - w1 - w2;
                    if w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9 {
                        let dy = w0 * f64::from(pts[0].y)
                            + w1 * f64::from(pts[1].y)
                            + w2 * f64::from(pts[2].y);
                        sample_pt(px, dy, pz);
                    }
                }
            }
        }
    }
    min_gap
}

#[test]
fn landed_stones_rest_on_sloped_and_seamed_beds() {
    use glam::{EulerRot, Quat};
    struct Surface<F: Fn(f64, f64) -> f64 + Send + Sync> {
        height: F,
        asphalt: f64,
        gravel: f64,
    }
    impl<F: Fn(f64, f64) -> f64 + Send + Sync> crate::Geology for Surface<F> {
        fn column(&self, cell: [i128; 2]) -> crate::Column {
            let x = (cell[0] as f64 + 0.5) * crate::CELL;
            let z = (cell[1] as f64 + 0.5) * crate::CELL;
            crate::Column {
                height: (self.height)(x, z),
                soil: [self.gravel, 0., 0., 0.],
                asphalt: self.asphalt,
                ..Default::default()
            }
        }
    }
    let settle_at =
        |map: &crate::atlas::Atlas, at: Location, id: u32, radius: f32, orientation: [f64; 4]| {
            let mut p = at;
            p.local[1] = map.height(p) + f64::from(radius);
            let mut stone = Laid::new(Particle {
                id,
                position: p,
                orientation,
                solid_radius: radius,
                solid_count: 1.,
                ..Default::default()
            });
            for _ in 0..30 {
                stone.lie(map, DT);
            }
            stone
        };

    // The same 30 mm stone used to float on one slope and sink into the opposite slope.
    let rot_285 = Quat::from_rotation_x(285_f32.to_radians())
        .to_array()
        .map(f64::from);
    for gx in [0.25_f64, -0.25] {
        let mut w = Domain::new_empty(Surface {
            height: move |x, _| gx * x,
            asphalt: 1.,
            gravel: 0.,
        });
        let here = Location::new(1.0, 0., 1.0);
        w.step_empty(DT, here);
        let stone = settle_at(&w.bed.map, here, 7, 0.03, rot_285);
        let gap = min_drawn_corner_clearance(&stone, &w.bed.map);
        assert!(
            gap.abs() < 1e-4,
            "stone id=7 r=0.03 rx=285deg on gx={gx:+.2} paved grade had clearance {:+.3} mm",
            gap * 1e3,
        );
    }

    // Multiple grades (X, Z, diagonal), sizes, IDs and orientations on paved ground.
    let turns = [
        rot_285,
        [0., 0., 0., 1.],
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_3)
            .to_array()
            .map(f64::from),
        Quat::from_euler(EulerRot::XYZ, 0.9, -0.7, 1.4)
            .to_array()
            .map(f64::from),
    ];
    for [gx, gz] in [
        [0.25, 0.],
        [-0.25, 0.],
        [0., 0.25],
        [0., -0.25],
        [0.2, -0.2],
    ] {
        let mut w = Domain::new_empty(Surface {
            height: move |x, z| gx * x + gz * z,
            asphalt: 1.,
            gravel: 0.,
        });
        let here = Location::new(1.0, 0., 1.0);
        w.step_empty(DT, here);
        for &radius in &[0.015_f32, 0.03, 0.05] {
            for &id in &[7_u32, 137, 42] {
                for &orientation in &turns {
                    let stone = settle_at(&w.bed.map, here, id, radius, orientation);
                    let gap = min_drawn_corner_clearance(&stone, &w.bed.map);
                    assert!(
                        gap.abs() < 1e-4,
                        "paved slope ({gx:+.2},{gz:+.2}) id={id} r={radius} clearance {:+.3} mm",
                        gap * 1e3,
                    );
                }
            }
        }
    }

    // Sloped loose gravel keeps proportional embedding relative to the sloped surface.
    let mut gravel_slope = Domain::new_empty(Surface {
        height: |x, _| 0.25 * x,
        asphalt: 0.,
        gravel: 0.2,
    });
    let here = Location::new(1.0, 0., 1.0);
    gravel_slope.step_empty(DT, here);
    let (bottom7, _) = crate::stone::vertical_span(7, 0.03, rot_285);
    let loose_stone = settle_at(&gravel_slope.bed.map, here, 7, 0.03, rot_285);
    let loose_gap = min_drawn_corner_clearance(&loose_stone, &gravel_slope.bed.map);
    assert!(
        (-0.4 * bottom7..=-0.1 * bottom7).contains(&loose_gap),
        "sloped loose gravel clearance {:+.3} mm (bottom={:.3} mm)",
        loose_gap * 1e3,
        bottom7 * 1e3,
    );

    // Physical contact across a tile seam, a ridge kink, and a valley kink.
    let tile_seam_x = 16. * crate::CELL;
    for (label, sign) in [("tile_slope", 0_i8), ("ridge_seam", -1), ("valley_seam", 1)] {
        let mut w = Domain::new_empty(Surface {
            height: move |x, _| match sign {
                0 => 0.25 * (x - tile_seam_x),
                -1 => -0.25 * (x - tile_seam_x).abs(),
                _ => 0.25 * (x - tile_seam_x).abs(),
            },
            asphalt: 1.,
            gravel: 0.,
        });
        let seam = Location::new(tile_seam_x, 0., 5.5 * crate::CELL);
        w.step_empty(DT, seam);
        for &orientation in &turns {
            let stone = settle_at(&w.bed.map, seam, 7, 0.03, orientation);
            let gap = min_drawn_mesh_clearance(&stone, &w.bed.map);
            assert!(
                gap.abs() < 1e-4,
                "{label} stone id=7 r=0.03 mesh clearance {:+.3} mm",
                gap * 1e3,
            );
        }
    }
}

#[test]
fn landed_stones_clear_ridges_peaks_and_twisted_beds() {
    use glam::Quat;
    struct Surface<F: Fn(f64, f64) -> f64 + Send + Sync> {
        height: F,
        asphalt: f64,
        gravel: f64,
    }
    impl<F: Fn(f64, f64) -> f64 + Send + Sync> crate::Geology for Surface<F> {
        fn column(&self, cell: [i128; 2]) -> crate::Column {
            let x = (cell[0] as f64 + 0.5) * crate::CELL;
            let z = (cell[1] as f64 + 0.5) * crate::CELL;
            crate::Column {
                height: (self.height)(x, z),
                soil: [self.gravel, 0., 0., 0.],
                asphalt: self.asphalt,
                ..Default::default()
            }
        }
    }
    let settle_at =
        |map: &crate::atlas::Atlas, at: Location, id: u32, radius: f32, orientation: [f64; 4]| {
            let mut p = at;
            p.local[1] = map.height(p) + f64::from(radius);
            let mut stone = Laid::new(Particle {
                id,
                position: p,
                orientation,
                solid_radius: radius,
                solid_count: 1.,
                ..Default::default()
            });
            for _ in 0..30 {
                stone.lie(map, DT);
            }
            stone
        };

    // Finding C8 exact repro: ID 7, r=30 mm, 30 deg about X, centred 3 mm east of a
    // cell-centred paved ridge with 25% grades.
    let rot_30 = Quat::from_rotation_x(30_f32.to_radians())
        .to_array()
        .map(f64::from);
    let ridge_x = 15.5 * crate::CELL; // cell 15 centre, right on the tile 0 / tile 1 seam
    let mut ridge = Domain::new_empty(Surface {
        height: move |x, _| -0.25 * (x - ridge_x).abs(),
        asphalt: 1.,
        gravel: 0.,
    });
    let at_c8 = Location::new(ridge_x + 0.003, 0., 5.5 * crate::CELL);
    ridge.step_empty(DT, at_c8);
    let stone_c8 = settle_at(&ridge.bed.map, at_c8, 7, 0.03, rot_30);
    let corner_gap = min_drawn_corner_clearance(&stone_c8, &ridge.bed.map);
    let mesh_gap = min_drawn_mesh_clearance(&stone_c8, &ridge.bed.map);
    eprintln!(
        "ridge C8 id=7 r=30mm rx=30deg +3mm: corner={:+.5} mm mesh={:+.5} mm",
        corner_gap * 1e3,
        mesh_gap * 1e3,
    );
    assert!(
        mesh_gap.abs() < 1e-4,
        "C8 ridge id=7 r=0.03 rx=30deg +3mm cut {:+.3} mm (corner {:+.3} mm)",
        mesh_gap * 1e3,
        corner_gap * 1e3,
    );

    // Multiple offsets and orientations across X-ridge (tile seam) and Z-ridge.
    let turns = [
        rot_30,
        [0., 0., 0., 1.],
        Quat::from_rotation_x(285_f32.to_radians())
            .to_array()
            .map(f64::from),
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_4)
            .to_array()
            .map(f64::from),
    ];
    for offset in [-0.012, -0.003, 0., 0.003, 0.012] {
        let p = Location::new(ridge_x + offset, 0., 5.5 * crate::CELL);
        for &orientation in &turns {
            let stone = settle_at(&ridge.bed.map, p, 7, 0.03, orientation);
            let gap = min_drawn_mesh_clearance(&stone, &ridge.bed.map);
            assert!(
                gap.abs() < 1e-4,
                "X-ridge offset={offset:+.3} mesh clearance {:+.3} mm",
                gap * 1e3,
            );
        }
    }
    let ridge_z = 16.5 * crate::CELL;
    let mut z_ridge = Domain::new_empty(Surface {
        height: move |_, z| -0.25 * (z - ridge_z).abs(),
        asphalt: 1.,
        gravel: 0.,
    });
    let at_z = Location::new(5.5 * crate::CELL, 0., ridge_z - 0.004);
    z_ridge.step_empty(DT, at_z);
    for &orientation in &turns {
        let stone = settle_at(&z_ridge.bed.map, at_z, 7, 0.03, orientation);
        let gap = min_drawn_mesh_clearance(&stone, &z_ridge.bed.map);
        assert!(
            gap.abs() < 1e-4,
            "Z-ridge mesh clearance {:+.3} mm",
            gap * 1e3,
        );
    }

    // 4-way cell-centre pyramid peak poking into the interior of a bottom drawn triangle.
    let (peak_x, peak_z) = (15.5 * crate::CELL, 15.5 * crate::CELL);
    let mut peak = Domain::new_empty(Surface {
        height: move |x, z| -0.3 * ((x - peak_x).abs() + (z - peak_z).abs()),
        asphalt: 1.,
        gravel: 0.,
    });
    let at_peak = Location::new(peak_x + 0.002, 0., peak_z - 0.002);
    peak.step_empty(DT, at_peak);
    for &id in &[7_u32, 42, 137] {
        for &orientation in &turns {
            let stone = settle_at(&peak.bed.map, at_peak, id, 0.03, orientation);
            let gap = min_drawn_mesh_clearance(&stone, &peak.bed.map);
            assert!(
                gap.abs() < 1e-4,
                "pyramid peak id={id} mesh clearance {:+.3} mm",
                gap * 1e3,
            );
        }
    }

    // Twisted bilinear saddle inside a single quad (no internal grid lines crossed):
    // H(u, v) rises along the u+v=1 diagonal, arching upward under a diagonal mesh edge.
    struct Saddle;
    impl crate::Geology for Saddle {
        fn column(&self, cell: [i128; 2]) -> crate::Column {
            let h = if (cell[0] + cell[1]) & 1 == 0 {
                0.
            } else {
                0.08
            };
            crate::Column {
                height: h,
                asphalt: 1.,
                ..Default::default()
            }
        }
    }
    let mut saddle = Domain::new_empty(Saddle);
    let at_saddle = Location::new(5. * crate::CELL, 0., 5. * crate::CELL);
    saddle.step_empty(DT, at_saddle);
    for &orientation in &turns {
        let stone = settle_at(&saddle.bed.map, at_saddle, 7, 0.03, orientation);
        let gap = min_drawn_mesh_clearance(&stone, &saddle.bed.map);
        assert!(
            gap.abs() < 1e-4,
            "twisted saddle quad mesh clearance {:+.3} mm",
            gap * 1e3,
        );
    }

    // Loose gravel on a ridge preserves deliberate soft-soil embedding relative to the crest.
    let mut gravel_ridge = Domain::new_empty(Surface {
        height: move |x, _| -0.25 * (x - ridge_x).abs(),
        asphalt: 0.,
        gravel: 0.2,
    });
    gravel_ridge.step_empty(DT, at_c8);
    let (bottom7, _) = crate::stone::vertical_span(7, 0.03, rot_30);
    let gravel_stone = settle_at(&gravel_ridge.bed.map, at_c8, 7, 0.03, rot_30);
    let gravel_gap = min_drawn_mesh_clearance(&gravel_stone, &gravel_ridge.bed.map);
    assert!(
        (-0.4 * bottom7..=-0.1 * bottom7).contains(&gravel_gap),
        "gravel ridge clearance {:+.3} mm (bottom={:.3} mm)",
        gravel_gap * 1e3,
        bottom7 * 1e3,
    );

    // Wide stone (> 3 cells across) on a paved saddle 4*(x-cx)*(z-cz) clamped to +/-0.45 m:
    // exercises the spilled stencil path (id=7, r=0.120 m, rx=120 deg, centred on a cell centre).
    let (cx, cz) = (5.5 * crate::CELL, 5.5 * crate::CELL);
    let mut wide_saddle = Domain::new_empty(Surface {
        height: move |x, z| 4. * (x - cx).clamp(-0.45, 0.45) * (z - cz).clamp(-0.45, 0.45),
        asphalt: 1.,
        gravel: 0.,
    });
    let at_wide = Location::new(cx, 0., cz);
    wide_saddle.step_empty(DT, at_wide);
    let rot_120 = Quat::from_rotation_x(120_f32.to_radians())
        .to_array()
        .map(f64::from);
    let wide_stone = settle_at(&wide_saddle.bed.map, at_wide, 7, 0.12, rot_120);
    let wide_gap = min_drawn_mesh_clearance(&wide_stone, &wide_saddle.bed.map);
    eprintln!(
        "wide saddle id=7 r=120mm rx=120deg: center_y={:+.8} m mesh_clearance={:+.5} mm",
        wide_stone.seen.position.local[1],
        wide_gap * 1e3,
    );
    assert!(
        wide_gap.abs() < 1e-4,
        "wide saddle id=7 r=0.12 rx=120deg cut {:+.3} mm (center_y={:.8} m)",
        wide_gap * 1e3,
        wide_stone.seen.position.local[1],
    );

    // Direct-read path (> 256 stencil cells, r=1.5 m) on the same saddle keeps exact clearance.
    let mut direct_stone = Laid::new(Particle {
        id: 7,
        position: Location::new(cx, wide_saddle.bed.map.height(at_wide) + 1.5, cz),
        orientation: rot_120,
        solid_radius: 1.5,
        solid_count: 1.,
        ..Default::default()
    });
    for _ in 0..90 {
        direct_stone.lie(&wide_saddle.bed.map, DT);
    }
    let direct_gap = min_drawn_mesh_clearance(&direct_stone, &wide_saddle.bed.map);
    assert!(
        direct_gap.abs() < 2e-4,
        "direct-path giant stone on saddle had clearance {:+.3} mm",
        direct_gap * 1e3,
    );
}

#[test]
fn cached_stone_reprobes_when_grade_changes_at_fixed_centre_height() {
    use glam::Quat;
    struct FlatLoose;
    impl crate::Geology for FlatLoose {
        fn column(&self, _cell: [i128; 2]) -> crate::Column {
            crate::Column {
                height: 0.5,
                asphalt: 1.,
                ..Default::default()
            }
        }
    }
    let rot_285 = Quat::from_rotation_x(285_f32.to_radians())
        .to_array()
        .map(f64::from);

    // Subcase A: Stone cached at the midpoint of one live quad; tilting west/east corners
    // symmetrically keeps map.height(p) unchanged while grade changes from 0% to +25%.
    let mut w = Domain::new_empty(FlatLoose);
    let mid = Location::new(5. * crate::CELL, 0., 5. * crate::CELL);
    w.step_empty(DT, mid);
    let bed_before = w.bed.map.height(mid);
    let mut p = mid;
    p.local[1] = bed_before + 0.03;
    let mut stone = Laid::new(Particle {
        id: 7,
        position: p,
        orientation: rot_285,
        solid_radius: 0.03,
        solid_count: 1.,
        ..Default::default()
    });
    for _ in 0..10 {
        stone.lie(&w.bed.map, DT);
    }
    assert!(stone.bed_state.is_some());
    assert!(min_drawn_corner_clearance(&stone, &w.bed.map).abs() < 1e-4);
    let y_flat = stone.seen.position.local[1];
    w.bed.debris.laid.push(stone);

    let (t, _) = w.bed.map.index(mid.cell).expect("live tile");
    w.bed.map.serial += 1;
    let serial = w.bed.map.serial;
    for z in 0..16_usize {
        for x in 0..16_usize {
            let cell = &mut w.bed.map.patches[t].data[z * 16 + x];
            let delta = (x as f64 - 4.5) * 0.25 * crate::CELL;
            cell.layer.bed += delta;
            cell.sync();
        }
    }
    w.bed.map.patches[t].touch(serial);
    assert!(
        (w.bed.map.height(mid) - bed_before).abs() < 1e-12,
        "centre height must stay unchanged for tilt test"
    );
    for _ in 0..16 {
        w.step_empty(DT, mid);
    }
    let tilted = &w.bed.debris.laid[0];
    let gap_a = min_drawn_corner_clearance(tilted, &w.bed.map);
    assert!(
        (tilted.seen.position.local[1] - y_flat).abs() > 0.002,
        "cached stone did not adjust to grade change at fixed centre height"
    );
    assert!(
        gap_a.abs() < 1e-4,
        "cached stone after interior grade tilt had clearance {:+.3} mm",
        gap_a * 1e3,
    );

    // Subcase B: Stone cached 5 mm west of cell 15's centre so its centre quad [14..=15] lies
    // wholly in tile 0, while its east drawn corners overhang into quad [15..=16] (tile 1).
    // Editing ONLY tile 1 keeps tile 0 and map.height(p) untouched; invalidation must cover tile 1.
    let mut w2 = Domain::new_empty(FlatLoose);
    let edge = Location::new(15.5 * crate::CELL - 0.005, 0., 5.5 * crate::CELL);
    w2.step_empty(DT, edge);
    let bed_edge = w2.bed.map.height(edge);
    let mut p2 = edge;
    p2.local[1] = bed_edge + 0.03;
    let mut edge_stone = Laid::new(Particle {
        id: 7,
        position: p2,
        orientation: [0., 0., 0., 1.],
        solid_radius: 0.03,
        solid_count: 1.,
        ..Default::default()
    });
    for _ in 0..10 {
        edge_stone.lie(&w2.bed.map, DT);
    }
    assert!(edge_stone.bed_state.is_some());
    assert!(min_drawn_corner_clearance(&edge_stone, &w2.bed.map).abs() < 1e-4);
    let y_edge_flat = edge_stone.seen.position.local[1];
    w2.bed.debris.laid.push(edge_stone);

    let (t1, _) = w2.bed.map.index([16, 5]).expect("live neighbour tile 1");
    w2.bed.map.serial += 1;
    let serial2 = w2.bed.map.serial;
    for cell in &mut *w2.bed.map.patches[t1].data {
        cell.layer.bed += 0.1;
        cell.sync();
    }
    w2.bed.map.patches[t1].touch(serial2);
    assert!(
        (w2.bed.map.height(edge) - bed_edge).abs() < 1e-12,
        "tile-0 centre height must stay unchanged when only tile 1 is edited"
    );
    for _ in 0..16 {
        w2.step_empty(DT, edge);
    }
    let after_seam = &w2.bed.debris.laid[0];
    let gap_b = min_drawn_corner_clearance(after_seam, &w2.bed.map);
    assert!(
        after_seam.seen.position.local[1] > y_edge_flat + 0.001,
        "cross-seam stone ignored neighbour tile 1 edit: y {} vs {}",
        after_seam.seen.position.local[1],
        y_edge_flat,
    );
    assert!(
        gap_b.abs() < 1e-4,
        "cross-seam cached stone after neighbour tile edit had clearance {:+.3} mm",
        gap_b * 1e3,
    );
}

#[test]
fn powder_streaks_end_where_the_powder_is() {
    // Their length used to grow with the turning of every later step, and
    // reached kilometres.
    let bed = crate::TestBed {
        material: crate::Material::Snow,
        depth: 0.3,
        snow_density: 100.,
        ..Default::default()
    };
    let (mut longest, mut seen) = (0_f64, 0);
    drive(bed, 20., 20., |_, w| {
        for p in w.particles().iter().filter(|p| p.solid_count > 1.) {
            longest = longest.max(norm(p.arc.map(f64::from)));
            seen += 1;
        }
    });
    assert!(seen > 100 && longest < 8., "{longest} m among {seen}");
}

#[test]
fn water_does_not_ride_along_for_ever() {
    // Drops that landed on the truck used to stay there for minutes.
    let bed = crate::TestBed {
        material: crate::Material::Asphalt,
        water: 0.06,
        ..Default::default()
    };
    let mut oldest = 0_f32;
    drive(bed, 6., 40., |_, w| {
        let drops = w.particles().iter().filter(|p| p.water && !p.haze);
        oldest = drops.map(|p| p.age_s).fold(oldest, f32::max);
    });
    assert!(oldest < 6., "{oldest} s in the air");
}

#[test]
fn dust_far_behind_lets_the_land_rest_until_it_is_gone() {
    // Every puff used to load the finest land below it every 0.75 s.
    let (mut w, _) = field();
    let near = w.pose().position.translated([3., 0., 0.]);
    let far = near.translated([600., 0., 0.]);
    let start = w.inventory().minerals_m3;
    let mut soil = [0.; 4];
    for (at, id) in [(near, 1), (far, 2)] {
        let floor = w.bed.map.full(at.cell).env.water.bed;
        let at = Location {
            local: [at.local[0], floor, at.local[2]],
            ..at
        };
        let v = [0., 0., 4e-6, 0.];
        soil[2] += v[2];
        w.bed.debris.haze.place(puff(at, 0.2, 5e-5, v, id));
    }
    let fine = |w: &Domain| {
        let map = &w.bed.map;
        map.index(far.cell)
            .is_some_and(|(t, _)| map.patches[t].active && map.patches[t].level == 0)
    };
    let dust = |w: &Domain| w.bed.debris.haze.minerals()[2];
    for _ in 0..120 {
        tick(&mut w);
        assert!(!fine(&w));
    }
    let left = dust(&w);
    assert!(
        left < soil[2] && left > 0.5 * soil[2],
        "{left} m3 in the air"
    );
    for _ in 0..60 * 400 {
        tick(&mut w);
    }
    assert_eq!(dust(&w), 0.);
    let end = w.inventory().minerals_m3;
    for k in 0..4 {
        assert!((end[k] - start[k] - soil[k]).abs() < 1e-12);
    }
}

#[test]
fn pace_leads_back_to_where_a_piece_was_a_tick_ago() {
    // Frames between two ticks draw pieces along it. The speed at the end of
    // the tick is wrong wherever a piece was slowed down or came to lie.
    use crate::Material::*;
    for (material, water, moisture) in [
        (Mud, 0., 0.9),
        (Gravel, 0., 0.1),
        (Dirt, 0., 0.05),
        (Snow, 0., 0.),
        (Asphalt, 0.06, 0.),
    ] {
        let bed = crate::TestBed {
            material,
            depth: 0.5,
            moisture,
            water,
            ..Default::default()
        };
        let mut old = std::collections::HashMap::new();
        let mut seen = 0;
        let mut worst = [0_f64; 2];
        drive(bed, 15., 8., |_, w| {
            let new: std::collections::HashMap<_, _> = w
                .particles()
                .iter()
                .map(|p| ((p.water, p.haze, p.id), *p))
                .collect();
            for (key, p) in &new {
                let Some(q) = old.get(key) else { continue };
                let q: &Particle = q;
                let back = p.position.translated(p.pace.map(|v| -f64::from(v) * DT));
                let gap = norm(back.relative_to(q.position));
                let gap = if p.haze {
                    gap / f64::from(p.scatter)
                } else {
                    gap
                };
                worst[usize::from(p.haze)] = worst[usize::from(p.haze)].max(gap);
                seen += 1;
            }
            old = new;
        });
        assert!(seen > 10_000);
        // Puffs that grow into one move to their common centre, by less than
        // anyone can see in a cloud of this size.
        assert!(worst[0] < 1e-6 && worst[1] < 0.8, "{material:?} {worst:?}");
    }
}

#[test]
fn coarse_dust_drops_out_of_the_wind_and_fine_dust_rides_on() {
    // What is left 30 m down a wind of 3 m/s if turbulence keeps a layer of
    // 4 m mixed: exp(-fall speed * time / height).
    for (diameter, expected) in [(1e-5, 0.98), (5e-5, 0.63), (1e-4, 0.24)] {
        let (mut w, at) = field();
        w.set_wind(crate::Wind {
            speed: 3.8,
            ..Default::default()
        });
        let start = [0., 0., 1e-3, 0.];
        w.bed.debris.haze.place(puff(at, 1.5, diameter, start, 1));
        let mut way = 0.;
        while way < 30. {
            tick(&mut w);
            way = w
                .particles()
                .iter()
                .map(|p| norm(p.position.relative_to(at)))
                .fold(0., f64::max);
        }
        let left: f64 = w
            .particles()
            .iter()
            .map(|p| f64::from(p.radius).powi(3) * 4. / 3. * PI * 2650.)
            .sum();
        let share = left / (start[2] * oxel_soil::BULK_DENSITY[2]);
        assert!(
            (share - expected).abs() < 0.12,
            "{share} of {diameter} m dust"
        );
    }
}

#[test]
fn dust_glides_over_a_hill_and_does_not_jump() {
    // The land under a puff used to be looked up every 0.75 s, and a wind of
    // 10 m/s carried it metres into a slope until then.
    let hill = |[x, _]: [f64; 2]| crate::Column {
        height: 3. * (0.15 * x).sin(),
        soil: [0., 0., 0.3, 0.],
        ..Default::default()
    };
    let mut w = Domain::new_with_pickup(hill);
    w.set_wind(crate::Wind {
        speed: 10.,
        towards: 0.5 * PI,
        ..Default::default()
    });
    let mut at = Location::new(12., 0., 20.);
    at.local[1] = w.bed.map.height(at);
    w.bed
        .debris
        .haze
        .place(puff(at, 0.6, 6e-6, [0., 0., 1e-3, 0.], 1));
    let mut last = None;
    for _ in 0..600 {
        tick(&mut w);
        let p = *w.particles().iter().find(|p| p.haze).unwrap();
        let above = p.position.local[1] - w.bed.map.height(p.position);
        assert!(
            above > 0.2 * f64::from(p.scatter),
            "{above} m above the hill"
        );
        let rise = p.position.local[1] - last.unwrap_or(p.position.local[1]);
        assert!(rise.abs() < 0.12, "{rise} m in a tick");
        last = Some(p.position.local[1]);
    }
}

#[test]
fn a_dust_trail_grows_as_large_as_measured_and_drifts_with_the_wind() {
    // Mean and deviation across from where it was thrown, mean and deviation
    // upward, and area per metre of what is 2 to 4 s old.
    let trail = |wind: f64| {
        let mut out = [0.; 5];
        let mut w = Domain::new_with_pickup(|_: [f64; 2]| dry_dirt(0.));
        w.set_wind(crate::Wind {
            speed: wind,
            towards: 0.5 * PI,
            ..Default::default()
        });
        let mut way = Vec::new();
        for _ in 0..(14. / DT) as usize {
            let throttle = (0.6 * (16.7 - w.truck.speed()) + 0.15).clamp(-1., 1.);
            w.step(
                DT,
                Controls {
                    throttle,
                    ..Default::default()
                },
            );
            way.push(w.pose().position);
        }
        let truck = w.pose().position;
        let mut sum = [0.; 5];
        for p in w
            .particles()
            .iter()
            .filter(|p| p.haze && (2. ..4.).contains(&p.age_s))
        {
            // Nobody steers, so the wind turns the truck after its dust.
            let thrown = way[way.len() - 1 - (f64::from(p.age_s) / DT) as usize];
            let [x, _, _] = p.position.relative_to(thrown);
            let [_, y, _] = p.position.relative_to(truck);
            let y = y - (w.bed.map.height(p.position) - truck.local[1]);
            let area = PI * f64::from(p.radius).powi(3) * 2. / f64::from(p.drop_diameter);
            let s2 = f64::from(p.scatter).powi(2);
            for (s, v) in sum.iter_mut().zip([1., x, x * x + s2, y, y * y + s2]) {
                *s += area * v;
            }
        }
        let [n, x, xx, y, yy] = sum;
        out[0] = x / n;
        out[1] = (xx / n - (x / n).powi(2)).sqrt();
        out[2] = y / n;
        out[3] = (yy / n - (y / n).powi(2)).sqrt();
        out[4] = n / (2. * 16.7);
        out
    };
    let [middle, wide, high, tall, area] = trail(0.);
    // 3.4 m high and 8 m wide for a car (EPA 2012).
    assert!((high + 1.65 * tall - 3.4).abs() < 1., "{high} and {tall} m");
    assert!((4.3 * wide - 8.).abs() < 2.4, "{wide} m");
    // Behind cars on a dry desert road, Moosmüller et al. (2005) measured
    // 5.6e-6 m² per metre, km/h and kg. Half of it is light that only bends.
    let measured = 0.5 * 5.6e-6 * (16.7 * 3.6) * 1650.;
    assert!(
        (0.6..1.5).contains(&(area / measured)),
        "{area} m²/m, measured {measured}"
    );
    // Two seconds of it hold some hundred puffs, whose middle wanders by a metre.
    assert!(middle.abs() < 1.5, "{middle} m");
    // Its middle, 1.4 m up, takes up three quarters of the wind in 3 s.
    let blown = trail(5.)[0] - middle;
    assert!((7. ..12.).contains(&blown), "{blown} m");
}

#[test]
fn dry_snow_hangs_behind_a_truck_and_all_of_it_comes_down() {
    let bed = crate::TestBed {
        material: crate::Material::Snow,
        depth: 0.3,
        snow_density: 150.,
        ..Default::default()
    };
    let mut w = Domain::on_test_bed(crate::TestBed {
        step_z: f64::INFINITY,
        ..bed
    });
    w.set_wind(crate::Wind {
        speed: 5.,
        ..Default::default()
    });
    let start = w.inventory().water_equivalent_m3();
    let mut most = 0_f64;
    for t in 0..60 * 12 {
        let throttle = if t < 60 * 8 { 1. } else { 0. };
        w.step(
            DT,
            Controls {
                throttle,
                brake: throttle == 0.,
                ..Default::default()
            },
        );
        most = most.max(w.bed.debris.haze.snow_kg());
    }
    let lost = w.inventory().water_equivalent_m3() - start;
    assert!(
        most > 0.2 && lost.abs() < 1e-9,
        "{most} kg in the air, {lost} m³ lost"
    );
    for _ in 0..60 * 400 {
        tick(&mut w);
    }
    assert_eq!(w.bed.debris.airborne_snow(), 0.);
    let lost = w.inventory().water_equivalent_m3() - start;
    assert!(lost.abs() < 1e-9, "{lost} m³ lost on the ground");
}

#[test]
fn wet_snow_makes_no_cloud() {
    let cloud = |celsius: f64| {
        let (mut w, at) = field();
        let r = oxel_vehicle::Cargo {
            snow_kg: 1.,
            snow_density: 300.,
            snow_temperature: celsius,
            point: [0., 0.4, 0.],
            velocity: [0., 5., 12.],
            ..Default::default()
        };
        w.bed.debris.shed_snow(at, r);
        assert!((w.bed.debris.airborne_snow() - 1e-3).abs() < 1e-15);
        w.bed.debris.haze.snow_kg()
    };
    assert!((0.02..0.4).contains(&cloud(-10.)), "{} kg", cloud(-10.));
    assert_eq!(cloud(0.), 0.);
}

#[test]
#[ignore = "timing; run alone with --ignored --nocapture"]
fn what_thrown_matter_costs() {
    use crate::Material::*;
    // Launches, flight and haze of one tick, over beds that throw much.
    for (name, material, moisture, density, water) in [
        ("shallow water", Asphalt, 0., 0., 0.02),
        ("dry dirt", Dirt, 0.05, 0., 0.),
        ("gravel", Gravel, 0.05, 0., 0.),
        ("dry sand", Sand, 0.03, 0., 0.),
        ("fresh snow", Snow, 0., 120., 0.),
    ] {
        if std::env::var("BED").is_ok_and(|bed| !name.contains(&bed)) {
            continue;
        }
        for speed in [16., 25., f64::INFINITY] {
            let bed = crate::TestBed {
                material,
                depth: 0.3,
                moisture,
                snow_density: density,
                water,
                ..Default::default()
            };
            let mut ms = vec![];
            let mut most = 0;
            drive(bed, speed, 14., |t, w| {
                if t > 240 {
                    let flight = w
                        .tick
                        .graph
                        .systems()
                        .into_iter()
                        .find(|s| s.name == "thrown");
                    ms.push(1e-3 * flight.expect("the pass that flies").last_us);
                    most = most.max(w.particles().len());
                }
            });
            ms.sort_by(f64::total_cmp);
            let at = |q: f64| ms[(q * (ms.len() - 1) as f64) as usize];
            eprintln!(
                "{name}, {speed} m/s: median {:.2} ms, 99 % {:.2}, {most} particles",
                at(0.5),
                at(0.99)
            );
        }
    }
}

#[test]
fn a_cloud_of_snow_comes_down_as_a_thin_cover() {
    // All of it used to land in the one cell below the middle of the puff.
    let mut w = Domain::new_with_pickup(|_: [f64; 2]| dry_dirt(1.));
    w.step(DT, Controls::default());
    let mut at = w.pose().position.translated([4., 0., 0.]);
    at.local[1] = w.bed.map.height(at);
    let snow = [0.3, -1.5];
    w.bed.debris.haze.place(haze::Puff {
        minerals: [0.; 4],
        density: 917.,
        snow,
        ..puff(at, 0.8, 2e-4, [0.; 4], 1)
    });
    for _ in 0..60 * 60 {
        tick(&mut w);
    }
    assert_eq!(w.bed.debris.haze.snow_kg(), 0.);
    let cells = w.bed.map.patches.iter().flat_map(|t| &t.data);
    let depths: Vec<f64> = cells
        .map(|c| c.env.snow_depth)
        .filter(|h| *h > 0.)
        .collect();
    let deepest = depths.iter().copied().fold(0., f64::max);
    assert!(
        depths.len() > 60 && deepest < 0.005,
        "{} cells, {deepest} m",
        depths.len()
    );
}

#[test]
fn a_late_puff_rewinds_only_as_far_as_its_birth() {
    for birth in [1.5 * DT, 3.5 * DT] {
        let mut w = Domain::new_empty(|_: [f64; 2]| dry_dirt(1.));
        w.set_wind(crate::Wind {
            speed: 6.,
            ..Default::default()
        });
        let at = Location::new(1., 0.6, 0.);
        let grain = puff(at, 0.3, 1e-5, [0., 0., 1e-3, 0.], 1);
        w.bed.debris.haze.add(grain, birth);
        let dt = 4. * DT;
        tick_at(&mut w, dt);
        let p = w.particles().iter().find(|p| p.haze).unwrap();
        let back = p.position.translated(p.pace.map(|v| -f64::from(v) * dt));
        assert!(norm(back.relative_to(at.translated([0., 0.3, 0.]))) < 1e-6);
        assert!((p.scatter - p.widens * dt as f32 - 0.3).abs() < 1e-5);
    }
}

#[test]
fn a_puff_tells_what_it_was_a_tick_before() {
    // A frame between two ticks takes everything back by its own pace. The
    // pattern in a cloud used to go back with the puff and not with the air.
    let mut w = Domain::new_empty(|_: [f64; 2]| dry_dirt(1.));
    w.set_wind(crate::Wind {
        speed: 6.,
        towards: 0.8,
        ..Default::default()
    });
    let mut last: Vec<crate::Particle> = vec![];
    for t in 0..90 {
        if t % 30 == 0 {
            let at = Location::new(1., 0.6, 0.5 * f64::from(t));
            w.bed
                .debris
                .haze
                .place(puff(at, 0.3, 1e-5, [0., 0., 1e-3, 0.], t));
        }
        let dt = if t % 4 == 0 { 4. * DT } else { DT };
        tick_at(&mut w, dt);
        let now: Vec<_> = w.particles().iter().filter(|p| p.haze).copied().collect();
        for p in &now {
            let Some(q) = last.iter().find(|q| q.id == p.id) else {
                continue;
            };
            assert!((p.scatter - p.widens * dt as f32 - q.scatter).abs() < 1e-5);
            for k in 0..3 {
                assert!((p.drift[k] - p.breeze[k] * dt as f32 - q.drift[k]).abs() < 1e-4);
            }
        }
        last = now;
    }
    // Launched half a second later at one place, a cloud has a pattern of its own.
    let first = last[0].drift;
    assert!(
        last.len() == 3 && first[0].hypot(first[2]) > 3.,
        "{first:?}"
    );
}

#[test]
fn far_dust_does_not_notice_a_splash() {
    // Puffs used to join by their place in the list and by a number that
    // counts everything thrown, so mist here changed the dust over there.
    let dust = |splash: bool| {
        let mut w = Domain::new_box(|_: [f64; 2]| dry_dirt(0.), [[-24., -5.], [24., 5.]]);
        w.set_wind(crate::Wind {
            speed: 2.,
            towards: 0.8,
            ..Default::default()
        });
        for t in 0..240_u32 {
            let dice = |j: u32| oxel_soil::throw_of_dice(t, j);
            if splash {
                for k in 0..12 {
                    let at =
                        Location::new(-18. + dice(k), 0.5 + 0.3 * dice(k + 12), 2. * dice(k + 24));
                    let id = w.bed.debris.number();
                    let mist = puff(at, 0.2, 5e-5, [0.; 4], id);
                    w.bed.debris.haze.place(haze::Puff {
                        water: 1e-6,
                        density: 1000.,
                        ..mist
                    });
                }
            }
            for k in 0..3 {
                let at = Location::new(15. + 0.4 * dice(k), 0.4, -3. + 0.02 * f64::from(t));
                let id = w.bed.debris.number();
                w.bed
                    .debris
                    .haze
                    .place(puff(at, 0.25, 1.8e-5, [0., 0., 1e-6, 0.], id));
            }
            tick(&mut w);
        }
        let far = w.particles().iter().filter(|p| p.position.cell[0] > 0);
        let dust: Vec<_> = far
            .map(|p| format!("{:?}", crate::Particle { id: 0, ..*p }))
            .collect();
        let ground = [14.5, 15., 15.5].map(|x| w.sample(Location::new(x, 0., 0.)).height);
        (dust, ground)
    };
    let (alone, beside) = (dust(false), dust(true));
    assert!(alone.0.len() > 10, "{} puffs", alone.0.len());
    assert!(alone == beside);
}

#[test]
fn few_stones_leave_a_ford() {
    // Drag stops a stone of 2 cm within its way through a few times its own
    // mass of water, 8 cm. Those of a whole handful used to fly out as if there
    // was none, up to 2.4 m high.
    let mut w = Domain::new_with_pickup(|[_, z]: [f64; 2]| {
        let below = z > 50.;
        crate::Column {
            height: -0.45 * ((z - 50.) / 8.).clamp(0., 1.),
            soil: [if below { 0.1 } else { 0. }, 0., 0., 0.],
            moisture: 1.,
            water_level: below.then_some(0.),
            ..Default::default()
        }
    });
    let mut highest = std::collections::HashMap::new();
    for _ in 0..900 {
        let throttle = (0.6 * (9. - w.truck.speed()) + 0.3).clamp(-1., 1.);
        w.step(
            DT,
            Controls {
                throttle,
                ..Default::default()
            },
        );
        if w.pose().position.relative_to(Location::ZERO)[2] < 62. {
            continue;
        }
        for p in w
            .particles()
            .iter()
            .filter(|p| !p.haze && p.material == crate::Material::Gravel)
        {
            let s = w.sample(p.position);
            let over = p.position.local[1] - s.height - s.water;
            let high = highest.entry(p.id).or_insert(over);
            *high = over.max(*high);
        }
    }
    let above = |h: f64| highest.values().filter(|&&high| high > h).count() as f64;
    // Below 15 cm of water none leave the bed, so they are those of the shallows.
    assert!(
        above(-1.) > 2000. && above(0.1) < 0.005 * above(-1.),
        "{} of {}",
        above(0.1),
        above(-1.)
    );
}

/// Through a ditch of water half a metre deep, and a minute on the bank. All that met the
/// truck is on it, has left it as drops or has dried, water and mud, at every rate.
#[test]
#[ignore = "72 seconds in the ford and on the bank at three rates"]
fn what_met_the_truck_in_a_ford_is_on_it_or_has_left() {
    use rayon::prelude::*;
    [15., 60., 240.].into_par_iter().for_each(|hz| {
        let mut w = Domain::new_with_pickup(|[x, z]: [f64; 2]| {
            let depth = 0.5 * ((z - 10.) / 4.).min((24. - z) / 4.).min(2. * (3. - x.abs())).clamp(0., 1.);
            crate::Column { height: -depth, soil: [0., 0., 0.1, 0.], moisture: 1., water_level: (depth > 0.).then_some(0.), ..Default::default() }
        });
        let before = w.inventory();
        let mut most = 0_f64;
        for tick in 0..(72. * hz) as usize {
            let gone = w.pose().position.relative_to(Location::ZERO)[2] > 30.;
            let throttle = if gone { 0. } else { (0.6 * (6. - w.truck.speed()) + 0.3).clamp(-1., 1.) };
            w.step(1. / hz, Controls { throttle, brake: gone, ..Default::default() });
            let film = &w.bed.debris.film;
            let on = [film.water(), film.cargo().map(|c| c[4..].iter().sum::<f64>()).sum()];
            let off = [film.came[0] - film.left[0] - film.dried - on[0], film.came[1] - film.left[1] - on[1]];
            assert!(off.iter().all(|v| v.abs() < 1e-11), "{hz} Hz, tick {tick}: {off:?} m3 of {:?}", film.came);
            most = most.max(on[0]);
        }
        let after = w.inventory();
        assert!((before.water_equivalent_m3() - after.water_equivalent_m3()).abs() < 1e-8);
        let film = &w.bed.debris.film;
        let [came, left, on] = [film.came[0], film.left[0], film.water()].map(|v| 1e3 * v);
        eprintln!("{hz} Hz: {came:.1} l came, {left:.1} l left, {:.2} l dried, {on:.2} l of {:.1} l are on it, {:.2} l of mud came", 1e3 * film.dried, 1e3 * most, 1e3 * film.came[1]);
        assert!(came > 40. && left > 0.9 * came, "{hz} Hz: {left} of {came} l have left");
        // It is only wet by now.
        let thickest = film.patches.iter().map(|p| p.thick()).fold(0., f64::max);
        assert!(thickest < 4. * crate::WETS_M, "{hz} Hz: {thickest} m stand on it");
    });
}

#[test]
fn a_few_drops_wake_no_pond_and_a_bucket_does() {
    let mut w = Domain::new_empty(|_: [f64; 2]| crate::Column {
        height: -1.,
        hardness: 1.,
        joints: 0.,
        water_level: Some(0.),
        ..Default::default()
    });
    (0..180).for_each(|_| w.step_empty(DT, Location::ZERO));
    // Beyond the fine cells around whoever is there.
    let at = Location::new(12.3, 0., 1.1);
    let key = tile(at.cell);
    let seen = |w: &Domain| {
        let t = &w.bed.map.patches[w.bed.map.ids[&key]];
        (t.level, t.awake > 0.)
    };
    let pond = |w: &Domain| {
        w.bed
            .map
            .patches
            .iter()
            .map(|t| t.data.iter().map(|c| c.env.water.depth).sum::<f64>() * t.area())
            .sum::<f64>()
    };
    let pour = |w: &mut Domain, k: u32, volume: f64| {
        let origin = w.bed.origin;
        let [x, y, z] = at.relative_to(origin);
        let position = [
            x + 0.08 * f64::from(k % 10) - 0.4,
            y + 0.3,
            z + 0.08 * f64::from(k / 10) - 0.4,
        ];
        let drop = Spray {
            position,
            velocity: [0.5, -1., 0.],
            volume,
            diameter: 0.004,
            ..Default::default()
        };
        assert!(w.bed.debris.splash(origin, drop));
    };
    let ((level, awake), before) = (seen(&w), pond(&w));
    assert!(level > 0 && !awake, "level {level}, awake {awake}");
    (0..100).for_each(|k| pour(&mut w, k, 1e-6));
    for _ in 0..60 {
        w.step_empty(DT, Location::ZERO);
        assert_eq!(seen(&w), (level, false));
    }
    // A second later their rings are far beyond the tile, so all of the pond counts.
    let (fell, flies) = (1e6 * (pond(&w) - before), 1e6 * w.bed.debris.water());
    assert!(
        (fell - 100.).abs() < 0.1 && flies.abs() < 0.1,
        "of 100 drops of a millilitre {fell} ml are in the pond and {flies} ml in the air"
    );
    pour(&mut w, 55, 5e-3);
    let woke = (0..60).any(|_| {
        w.step_empty(DT, Location::ZERO);
        seen(&w).1
    });
    assert!(woke, "a bucket makes no wave");
}

#[test]
fn partial_pickup_takes_the_same_share_of_projected_area() {
    let mut grain = Grain::new([0., 1., 0.], [2., 3., 0.], [0., 0.0001, 0., 0.]);
    grain.from_tread(tyre(10.));
    assert!(grain.solid_count() > 1.);
    let mut debris = Debris::default();
    debris.throw(Location::ZERO, grain);
    debris.thrown((Location::ZERO, 2.), ([0.; 3], 0., 0.), |_| {
        ([0.25; 4], 1., None, false)
    });
    let mut left = debris.clouds[0].grains[0];
    assert_eq!(left.solid_count(), 0.25 * grain.solid_count());
    grain.fly(DT);
    left.fly(DT);
    assert_eq!(left.velocity, grain.velocity);
}

#[test]
fn complete_pickup_keeps_the_next_parcels_scatter() {
    let mut debris = Debris::default();
    for x in [0., 10.] {
        debris.throw(Location::ZERO, Grain::new([x, 0., 0.], [0.; 3], [0.001; 4]));
    }
    debris.clouds[0].meta[1].scatter_mps = 2.;
    debris.thrown((Location::ZERO, 1.), ([0.; 3], 0., 0.), |_| {
        ([0.; 4], 1., None, false)
    });
    let cloud = &debris.clouds[0];
    assert_eq!(cloud.grains.len(), 1);
    assert_eq!(cloud.meta[0].scatter_mps, 2.);
    assert_eq!(cloud.meta.len(), 1);
}

#[test]
fn empty_world_uses_the_ground_for_wind_and_has_no_hull() {
    let mut w = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
    w.set_wind(crate::Wind {
        speed: 10.,
        towards: 0.5 * PI,
        ..Default::default()
    });
    let at = Location::at_cell(800, -500);
    let mut g = Grain::new([0., 1., 0.], [0.; 3], [0., 1e-6, 0., 0.]);
    g.crumble(0.0005, g.mass() / g.volume());
    w.bed.debris.throw(at, g);
    w.step_empty(DT, at);
    assert_eq!(w.bed.debris.focus, at);
    assert!(w.bed.debris.stood.is_none());
    let velocity = w.bed.debris.clouds[0].grains[0].velocity;
    assert!(velocity[0] > 0.01, "{velocity:?}");
}

#[test]
fn stones_from_gravel_spin_against_a_wall_stay_below_the_roof() {
    let mut w = Domain::on_test_bed(crate::TestBed {
        material: crate::Material::Gravel,
        depth: 0.35,
        moisture: 0.04,
        step_z: 3.0,
        step: 3.0,
        ..Default::default()
    });
    let mut peak = f64::NEG_INFINITY;
    let mut thrown = 0_usize;
    for _ in 0..60 * 5 {
        w.step(
            DT,
            Controls {
                throttle: 1.,
                ..Default::default()
            },
        );
        let roof = w.pose().position.local[1] + 1.15;
        for p in w.particles() {
            if !p.haze && !p.water {
                thrown += 1;
                peak = peak.max(p.position.local[1] - roof);
            }
        }
    }
    assert!(thrown > 10, "expected thrown gravel stones, got {thrown}");
    assert!(
        peak < 1.5,
        "gravel stones reached {peak:.2} m over the roof (limit 1.5 m)"
    );
}

#[test]
fn pure_rolling_on_a_steep_grade_produces_no_lug_fling() {
    let slope = 30.0_f64.to_radians();
    let (s, c) = slope.sin_cos();
    let mut w = Domain::new_box(
        move |[_, z]: [f64; 2]| crate::Column {
            height: z * slope.tan(),
            soil: [0., 0.3, 0., 0.],
            moisture: 0.1,
            ..Default::default()
        },
        [[-2.5, -2.5], [2.5, 2.5]],
    );
    let mut truck = w.truck.clone();
    let speed = 10.0;
    let normal = [0., c, -s];
    let ahead = [0., s, c];
    for wheel in &mut truck.wheels {
        let r = wheel.mount.tyre.radius;
        wheel.grounded = true;
        wheel.normal = normal;
        wheel.normal_load = 4000.;
        wheel.orientation = [0., 0., 0., 1.];
        wheel.position = [0., r + 0.3, 0.];
        wheel.point = add(wheel.position, scale(normal, -r));
        wheel.velocity = scale(ahead, speed);
        // Pure rolling in the contact frame: axle = +X, cross(+X, -r*normal) = -r*ahead.
        wheel.omega = speed / r;
    }
    let mut trace = crate::Diagnostics::default();
    let origin = w.bed.origin;
    w.bed
        .debris
        .raise(&mut w.bed.map, &truck, origin, [0., DT], &mut trace);
    let (kept, _) = w.bed.debris.scoop(
        Some(truck.first),
        [0., 1e-3, 0., 0.],
        0.1,
        Default::default(),
    );
    assert!(
        (kept[1] - 1e-3).abs() < 1e-12,
        "pure rolling on a 30 deg grade flung soil: kept {} of 1e-3",
        kept[1]
    );
}

#[test]
fn tyre_only_impact_does_not_crumble_a_clod() {
    let mut w = Domain::on_test_bed(crate::TestBed {
        material: crate::Material::Dirt,
        depth: 0.3,
        moisture: 0.5,
        ..Default::default()
    });
    w.step(DT, Controls::default());
    let origin = w.bed.origin;
    let wheel = &w.truck.wheels[0];
    let r = wheel.mount.tyre.radius;
    // Shoot a cohesive mud clod directly into the front of the tyre, away from body panels.
    let start = add(wheel.position, [0., -0.25 * r, r + 0.15]);
    let mut clod = Grain::new(start, [0., 0., -15.], [0., 0., 4e-4, 0.]);
    clod.moisture = 0.5;
    let mut next = clod;
    next.position = add(start, scale(clod.velocity, DT));
    let sweep = Sweep::new(&w.truck);
    let shell = crate::hull::Shell::new(&w.truck, origin, DT);
    let mut reactions = crate::solid::Reactions::default();
    let budget = SoilBudget::default();
    let breakup = oxel_soil::BreakupParams::default();
    let air = Air::of(&Flow::default(), origin, &w.truck, &[]);
    let mut drag = [0.; 3];
    let mut way = Way {
        origin,
        dt: DT,
        air: &air,
        shell: &shell,
        sweep: &sweep,
        budget: &budget,
        breakup: &breakup,
        reactions: &mut reactions,
        drag: &mut drag,
        struck: false,
        aside: [0.; 3],
    };
    let hit = way.strike(&mut next, start);
    assert!(hit, "expected clod to strike tyre");
    assert_eq!(reactions.hits(), 0, "impact should be tyre-only, not panel");
    assert!(
        next.solid_count() <= 1.,
        "tyre-only impact crumbled clod into {} pieces",
        next.solid_count()
    );
}
