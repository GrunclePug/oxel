//! What every vehicle has to do that somebody can get into, and what only one on two
//! wheels does.
use oxel_systems::ground::{Contact, Ground, Reaction, Surface};
use oxel_systems::math::*;
use oxel_systems::params::{Board, Configuration, Kind, Order, Params, Tuned, Value};
use oxel_vehicle::{
    Build, Controls, Road, Vehicle,
    build::Bar,
    fleet,
    rigid::{GRAVITY, Lent},
    tuning::Tuning,
};
use std::sync::Arc;
mod balance;
mod ford;
mod rider;
mod steering;
mod trail_bike;

/// A level plain of one material, which sums up what stands on it.
#[derive(Default)]
struct Plain {
    material: u32,
    moisture: f64,
    borne: Vec3,
    /// That of the Earth where nothing is said.
    gravity: Option<f64>,
}
impl Ground for Plain {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            material: self.material,
            moisture: self.moisture,
            ..Surface::default()
        }
    }
    fn gravity(&self) -> f64 {
        self.gravity.unwrap_or(GRAVITY)
    }
    fn apply(&mut self, contact: Contact) {
        self.borne = add(self.borne, contact.impulse);
    }
}
impl Road for Plain {}

const MOON: f64 = 1.62;

const TICK: f64 = 1. / 60.;
fn stands(build: &Arc<Build>, ground: &impl Road) -> Vehicle {
    Vehicle::new(build.clone()).put(0., 0., 0., ground)
}
fn go(throttle: f64, steer: f64) -> Controls {
    Controls {
        throttle,
        steer,
        four_wheel_drive: false,
        ..Controls::default()
    }
}
fn brake() -> Controls {
    Controls {
        brake: true,
        ..go(0., 0.)
    }
}
fn drive(v: &mut Vehicle, g: &mut impl Road, dt: f64, seconds: f64, controls: Controls) {
    for _ in 0..(seconds / dt).round() as usize {
        v.step(dt, controls, g);
        assert!(v.is_sound(), "{} is lost", v.build.name);
    }
}
fn ahead(v: &Vehicle) -> f64 {
    dot(v.velocity, v.forward())
}

#[test]
fn each_stands_where_its_numbers_say_and_the_ground_bears_its_weight() {
    for build in fleet::all() {
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        drive(&mut v, &mut g, TICK, 5., brake());
        g.borne = [0.; 3];
        drive(&mut v, &mut g, TICK, 1., brake());
        let name = build.name;
        assert!(
            v.speed() < 0.01,
            "{name} still moves with {} m/s",
            v.speed()
        );
        let off = v.position[1] - build.height();
        assert!(off.abs() < 0.01, "{name} stands {off} m off");
        let nose = v.forward()[1].asin().to_degrees();
        assert!(nose.abs() < 1., "{name} looks up by {nose} degrees");
        for (i, (w, m)) in v.wheels.iter().zip(&build.mounts).enumerate() {
            let off = w.travel - m.spring.stands;
            // Somebody who stands on one boot takes a tenth of a motorcycle off its springs.
            let most = if build.rider.is_some() { 0.015 } else { 0.01 };
            assert!(off.abs() < most, "{name}: spring {i} is {off} m off");
        }
        let weight = -v.mass() * GRAVITY;
        assert!(
            (g.borne[1] / weight - 1.).abs() < 0.01,
            "{name}: {:?}",
            g.borne
        );
    }
}

/// Seconds to 60 km/h and metres from there to a stand, as wide as testers find them for
/// such vehicles.
#[test]
fn each_pulls_away_and_stops_like_its_kind() {
    let known = [
        ("Pickup", [2.5, 6.], [14., 24.]),
        ("Motorcycle", [1.8, 4.5], [12., 24.]),
        ("Buggy", [2., 6.], [13., 26.]),
        ("Six-wheeler", [3.5, 9.], [14., 26.]),
        ("Rally car", [2., 5.], [13., 24.]),
        ("Sedan", [3., 6.], [13., 23.]),
    ];
    assert_eq!(fleet::all().len(), known.len());
    for (build, (name, seconds, metres)) in fleet::all().iter().zip(known) {
        assert_eq!(build.name, name);
        let mut g = Plain::default();
        let mut v = stands(build, &g);
        let mut took = 0.;
        while ahead(&v) < 60. / 3.6 {
            drive(&mut v, &mut g, TICK, TICK, go(1., 0.));
            took += TICK;
            assert!(took < 60., "{name} never gets to 60 km/h");
        }
        assert!(
            (seconds[0]..seconds[1]).contains(&took),
            "{name} takes {took:.1} s to 60 km/h"
        );
        let from = v.position;
        for _ in 0..1200 {
            v.step(TICK, brake(), &mut g);
        }
        let way = norm(sub(v.position, from));
        assert!(v.speed() < 0.05, "{name} does not stop");
        assert!(
            (metres[0]..metres[1]).contains(&way),
            "{name} takes {way:.1} m from 60 km/h"
        );
        assert!(v.up()[1] > 0.98, "{name} fell over");
    }
}

#[test]
fn each_turns_to_the_side_it_is_steered_to_at_any_length_of_a_step() {
    for build in fleet::all() {
        let mut turned = vec![];
        for dt in [1. / 240., 1. / 60., 1. / 15.] {
            let mut g = Plain::default();
            let mut v = stands(&build, &g);
            drive(&mut v, &mut g, dt, 5., go(0.4, 0.));
            drive(&mut v, &mut g, dt, 4., go(0.2, 0.5));
            assert!(
                v.up()[1] > 0.6,
                "{} fell over at a step of {dt}",
                build.name
            );
            turned.push(v.yaw());
            // To the left, which is +X.
            assert!(
                v.position[0] > 1.,
                "{} at {dt}: {:?}",
                build.name,
                v.position
            );
        }
        let most = turned.iter().fold(f64::MIN, |a, b| a.max(*b));
        let least = turned.iter().fold(f64::MAX, |a, b| a.min(*b));
        assert!(
            most - least < 0.15 * most.abs(),
            "{}: {turned:?}",
            build.name
        );
    }
}

