//! On a force plate every exchange between a falling body and the
//! ground has a place, direction and impulse.
use glam::{DQuat, DVec3};
use oxel_ground::{Contact, Ground, Location};
use oxel_systems::ground::Surface;
use oxel_walker::{
    Intent, Person,
    skeleton::{Joint::*, Pose},
};

const RATES: [i32; 3] = [30, 60, 144];

#[derive(Default)]
struct Floor {
    slope: f64,
    contacts: Vec<Contact>,
}
impl Ground for Floor {
    fn sample(&self, _: f64, z: f64) -> Surface {
        Surface {
            height: z * self.slope,
            normal: DVec3::new(0., 1., -self.slope).normalize().to_array(),
            ..Default::default()
        }
    }
    fn apply(&mut self, c: Contact) {
        self.contacts.push(c);
    }
}

fn step(p: &mut Person, floor: &mut Floor, hz: i32) {
    floor.contacts.clear();
    p.meet(floor, Location::ZERO, 1. / f64::from(hz));
}

fn point(pose: &Pose, i: usize) -> DVec3 {
    DVec3::from(pose.place.relative_to(Location::ZERO)) + DVec3::from(pose.joints[i].at)
}

#[test]
fn a_throw_preserves_every_joint_of_the_rider() {
    for hz in RATES {
        let mut floor = Floor::default();
        let mut p = Person::new(Location::new(1., 0., 4.), 0.45);
        p.intent = Intent {
            go: [0.5, 0.7],
            run: true,
            ..Intent::default()
        };
        for _ in 0..hz {
            step(&mut p, &mut floor, hz);
        }
        let mut pose = p.shown().pose();
        pose.place = pose.place.translated([0., 1., 0.]);
        let speed = [1., -0.1, 4.];
        p.release_pose(&pose, speed, [0.4, 0., -0.2]);
        assert_eq!(p.velocity(), speed);
        let released = p.shown().pose();
        let mut max = 0_f64;
        let mut angle = 0_f64;
        for (i, j) in pose.joints.iter().enumerate() {
            max = max.max(point(&pose, i).distance(point(&released, i)));
            let q = DQuat::from_array(j.turn);
            let b = DQuat::from_array(released.joints[i].turn);
            angle = angle.max(q.angle_between(b));
        }
        eprintln!("{hz} Hz release {max:.8} m and {angle:.8} rad");
        assert!(max < 1e-6 && angle < 1e-6);
    }
}

#[test]
fn a_slide_presses_separate_places_and_does_work() {
    for hz in RATES {
        let mut p = Person::new(Location::ZERO, 0.);
        let mut floor = Floor::default();
        p.release(
            Location::new(0., 0.45, 0.),
            0.,
            [0., -1.2, 5.],
            DQuat::from_rotation_x(1.35).to_array(),
            [0.1, 0., 0.3],
        );
        let mut work = 0.;
        let mut spread = 0_f64;
        let mut count = 0;
        for _ in 0..hz {
            step(&mut p, &mut floor, hz);
            for c in &floor.contacts {
                assert!(c.normal_load >= 0. && c.work >= 0.);
                work += c.work;
                if c.slip_speed.hypot(c.lateral_speed) > 0.5 {
                    count += 1;
                }
                for d in &floor.contacts {
                    if c.normal_load > 5. && d.normal_load > 5. {
                        spread = spread.max(DVec3::from(c.point).distance(d.point.into()));
                    }
                }
            }
        }
        eprintln!("{hz} Hz {count} moving prints, spread {spread:.3} m, work {work:.1} J");
        assert!(count > 3 && spread > 0.45 && work > 30.);
    }
}

#[test]
fn the_hands_meet_the_ground_before_the_face() {
    for hz in RATES {
        for slope in [-0.12, 0., 0.12] {
            let mut floor = Floor {
                slope,
                ..Floor::default()
            };
            let mut p = Person::new(Location::ZERO, 0.);
            for _ in 0..hz {
                step(&mut p, &mut floor, hz);
            }
            p.shove([0., 0., 330.], 0.4);
            let mut first = None;
            let mut closest = f64::MAX;
            for k in 0..hz * 2 {
                step(&mut p, &mut floor, hz);
                let pose = p.shown().pose();
                let head = point(&pose, Head as usize);
                closest = closest.min(head.y - slope * head.z);
                for j in [HandL, HandR] {
                    let hand = point(&pose, j as usize);
                    for c in &floor.contacts {
                        if c.normal_load > 10. && hand.distance(c.point.into()) < 0.20 {
                            first.get_or_insert(f64::from(k + 1) / f64::from(hz));
                        }
                    }
                }
            }
            eprintln!("{hz} Hz, grade {slope}, wrist at {first:?} s, head {closest:.3} m");
            assert!(first.is_some_and(|s| s < 1.) && closest > 0.08);
        }
    }
}

#[test]
fn a_drop_beyond_the_legs_starts_a_fall_before_contact() {
    for hz in RATES {
        let mut floor = Floor::default();
        for high in [1.2, 3.5] {
            let mut p = Person::new(Location::new(0., high, 0.), 0.);
            p.decks.push(oxel_walker::Deck {
                boxes: vec![[[-1., high - 0.2, -1.], [1., high, 1.]]],
                ..Default::default()
            });
            for _ in 0..hz {
                step(&mut p, &mut floor, hz);
            }
            let start = p.hips().relative_to(Location::ZERO)[1];
            assert!(start > high + 0.8);
            p.decks[0].boxes.clear();
            let mut release = None;
            let mut hit = None;
            for k in 0..2 * hz {
                step(&mut p, &mut floor, hz);
                if p.lies() && release.is_none() {
                    release = Some(k);
                }
                if floor.contacts.iter().any(|c| c.normal_load > 0.) {
                    hit = Some(k);
                    break;
                }
            }
            let touch = hit.expect("the floor takes the load");
            eprintln!("{hz} Hz, {high} m, release {release:?}, first contact {touch}");
            if high > 2. {
                let free = release.expect("the legs cannot absorb this much energy");
                assert!(f64::from(touch - free) / f64::from(hz) > 0.12);
            } else {
                assert!(release.is_none(), "short drop already gave up the legs");
            }
        }
    }
}
