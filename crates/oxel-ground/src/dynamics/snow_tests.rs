//! Snow under the pickup and behind it.
use crate::divide::Scenario;
use crate::{Column, Controls, Domain, Location, Material, TestBed, TyreKind};

const DT: f64 = 1. / 60.;

#[test]
fn all_snow_rests_ten_seconds_after_a_drive() {
    // A film a grain thick used to draw a trickle out of the bank above it for minutes.
    for celsius in [-2., -12.] {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        w.set_weather(0., celsius, false);
        w.relocate(Location::new(179., 0., -69.), 0.);
        for t in 0..60 * 16 {
            let drives = t < 60 * 6;
            let throttle = if drives { 0.7 } else { 0. };
            w.step(
                DT,
                Controls {
                    throttle,
                    steer: 0.4,
                    brake: !drives,
                    ..Default::default()
                },
            );
        }
        let awake = w.bed.map.patches.iter().filter(|t| t.snow_active).count();
        assert_eq!(awake, 0, "tiles whose snow still slides at {celsius} C");
    }
}

/// Speed in m/s and mean slip after some seconds at full throttle on snow of this depth
/// in m and density, driven straight on.
fn sets_off(tyre: TyreKind, depth: f64, snow_density: f64, seconds: usize) -> [f64; 2] {
    let bed = TestBed {
        material: Material::Snow,
        depth,
        snow_density,
        step_z: f64::INFINITY,
        ..Default::default()
    };
    let mut w = Domain::on_test_bed(bed);
    let mut slip = 0.;
    for _ in 0..60 * seconds {
        let pose = w.pose();
        let [qx, qy, qz, qw] = pose.orientation;
        let heading = (2. * (qx * qz + qw * qy)).atan2(1. - 2. * (qx * qx + qy * qy));
        let aside = pose.position.relative_to(Location::ZERO)[0];
        let steer = (-1.5 * heading - 0.1 * aside).clamp(-1., 1.);
        w.step(
            DT,
            Controls {
                throttle: 1.,
                steer,
                tyre,
                ..Default::default()
            },
        );
        let speed = w.truck.speed().abs();
        let tread = w.truck.wheels.iter().map(|w| w.omega.abs()).sum::<f64>() / 4.
            * oxel_vehicle::rigid::RADIUS;
        slip += (1. - speed / tread.max(0.1)).max(0.) / (60 * seconds) as f64;
    }
    [w.truck.speed(), slip]
}

#[test]
fn every_tyre_gets_through_8_cm_of_fresh_snow() {
    use TyreKind::*;
    for tyre in [Highway, AllTerrain, OffRoad, Mud, Chains] {
        let [speed, slip] = sets_off(tyre, 0.08, 100., 6);
        println!("{tyre:?}: {speed:.1} m/s after 6 s, mean slip {slip:.2}");
        assert!(speed > 5., "{tyre:?} reaches {speed} m/s with {slip} slip");
    }
}

#[test]
fn time_that_passes_is_no_change_of_weather() {
    // Otherwise every column at rest is asked again in each tick.
    let bed = TestBed {
        material: Material::Snow,
        depth: 0.3,
        step_z: f64::INFINITY,
        ..Default::default()
    };
    let mut w = Domain::on_test_bed(bed);
    let dynamics = w.tick.dynamics.clone();
    let [before, now] = [(); 2].map(|()| {
        w.step(DT, Controls::default());
        w.tick.graph.edit(&dynamics).weather
    });
    assert!(before.is_some() && before == now, "{before:?} then {now:?}");
}