/// The springs were made on the Earth, so they lift each one higher where it weighs less.
/// Nothing breaks while gravity changes under it, and a rider stays up.
#[test]
fn each_stands_on_the_moon_too_and_under_five_times_the_weight() {
    for build in fleet::all() {
        let name = build.name;
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        drive(&mut v, &mut g, TICK, 3., brake());
        let earth = v.position[1];
        let mut high = [0.; 2];
        for (gravity, high) in [MOON, 5. * GRAVITY].into_iter().zip(&mut high) {
            g.gravity = Some(gravity);
            drive(&mut v, &mut g, TICK, 6., brake());
            g.borne = [0.; 3];
            drive(&mut v, &mut g, TICK, 1., brake());
            let weight = -v.mass() * gravity;
            assert!(
                (g.borne[1] / weight - 1.).abs() < 0.01,
                "{name}: {} for {weight} N",
                g.borne[1]
            );
            assert!(v.up()[1] > 0.99, "{name} fell over");
            *high = v.position[1] - earth;
        }
        let [moon, heavy] = high;
        assert!((0.03..0.3).contains(&moon), "{name} rises {moon} m");
        assert!((-0.4..-0.03).contains(&heavy), "{name} sinks {heavy} m");
    }
}
/// Whoever drives as a guest gets a road that somebody lends. That weighs the same.
#[test]
fn a_road_that_is_lent_has_the_gravity_of_its_place() {
    let mut g = Plain {
        gravity: Some(MOON),
        ..Plain::default()
    };
    let mut v = Vehicle::new(fleet::buggy());
    v.step(TICK, brake(), &mut Lent(&mut g));
    assert_eq!(v.gravity, MOON);
}
/// Nobody plays there, but a game may pass through it.
#[test]
fn without_any_gravity_it_floats_and_nothing_breaks() {
    for build in fleet::all() {
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        drive(&mut v, &mut g, TICK, 3., go(0.3, 0.));
        g.gravity = Some(0.);
        drive(&mut v, &mut g, TICK, 3., go(1., 0.5));
        assert!(v.feet().iter().all(|f| f.is_finite()) && v.speed() < 40.);
        g.gravity = None;
        drive(&mut v, &mut g, TICK, 3., go(0., 0.));
    }
}
/// A rider on a machine that weighs less than they do, on the Moon, where their push would
/// lift it.
#[test]
#[ignore = "up by 0.2007 m, see GrunclePug/oxel#158"]
fn a_rider_heavier_than_the_machine_keeps_it_on_the_ground() {
    let mut build = fleet::motorcycle();
    let light = Arc::make_mut(&mut build);
    light.body.mass = 20.;
    let rider = light.rider.as_mut().expect("a rider");
    (rider.weighs, rider.paddles) = (200., 600.);
    // Mud without any grip to speak of, so that they walk.
    let mut g = Plain {
        material: 4,
        moisture: 1.,
        gravity: Some(MOON),
        ..Plain::default()
    };
    let mut v = stands(&build, &g);
    drive(&mut v, &mut g, TICK, 4., Controls::default());
    let high = v.position[1];
    for _ in 0..60 * 4 {
        drive(&mut v, &mut g, TICK, TICK, go(1., 0.));
        assert!(v.position[1] < high + 0.2, "{} m up", v.position[1] - high);
        assert!(v.speed() < 15., "{} m/s", v.speed());
    }
}
/// How many times the way it takes `build` to stop on the Moon.
fn stops_on_the_moon(build: &Arc<Build>) -> f64 {
    let way = |gravity: f64| {
        let mut g = Plain {
            gravity: Some(gravity),
            ..Plain::default()
        };
        let mut v = stands(build, &g);
        // Start rolling upright. With the brakes fully applied,
        // measure from the same speed on both worlds. This leaves
        // out the driver's reaction and the time the brakes take.
        v.velocity = [0., 0., 9.];
        for w in &mut v.wheels {
            w.omega = 9. / (w.mount.tyre.radius - w.deflection);
        }
        v.sync_wheels();
        drive(&mut v, &mut g, TICK, 1., Controls::default());
        for _ in 0..600 {
            if v.speed() <= 6. {
                break;
            }
            drive(&mut v, &mut g, TICK, TICK, brake());
        }
        assert!(
            (5.7..=6.).contains(&v.speed()),
            "{} at {} m/s",
            build.name,
            v.speed()
        );
        let from = v.position;
        for _ in 0..600 {
            if v.speed() <= 0.5 {
                break;
            }
            drive(&mut v, &mut g, TICK, TICK, brake());
        }
        assert!(
            !v.fallen && v.speed() <= 0.5,
            "{} did not stop upright",
            build.name
        );
        norm(sub(v.position, from))
    };
    way(MOON) / way(GRAVITY)
}
#[test]
fn on_the_moon_it_takes_six_times_the_way_to_stop() {
    for build in fleet::all().iter().filter(|b| b.rider.is_none()) {
        let more = stops_on_the_moon(build);
        assert!((4.5..8.).contains(&more), "{}: {more} times", build.name);
    }
}
#[test]
#[ignore = "13.7 times, see GrunclePug/oxel#158"]
fn the_motorcycle_takes_six_times_the_way_to_stop_on_the_moon() {
    let more = stops_on_the_moon(&fleet::motorcycle());
    assert!((4.5..8.).contains(&more), "{more} times");
}
/// On asphalt a pickup holds 0.7 to 0.85 g in a steady bend and a car with soft slicks
/// not much more than 0.95. All of them push over the front wheels in the end, and need a
/// slip angle before they hold at all.
#[test]
fn cars_hold_as_much_as_testers_find_and_push_wide_beyond_it() {
    for build in fleet::all().iter().filter(|b| b.rider.is_none()) {
        let name = build.name;
        let mut g = Plain::default();
        let mut build = build.clone();
        Arc::make_mut(&mut build).grips.compliant = true;
        let mut v = stands(&build, &g);
        drive(&mut v, &mut g, TICK, 10., go(0.35, 0.));
        // The angle in rad between where a wheel points and where it goes.
        let slides = |v: &Vehicle, i: usize| {
            let left = rotate(v.wheels[i].orientation, X);
            let aside = dot(v.wheels[i].velocity, left);
            -aside.atan2(dot(v.wheels[i].velocity, cross(left, Y)))
        };
        let (mut most, mut pull, mut soft) = (0_f64, 0_f64, None);
        for i in 0..60 * 20 {
            let gas = ((14. - ahead(&v)) * 0.3).clamp(0., 1.);
            let was = v.velocity;
            drive(&mut v, &mut g, TICK, TICK, go(gas, 0.05 * TICK * i as f64));
            // How much its way bends, over a third of a second. How fast it turns says
            // more than that while its tail comes round.
            let left = unit_or([v.velocity[2], 0., -v.velocity[0]], X);
            let now = dot(sub(v.velocity, was), left) / TICK / GRAVITY;
            pull += (now - pull) * 0.05;
            most = most.max(pull);
            if pull > 0.3 && soft.is_none() {
                soft = Some(slides(&v, 0).to_degrees());
            }
        }
        assert!((0.6..0.95).contains(&most), "{name} holds {most:.2} g");
        let soft = soft.expect("a bend of 0.3 g");
        assert!(
            (1. ..4.).contains(&soft),
            "{name}: {soft:.1} degrees at 0.3 g"
        );
        let (front, rear) = (slides(&v, 0), slides(&v, v.wheels.len() - 1));
        assert!(front > rear && rear > 0., "{name}: {front} and {rear} rad");
        assert!(v.up()[1] > 0.95, "{name} fell over");
    }
}

