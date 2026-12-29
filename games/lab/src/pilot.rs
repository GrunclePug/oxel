//! The hands and the eyes of a film. With a fixed throttle and wheel a drive ends
//! elsewhere after every change to the ground, and no longer meets the tree, the
//! deep water or its own track. This driver steers for places as a player does,
//! and the bystander turns their head after whatever the player is in.
use crate::{craft::Shown, drive::Desk, replay::surface};
use glam::{DQuat, DVec3};
use oxel_ground::{Domain, Location};
use std::{collections::VecDeque, f64::consts::PI};

/// From the front axle of the pickup to its rear one, m, and how far its front
/// wheels turn, rad, as in `oxel_vehicle::rigid`.
const WHEELBASE: f64 = 2.64;
const LOCK: f64 = 0.56;
/// How fast somebody on foot turns with the mouse, rad/s.
const TURNS: f64 = 2.5;

/// Drives through places, one after the other, and brakes at the last.
#[derive(Debug)]
pub struct Driver {
    /// Each place with the speed on the way there, m/s, backwards when negative.
    pub way: VecDeque<(Location, f64)>,
    /// The throttle that the ground has asked for so far.
    pub held: f64,
    /// Whether a tick has gone by since the script asked for the drive. Another craft
    /// or another place of the same line is there only after it.
    pub begun: bool,
}
/// A straight camera move, eased at both ends so the view holds still on arrival.
pub struct Flight {
    pub from: Location,
    pub to: Location,
    pub seconds: f64,
    pub elapsed: f64,
}
impl Flight {
    pub fn fly(&mut self, desk: &mut Desk, dt: f64) -> bool {
        self.elapsed += dt;
        let t = (self.elapsed / self.seconds).min(1.);
        let share = glam::FloatExt::smoothstep(t, 0., 1.);
        desk.camera.following = false;
        desk.camera.target = self
            .from
            .translated(self.to.relative_to(self.from).map(|v| v * share));
        t < 1.
    }
}
/// Where somebody stands who looks at the craft the player is in.
#[derive(Clone, Copy, Debug)]
pub enum Watch {
    /// Metres over the ground or the water at a place.
    At(Location, f64),
    /// To the left of the craft, above and ahead of it.
    Beside([f64; 3]),
}

fn wrapped(angle: f64) -> f64 {
    angle.sin().atan2(angle.cos())
}
impl Driver {
    /// Turn the wheel, the throttle or the head for the next `dt` seconds.
    pub fn steer(&mut self, here: &Shown, d: &mut Desk, dt: f64) {
        if !std::mem::replace(&mut self.begun, true) {
            return;
        }
        let on_foot = here.card.is_person();
        let ahead = DQuat::from_array(here.turn) * DVec3::Z;
        let v = DVec3::from_array(here.velocity).dot(ahead);
        // What it goes for lies this far ahead, or it would swing from side to side.
        let near = if on_foot {
            0.4
        } else {
            (0.5 * v.abs()).clamp(2., 12.)
        };
        let (error, far, speed) = loop {
            let Some(&(next, speed)) = self.way.front() else {
                (d.control.throttle, d.control.steer, d.control.brake) = (0., 0., !on_foot);
                return;
            };
            let back = if speed < 0. { PI } else { 0. };
            let [x, _, z] = next.relative_to(here.at);
            let (error, far) = (wrapped(x.atan2(z) - here.heading() - back), x.hypot(z));
            // Behind it and nearer than it can turn, a place is as good as passed.
            let passed = !on_foot && error.abs() > 0.5 * PI && far < 9. && self.way.len() > 1;
            if far > near && !passed {
                break (error, far, speed);
            }
            self.way.pop_front();
        };
        if on_foot {
            // The keys count from where the camera looks. It turns to where they go, but
            // with a bystander it looks elsewhere again in the next tick.
            let look = wrapped(here.heading() + error - d.camera.yaw);
            let turn = look.clamp(-TURNS * dt, TURNS * dt);
            d.camera.yaw += turn;
            d.camera.align = false;
            (d.control.steer, d.control.throttle) = (look - turn).sin_cos();
            return;
        }
        let wheel = if here.card.is_pickup() {
            1.2 * (2. * WHEELBASE * error.sin() / far).atan() / LOCK
        } else {
            2. * error
        };
        // Backwards the tail goes the other way.
        d.control.steer = (wheel * speed.signum()).clamp(-1., 1.);
        let lacks = (speed - v) * speed.signum();
        self.held = (self.held + 0.25 * lacks * dt).clamp(0., 1.);
        d.control.throttle = (0.35 * lacks + self.held).clamp(0., 1.) * speed.signum();
        d.control.brake = lacks < -1.5;
        if d.control.brake {
            (d.control.throttle, self.held) = (0., 0.);
        }
    }
}
impl Watch {
    /// Turn the eyes to what the camera follows anyway. So the world does the same
    /// as for a camera behind the craft, and one drive can be seen from anywhere.
    pub fn look(self, here: &Shown, d: &mut Desk, world: &Domain) {
        let eye = match self {
            Self::At(at, height) => {
                let mut eye = at;
                eye.local[1] = surface(world, at) + height;
                eye
            }
            Self::Beside([left, up, ahead]) => {
                let (s, c) = here.heading().sin_cos();
                here.at
                    .translated([left * c + ahead * s, up, ahead * c - left * s])
            }
        };
        let camera = &mut d.camera;
        let way = DVec3::from_array(eye.relative_to(camera.target));
        camera.range = way.length().max(0.16);
        camera.yaw = (-way.x).atan2(-way.z);
        camera.pitch = (way.y / camera.range).asin();
        camera.align = false;
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        craft::Card,
        drive::STEP,
        field::Field,
        game::Game,
        options::{Event, Options},
    };
    use clap::Parser;
    use glam::DVec2;
    use oxel_ground::systems::clock::Simulation;

