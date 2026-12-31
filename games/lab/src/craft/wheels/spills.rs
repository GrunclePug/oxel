use super::*;
use glam::{DQuat, DVec3};
use oxel_ground::{Column, Location};
use oxel_walker::{Person, skeleton::Joint};

#[test]
fn a_crash_releases_the_drawn_rider_with_their_incoming_velocity() {
    for hz in [30, 60, 144] {
        let mut world = Domain::new_empty(|_| Column::default());
        let mut bike = Rolls::new(&models::MOTORCYCLE, 8);
        bike.place(&mut world, Location::ZERO, 0.3);
        let dt = 1. / f64::from(hz);
        let at = bike.at();
        let incoming = DVec3::new(3., -0.2, 13.);
        let spin = DVec3::new(0.37, 0.22, -0.18);
        bike.with.velocity = incoming.to_array();
        bike.with.angular_velocity = spin.to_array();
        bike.with.sync_wheels();
        bike.steer(Some(&Helm::default()), dt);
        bike.act(&mut world, dt);
        let point = DVec3::from(bike.with.position)
            + DQuat::from_array(bike.with.orientation) * DVec3::new(0., -0.48, 0.8);
        bike.with
            .apply_impulse_at_point([-260., 380., -1600.], point.to_array());
        let pose = bike.kind.rig().driver(&bike.with, at, bike.kind.sits);
        let root = pose
            .place
            .translated(pose.joints[Joint::Pelvis as usize].at);
        let speed = incoming + spin.cross(DVec3::from(root.relative_to(at)));
        let event = bike.spill().expect("impact");
        assert_eq!(event.pose, pose);
        assert_eq!(event.spin, spin.to_array());
        assert!(speed.distance(DVec3::from(event.velocity)) < 1e-8);
        let mut person = Person::new(Location::ZERO, 0.);
        event.land(&mut person);
        assert!(person.lies());
        assert!(DVec3::from(person.hips().relative_to(root)).length() < 1e-6);
        assert!(speed.distance(DVec3::from(person.velocity())) < 1e-6);
        assert!(bike.spill().is_none());
        assert!(bike.with.stand_shoe().is_none());
        assert!((bike.with.mass() - 204.).abs() < 1e-6);
    }
}

#[test]
fn a_side_blow_that_rolls_the_frame_out_from_under_the_rider_ejects_them() {
    for hz in [30, 60, 144] {
        let mut bike = Vehicle::new(models::MOTORCYCLE.build());
        bike.velocity = [0., 0., 15.];
        bike.sync_wheels();
        let mut impact = oxel_walker::motorcycle::Impact::default();
        impact.begin(&bike);
        // At speed the guard catches on one side and the bar on
        // the other. Each blow is 500 N s, one metre apart.
        bike.apply_wrench([0.; 3], [0., 0., 500.]);
        assert!(bike.angular_velocity[2].abs() > 2.);
        let spill = impact.release(Location::ZERO, &mut bike, 1. / f64::from(hz));
        assert!(
            spill.is_some(),
            "{hz} Hz: spin {:?}, velocity {:?}",
            bike.angular_velocity,
            bike.velocity
        );
    }
}

#[test]
fn the_falling_pelvis_keeps_its_speed_across_the_saddle() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut bike = Vehicle::new(models::MOTORCYCLE.build());
        bike.velocity = [0., 0., 6.];
        bike.sync_wheels();
        let mut impact = oxel_walker::motorcycle::Impact::default();
        impact.begin(&bike);
        bike.stance.as_mut().unwrap().shift += 0.36 * dt;
        assert!(impact.release(Location::ZERO, &mut bike, dt).is_none());
        impact.begin(&bike);
        bike.velocity[2] = 0.;
        let rider = impact
            .release(Location::ZERO, &mut bike, dt)
            .expect("hard impact");
        assert!(
            (rider.velocity[0] - 0.36).abs() < 1e-8,
            "{hz} Hz {:?}",
            rider.velocity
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