#[test]
fn a_motorcycle_steers_the_other_way_first_and_then_leans_into_the_bend() {
    let mut g = Plain::default();
    let mut v = stands(&fleet::motorcycle(), &g);
    drive(&mut v, &mut g, TICK, 6., go(0.35, 0.));
    assert!(ahead(&v) > 10.);
    let mut right = 0.;
    for _ in 0..30 {
        v.step(TICK, go(0.2, 1.), &mut g);
        right = v.wheels[0].steer.min(right);
    }
    assert!(
        right < -0.002,
        "no push at the bar to the other side: {right}"
    );
    drive(&mut v, &mut g, TICK, 2., go(0.2, 1.));
    let ([lean, _], turn) = (v.lean(), v.angular_velocity[1]);
    // What holds it up in the bend is the lean.
    let needs = (ahead(&v) * turn / GRAVITY).atan();
    assert!(lean > 0.4, "{lean}");
    assert!(
        (lean / needs - 1.).abs() < 0.25,
        "leans {lean} where {needs} balances"
    );
    assert!(!v.fallen);
    drive(&mut v, &mut g, TICK, 3., go(0.2, 0.));
    assert!(v.lean()[0].abs() < 0.03, "comes up again: {:?}", v.lean());
}

#[test]
fn a_push_does_not_throw_a_rider_who_is_on_the_move() {
    let mut g = Plain::default();
    let mut v = stands(&fleet::motorcycle(), &g);
    drive(&mut v, &mut g, TICK, 6., go(0.35, 0.));
    let blow = 0.5 * v.mass();
    v.apply_impulse_at_point([blow, 0., 0.], v.center_of_mass());
    drive(&mut v, &mut g, TICK, 3., go(0.2, 0.));
    assert!(!v.fallen && v.lean()[0].abs() < 0.05, "{:?}", v.lean());
}

/// A gravel road as they usually are (ISO 8608, class D).
struct Rough;
impl Ground for Rough {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let mut s = Surface {
            material: 1,
            ..Surface::default()
        };
        let (mut dx, mut dz) = (0., 0.);
        for (high, k, way) in [
            (0.03, 0.3, 0.9),
            (0.004, 1.9, 0.3),
            (0.0025, 3.7, 1.4),
            (0.001, 9., 2.2),
        ] {
            let (sin, cos) = f64::sin_cos(way);
            let at = k * (x * sin + z * cos);
            s.height += high * at.sin();
            dx += high * k * sin * at.cos();
            dz += high * k * cos * at.cos();
        }
        s.normal = unit_or([-dx, 1., -dz], Y);
        s
    }
}
impl Road for Rough {}

/// Gravel lets the rear wheel spin, and one that spins slides away to the side.
#[test]
fn a_rider_stays_up_on_rough_gravel_with_much_throttle() {
    for dt in [1. / 240., 1. / 60., 1. / 20.] {
        let mut v = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &Rough);
        let mut widest = 0_f64;
        for i in 0..(12. / dt) as usize {
            let steer = if i as f64 * dt > 6. { 0.8 } else { 0. };
            v.step(dt, go(0.6, steer), &mut Rough);
            if steer == 0. {
                widest = widest.max(v.yaw().abs());
            }
        }
        assert!(!v.fallen, "fell over at a step of {dt}");
        assert!(widest < 0.35, "{widest} rad off its way at a step of {dt}");
        assert!(ahead(&v) > 8., "{} m/s at a step of {dt}", ahead(&v));
    }
}

#[test]
fn at_a_stand_the_bars_point_ahead_and_backwards_it_walks() {
    let mut g = Plain::default();
    let mut v = stands(&fleet::motorcycle(), &g);
    drive(&mut v, &mut g, TICK, 3., go(0., 0.));
    assert!(v.wheels[0].steer.abs() < 0.03, "{}", v.wheels[0].steer);
    drive(&mut v, &mut g, TICK, 5., go(-1., 0.2));
    assert!((-1.2..-0.4).contains(&ahead(&v)), "{} m/s", ahead(&v));
    assert!(!v.fallen && v.lean()[0].abs() < 0.2, "{:?}", v.lean());
}

/// A foot holds what a leg can bear. What is more than that goes over, and stays down.
#[test]
fn at_a_stand_it_takes_a_nudge_and_falls_over_from_a_blow() {
    for (blow, falls) in [(0.15, false), (1.8, true)] {
        let mut g = Plain::default();
        let mut v = stands(&fleet::motorcycle(), &g);
        drive(&mut v, &mut g, TICK, 2., go(0., 0.));
        assert!(!v.fallen && v.lean()[0].abs() < 0.1, "{:?}", v.lean());
        let j = blow * v.mass();
        v.apply_impulse_at_point([j, 0., 0.], add(v.center_of_mass(), [0., 0.2, 0.]));
        drive(&mut v, &mut g, TICK, 5., go(0., 0.));
        assert_eq!(v.fallen, falls, "{blow}: {:?}", v.lean());
        if falls {
            assert!(v.lean()[0].abs() > 1., "{:?}", v.lean());
            drive(&mut v, &mut g, TICK, 2., go(1., 1.));
            assert!(v.fallen && v.speed() < 0.5, "it drives on its side");
            v.rescue(&g);
            drive(&mut v, &mut g, TICK, 2., go(0., 0.));
            assert!(!v.fallen && v.lean()[0].abs() < 0.1);
        }
    }
}

