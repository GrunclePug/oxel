//! The pickup with the engine and gearbox of `oxel_vehicle::burn`.
use oxel_systems::ground::{Ground, Surface};
use oxel_vehicle::{Controls, Road, Vehicle};

struct Street;
impl Ground for Street {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
}
impl Road for Street {}
fn truck() -> Vehicle {
    Vehicle::spawn(0., 0., 0., &Street)
}
fn run(v: &mut Vehicle, seconds: f64, throttle: f64) -> i32 {
    let mut top = 0;
    for _ in 0..(seconds * 60.) as usize {
        let controls = Controls {
            throttle,
            ..Controls::default()
        };
        v.step(1. / 60., controls, &mut Street);
        let gear = v.power.drive.gear;
        top = if gear.abs() > top { gear.abs() } else { top };
    }
    top
}
fn gear(v: &Vehicle) -> i32 {
    v.power.drive.gear
}

#[test]
fn it_stands_still_until_somebody_presses_the_pedal() {
    let mut v = truck();
    run(&mut v, 5., 0.);
    let from = v.position;
    run(&mut v, 20., 0.);
    let moved = (v.position[0] - from[0]).hypot(v.position[2] - from[2]);
    assert!(
        moved < 1e-3 && gear(&v) == 0,
        "{moved} m in gear {}",
        gear(&v)
    );
}

#[test]
fn it_shifts_up_brakes_with_the_engine_and_lets_go() {
    let mut v = truck();
    let top = run(&mut v, 12., 1.);
    let fast = v.speed();
    assert!(
        top >= 3 && (25. ..45.).contains(&fast),
        "gear {top}, {fast} m/s"
    );
    let drive = v.power.drive;
    assert!(
        (250. ..620.).contains(&drive.crank),
        "{} rad/s",
        drive.crank
    );

    // Off the pedal no fuel flows. The engine still slows the car.
    run(&mut v, 1., 0.);
    assert_eq!(v.power.drive.made.fuel, 0.);
    let was = v.speed();
    run(&mut v, 4., 0.);
    // 43 N m at 2000 rev/min in sixth gear give 0.1, the tyres as much, and the
    // air at 35 m/s 0.55.
    let slows = (was - v.speed()) / 4.;
    assert!((0.6..0.9).contains(&slows), "{slows} m/s2");

    let mut v = truck();
    run(&mut v, 2., 1.);
    run(&mut v, 90., 0.);
    let idle = v.power.drive;
    assert!(
        gear(&v) == 0 && (idle.crank - 62.8).abs() < 5.,
        "{}",
        idle.crank
    );
}

/// A road that falls by 20 %.
struct Hill;
impl Ground for Hill {
    fn sample(&self, _: f64, z: f64) -> Surface {
        let long = 1.04_f64.sqrt();
        Surface {
            height: -0.2 * z,
            normal: [0., 1. / long, 0.2 / long],
            ..Surface::default()
        }
    }
}
impl Road for Hill {}

#[test]
fn the_low_range_keeps_its_gear_and_holds_it_back_downhill() {
    let [high, low] = [false, true].map(|low_gear| {
        let mut v = Vehicle::spawn(0., 0., 0., &Hill);
        for i in 0..60 * 12 {
            let controls = Controls {
                throttle: if i < 60 { 0.5 } else { 0. },
                low_gear,
                ..Controls::default()
            };
            v.step(1. / 60., controls, &mut Hill);
        }
        v.speed()
    });
    assert!(low < 10. && high > 15., "{low} and {high} m/s");
}

#[test]
fn it_backs_up() {
    let mut v = truck();
    run(&mut v, 3., -0.5);
    assert!(gear(&v) == -1 && v.velocity[2] < -1., "{:?}", v.velocity);
}

#[test]
fn a_rescue_keeps_its_engine() {
    let mut v = truck();
    run(&mut v, 1., 1.);
    let was = v.power.clone();
    v.rescue(&Street);
    assert!(was.drive.gear == 1 && v.power == was);
}