#[test]
fn a_heavy_tyre_pushes_deep_snow_into_the_snow_beside_it() {
    use oxel_systems::ground::Contact;
    let ground = |[_, _]: [f64; 2]| crate::Column {
        height: 0.2,
        snow_depth: 0.2,
        snow_density: 120.,
        ..Default::default()
    };
    let mut w = Domain::new_box(ground, [[-1.5, -1.5], [1.5, 1.5]]);
    let before = w.inventory();
    let (width, length) = (0.26, 0.25);
    let load = 150e3 * width * length;
    for k in 0..240 {
        let place = Location::new(0.07, 0., 2. * f64::from(k) / 240. - 1.);
        w.step_with(DT / 4., place, |ground, origin, dt| {
            let [x, _, z] = place.relative_to(origin);
            ground.apply(Contact {
                point: [x, ground.height(x, z), z],
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                impulse: [0., -load * dt, 0.],
                normal_load: load,
                pressure: load / width / length,
                length,
                width,
                hub_speed: 2.,
                dt,
                ..Contact::default()
            });
        });
    }
    let at = |x: f64| w.sample(Location::new(x, 0., 0.07));
    let [rut, beside, away] = [at(0.07), at(0.35), at(1.)];
    for x in [-0.49, -0.35, -0.21, -0.07, 0.07, 0.21, 0.35, 0.49, 1.] {
        let s = at(x);
        println!(
            "x {x} height {:.4} snow {:.4} density {:.0} swe {:.2}",
            s.height,
            s.snow,
            s.snow_density,
            s.snow * s.snow_density
        );
    }
    assert!(rut.snow < 0.05, "{} m of snow left in the rut", rut.snow);
    assert!(
        (beside.height - away.height).abs() < 0.005,
        "{} m beside it",
        beside.height - away.height
    );
    assert!(
        beside.snow_density > 1.1 * away.snow_density,
        "{} kg/m3 beside it",
        beside.snow_density
    );
    let lost = w.inventory().water_equivalent_m3() - before.water_equivalent_m3();
    assert!(lost.abs() < 1e-12, "{lost} m3 of water came or went");
}

#[test]
fn powder_lets_go_of_a_truck_that_settled_in_it() {
    // It stood in four holes, dug through their floors and could not climb out.
    let bed = TestBed {
        material: Material::Snow,
        depth: 0.3,
        snow_density: 100.,
        step_z: f64::INFINITY,
        ..Default::default()
    };
    let mut w = Domain::on_test_bed(bed);
    for t in 0..60 * 6 {
        let brake = t < 60;
        let throttle = if brake { 0. } else { 1. };
        w.step(
            DT,
            Controls {
                throttle,
                brake,
                ..Default::default()
            },
        );
    }
    let floors = w
        .truck
        .wheels
        .iter()
        .map(|q| w.sample(w.bed.origin.translated(q.position)).snow);
    let thinnest = floors.fold(f64::INFINITY, f64::min);
    let speed = w.truck.speed();
    assert!(
        speed > 5. && thinnest > 0.08,
        "{speed} m/s after 5 s on a floor of {thinnest} m"
    );
}

/// Water that runs over snow gives it its momentum with all that the snow takes up. The
/// snow lies all the same, on a slope of 1 in 5.
#[test]
fn snow_that_a_film_runs_over_lies_still() {
    let mut w = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: 0.2 * x,
        soil: [0., 0.3, 0., 0.],
        snow_depth: 0.1,
        ..Column::default()
    });
    w.set_weather(0., 2., false);
    w.step_empty(DT, Location::ZERO);
    let map = &mut w.bed.map;
    for t in &mut map.patches {
        t.wet = true;
        t.data.iter_mut().for_each(|c| c.env.water.depth = 0.01);
        t.touch(map.serial);
    }
    map.replan = true;
    w.step_empty(DT, Location::ZERO);
    let map = &mut w.bed.map;
    let pushed = map
        .patches
        .iter()
        .flat_map(|t| t.data.iter())
        .filter(|c| c.env.snow_velocity != [0.; 2])
        .count();
    assert!(pushed > 1000, "nothing pushes the snow");
    for t in &mut map.patches {
        t.snow_active = true;
        t.snow_released.fill(true);
    }
    map.replan = true;
    for tick in 0..10 {
        w.step_empty(DT, Location::ZERO);
        let awake: usize = w
            .bed
            .map
            .patches
            .iter()
            .map(|t| t.snow_released.iter().filter(|r| **r).count())
            .sum();
        assert!(
            tick < 5 || awake == 0,
            "{awake} cells of snow still slide in tick {tick}"
        );
    }
}

