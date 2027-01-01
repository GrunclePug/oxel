use super::*;
use oxel_systems::ground::{Ground, Surface};

pub(super) struct Flat;
impl Ground for Flat {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
}
impl Road for Flat {}

pub(super) fn brake() -> Controls {
    Controls {
        brake: true,
        ..Controls::default()
    }
}

pub(super) fn on_the_level(speed: f64) -> (Vehicle, Rider, Ride) {
    let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &Flat);
    v.roll_at(speed);
    let r = v.build.rider.unwrap();
    let falls = v.topples(v.gravity);
    let ride = Ride::feel(&mut v, &r, &Flat, 1. / 240., &falls);
    (v, r, ride)
}

#[test]
fn aim_between_crests_for_the_load_that_even_full_drive_cannot_take_away() {
    let (mut v, r, mut ride) = on_the_level(0.);
    let weight = ride.mass * ride.g;
    let base = ride.a + ride.b;
    let nose = weight * ride.b / base;
    // The front just lost contact. Pick a rear grip at which the
    // greatest drive leaves a known normal reaction at the front.
    v.wheels[0].normal_load = 0.;
    ride.front.load = nose;
    v.feels.gas = 1.;
    for share in [0., 0.5, 1.] {
        let load = share * r.ways.bars.needs * nose;
        let thrust = (ride.b * weight - base * load) / ride.height();
        ride.rear.grip = thrust / (weight - load);
        assert!((ride.purchase(&v, &r, false) - share).abs() < 1e-12);
        assert_eq!(ride.purchase(&v, &r, true), 0.);
    }
}

#[test]
fn grip_alone_cannot_lift_the_front_between_crests() {
    let (mut v, r, mut ride) = on_the_level(12.);
    v.wheels[0].normal_load = 0.;
    let nose = ride.mass * ride.g * ride.b;
    ride.front.load = nose / (ride.a + ride.b);
    ride.rear.grip = 2. * ride.b / ride.height();
    assert_eq!(ride.purchase(&v, &r, false), 1.);
    // If the turn already uses the returning grip, none is spare.
    ride.bank = 0.5;
    ride.front.grip = 0.1;
    assert_eq!(ride.purchase(&v, &r, false), 0.);
    ride.bank = 0.;
    // Let the axle and excess spin each supply half the
    // impulse to unload the fork over one bar movement.
    let rear = &mut v.wheels[1];
    let radius = rear.mount.tyre.radius - rear.deflection;
    let torque = 0.5 * radius * nose / ride.height();
    v.power.pull.torque = torque;
    rear.omega += torque * r.ways.bars.feels / rear.inertia();
    assert!(ride.purchase(&v, &r, false) < 1e-12);
}

#[test]
fn a_gap_cannot_give_more_steering_than_the_fork_just_carried() {
    let (mut v, r, mut ride) = on_the_level(0.);
    let nose = ride.mass * ride.g * ride.b / (ride.a + ride.b);
    v.wheels[0].normal_load = 0.;
    ride.front.load = 0.5 * r.ways.bars.needs * nose;
    ride.rear.grip = 0.5 * ride.b / ride.height();
    assert!((ride.purchase(&v, &r, false) - 0.5).abs() < 1e-12);
    ride.drive = ride.mass * ride.g * ride.b / ride.height();
    assert!(ride.purchase(&v, &r, false) < 1e-12);
}

#[test]
fn a_heavy_landing_can_leave_load_for_steering() {
    let (mut v, r, mut ride) = on_the_level(0.);
    let weight = ride.mass * ride.g;
    let nose = weight * ride.b / (ride.a + ride.b);
    let limit = weight * ride.b / ride.height();
    // Both tyres strike together. Lift-off would require the
    // torque corresponding to the whole load at this instant.
    ride.front.load = 0.;
    for multiple in [1., 2., 4.] {
        let front = 0.5 * r.ways.bars.needs * nose * multiple;
        v.wheels[0].normal_load = front;
        v.wheels[1].normal_load = multiple * weight - front;
        ride.drive = 0.5 * multiple * limit;
        assert!((ride.purchase(&v, &r, true) - 0.5).abs() < 1e-12);
        assert_eq!(ride.purchase(&v, &r, false), 0.);
        ride.drive = 1.01 * multiple * limit;
        assert_eq!(ride.purchase(&v, &r, true), 0.);
    }
    ride.drive = 0.;
    v.wheels[0].normal_load = 0.;
    assert_eq!(ride.purchase(&v, &r, true), 0.);
}

#[test]
fn a_front_brake_can_spend_the_entire_forecast_but_never_the_measured_load() {
    let (mut v, r, mut ride) = on_the_level(0.);
    let nose = ride.mass * ride.g * ride.b / (ride.a + ride.b);
    ride.front.load = r.ways.bars.needs * nose;
    ride.front.grip = 0.5;
    ride.rear.grip = 0.5 * ride.b / ride.height();
    let wheel = &mut v.wheels[0];
    wheel.normal_load = 0.;
    let full = wheel.mount.brake / (wheel.mount.tyre.radius - wheel.deflection);
    for available in [0_f64, 0.5, 1.] {
        let brake = (1. - available * available).sqrt() * ride.front.grip * ride.front.load;
        v.braking = brake / full;
        assert!((ride.purchase(&v, &r, false) - available).abs() < 1e-10);
    }
    v.braking = 1.;
    v.wheels[0].normal_load = nose;
    assert_eq!(ride.purchase(&v, &r, false), 1.);
}

#[test]
fn trim_follows_the_rear_patch_as_it_rolls_back_under_the_mass() {
    let (mut v, r, mut ride) = on_the_level(12.);
    v.wheels[0].normal_load = 0.;
    ride.front.load = 0.;
    ride.leg = 0.;
    ride.rear.load = 0.5 * ride.mass * ride.g;
    ride.rear.slip = ride.v;
    ride.across = 1.;
    let [drift, _, course] = ride.trim(&v, &r, 0., &intent::Slide::default());
    // A unit impulse changes translation, roll and yaw together.
    let mobility =
        ride.mass.recip() + ride.height().powi(2) / ride.roll + ride.b.powi(2) / ride.yaw;
    let expected = (-0.5 * ride.time() * ride.rear.stiff(ride.v) * mobility).exp();
    assert!((expected - drift).abs() < 1e-10);
    assert!((expected - ride.v * course.tan()).abs() < 1e-10);
}

#[test]
fn either_contact_can_be_the_one_that_frees_the_roll() {
    let (mut v, r, mut ride) = on_the_level(12.);
    ride.leg = 0.;
    ride.across = 1.;
    let normal = 0.5 * ride.mass * ride.g;
    ride.front.load = normal;
    ride.rear.load = normal;
    let mut residual = |front: f64, rear: f64| {
        v.wheels[0].normal_load = front * normal;
        v.wheels[1].normal_load = rear * normal;
        ride.trim(&v, &r, 0., &intent::Slide::default())[0]
    };
    let free = residual(0., 1.);
    let held = residual(1., 1.);
    assert!(free < held);
    assert_eq!(free, residual(1., 0.));
    // Half support gives the arithmetic mean of the two
    // decay rates, so the geometric mean of the residuals.
    let half = (free * held).sqrt();
    for (a, b) in [(0.5, 1.), (1., 0.5), (0.5, 0.5)] {
        assert!((residual(a, b) - half).abs() < 1e-10);
    }
}