    struct Take {
        game: Game,
        field: Field,
    }
    impl Take {
        fn on(map: &str, site: &str) -> Self {
            let opts = Options::parse_from(["test", "--map", map, "--site", site]);
            let site = opts.site().unwrap();
            let mut field = Field::new(opts.map, site, opts.seed, opts.craft);
            Self {
                game: Game::new(&opts, site, &mut field),
                field,
            }
        }
        fn event(&mut self, event: serde_json::Value) {
            let event: Event = serde_json::from_value(event).unwrap();
            self.game.event(&mut self.field, &event).unwrap();
        }
        /// Where the craft goes and how fast, tick by tick.
        fn runs(&mut self, seconds: f64) -> Vec<(DVec2, f64)> {
            let ticks = (seconds / STEP).round() as usize;
            (0..ticks)
                .map(|_| {
                    self.game.pilot(STEP);
                    let asked = self.game.commands([1280, 720], |_| 0.);
                    self.field.command(asked);
                    self.field.step(STEP);
                    self.game.watch(&mut self.field, STEP);
                    self.game.bystand(&self.field.world);
                    let here = self.game.here();
                    let [x, _, z] = here.at.relative_to(oxel_ground::Location::ZERO);
                    (DVec2::new(x, z), here.speed())
                })
                .collect()
        }
    }
    fn nearest(track: &[(DVec2, f64)], to: [f64; 2]) -> f64 {
        track
            .iter()
            .map(|(at, _)| at.distance(to.into()))
            .fold(f64::INFINITY, f64::min)
    }