/// Snow in m³ that passed a face while a bank so many m high fell onto 5 cm in front of
/// it, how far its middle came in m, and the most steps of a tick.
fn bank_falls(high: f64, hz: f64) -> [f64; 3] {
    let ground = move |[x, _]: [f64; 2]| Column {
        snow_depth: if x < 0. { high } else { 0.05 },
        snow_density: 100.,
        ..Column::default()
    };
    let mut w = Domain::new_box(ground, [[-1.6, -0.7], [1.6, 0.7]]);
    w.set_weather(0., -8., false);
    let middle = |w: &Domain| {
        let (mut all, mut sum) = (0., 0.);
        for k in -11..11 {
            let x = (f64::from(k) + 0.5) * crate::CELL;
            let swe = w.sample(Location::new(x, 0., 0.07)).snow_swe;
            (all, sum) = (all + swe, sum + swe * x);
        }
        sum / all
    };
    let (start, mut steps) = (middle(&w), 0);
    for _ in 0..(5. * hz) as usize {
        w.step_empty(1. / hz, Location::ZERO);
        steps = steps.max(w.diagnostics().snow_steps);
    }
    assert!(w.bed.map.patches.iter().all(|t| !t.snow_active), "{hz} Hz");
    [
        w.diagnostics().moved_snow_m3,
        middle(&w) - start,
        steps as f64,
    ]
}

#[test]
fn a_bank_falls_alike_in_long_and_in_short_ticks() {
    for high in [0.6, 1.2] {
        let [slow, usual, quick] = [15., 60., 240.].map(|hz| bank_falls(high, hz));
        println!("{high} m: {slow:?} {usual:?} {quick:?}");
        for other in [slow, quick] {
            for k in 0..2 {
                let ratio = other[k] / usual[k];
                assert!((ratio - 1.).abs() < 0.1, "{other:?} and {usual:?} at 60 Hz");
            }
        }
        assert!(usual[2] <= 3. && slow[2] <= 8.);
    }
}

/// 30 cm of snow in cells of 7 cm took a second step of 0.27 ms in each tick.
#[test]
fn a_tick_takes_no_step_for_a_remainder() {
    let rate = (oxel_systems::GRAVITY * 0.3).sqrt() / (0.5 * crate::CELL);
    let mut cut = 0;
    let mut step = |left: f64, rate: f64| super::snow::even_step(left, left, rate, &mut cut);
    assert_eq!(step(DT, rate), DT);
    assert_eq!(step(DT, 0.), DT);
    for hz in [15., 30., 60., 120., 240.] {
        for rate in [rate, 3. * rate, 10. * rate] {
            let h = step(1. / hz, rate);
            let count = 1. / hz / h;
            assert!((count - count.round()).abs() < 1e-9 && h * rate <= 0.48 + 1e-12);
        }
    }
    assert_eq!(cut, 0);
}

/// Each load of a tyre sent snow on its way at a speed that it then kept for all of the
/// next step, however soon friction would have stopped it. So 21 % more of it moved at
/// 60 Hz than at 240.
#[test]
fn a_truck_moves_as_much_snow_in_long_and_in_short_ticks() {
    let moved = |hz: f64| {
        let mut w = Domain::on_test_bed(TestBed {
            material: Material::Snow,
            depth: 0.3,
            snow_density: 100.,
            step_z: f64::INFINITY,
            ..Default::default()
        });
        w.set_weather(0., -8., false);
        for _ in 0..hz as usize {
            let throttle = 1.;
            w.step(
                1. / hz,
                Controls {
                    throttle,
                    ..Default::default()
                },
            );
        }
        w.diagnostics().moved_snow_m3
    };
    let [usual, quick] = [60., 240.].map(moved);
    println!("{usual} m3 at 60 Hz, {quick} at 240");
    assert!(
        quick > 0.01 && (usual / quick - 1.).abs() < 0.1,
        "{usual} m3 at 60 Hz and {quick} at 240"
    );
}
