//! What the rider's hands pass on to the machine.
use super::*;

/// A spinning tread can easily outrun the bike while the crank is
/// still pulling in top gear. The wrist goes on opening all the same.
#[test]
fn a_fast_rear_wheel_cannot_close_the_throttle() {
    let mut road = Plain::default();
    let mut v = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
    v.velocity = scale(v.forward(), 32.);
    v.wheels[0].omega = 32. / v.wheels[0].mount.tyre.radius;
    let spin = 166.;
    v.wheels[1].omega = spin;
    v.power.drive.gear = 6;
    v.power.drive.crank = spin * v.build.gears.ratio(6, false);
    assert!(v.power.drive.crank < v.build.engine.limit);
    v.sync_wheels();
    let wrist = v.build.rider.as_ref().unwrap().ways.hand.wrist;
    v.step(1. / 240., go(0.7, 0.), &mut road);
    assert!((v.telemetry().gas - wrist / 240.).abs() < 1e-9);
}

#[test]
fn a_rider_has_neither_a_wheel_governor_nor_a_brake_delay() {
    for build in [fleet::motorcycle(), fleet::pickup()] {
        let mut tuned = Tuned::new(Tuning::of(&build));
        let mut board = Board::default();
        board.read(&mut tuned);
        let has = |path| board.rows.iter().any(|row| row.path == path);
        assert!(has("engine/speed limit"));
        assert_eq!(has("engine/top speed"), build.rider.is_none());
        assert_eq!(has("driver aids/brake delay"), build.rider.is_none());
        if build.rider.is_none() {
            let top = Order::Set("engine/top speed".into(), Value::Number(40.));
            let delay = Order::Set("driver aids/brake delay".into(), Value::Number(0.2));
            assert!(top.obey(&mut tuned).is_empty());
            assert!(delay.obey(&mut tuned).is_empty());
            let changed = tuned.build();
            assert_eq!(changed.governed, 40.);
            assert_eq!(changed.aids.bites, 0.2);
        }
    }
}