    #[test]
    fn the_driver_meets_every_place_at_the_speed_asked_for() {
        let mut take = Take::on("snow", "start");
        let way = [[0., 20.], [-12., 28.], [-24., 14.], [-12., -8.], [0., 0.]];
        take.event(serde_json::json!({"tick":0,"drive":{"to":way,"speed":5.0}}));
        let track = take.runs(26.);
        for place in way {
            assert!(
                nearest(&track, place) < 2.5,
                "{} m past {place:?}",
                nearest(&track, place)
            );
        }
        let usual = track[240..600].iter().map(|(_, v)| v).sum::<f64>() / 360.;
        assert!((usual - 5.).abs() < 0.8, "{usual} m/s");
        assert!(
            track.last().unwrap().1 < 0.3,
            "still {} m/s at the end",
            track.last().unwrap().1
        );
    }
    #[test]
    fn each_place_has_its_own_speed_and_way_round() {
        let mut take = Take::on("snow", "start");
        take.event(serde_json::json!({"tick":0,"drive":{"to":[[0.0,40.0],[0.0,70.0,3.0],[0.0,55.0,-2.0]],"speed":7.0}}));
        let track = take.runs(34.);
        let passing = |z: f64| {
            track
                .iter()
                .find(|(at, _)| at.y > z)
                .unwrap_or_else(|| panic!("never came to {z} m"))
                .1
        };
        assert!((passing(35.) - 7.).abs() < 1., "{} m/s", passing(35.));
        assert!((passing(64.) - 3.).abs() < 0.7, "{} m/s", passing(64.));
        let (end, speed) = *track.last().unwrap();
        assert!(
            end.distance([0., 55.].into()) < 3. && speed < 0.3,
            "it ends at {end} with {speed} m/s"
        );
        assert!(
            take.game.here().heading().abs() < 0.3,
            "it has turned round"
        );
    }
    #[test]
    fn somebody_on_foot_goes_where_they_are_sent_and_the_bystander_sees_them() {
        let mut take = Take::on("lake", "slip");
        take.event(serde_json::json!({"tick":0,"craft":"person"}));
        take.event(serde_json::json!({"tick":0,"drive":{"to":[[-1.0,-9.0],[8.0,-9.0]]},"watch":{"from":[2.0,-18.0],"height":1.7}}));
        let track = take.runs(14.);
        assert!(take.game.here().card == Card::find("person").unwrap());
        for place in [[-1., -9.], [8., -9.]] {
            assert!(
                nearest(&track, place) < 0.6,
                "{} m past {place:?}",
                nearest(&track, place)
            );
        }
        let camera = &take.game.desk.camera;
        let [x, y, z] = camera
            .eye()
            .relative_to(oxel_ground::Location::new(2., 0., -18.));
        assert!(
            x.hypot(z) < 1e-6 && (2.8..3.1).contains(&y),
            "the eye is at {x}, {y}, {z}"
        );
        assert!(camera.target.relative_to(take.game.here().at)[0].abs() < 0.3);
    }