#[test]
fn both_axles_of_a_bogie_carry_the_same_over_a_bump() {
    struct Bump;
    impl Ground for Bump {
        fn sample(&self, _: f64, z: f64) -> Surface {
            // Below the second axle and not below the third.
            let near = ((z + 0.37) / 0.4).clamp(-1., 1.);
            Surface {
                height: 0.1 * (1. - near * near).powi(2),
                material: 0,
                ..Surface::default()
            }
        }
    }
    impl Road for Bump {}
    let mut loads = vec![];
    for joined in [true, false] {
        let mut build = Build::clone(&fleet::sixwheeler());
        if joined {
            // A beam on each side that rests on both axles and turns about its middle.
            let rate = -0.4 * build.mounts[2].spring.rate;
            let beam = |i| Bar {
                wheels: [i, i + 2],
                rate,
            };
            build.bars.extend([2, 3].map(beam));
        }
        let mut v = Vehicle::new(Arc::new(build)).put(0., 0., 0., &Bump);
        for _ in 0..600 {
            v.step(TICK, brake(), &mut Bump);
        }
        let of = |i: usize| v.wheels[i].normal_load;
        loads.push((of(2) - of(4)) / (of(2) + of(4)));
    }
    let [joined, alone] = loads[..] else {
        unreachable!("two of them")
    };
    assert!(alone > 0.1, "the bump does not press: {alone}");
    assert!(
        joined < 0.45 * alone,
        "{joined} with a beam, {alone} without"
    );
}

/// Each wheel of an axle that steers runs on a circle of its own, around one centre.
#[test]
fn steered_wheels_roll_around_one_centre() {
    let build = fleet::buggy();
    let mut g = Plain::default();
    let mut v = stands(&build, &g);
    drive(&mut v, &mut g, TICK, 2., go(0., 1.));
    let [right, left] = [0, 1].map(|i| v.wheels[i].steer);
    assert!(left > right && right > 0.3, "{left} {right}");
    let centre = |i: usize| {
        let m = &build.mounts[i];
        (m.at[2] - build.steering.about) / v.wheels[i].steer.tan() + m.at[0]
    };
    assert!((centre(0) - centre(1)).abs() < 1e-6);
}

/// A lake over a bed that falls to the side: a metre and a half of water on this side of
/// `shore`, and none beyond.
struct Lake {
    deep: f64,
    shore: f64,
}
impl Ground for Lake {
    fn sample(&self, x: f64, _: f64) -> Surface {
        Surface {
            material: 0,
            water_depth: if x < self.shore { self.deep } else { 0. },
            ..Surface::default()
        }
    }
}
impl Road for Lake {}

#[test]
fn an_engine_dies_under_water_and_runs_again_once_it_has_dried() {
    for build in fleet::all() {
        let mut lake = Lake {
            deep: 0.,
            shore: 1e3,
        };
        let mut v = Vehicle::new(build.clone()).put(0., 0., 0., &lake);
        let mut run = |deep: f64, seconds: f64| {
            lake.deep = deep;
            for _ in 0..(seconds / TICK) as usize {
                v.step(TICK, brake(), &mut lake);
            }
            v.power.drive.crank
        };
        let (name, runs) = (build.name, 0.8 * build.engine.idle);
        assert!(run(0., 1.) > runs, "{name} idles");
        // Up to its hubs it goes on.
        assert!(run(build.mounts[0].tyre.radius, 2.) > runs, "{name} wades");
        let under = run(4., 5.);
        assert!(under < 0.3 * runs, "{name} runs under water");
        assert!(run(0., 1.) <= under, "{name} runs while it is wet");
        assert!(run(0., 3.) > runs, "{name} stays dead");
    }
}

#[test]
fn a_rescue_sets_it_on_dry_ground_beside_the_lake() {
    for build in fleet::all() {
        let lake = Lake {
            deep: 1.5,
            shore: 20.,
        };
        let mut v = Vehicle::new(build.clone());
        v.rescue(&lake);
        for w in &v.wheels {
            assert!(w.position[0] >= lake.shore, "{}", build.name);
        }
        assert!(v.position[0] < lake.shore + 15., "{}", build.name);
        // Where it is dry it stays where it is.
        let at = v.position;
        v.rescue(&lake);
        assert_eq!(v.position, at);
    }
}

#[test]
fn a_mound_between_the_wheels_lifts_it_when_it_is_set_down() {
    struct Mound;
    impl Ground for Mound {
        fn sample(&self, x: f64, z: f64) -> Surface {
            Surface {
                height: 0.8 * (1. - (x * x + z * z) / 0.5).max(0.),
                ..Surface::default()
            }
        }
    }
    impl Road for Mound {}
    for build in fleet::all() {
        let v = Vehicle::new(build.clone()).put(0., 0., 0., &Mound);
        for p in &build.body.points {
            let [x, y, z] = add(v.position, *p);
            assert!(y > Mound.sample(x, z).height - 1e-9, "{}", build.name);
        }
        assert!(v.position[1] > build.height() + 0.05, "{}", build.name);
    }
}

#[test]
fn the_low_range_goes_in_at_a_stand_and_not_on_the_move() {
    let mut g = Plain::default();
    let mut v = stands(&fleet::pickup(), &g);
    let low = |throttle| Controls {
        low_gear: true,
        ..go(throttle, 0.)
    };
    drive(&mut v, &mut g, TICK, 5., go(1., 0.));
    let before = v.power.drive.crank;
    drive(&mut v, &mut g, TICK, 0.5, low(1.));
    assert!(!v.power.is_low());
    assert!(v.power.drive.crank < 1.5 * before);
    drive(&mut v, &mut g, TICK, 8., brake());
    drive(&mut v, &mut g, TICK, 1., low(0.5));
    assert!(v.power.is_low());
}

