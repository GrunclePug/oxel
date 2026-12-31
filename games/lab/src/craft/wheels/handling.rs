use super::*;
use crate::craft::Keys;
use oxel_ground::Column;
use oxel_ground::systems::math::{Z, turn};
use oxel_walker::{Intent, Person};
struct Ride {
    bike: Rolls,
    who: Person,
    world: Domain,
    hz: i32,
    held: f64,
}
impl Ride {
    fn start(hz: i32, dropped: f64) -> Self {
        let mut world = Domain::new_empty(|_| Column::default());
        let mut bike = Rolls::new(&models::MOTORCYCLE, 8);
        bike.place(&mut world, Location::ZERO, 0.);
        if dropped != 0. {
            bike.with.orientation = turn(Z, -dropped * 0.48);
            bike.with.angular_velocity[2] = -dropped;
            bike.with.sync_wheels();
        }
        let side = if dropped == 0. { 1. } else { dropped };
        let who = Person::new(
            Location::new(1.35 * side, 0., 0.),
            -side * std::f64::consts::FRAC_PI_2,
        );
        let mut play = Self {
            bike,
            world,
            who,
            hz,
            held: 0.,
        };
        play.go(3., 0., 0., false);
        play
    }
    fn go(&mut self, seconds: f64, gas: f64, steer: f64, take: bool) {
        let dt = 1. / f64::from(self.hz);
        for k in 0..(seconds / dt).round() as i32 {
            let input = Helm {
                controls: Controls {
                    throttle: gas,
                    steer,
                    ..Controls::default()
                },
                tapped: if k == 0 && take {
                    Keys::from_iter([egui::Key::F])
                } else {
                    Keys::default()
                },
                ..Helm::default()
            };
            let bike = &mut self.bike;
            let who = &mut self.who;
            bike.steer(None, dt);
            bike.act(&mut self.world, dt);
            who.hands = [None; 2];
            who.intent = Intent::default();
            who.brace = [0.; 2];
            bike.guide(Some(who), &input, dt);
            self.world
                .step_among(dt, Controls::default(), Some(bike.at()), &mut [bike, who]);
            if let Some(target) = bike.by_hand.grips(&bike.with, bike.at()) {
                self.held += dt;
                // The visitor should first see a grip when the hands have reached it.
                use glam::DVec3;
                use oxel_walker::skeleton::Joint::{HandL, HandR};
                let pose = who.shown().pose();
                let mut missed = [0.; 2];
                for (i, joint) in [HandL, HandR].into_iter().enumerate() {
                    let touch = who.hands[i].expect("holding the bar and rear handrail");
                    let wrist = DVec3::from(pose.joints[joint as usize].at);
                    let tip = wrist
                        + DVec3::from(touch.along) * (who.reach.palm_open - who.reach.palm_curl)
                        + DVec3::from(touch.palm) * who.reach.handle_thick;
                    missed[i] = DVec3::from(target[i].0.relative_to(pose.place)).distance(tip);
                }
                assert!(
                    missed.into_iter().all(|m| m < 0.065),
                    "{} Hz at {:.3} s, bank {:.1}°, palms missed by {:?} m",
                    self.hz,
                    self.held,
                    bike.with.lean()[0].to_degrees(),
                    missed
                );
            } else {
                self.held = 0.;
            }
        }
    }
}

#[test]
fn a_walker_lifts_the_near_bar_to_pick_up_a_motorcycle() {
    for hz in [30, 60, 144] {
        for side in [-1., 1.] {
            let mut r = Ride::start(hz, side);
            assert!(r.bike.with.fallen);
            r.go(3.5, 0., 0., true);
            assert!(r.who.hands.iter().all(Option::is_some));
            assert!(!r.bike.with.fallen && r.bike.with.up()[1] > 0.98);
            assert!(r.who.grounded());
            r.go(2., 0., 0., true);
            assert!(r.bike.with.stand_load() > 100.);
            assert!(!r.bike.by_hand.active());
        }
    }
}

#[test]
fn a_walker_turns_and_pushes_the_bike_in_both_directions() {
    for hz in [30, 60, 144] {
        for gas in [-1., 1.] {
            let mut r = Ride::start(hz, 0.);
            assert!(r.bike.with.stand_load() > 100.);
            r.go(1.8, 0., 0., true);
            let start = r.bike.at();
            r.go(3., gas, 0.55, false);
            let bike = &r.bike.with;
            assert!(!bike.fallen && r.bike.at().relative_to(start)[2] * gas > 1.);
            assert!(bike.yaw() * gas > 0.15);
            assert!(r.who.hands.iter().all(Option::is_some));
            assert!(bike.feet() == [0.; 2] && bike.stand_travel() == 0.);
        }
    }
}

#[test]
fn a_walker_cannot_hold_the_bar_from_the_ground_or_from_another_vehicle() {
    for hz in [30, 60, 144] {
        for down in [false, true] {
            let mut r = Ride::start(hz, 0.);
            r.go(1.6, 0., 0., true);
            assert!(r.bike.by_hand.active());
            if down {
                let at = r.who.hips();
                r.who.release(at, 0., [0.; 3], [0., 0., 0., 1.], [0.; 3]);
                assert!(r.who.lies());
            }
            r.who.hands = [None; 2];
            let before = r.bike.with.momenta();
            r.bike.guide(
                down.then_some(&mut r.who),
                &Helm::default(),
                1. / f64::from(hz),
            );
            assert_eq!(before, r.bike.with.momenta());
            assert!(!r.bike.by_hand.active());
            assert!(r.who.hands.iter().all(Option::is_none));
        }
    }
}

/// A rock keeps them off. They walked against it until somebody pressed the key again.
#[test]
fn a_walker_who_cannot_get_to_the_bar_gives_up() {
    for hz in [30, 60, 144] {
        let mut r = Ride::start(hz, 0.);
        r.who = Person::new(Location::new(2.4, 0., 0.), -std::f64::consts::FRAC_PI_2);
        for k in 0..2 * hz {
            let tapped = if k == 0 {
                Keys::from_iter([egui::Key::F])
            } else {
                Keys::default()
            };
            let input = Helm {
                tapped,
                ..Helm::default()
            };
            // They want to go there, and stay where they are.
            r.bike.guide(Some(&mut r.who), &input, 1. / f64::from(hz));
            assert!(k > hz || r.bike.by_hand.active());
        }
        assert!(!r.bike.by_hand.active(), "{hz} Hz");
    }
}
