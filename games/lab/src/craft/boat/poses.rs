//! The same person as in the pickup. Targets are measured from the hips,
//! in the direction the person faces, before the hull places them in the world.
use glam::{DQuat, DVec3, dvec3};
use oxel_boat::{Boat, skiff::Skiff};
use oxel_ground::Location;
use oxel_vehicle_render::seat::{Seat, sit};
use oxel_walker::skeleton::Pose;
use std::f64::consts::PI;

const SIDES: [f64; 2] = [1., -1.];

pub(super) fn rowing(s: &Skiff) -> Seat {
    // Facing the transom, the left hand works the starboard oar.
    let hip = s.hip();
    let aft = DQuat::from_rotation_y(PI);
    let grip = SIDES.map(|left| aft * (s.grip(-left) - hip));
    let rise = s.rise();
    let release = (rise * 2.5 + hip.x.abs() * 3.).min(1.);
    // Even when pulling on one side, rock far enough to hold the other grip.
    let reach = grip[0].z.max(grip[1].z);
    let rock = (1.4 * (reach - 0.32)).clamp(-0.5, 0.55);
    // With one oar drawn in, let the elbow pass alongside the ribs.
    let lean = (0.7 * (grip[1].z - grip[0].z)).clamp(-0.3, 0.3);
    let step = 0.72 - 0.42 * rise;
    let half = (s.lines().section(hip.z - step).side[1][0] - 0.09).max(0.);
    Seat {
        hips: DVec3::ZERO,
        leans: [
            rock * (1. - release) + 0.12 * release,
            lean * (1. - release) - 0.36 * hip.x,
        ],
        hands: std::array::from_fn(|i| {
            let balance = dvec3(SIDES[i] * (0.32 + rise * 0.27), 0.09, 0.25);
            grip[i].lerp(balance, release)
        }),
        palms: SIDES.map(|left| {
            let shaft = aft * s.oar(-left).1 * DVec3::X;
            (shaft * shaft.y).lerp(DVec3::ZERO, release) - DVec3::Y
        }),
        feet: SIDES.map(|left| {
            let x = (0.75 * hip.x - left * 0.2).clamp(-half, half);
            dvec3(hip.x - x, s.floor() - hip.y, step)
        }),
        toes: [0.; 2],
        gaze: dvec3(-hip.x, -0.08, 1.),
    }
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Once heel pushes the boat past comfortable footing, bend the torso, let the
/// feet slip free of the tilted floor and reach both hands for the low gunwale.
fn steady_or_grab(boat: &Boat, hip: DVec3, facing: DQuat, mut seat: Seat) -> Pose {
    let hull = boat.pose();
    let heel = boat.vessel.heel().abs();
    let base_turn = hull.turn * facing;
    let hips_at = hull.place(hip);
    if heel <= 18. {
        return sit(hips_at, base_turn, &seat);
    }
    let s = boat.skiff().expect("aboard a skiff");
    let low_side = if (hull.turn * DVec3::X).y < 0. {
        1.
    } else {
        -1.
    };
    let reach = smooth((heel - 18.) / 22.);
    let slip = smooth((heel - 28.) / 28.);

    let rail = DVec3::from(hull.place(s.rail_at(low_side, hip.z)).relative_to(hips_at));
    let along = hull.turn * DVec3::Z;
    // The rail passes under the hips during the roll. Keep facing downhill.
    let toward = DVec3::Y.cross(along).normalize_or(DVec3::X) * low_side;
    let yaw_rail = DQuat::from_rotation_y(toward.x.atan2(toward.z));
    // Face toward the dipping rail and pitch forward over it instead of tipping
    // sideways like a rigid board bolted to the hull.
    let grab_turn = yaw_rail * DQuat::from_rotation_x(0.9 * slip);
    let turn = base_turn.slerp(grab_turn, 0.85 * reach);
    // A rower already leaning out is down by the rail.
    let lean = (hip.x.abs() / s.rail_at(1., hip.z).x).min(1.);
    let crouch = toward * (0.12 * slip) - DVec3::Y * (0.32 * reach * (1. - lean));
    let clear = oxel_server::crew::overboard(&hull, s, hip) - hull.turn * (hip - hull.centre);
    let at = crouch.lerp(clear, smooth((heel - 46.) / 24.));

    let left = along * along.dot(yaw_rail * DVec3::X).signum();
    let hand_base = seat.hands;
    let palm_base = seat.palms;
    let foot_base = seat.feet;
    let up_hull = hull.turn * DVec3::Y;

    seat.hips = DVec3::ZERO;
    seat.leans[0] = seat.leans[0] * (1. - reach) + (0.45 * reach + 0.40 * slip);
    seat.leans[1] *= 1. - reach;
    seat.gaze = (turn.inverse() * (rail - at - DVec3::Y * 0.25))
        .normalize_or(DVec3::Z)
        .lerp(seat.gaze, 1. - reach);

    for (i, side_sign) in SIDES.into_iter().enumerate() {
        let base_hand = base_turn * hand_base[i];
        let grasp = rail + left * (side_sign * 0.22);
        let hand_world = base_hand.lerp(grasp, reach);
        seat.hands[i] = turn.inverse() * (hand_world - at);
        let base_palm = base_turn * palm_base[i];
        seat.palms[i] = turn.inverse() * base_palm.lerp(DVec3::NEG_Y, reach);

        // Release the uphill foot first, then both feet off the floor so the
        // knees bend and trail behind as the person pitches toward the rail.
        let base_foot = base_turn * foot_base[i];
        let is_high = f64::from(base_foot.dot(toward) < 0.);
        let lift = smooth((heel - (20. - 4. * is_high)) / 24.);
        let trail = at
            + yaw_rail
                * dvec3(
                    side_sign * 0.16,
                    -0.58 + 0.12 * is_high,
                    -0.34 - 0.10 * is_high,
                )
            + up_hull * (0.18 * lift);
        let boot_world = base_foot.lerp(trail, lift);
        seat.feet[i] = turn.inverse() * (boot_world - at);
        seat.toes[i] = seat.toes[i] * (1. - lift) + 0.72 * lift;
    }
    let mut pose = sit(hips_at.translated(at.to_array()), turn, &seat);
    if heel > 48. {
        let mut free = oxel_walker::Person::new(hips_at, 0.);
        oxel_server::crew::fall(&mut free, boat, hip);
        let target = free.shown().pose();
        // Turn each bone toward its free-fall direction about its parent.
        let share = smooth((heel - 48.) / 22.);
        let start = pose.joints;
        for (i, parent) in oxel_walker::skeleton::PARENTS.into_iter().enumerate() {
            let turn = DQuat::from_array(start[i].turn);
            pose.joints[i].turn = turn
                .slerp(DQuat::from_array(target.joints[i].turn), share)
                .to_array();
            if let Some(parent) = parent {
                let j = parent as usize;
                let a = DVec3::from(start[i].at) - DVec3::from(start[j].at);
                let b = DVec3::from(target.joints[i].at) - DVec3::from(target.joints[j].at);
                let arc =
                    DQuat::from_rotation_arc(a.normalize_or(DVec3::Y), b.normalize_or(DVec3::Y));
                pose.joints[i].at = (DVec3::from(pose.joints[j].at)
                    + DQuat::IDENTITY.slerp(arc, share) * a)
                    .to_array();
            }
        }
    }
    pose
}

pub(super) fn row(boat: &Boat) -> Pose {
    let s = boat.skiff().expect("rowing a skiff");
    steady_or_grab(boat, s.hip(), DQuat::from_rotation_y(PI), rowing(s))
}

fn riding(s: &Skiff, hip: DVec3) -> Seat {
    // Towards the bow the floor rises with the chine.
    let rise = ((hip.y - 0.48) / (s.floor() + 0.9 - 0.48)).clamp(0., 1.);
    let step = (0.54 - 0.39 * rise).min(s.lines().length - hip.z - 0.12);
    let floor = s
        .floor()
        .max(s.lines().section(hip.z + step).side[1][1] + 0.015);
    Seat {
        hips: DVec3::ZERO,
        leans: [0.1, 0.],
        hands: SIDES.map(|left| dvec3(left * (0.22 + 0.36 * rise), 0.21 - 0.12 * rise, 0.31)),
        palms: [DVec3::NEG_Y; 2],
        feet: SIDES.map(|left| {
            let half = (s.lines().section(hip.z + step).side[1][0] - 0.07).max(0.);
            let x = (hip.x + left * 0.14).clamp(-half, half);
            dvec3(x - hip.x, floor - hip.y, step)
        }),
        toes: [0.; 2],
        gaze: DVec3::Z,
    }
}

pub(super) fn passenger(boat: &Boat, hip: DVec3) -> Pose {
    let s = boat.skiff().expect("aboard a skiff");
    steady_or_grab(boat, hip, DQuat::IDENTITY, riding(s, hip))
}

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
}