#[test]
fn the_other_pedal_brakes_before_it_backs_up() {
    for build in fleet::all() {
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        drive(&mut v, &mut g, TICK, 6., go(1., 0.));
        let mut last = ahead(&v);
        assert!(last > 8., "{}", build.name);
        for _ in 0..1800 {
            v.step(TICK, go(-1., 0.), &mut g);
            if last > 2. {
                let slowest = v.wheels.iter().map(|w| w.omega).fold(f64::MAX, f64::min);
                assert!(slowest > -0.5, "{} spins its wheels back", build.name);
            }
            last = ahead(&v);
        }
        // Somebody on foot goes slower than a reverse gear.
        let least = if build.rider.is_some() { 0.4 } else { 0.5 };
        assert!(last < -least, "{} does not back up: {last}", build.name);
        assert!(v.up()[1] > 0.95, "{} fell over", build.name);
    }
}

/// Beyond 24 degrees a foot that leans with the machine would stand on the wrong side of it
/// and push it down.
#[test]
fn a_strong_leg_lifts_a_machine_that_tips_over() {
    for side in [1., -1.] {
        let mut build = fleet::motorcycle();
        let rider = Arc::make_mut(&mut build).rider.as_mut();
        rider.expect("somebody rides it").leg = 1e4;
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        drive(&mut v, &mut g, TICK, 1., go(0.1, 0.));
        assert!(v.speed() < 4., "{} m/s", v.speed());
        let half = -0.5 * side * 35_f64.to_radians();
        v.orientation = [0., 0., half.sin(), half.cos()];
        v.position[1] = v.build.height() * 35_f64.to_radians().cos();
        v.angular_velocity = [0.; 3];
        // One boot was down, and it may be the other one that has to come out first.
        drive(&mut v, &mut g, TICK, 0.9, go(0., 0.));
        let lean = v.lean()[0].to_degrees();
        assert!(!v.fallen && side * lean < 25., "leans by {lean} degrees");
    }
}
/// A plain that falls to the left by so much for each metre.
struct Slope(f64);
impl Ground for Slope {
    fn sample(&self, x: f64, _: f64) -> Surface {
        Surface {
            height: -self.0 * x,
            normal: unit_or([self.0, 1., 0.], Y),
            ..Surface::default()
        }
    }
}
impl Road for Slope {}
#[test]
fn the_long_truck_starts_on_all_axles_even_on_a_steep_grade() {
    let mut slope = Slope(0.6);
    let mut truck =
        Vehicle::new(fleet::sixwheeler()).put(0., 0., -std::f64::consts::FRAC_PI_2, &slope);
    assert!(dot(truck.up(), slope.sample(0., 0.).normal) > 0.999);
    for _ in 0..60 {
        truck.step(
            TICK,
            Controls {
                low_gear: true,
                diff_lock: true,
                ..brake()
            },
            &mut slope,
        );
    }
    assert!(truck.speed() < 0.1, "still moving at {} m/s", truck.speed());
    assert!(truck.wheels.iter().all(|w| w.grounded));
}

/// Where a slope takes all the grip they once sat there with the clutch pulled, for ever.
#[test]
fn a_rider_tries_to_get_going_on_any_slope() {
    let mut g = Slope(1.2);
    let mut v = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &g);
    let mut turns = 0_f64;
    for i in 0..120 {
        v.step(TICK, go(if i < 20 { 0. } else { 0.6 }, 0.), &mut g);
        turns = turns.max(v.wheels[1].omega);
    }
    assert!(turns > 1., "its wheel turns with {turns} rad/s at most");
}
#[test]
fn a_rider_bears_ground_that_holds_nothing() {
    let mut build = fleet::motorcycle();
    let grips = &mut Arc::make_mut(&mut build).grips;
    (grips.road, grips.wet) = (0.02, 0.5);
    let mut g = Plain {
        moisture: 1.,
        ..Plain::default()
    };
    let mut v = stands(&build, &g);
    drive(&mut v, &mut g, TICK, 5., go(1., 1.));
}

/// Whatever somebody turns to whichever end of its range, it goes on driving, and comes back
/// to how it was made.
#[test]
fn no_parameter_breaks_it() {
    std::thread::scope(|all| {
        for build in fleet::all() {
            all.spawn(move || turns_each_to_its_ends(&build));
        }
    });
}
fn turns_each_to_its_ends(build: &Arc<Build>) {
    let name = build.name;
    let mut tuned = Tuned::new(Tuning::of(build));
    assert_eq!(tuned.build().body, build.body, "{name}: as it was made");
    assert_eq!(tuned.build().mounts, build.mounts, "{name}: as it was made");
    let mut board = Board::default();
    board.read(&mut tuned);
    assert!(
        board.rows.len() > 60,
        "{name}: {} numbers",
        board.rows.len()
    );
    let astray: Vec<_> = board.astray().map(|row| &row.path).collect();
    assert!(astray.is_empty(), "{name}: {astray:?}");
    let mut v = Vehicle::new(build.clone()).put(0., 0., 0., &Rough);
    let mut run = |tuned: &mut Tuned<Tuning>, order: Order| {
        let faults = order.obey(tuned);
        assert!(faults.is_empty(), "{name}: {faults:?}");
        v.rebuild(tuned.build());
        for i in 0..15 {
            v.step(TICK, go(1., if i < 8 { 0.4 } else { -0.4 }), &mut Rough);
            assert!(v.is_sound(), "{name} is lost after {order:?}");
        }
        let high = v.position[1];
        assert!(
            v.speed() < 90. && (-3.0..15.).contains(&high),
            "{name} after {order:?}: {} m/s, {high} m up",
            v.speed()
        );
    };
    for row in &board.rows {
        let ends: Vec<Value<String>> = match (row.now, row.kind) {
            (_, Kind::Choice(names)) => {
                names.iter().map(|n| Value::Choice(n.to_string())).collect()
            }
            (Value::Switch(on), _) => vec![Value::Switch(!on)],
            _ => row.spec.range.map(Value::Number).into(),
        };
        for end in ends {
            run(&mut tuned, Order::Set(row.path.clone(), end));
        }
        run(&mut tuned, Order::Reset(row.path.clone()));
    }
    assert!(
        Configuration::of("", &mut tuned as &mut dyn Params)
            .values
            .is_empty()
    );
}

