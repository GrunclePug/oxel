//! On a force plate every exchange between a falling body and the
//! ground has a place, direction and impulse.
use glam::{DQuat, DVec3};
use oxel_ground::{Contact, Ground, Location};
use oxel_systems::ground::Surface;
use oxel_walker::{Intent, Person, skeleton::Pose};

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
