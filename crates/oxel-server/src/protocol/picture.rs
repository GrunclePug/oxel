//! Wheel transforms are for drawing. Store millimetre offsets from the
//! exact chassis point so accuracy is independent of world coordinates.
use super::{Location, Pose};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Serialize, Deserialize)]
struct Picture {
    at: Location,
    turn: [f64; 4],
    velocity: [f64; 3],
    hubs: Vec<([i32; 3], [i16; 4])>,
    stand: u8,
    squat: [u8; 2],
    asleep: bool,
}

pub(super) fn serialize<S: Serializer>(p: &Pose, s: S) -> Result<S::Ok, S::Error> {
    Picture {
        at: p.at,
        turn: p.turn,
        velocity: p.velocity,
        hubs: p
            .hubs
            .iter()
            .map(|(at, q)| {
                (
                    at.relative_to(p.at).map(|x| (x * 1000.).round() as i32),
                    q.map(|x| (x * 32767.).round() as i16),
                )
            })
            .collect(),
        stand: p.stand,
        squat: p.squat,
        asleep: p.asleep,
    }
    .serialize(s)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Pose, D::Error> {
    let p = Picture::deserialize(d)?;
    let mut hubs = Vec::with_capacity(p.hubs.len());
    for (offset, q) in p.hubs {
        let turn = glam::DQuat::from_array(q.map(|x| f64::from(x) / 32767.));
        // Rounding four unit components by half a count changes the
        // norm by at most 1/32767. Validate before normalising.
        if (turn.length_squared() - 1.).abs() > 0.000065 {
            return Err(serde::de::Error::custom(
                "invalid joint or wheel orientation",
            ));
        }
        hubs.push((
            p.at.translated(offset.map(|v| f64::from(v) / 1000.)),
            turn.normalize().to_array(),
        ));
    }
    Ok(Pose {
        at: p.at,
        turn: p.turn,
        velocity: p.velocity,
        hubs,
        stand: p.stand,
        squat: p.squat,
        asleep: p.asleep,
    })
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use glam::{DQuat, DVec3};
    use oxel_walker::{Person, skeleton::Joint};

    fn close_falls() -> Frame {
        let guests = (0..SEATS)
            .map(|id| {
                let s = id as f64;
                let yaw = 0.71 * s;
                let mut p = Person::new(Location::ZERO, yaw);
                let at = Location::new(1.72 * s, 1.25, -1.22 * s);
                let tilt = DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(0.492 * s);
                p.release(at, yaw, [2., -1., s], tilt.to_array(), [1., 0., -2.]);
                let pose = p.shown().pose();
                let hubs = pose
                    .joints
                    .iter()
                    .take(Joint::ToesL as usize)
                    .enumerate()
                    .map(|(k, j)| {
                        let t = 0.1 * (k + 1) as f64 * (s + 0.3);
                        let varies = DQuat::from_scaled_axis(DVec3::new(
                            libm::sin(t),
                            libm::cos(2.1 * t),
                            libm::sin(0.8 * t),
                        ));
                        (pose.place.translated(j.at), (tilt * varies).to_array())
                    })
                    .collect();
                GuestRow {
                    id,
                    kind: Kind::Person,
                    driver: Some(id as u8),
                    owner: Some(id as u8),
                    length: 0.,
                    trim: None,
                    finish: None,
                    aboard: None,
                    crew: None,
                    pose: Pose {
                        at: p.at(),
                        turn: DQuat::from_rotation_y(yaw).to_array(),
                        velocity: p.velocity(),
                        hubs,
                        stand: 0,
                        squat: [0; 2],
                        asleep: false,
                    },
                }
            })
            .collect();
        Frame {
            guests,
            tick: 71,
            seat: 0,
            dug: [0; SEATS],
            prints: None,
            lag_ms: 0,
            says: None,
            cells: vec![],
            area: Window::new(Location::ZERO, [0; 32]),
        }
    }

    fn round_trip(f: Frame) -> std::io::Result<(Frame, usize)> {
        let mut pages = f.pages();
        assert_eq!(pages.len(), 1);
        let bytes = pages.next().expect("one picture")?;
        let mut page = None;
        Frame::append(&mut page, &bytes, &mut Default::default())?;
        let mut f = page.expect("one view");
        f.wheels()?;
        Ok((f, bytes.len()))
    }

    #[test]
    fn eight_nearby_falls_fit_the_view_and_distant_joints_go_away() -> Result<()> {
        let (mut actual, size) = round_trip(close_falls())?;
        eprintln!("{SEATS} nearby falling walkers, one VIEW of {size} B");
        assert!(size < 8 << 20);
        for row in &actual.guests {
            assert_eq!(row.pose.hubs.len(), Joint::ToesL as usize);
        }
        actual.guests[1].pose.at = Location::new(0., 0., 130.);
        let (distant, _) = round_trip(actual)?;
        assert!(distant.guests[1].pose.hubs.is_empty());
        assert_eq!(distant.guests[0].pose.hubs.len(), Joint::ToesL as usize);
        Ok(())
    }

    #[test]
    fn a_walker_picture_has_complete_joints_and_unit_turns() {
        for count in [0, 2, 19] {
            let mut f = close_falls();
            f.guests[1].pose.hubs.truncate(count);
            let (sent, _) = round_trip(f).unwrap();
            assert_eq!(sent.guests[1].pose.hubs.len(), count);
        }
        for count in [1, 3, 5, 18, 20] {
            let mut f = close_falls();
            let pose = &mut f.guests[1].pose;
            pose.hubs
                .resize(count, (pose.at, DQuat::IDENTITY.to_array()));
            assert!(round_trip(f).is_err(), "accepted {count} joints");
        }
        for turn in [[0., 0., 0., 0.6], [f64::NAN, 0., 0., 0.]] {
            let mut f = close_falls();
            f.guests[1].pose.hubs[2].1 = turn;
            assert!(round_trip(f).is_err(), "accepted {turn:?}");
            let mut f = close_falls();
            f.guests[1].pose.turn = turn;
            assert!(round_trip(f).is_err(), "accepted root {turn:?}");
        }
    }

    #[test]
    fn a_quarter_turn_keeps_the_length_of_the_limbs() {
        use oxel_walker::skeleton::PARENTS;
        let at = Location::new(12345., 1.5, -61234.);
        let p = Person::new(at, 0.);
        let pose = |a: f64| {
            let mut p = p.clone();
            let q = DQuat::from_rotation_x(a);
            p.release(at, 0., [0.; 3], q.to_array(), [0.; 3]);
            Pose {
                at: p.at(),
                turn: DQuat::IDENTITY.to_array(),
                velocity: p.velocity(),
                hubs: p.falling_joints(),
                stand: 0,
                squat: [0; 2],
                asleep: false,
            }
        };
        let a = pose(0.);
        let b = pose(std::f64::consts::FRAC_PI_2);
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let view = crate::presentation::between(&a, &b, t);
            for (i, par) in PARENTS[..a.hubs.len()].iter().enumerate().skip(1) {
                let root = par.expect("a limb is attached") as usize;
                let span =
                    |row: &Pose| DVec3::from(row.hubs[i].0.relative_to(row.hubs[root].0)).length();
                assert!(
                    (span(&view) - span(&a)).abs() < 1e-7,
                    "joint {i} went from {} to {} m at {t}",
                    span(&a),
                    span(&view)
                );
            }
            let mut shown = p.shown();
            shown.remote_fall(&view.hubs);
            let root = shown.pose().joints[0].turn;
            assert!(
                DQuat::from_array(root)
                    .angle_between(DQuat::from_rotation_x(t * std::f64::consts::FRAC_PI_2))
                    < 1e-6
            );
        }
    }
    #[test]
    fn a_view_cannot_pair_unequal_joint_counts() {
        let down = close_falls().guests.swap_remove(0).pose;
        let mut up = down.clone();
        up.hubs.clear();
        let mut grip = down.clone();
        grip.hubs.truncate(2);
        for (a, b) in [
            (&up, &down),
            (&down, &up),
            (&up, &grip),
            (&grip, &up),
            (&grip, &down),
            (&down, &grip),
        ] {
            assert_eq!(crate::presentation::between(a, b, 0.).hubs, a.hubs);
            assert_eq!(crate::presentation::between(a, b, 1.).hubs, b.hubs);
            for t in [0.1, 0.5, 0.9] {
                let q = crate::presentation::between(a, b, t);
                assert_eq!(&q.hubs, if t < 0.5 { &a.hubs } else { &b.hubs });
            }
        }
    }
}
