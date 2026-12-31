//! On the rail on the way back in. On the way out, keep the same seat
//! and grip as the host, up to the instant of release.
use glam::{DQuat, DVec3, dvec3};
use oxel_boat::Boat;
use oxel_ground::Location;
pub(super) use oxel_server::crew::seated::{passenger, riding, row, rowing};
use oxel_walker::{seat::sit, skeleton::Pose};
use std::f64::consts::PI;

const SIDES: [f64; 2] = [1., -1.];

/// Hang vertically even off a capsized hull. Pull up first, then pivot on
/// the gunwale, bringing one boot over at a time before settling on the thwart.
pub(super) fn hang(
    boat: &Boat,
    side: f64,
    hips: Location,
    climb: f64,
    passenger: Option<usize>,
) -> Pose {
    let s = boat.skiff().expect("boarding a skiff");
    let hull = boat.pose();
    let (hip, facing, mut seat) = if let Some(i) = passenger {
        let hip = s.passenger(i).expect("seat");
        (hip, hull.turn, riding(s, hip))
    } else {
        (s.hip(), hull.turn * DQuat::from_rotation_y(PI), rowing(s))
    };
    let rail = DVec3::from(hull.place(s.rail_at(side, hip.z)).relative_to(hips));
    let aboard = DVec3::from(hull.place(hip).relative_to(hips));
    let along = hull.turn * DVec3::Z;
    // When hanging directly below the rail, look across the beam.
    let mut toward = dvec3(rail.x, 0., rail.z);
    if toward.length_squared() < 0.05_f64.powi(2) {
        toward = (along.cross(DVec3::Y) * side).normalize_or(-DVec3::X * side);
    }
    let inward = DQuat::from_rotation_y(toward.x.atan2(toward.z));
    let stage = |start: f64, end: f64| {
        let t = ((climb - start) / (end - start)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let pull = stage(0., 0.5);
    let settle = stage(0.55, 1.);
    let turn = inward.slerp(facing, stage(0.38, 0.9));
    let perch = rail + DVec3::Y * 0.19;
    let at = (perch * pull).lerp(aboard, settle);
    let let_go = stage(0.35, 0.85);
    seat.leans[0] = (0.1 + 0.63 * pull) * (1. - let_go) + seat.leans[0] * let_go;
    let left = along * along.dot(inward * DVec3::X).signum();
    for (i, hand) in SIDES.into_iter().enumerate() {
        let grasp = turn.inverse() * (rail + left * (hand * 0.22) - at);
        seat.hands[i] = grasp.lerp(seat.hands[i], let_go);
        seat.palms[i] = DVec3::NEG_Y.lerp(seat.palms[i], let_go);
        let lead = 0.12 * hand * side;
        let lift = stage(0.2 + lead, 0.56 + lead);
        let land = stage(0.57 + lead, 0.88 + lead);
        let foot = dvec3(hand * 0.14, -0.98, -0.08);
        let over = rail + left * (hand * 0.14) + DVec3::Y * 0.09;
        let boot = (inward * foot)
            .lerp(over, lift)
            .lerp(aboard + facing * seat.feet[i], land);
        seat.feet[i] = turn.inverse() * (boot - at);
        seat.toes[i] = 0.7 * (1. - lift);
    }
    sit(hips.translated(at.to_array()), turn, &seat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_boat::{
        body::Sea,
        skiff::{Design, Orders},
    };
    use oxel_walker::skeleton::Joint;

    #[test]
    fn both_hands_hold_the_grips_all_the_way_through_a_stroke() {
        for row in [[true, true], [true, false]] {
            let mut boat = Design::example().launch(Location::ZERO, 0.4);
            boat.crew(Orders {
                row,
                ..Orders::default()
            });
            for _ in 0..135 {
                let seat = rowing(boat.skiff().expect("skiff"));
                assert!(seat.gaps().into_iter().all(|gap| gap < 0.002));
                boat.vessel.step(&Sea::default(), 1. / 60.);
            }
        }
    }

    #[test]
    fn from_either_rail_into_each_seat() {
        let boat = Design::example().launch(Location::ZERO, 1.2);
        let hull = boat.pose();
        let s = boat.skiff().expect("skiff");
        for side in SIDES {
            for place in [None, Some(0), Some(1)] {
                let hip = place.map_or_else(|| s.hip(), |i| s.passenger(i).expect("seat"));
                let rail = hull.place(s.rail_at(side, hip.z));
                let hips = rail.translated([0., -0.78, 0.]);
                let start = hang(&boat, side, hips, 0., place);
                let chest = DQuat::from_array(start.joints[Joint::Chest as usize].turn);
                assert!((chest * DVec3::Z).dot(hull.turn * DVec3::X) * side < -0.95);
                for (i, joint) in [Joint::HandL, Joint::HandR].into_iter().enumerate() {
                    let wrist = DVec3::from(start.joints[joint as usize].at);
                    let grip = DVec3::from(rail.relative_to(hips))
                        + hull.turn * DVec3::Z * (0.22 * side * SIDES[i]);
                    assert!(wrist.distance(grip) < 0.1);
                }
                for step in 1..20 {
                    let pose = hang(&boat, side, hips, f64::from(step) / 20., place);
                    assert!(
                        pose.joints
                            .iter()
                            .all(|j| DQuat::from_array(j.turn).is_normalized())
                    );
                }
                let seated = place.map_or_else(|| row(&boat), |_| passenger(&boat, hip));
                let end = hang(&boat, side, hips, 1., place);
                assert!(DVec3::from(end.place.relative_to(seated.place)).length() < 1e-6);
                for (a, b) in end.joints.iter().zip(seated.joints) {
                    assert!(DVec3::from(a.at).distance(DVec3::from(b.at)) < 1e-6);
                }
            }
        }
    }

    #[test]
    fn losing_balance_lifts_feet_bends_torso_and_reaches_the_low_rail() {
        let mut boat = Design::example().launch(Location::ZERO, 0.3);
        boat.crew(Orders {
            stand: true,
            side: 0.,
            ..Orders::default()
        });
        for _ in 0..90 {
            boat.vessel.step(&Sea::default(), 1. / 60.);
        }
        let s = boat.skiff().expect("skiff").clone();
        for sign in [-1., 1.] {
            let mut previous = None;
            for deg in 50..=70 {
                boat.vessel.body.turn = DQuat::from_rotation_z(sign * f64::from(deg).to_radians());
                let pose = row(&boat);
                if let Some(last) = previous {
                    assert!(
                        DVec3::from(pose.place.relative_to(last)).length() < 0.05,
                        "hips jumped at {deg}°"
                    );
                }
                previous = Some(pose.place);
            }
            boat.vessel.body.turn = DQuat::from_rotation_z(sign * 52_f64.to_radians());
            let hull = boat.pose();
            let pose = row(&boat);
            assert!(
                pose.joints
                    .iter()
                    .all(|j| DQuat::from_array(j.turn).is_normalized())
            );
            // Both feet must lift off the tilted floor rather than staying glued.
            let floor_origin = hull.place(DVec3::new(0., s.floor(), s.hip().z));
            let floor_up = hull.turn * DVec3::Y;
            for joint in [Joint::FootL, Joint::FootR] {
                let foot = pose.place.translated(pose.joints[joint as usize].at);
                let above = DVec3::from(foot.relative_to(floor_origin)).dot(floor_up);
                assert!(
                    above > 0.12,
                    "foot {joint:?} stayed glued to the floor at 52° heel: {above:.3} m"
                );
            }
            // Both hands reach toward the low gunwale rail.
            let low_side = if (hull.turn * DVec3::X).y < 0. {
                1.
            } else {
                -1.
            };
            let rail = hull.place(s.rail_at(low_side, s.hip().z));
            for joint in [Joint::HandL, Joint::HandR] {
                let hand = pose.place.translated(pose.joints[joint as usize].at);
                let far = DVec3::from(hand.relative_to(rail)).length();
                assert!(
                    far < 0.45,
                    "hand {joint:?} did not reach for the low rail at 52° heel: {far:.3} m"
                );
            }
        }
    }

    /// Hold the same rail until the last picture. Eject from the actual
    /// pelvis and let the next motion belong to the free body.
    #[test]
    fn a_capsize_keeps_the_last_grip_and_velocity_of_every_seat() {
        use oxel_server::crew::{fall, hip};
        use oxel_walker::Person;
        let mut boat = Design::example().launch(Location::new(715., 0., -208.), 0.);
        boat.vessel.body.velocity = dvec3(1.2, 0.25, -0.8);
        for sign in [-1., 1.] {
            boat.vessel.body.turn =
                DQuat::from_rotation_y(0.67) * DQuat::from_rotation_z(sign * 70_f64.to_radians());
            boat.vessel.body.spin = dvec3(0.5, 0.1, 0.64 * sign);
            let hull = boat.pose();
            let s = boat.skiff().expect("rowing a skiff");
            let low = if (hull.turn * DVec3::X).y < 0. {
                1.
            } else {
                -1.
            };
            for i in 0..3 {
                let seat = hip(s, i);
                let last = if i == 0 {
                    row(&boat)
                } else {
                    passenger(&boat, seat)
                };
                let rail = hull.place(s.rail_at(low, seat.z));
                let root = last
                    .place
                    .translated(last.joints[Joint::Pelvis as usize].at);
                let hand_gap = [Joint::HandL, Joint::HandR].map(|j| {
                    let hand = last.place.translated(last.joints[j as usize].at);
                    DVec3::from(hand.relative_to(rail)).length()
                });
                let mut who = Person::new(hull.at, 0.);
                fall(&mut who, &boat, seat);
                let before = who.shown().pose();
                let shift = DVec3::from(before.place.relative_to(last.place));
                let jump = before
                    .joints
                    .iter()
                    .zip(last.joints)
                    .map(|(a, b)| (shift + DVec3::from(a.at) - DVec3::from(b.at)).length())
                    .fold(0., f64::max);
                let arm = DVec3::from(root.relative_to(hull.at));
                let velocity = hull.velocity + hull.spin.cross(arm);
                let err = DVec3::from(who.velocity()).distance(velocity);
                eprintln!(
                    "heel {sign} place {i} rail {hand_gap:.3?} joint jump {jump:.6} m velocity error {err:.3} m/s"
                );
                assert!(who.lies() && who.books().falls == 1);
                assert!(jump < 2e-6 && err < 1e-8);
                assert!(hand_gap.into_iter().all(|d| d < 0.48));
            }
        }
    }
}