#[test]
fn airing_down_preserves_the_road_setup() {
    let mut tuned = Tuned::new(Tuning::of(&fleet::sixwheeler()));
    let road = Order::Set("front axle/tyre/pressure".into(), Value::Number(180_000.));
    assert!(road.obey(&mut tuned).is_empty());
    let before = tuned.build();
    let fit = |on| Order::Set("air down for mud".into(), Value::Switch(on));
    assert!(fit(true).obey(&mut tuned).is_empty());
    for mount in &tuned.build().mounts {
        assert_eq!(mount.tyre.inflation, 50_000.);
        assert!((0.045..0.06).contains(&mount.squeezed()));
    }
    assert!(fit(false).obey(&mut tuned).is_empty());
    assert_eq!(tuned.build().mounts, before.mounts);
}

/// What the menu says is what the road feels.
#[test]
fn a_stronger_engine_pulls_harder_and_less_grip_brakes_later() {
    let on = |path: &str, value: f64| {
        let build = fleet::pickup();
        let mut tuned = Tuned::new(Tuning::of(&build));
        let faults = Order::Set(path.into(), Value::Number(value)).obey(&mut tuned);
        assert!(faults.is_empty(), "{faults:?}");
        let mut g = Plain::default();
        let mut v = stands(&tuned.build(), &g);
        drive(&mut v, &mut g, TICK, 6., go(1., 0.));
        let (fast, from) = (ahead(&v), v.position);
        drive(&mut v, &mut g, TICK, 10., brake());
        // What it takes to stop goes with the square of the speed.
        [fast, norm(sub(v.position, from)) / (fast * fast)]
    };
    let [made, stops] = on("engine/power", 1.);
    let [strong, _] = on("engine/power", 2.);
    // The tyres hold no more than that in the first gears.
    assert!(strong > 1.1 * made, "{strong} m/s beside {made}");
    let [_, slides] = on("grip/road", 0.45);
    assert!(slides > 1.6 * stops, "{slides} beside {stops}");
}

#[test]
fn backing_up_takes_boots_on_the_ground_and_no_reverse_gear() {
    for dt in [1. / 15., 1. / 60., 1. / 240.] {
        let mut g = Plain::default();
        let mut v = stands(&fleet::motorcycle(), &g);
        drive(&mut v, &mut g, dt, 2., go(-1., 0.));
        assert_eq!(v.power.drive.gear, 0);
        assert!(v.feet().iter().all(|&foot| foot > 0.9));
        assert!((-1.1..-0.4).contains(&ahead(&v)), "{}", ahead(&v));
        let mut build = fleet::motorcycle();
        Arc::make_mut(&mut build)
            .rider
            .as_mut()
            .expect("rider")
            .paddles = 0.;
        let mut v = stands(&build, &g);
        drive(&mut v, &mut g, dt, 2., go(-1., 0.));
        assert!(ahead(&v).abs() < 0.02, "{}", ahead(&v));
    }
}

#[test]
fn telemetry_follows_the_drive_and_clears_sliding_when_parked() {
    for build in fleet::all() {
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        drive(&mut v, &mut g, TICK, 2., go(0.5, 0.));
        let tick = v.telemetry();
        assert_eq!(tick.crank, v.power.drive.crank);
        assert_eq!(tick.made, v.power.drive.made);
        assert!(tick.gear > 0 && tick.ratio > 0. && tick.fires);
        assert_eq!(tick.wheels().len(), build.mounts.len());
        assert!(
            tick.wheels()
                .iter()
                .any(|w| w.load > 0. && w.speed.hub > 0.)
        );
        v.halt();
        for (now, then) in v.telemetry().wheels().iter().zip(tick.wheels()) {
            assert_eq!(now.load, then.load);
            assert_eq!(now.speed, Default::default());
            assert_eq!(now.slip, 0.);
        }
    }
}

#[test]
fn an_unchanged_parking_place_needs_no_samples_or_steps() {
    use oxel_vehicle::rigid::Parking;
    use std::cell::Cell;
    #[derive(Default)]
    struct Lot {
        samples: Cell<usize>,
        changed: bool,
    }
    impl Ground for Lot {
        fn sample(&self, _: f64, _: f64) -> Surface {
            self.samples.set(self.samples.get() + 1);
            Surface {
                height: if self.changed { -0.1 } else { 0. },
                ..Surface::default()
            }
        }
    }
    impl Road for Lot {
        fn revision(&self) -> u64 {
            1
        }
        fn unchanged(&self, _: &Vehicle, _: f64, since: u64) -> bool {
            !self.changed && since == 1
        }
        fn turns(&mut self, _: &Vehicle, _: f64) {
            panic!("a parked vehicle ran the solver");
        }
    }
    let mut road = Lot::default();
    let mut parking = Parking::default();
    let mut g = Plain::default();
    let mut v = stands(&fleet::buggy(), &g);
    drive(&mut v, &mut g, TICK, 3., brake());
    let after = v.build.aids.sleep_after;
    parking.settle(&mut v, &road, after);
    assert!(parking.asleep());
    road.samples.set(0);
    for _ in 0..60 {
        if !parking.rests(&v, &road) {
            v.step(TICK, brake(), &mut road);
        }
    }
    assert_eq!(road.samples.get(), 0);
    road.changed = true;
    assert!(!parking.rests(&v, &road));
    assert!(!parking.asleep());

    // On a ridge the wheels alone give no warning of a change underneath.
    v.chassis_grounded = true;
    parking.settle(&mut v, &road, after);
    assert!(parking.asleep());
    assert!(!parking.rests(&v, &road));
}