    #[test]
    fn the_chase_camera_ignores_the_clearance_bar_and_respects_walls_and_roofs() {
        let on_playground = |craft: Option<&str>, at: [f64; 3], yaw: f64, pitch: f64| {
            let mut args = vec!["test", "--map", "playground", "--site", "clearance"];
            if let Some(key) = craft {
                args.extend(["--craft", key]);
            }
            let opts = Options::parse_from(args);
            let site = opts.site().unwrap();
            let mut field = Field::new(opts.map, site, opts.seed, opts.craft);
            field.place_helm(oxel_ground::Location::new(at[0], at[1], at[2]), yaw);
            let mut game = Game::new(&opts, site, &mut field);
            game.desk.camera.yaw = yaw;
            game.desk.camera.pitch = pitch;
            game.desk.camera.align = false;
            Take { game, field }
        };
        let step_one = |take: &mut Take, dt: f64| {
            let asked = take.game.commands([1280, 720], |_| 0.);
            take.field.command(asked);
            take.field.step(dt);
            take.game.watch(&mut take.field, dt);
        };

        let mut wall_at_half = Vec::new();
        for rate in [30.0_f64, 60., 144.] {
            let dt = 1. / rate;

            // 1. Walk on foot under the 2.03 m stand_bar at [7, 4]: chase range stays steady.
            let mut take = on_playground(None, [7., 0., 0.], 0., 0.32);
            let start_range = take.game.desk.camera.range;
            take.game.desk.control.throttle = 1.;
            let mut min_range = f64::INFINITY;
            for _ in 0..(4.8 * rate).round() as usize {
                step_one(&mut take, dt);
                min_range = min_range.min(take.game.view().range);
            }
            let end_z = take.game.here().at.relative_to(oxel_ground::Location::ZERO)[2];
            assert!(
                end_z > 6.8,
                "walker only reached z={end_z:.2} m at {rate} Hz"
            );
            assert!(
                min_range >= start_range - 0.1,
                "clearance bar pulled camera from {start_range:.2} to {min_range:.2} m at {rate} Hz"
            );

            // 2. Walk on foot through the 2.03 m stand_tube roof at [11, 4] towards open yard:
            // measure only once clear of stoop_tube (z < 3.0) so only stand_tube can pull in.
            let mut take = on_playground(None, [11., 0., 6.0], std::f64::consts::PI, 0.32);
            take.game.desk.control.throttle = 1.;
            let mut min_tube = f64::INFINITY;
            for _ in 0..(5.8 * rate).round() as usize {
                step_one(&mut take, dt);
                let z = take.game.here().at.relative_to(oxel_ground::Location::ZERO)[2];
                if z < 3.0 {
                    min_tube = min_tube.min(take.game.view().range);
                }
            }
            let tube_z = take.game.here().at.relative_to(oxel_ground::Location::ZERO)[2];
            assert!(
                tube_z < -1.8,
                "walker only reached z={tube_z:.2} m leaving stand_tube at {rate} Hz"
            );
            assert!(
                min_tube < start_range - 0.8,
                "stand_tube roof did not pull camera in: min {min_tube:.2} m at {rate} Hz"
            );
            assert!(
                take.game.view().range > start_range - 0.3,
                "camera did not recover after leaving stand_tube: {:.2} m at {rate} Hz",
                take.game.view().range
            );

            // 3. Wall behind the player (wall2 at [-23, 16], front face at z = 16.125):
            // eye stays on the player's side and eases back out by elapsed time.
            let mut take = on_playground(None, [-23., 0., 17.8], 0., 0.15);
            for _ in 0..(0.6 * rate).round() as usize {
                step_one(&mut take, dt);
                let eye_z = take
                    .game
                    .view()
                    .eye()
                    .relative_to(oxel_ground::Location::ZERO)[2];
                assert!(
                    eye_z > 16.15,
                    "camera went behind wall2: eye_z={eye_z:.3} at {rate} Hz"
                );
            }
            let pressed = take.game.view().range;
            assert!(
                pressed < 1.8,
                "wall2 did not pull camera in: {pressed:.2} m at {rate} Hz"
            );
            take.game.desk.control.throttle = 1.;
            let mut range_half = 0.;
            for step in 0..(2.6 * rate).round() as usize {
                step_one(&mut take, dt);
                let eye_z = take
                    .game
                    .view()
                    .eye()
                    .relative_to(oxel_ground::Location::ZERO)[2];
                assert!(
                    eye_z > 16.15,
                    "camera crossed wall2 while leaving: eye_z={eye_z:.3} at {rate} Hz"
                );
                if step + 1 == (1.8 * rate).round() as usize {
                    range_half = take.game.view().range;
                }
            }
            assert!(
                range_half > pressed + 0.5 && take.game.view().range > start_range - 0.3,
                "wall2 release failed: {pressed:.2} -> {range_half:.2} -> {:.2} at {rate} Hz",
                take.game.view().range
            );
            wall_at_half.push(range_half);
        }
        assert!(
            (wall_at_half[0] - wall_at_half[2]).abs() < 0.25
                && (wall_at_half[1] - wall_at_half[2]).abs() < 0.18,
            "wall2 easing diverged across rates: {wall_at_half:?}"
        );

        // 4. Vehicle (motorcycle) driving under the 2.03 m stand_bar at [7, 4]: range stays steady.
        let mut take = on_playground(Some("motorcycle"), [7., 0., -2.], 0., 0.38);
        let bike_range = take.game.desk.camera.range;
        take.game.desk.control.throttle = 0.22;
        let mut min_bike = f64::INFINITY;
        for _ in 0..180 {
            step_one(&mut take, 1. / 60.);
            min_bike = min_bike.min(take.game.view().range);
            if take.game.here().at.relative_to(oxel_ground::Location::ZERO)[2] > 7.4 {
                break;
            }
        }
        let bike_z = take.game.here().at.relative_to(oxel_ground::Location::ZERO)[2];
        assert!(
            bike_z > 7.2,
            "motorcycle only reached z={bike_z:.2} m under stand_bar"
        );
        assert!(
            min_bike >= bike_range - 0.15,
            "stand_bar pulled motorcycle camera from {bike_range:.2} to {min_bike:.2} m"
        );
    }
}
