use super::*;
use glam::DVec3;
use oxel_ground::{Location, Road};
use oxel_vehicle::Controls;
use oxel_walker::{Person, motorcycle::Impact, skeleton::Joint};

struct Level;
impl Ground for Level {
    fn sample(&self, _: f64, _: f64) -> oxel_ground::systems::ground::Surface {
        Default::default()
    }
}
impl Road for Level {}

/// Ride along, take the blow, and go on as the game does until they come off.
/// What the bike did at each step is what the arms and legs have to hold.
fn struck(
    hz: u32,
    speed: f64,
    blow: impl Fn(&mut Vehicle),
) -> Option<(f64, oxel_walker::motorcycle::Spill, Vehicle)> {
    let dt = 1. / f64::from(hz);
    let mut v = Vehicle::new(models::MOTORCYCLE.build()).put(0., 0., 0., &Level);
    v.velocity = [0., 0., speed];
    for w in &mut v.wheels {
        w.omega = speed / w.mount.tyre.radius;
    }
    v.sync_wheels();
    let mut impact = Impact::default();
    for tick in 0..hz * 3 / 2 {
        impact.begin(&v);
        if tick == hz / 2 {
            blow(&mut v);
        }
        v.step(dt, Controls::default(), &mut Level);
        let after = f64::from(tick) * dt - 0.5;
        if let Some(spill) = impact.release(Location::ZERO, &mut v, dt) {
            return Some((after, spill, v));
        }
    }
    None
}

/// The bars stop, the rider does not: they go over them with what is left of their speed.
#[test]
fn a_crash_sends_the_rider_over_the_bars_at_nearly_their_own_speed() {
    for hz in [30, 60, 144] {
        for speed in [8., 13., 20.] {
            let (after, spill, bike) = struck(hz, speed, |v| {
                let stops = -v.mass() * v.velocity[2];
                let middle = v.center_of_mass();
                v.apply_impulse_at_point([0., 0., stops], middle);
            })
            .unwrap_or_else(|| panic!("{hz} Hz, {speed} m/s: still in the saddle"));
            let flies = spill.velocity[2];
            assert!((0. ..0.25).contains(&after), "{hz} Hz, {speed}: {after} s");
            assert!(
                flies > 0.6 * speed && flies < 1.02 * speed,
                "{hz} Hz, {speed} m/s: they leave with {flies}"
            );
            let root = spill
                .pose
                .place
                .translated(spill.pose.joints[Joint::Pelvis as usize].at);
            let (velocity, mut person) = (spill.velocity, Person::new(Location::ZERO, 0.));
            spill.land(&mut person);
            assert!(person.lies());
            assert!(DVec3::from(person.hips().relative_to(root)).length() < 1e-6);
            assert!((DVec3::from(velocity) - DVec3::from(person.velocity())).length() < 1e-6);
            assert!(bike.stand_shoe().is_none());
            assert!((bike.mass() - 204.).abs() < 1e-6);
        }
    }
}

/// At speed the guard catches on one side and the bar on the other. Each blow is 500 N s,
/// one metre apart. The bike goes down, and nobody stays on it as it slides.
#[test]
fn a_side_blow_that_rolls_the_frame_out_from_under_the_rider_ejects_them() {
    for hz in [30, 60, 144] {
        let off = struck(hz, 15., |v| v.apply_wrench([0.; 3], [0., 0., 500.]));
        let (after, spill, _) = off.unwrap_or_else(|| panic!("{hz} Hz: still in the saddle"));
        assert!(after < 1., "{hz} Hz: {after} s");
        let on = DVec3::from(spill.velocity);
        assert!(
            (10. ..17.).contains(&on.z) && on.x.abs() < 6.,
            "{hz} Hz: {on}"
        );
    }
}

#[test]
fn emergency_braking_and_a_kerb_are_not_a_crash() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut v = Vehicle::new(models::MOTORCYCLE.build());
        let mut impact = oxel_walker::motorcycle::Impact::default();
        v.velocity = [0., 0., 19.];
        for step in 0..2 * hz {
            impact.begin(&v);
            v.velocity[2] = (v.velocity[2] - 10. * dt).max(0.);
            v.velocity[1] = if step == hz / 2 { 1.8 } else { 0. };
            assert!(impact.release(Location::ZERO, &mut v, dt).is_none());
        }
    }
}