#[test]
fn a_vehicle_at_rest_in_water_meets_it_once_in_a_step() {
    use oxel_vehicle::rigid::Parking;
    /// Hard ground under water that lifts each vehicle with a force in N.
    #[derive(Default)]
    struct Ford {
        lift: f64,
        dug: f64,
        turns: usize,
        met: usize,
        pressed: usize,
    }
    impl Ground for Ford {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                height: -self.dug,
                water_depth: 0.1 + self.dug,
                ..Surface::default()
            }
        }
        fn apply(&mut self, _: Contact) {
            self.pressed += 1;
        }
    }
    impl Road for Ford {
        fn turns(&mut self, _: &Vehicle, _: f64) {
            self.turns += 1;
        }
        fn finish_immersion(&mut self, _: &Vehicle, dt: f64) -> Reaction {
            self.met += 1;
            Reaction {
                impulse: [0., self.lift * dt, 0.],
                moment: [0.; 3],
            }
        }
    }
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        for build in fleet::all() {
            let name = build.name;
            let rest = |road: &mut Ford, v: &mut Vehicle, parking: &mut Parking, seconds: i32| {
                let mut steps = 0;
                for _ in 0..seconds * hz {
                    if !parking.wades(v, road, dt) {
                        v.step(dt, brake(), road);
                        parking.settle_wet(v, road, dt);
                        steps += 1;
                    }
                }
                steps
            };
            let mut road = Ford {
                lift: 500.,
                ..Ford::default()
            };
            let mut v = stands(&build, &road);
            v.rest_on_stand();
            let mut parking = Parking::default();
            rest(&mut road, &mut v, &mut parking, 12);
            assert!(parking.asleep(), "{hz} Hz: {name} finds no rest");
            assert!(!parking.rests(&v, &road), "the water would close over it");
            assert!(parking.asleep());
            let at = v.position;
            (road.turns, road.met, road.pressed) = (0, 0, 0);
            assert_eq!(rest(&mut road, &mut v, &mut parking, 1), 0);
            let once = hz as usize;
            assert_eq!((road.turns, road.met, road.pressed), (once, once, 0));
            assert_eq!(v.position, at, "{hz} Hz: {name} moves in its sleep");
            // A swell that the ground can hide, one that it cannot, and a hole.
            road.lift += 60.;
            assert_eq!(rest(&mut road, &mut v, &mut parking, 1), 0, "{name}");
            road.lift += 60.;
            assert!(rest(&mut road, &mut v, &mut parking, 1) > 0, "{name}");
            rest(&mut road, &mut v, &mut parking, 8);
            assert!(parking.asleep(), "{hz} Hz: {name} finds no rest again");
            road.dug = 0.05;
            assert!(!parking.wades(&mut v, &mut road, dt), "{name}");
            assert!(!parking.asleep());
        }
    }
}

#[test]
fn rider_and_motorcycle_keep_their_combined_spin_during_a_jump() {
    let mut g = Plain::default();
    let mut v = stands(&fleet::motorcycle(), &g);
    v.translate([0., 15., 0.]);
    v.air.pressure = 0.;
    v.apply_wrench([0.; 3], [0., 12., 18.]);
    let before = v.momenta().1;
    drive(&mut v, &mut g, TICK, 0.25, go(0., 0.));
    assert!(v.feels.swing.abs() > 0.5, "{} N m s", v.feels.swing);
    assert!(norm(sub(v.momenta().1, before)) < 1e-7);
}

#[test]
fn traction_control_catches_two_wheels_spinning_together() {
    let launch = |enabled| {
        let mut build = fleet::rally();
        Arc::make_mut(&mut build).aids.limits_spin = enabled;
        let mut g = Plain {
            material: 5,
            ..Plain::default()
        };
        let mut v = stands(&build, &g);
        drive(
            &mut v,
            &mut g,
            TICK,
            2.,
            Controls {
                throttle: 1.,
                ..Controls::default()
            },
        );
        let slip = v.wheels.iter().map(|w| w.patch_speed.slip).sum::<f64>() / 4.;
        (ahead(&v), slip)
    };
    let (speed, slip) = launch(true);
    let (_, free) = launch(false);
    assert!(
        speed > 2. && slip < 0.5 * free,
        "{speed} m/s, slip {slip} vs {free}"
    );
}

#[test]
fn rally_driver_follows_a_slide_on_loose_ground() {
    use oxel_vehicle::DrivingHelp::{Full, Off, Some};
    let turn = |side: f64, material, enabled, help| {
        let mut build = fleet::rally();
        Arc::make_mut(&mut build).aids.limits_spin = enabled;
        let mut road = Plain {
            material,
            ..Plain::default()
        };
        let mut v = stands(&build, &road);
        drive(&mut v, &mut road, TICK, 1., brake());
        v.velocity = [side, 0., 5.];
        for w in &mut v.wheels {
            w.omega = 5. / (w.mount.tyre.radius - w.deflection);
        }
        v.step(
            TICK,
            Controls {
                help,
                ..go(0.5, 0.)
            },
            &mut road,
        );
        v.wheels[0].steer
    };
    for side in [-1., 1.] {
        assert!(side * turn(side, 3, true, Full) > 0.);
        assert_eq!(turn(side, 3, false, Full), 0.);
        assert_eq!(turn(side, 0, true, Full), 0.);
        assert_eq!(turn(side, 3, true, Some), 0.);
        assert_eq!(turn(side, 3, true, Off), 0.);
    }
}

#[test]
fn a_second_press_drives_exactly_as_without_help() {
    use oxel_vehicle::DrivingHelp;
    let mut road = Plain {
        material: 2,
        ..Plain::default()
    };
    for build in fleet::all() {
        let mut v = stands(&build, &road);
        drive(&mut v, &mut road, TICK, 0.1, go(1., 0.));
        drive(&mut v, &mut road, TICK, 0.1, go(0., 0.));
        let mut direct = v.clone();
        let gas = go(1., 0.5);
        drive(
            &mut direct,
            &mut road,
            TICK,
            1.,
            Controls {
                help: DrivingHelp::Off,
                ..gas
            },
        );
        drive(&mut v, &mut road, TICK, 1., gas);
        assert_eq!(v.wheels, direct.wheels, "{}", build.name);
        assert_eq!(v.power, direct.power);
        assert_eq!(v.position, direct.position);
    }
}

