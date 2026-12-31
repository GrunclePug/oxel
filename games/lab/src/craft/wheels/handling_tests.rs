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
    /// How far a palm may be from its grip, m.
    misses: f64,
}
impl Ride {
    fn start(hz: i32, dropped: f64) -> Self {
        Self::on(hz, dropped, [0.; 2])
    }
    /// On ground that rises by so much to the left of the motorcycle and ahead of it.
    fn on(hz: i32, dropped: f64, [left, ahead]: [f64; 2]) -> Self {
        let mut world = Domain::new_empty(move |[x, z]: [f64; 2]| Column {
            height: left * x + ahead * z,
            ..Column::default()
        });
        let mut bike = Rolls::new(&models::MOTORCYCLE, 8);
        bike.place(&mut world, Location::ZERO, 0.);
        if dropped != 0. {
            bike.with.orientation = turn(Z, -dropped * 0.48);
            bike.with.angular_velocity[2] = -dropped;
            bike.with.sync_wheels();
        }
        let side = if dropped == 0. { 1. } else { dropped };
        let who = Person::new(
            Location::new(1.35 * side, 1.35 * side * left, 0.),
            -side * std::f64::consts::FRAC_PI_2,
        );
        let mut play = Self {
            bike,
            world,
            who,
            hz,
            held: 0.,
            // Who stands higher or lower than the wheels reaches less far.
            misses: 0.065 + 0.3 * left.hypot(ahead),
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
                // The bike goes on for a tick after the hands have looked where its bar is.
                let most = self.misses + 0.15 * dt;
                assert!(
                    missed.into_iter().all(|m| m < most),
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

/// They leaned it over as far as they go and stood there with it until somebody drove off:
/// the stand found no ground on one slope, and was not let down on the other.
#[test]
fn a_walker_parks_a_motorcycle_on_a_slope_or_lets_it_lie_down() {
    for hz in [30, 60, 144] {
        for slope in [
            [0.1, 0.],
            [-0.1, 0.],
            [-0.25, 0.],
            [0.25, 0.],
            [0., 0.2],
            [0., 0.6],
        ] {
            let mut r = Ride::on(hz, 1., slope);
            r.go(3.5, 0., 0., true);
            let held = r.bike.by_hand.active();
            r.go(6., 0., 0., held);
            let bike = &r.bike.with;
            let ends = (bike.stand_load(), bike.needs_lift(), bike.lean()[0]);
            eprintln!("{hz} Hz on {slope:?}: held {held}, then {ends:.2?}");
            assert!(!r.bike.by_hand.active(), "{hz} Hz on {slope:?}: {ends:?}");
            // Lying on the slope it may touch that with the shoe as well.
            let steep = slope[0].hypot(slope[1]) > 0.2;
            assert_eq!(bike.needs_lift(), steep, "{hz} Hz on {slope:?}: {ends:?}");
            assert!(
                steep || bike.stand_load() > 100.,
                "{hz} Hz on {slope:?}: {ends:?}"
            );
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