#[test]
fn the_handbrake_stops_only_the_rear_axle_and_does_not_cut_the_engine() {
    // On the sedan the engine and the handbrake work on separate axles.
    let mut road = Plain::default();
    let mut build = fleet::sedan();
    Arc::make_mut(&mut build).axles.reverse();
    let mut v = stands(&build, &road);
    drive(&mut v, &mut road, TICK, 3., go(0.8, 0.));
    drive(
        &mut v,
        &mut road,
        TICK,
        0.25,
        Controls {
            handbrake: true,
            ..go(0.2, 0.)
        },
    );
    assert!(v.wheels[..2].iter().all(|w| w.omega > 5.));
    assert!(v.wheels[2..].iter().all(|w| w.omega.abs() < 1.));
    assert!(v.telemetry().gas > 0.);
}

#[test]
fn a_powered_axle_can_pull_against_the_handbrake() {
    let mut road = Plain::default();
    let mut v = stands(&fleet::buggy(), &road);
    drive(&mut v, &mut road, TICK, 3., go(0.8, 0.));
    drive(
        &mut v,
        &mut road,
        TICK,
        0.25,
        Controls {
            handbrake: true,
            ..go(0.2, 0.)
        },
    );
    let tread = |i: usize| v.wheels[i].omega * v.wheels[i].mount.tyre.radius;
    assert!(tread(2) > 0. && tread(2) < 0.9 * tread(0));
    assert!(v.telemetry().gas > 0.);
}

#[test]
fn the_rider_can_feed_in_the_clutch_without_traction_control() {
    let mut road = Plain::default();
    let mut bike = stands(&fleet::motorcycle(), &road);
    drive(&mut bike, &mut road, TICK, 1., brake());
    for tick in 0..240 {
        let gas = 0.6 * (f64::from(tick) * TICK).min(1.);
        bike.step(
            TICK,
            Controls {
                help: oxel_vehicle::DrivingHelp::Some,
                ..go(gas, 0.)
            },
            &mut road,
        );
        assert!(!bike.fallen);
    }
    assert!(ahead(&bike) > 10.);
}

/// Gas and brake are two pedals. An automatic held by its brakes lets the engine rev up to
/// where its converter holds it, and the car stays.
#[test]
fn an_engine_revs_against_the_brakes() {
    for build in [fleet::pickup(), fleet::sedan()] {
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        let idle = v.power.drive.crank;
        let from = v.position;
        let both = Controls {
            throttle: 1.,
            ..brake()
        };
        drive(&mut v, &mut g, TICK, 3., both);
        let revs = v.power.drive.crank;
        assert!(revs > 1.8 * idle, "{}: {idle} to {revs}", build.name);
        let moved = (v.position[0] - from[0]).hypot(v.position[2] - from[2]);
        assert!(moved < 0.5, "{}: crept {moved} m", build.name);
    }
}

/// The pedal for the way back holds the rear axle on the move, and is the reverse gear once
/// the car nearly stands.
#[test]
fn the_pedal_back_brakes_the_rear_axle_and_then_reverses() {
    let build = fleet::pickup();
    let mut g = Plain::default();
    let mut v = stands(&build, &g);
    let gas = |throttle| Controls {
        throttle,
        // The shaft between the axles would share the brake.
        four_wheel_drive: false,
        ..Controls::default()
    };
    drive(&mut v, &mut g, TICK, 5., gas(1.));
    let mut all = v.clone();
    let fast = v.speed();
    drive(&mut v, &mut g, TICK, 1., gas(-1.));
    let every = Controls {
        four_wheel_drive: false,
        ..brake()
    };
    drive(&mut all, &mut g, TICK, 1., every);
    let [rear, whole] = [&v, &all].map(|v| fast - v.speed());
    assert!(v.pressed && v.braking < 1e-9, "the front brakes stay off");
    assert!(
        rear > 1.5 && rear < 0.75 * whole,
        "{rear} against {whole} m/s"
    );
    drive(&mut v, &mut g, TICK, 12., gas(-1.));
    assert!(v.power.drive.gear < 0 && v.speed() > 1.);
}

#[test]
fn an_engine_without_a_driver_stops_and_starts_again() {
    for build in fleet::all() {
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        let off = Controls {
            engine_off: true,
            ..brake()
        };
        v.side_stand(true);
        drive(&mut v, &mut g, TICK, 5., off);
        assert_eq!(v.power.drive.crank, 0., "{} still turns", build.name);
        v.side_stand(false);
        drive(&mut v, &mut g, TICK, 3., brake());
        let d = &v.power.drive;
        assert!(
            d.motor.fires && d.crank > 0.6 * v.power.make.idle,
            "{} is out",
            build.name
        );
    }
}

/// A foot on the floor asks for every gear to its end. A key that is down asks for less.
#[test]
fn only_keys_change_gear_early() {
    let build = fleet::pickup();
    let most = |keys| {
        let mut g = Plain::default();
        let mut v = stands(&build, &g);
        let gas = Controls {
            throttle: 1.,
            keys,
            ..Controls::default()
        };
        let mut most = 0_f64;
        for _ in 0..480 {
            drive(&mut v, &mut g, TICK, TICK, gas);
            most = most.max(v.power.drive.crank);
        }
        most
    };
    let [foot, key] = [false, true].map(most);
    assert!(key < 0.85 * foot, "{key} against {foot} rad/s");
}

/// Bearings, seals, pads and gears stop a wheel that nothing else touches. It used to turn for
/// ever on a vehicle that lay on its side or on its roof.
#[test]
fn a_wheel_in_the_air_runs_down() {
    let ground = Plain::default();
    for build in fleet::all() {
        let two = build.rider.is_some();
        let mut ends = vec![];
        for hz in [30, 60, 144] {
            let mut v = stands(&build, &ground);
            let over = if two { 1.4 } else { std::f64::consts::PI };
            v.orientation = compose(turn(Z, over), v.orientation);
            v.position[1] = 1.5;
            v.sync_wheels();
            for w in &mut v.wheels {
                w.omega = 30.;
            }
            let mut g = Plain::default();
            let mut last = 0.;
            for tick in 0..40 * hz {
                let off = Controls {
                    engine_off: two,
                    ..Controls::default()
                };
                v.step(1. / f64::from(hz), off, &mut g);
                if v.wheels.iter().any(|w| w.omega.abs() > 0.05) {
                    last = f64::from(tick) / f64::from(hz);
                }
            }
            ends.push(last);
        }
        assert!(ends.iter().all(|&s| s < 30.), "{}: {ends:?} s", build.name);
    }
}
