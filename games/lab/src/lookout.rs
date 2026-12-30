//! The views out of a craft: from the seat of its driver, over its bonnet. The eye is fixed
//! to the craft as it is drawn, so nothing near it trembles, however ticks and frames fall.
//! Its tilt is another matter. A view that takes all of it makes some people sick, so games
//! let the player choose a share.
use crate::{
    chase::{eases, pace},
    craft::Eye,
    drive::NEAREST,
    tuning::Camera,
};
use glam::{DQuat, DVec3, EulerRot};
use oxel_ground::Location;
use oxel_ground_render::camera::Orbit;
use std::f64::consts::PI;

/// Nobody looks further up or down than this, rad.
const STEEP: f64 = 0.5 * PI - 0.1;

/// Where the craft is drawn, how it stands there, and how fast it goes ahead, m/s.
#[derive(Clone, Copy, Debug)]
pub struct Mount {
    pub at: Location,
    pub turn: DQuat,
    pub speed: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Lookout {
    /// Where the head turns to: to the left and down from where the eye looks by itself, rad.
    pub look: [f64; 2],
    /// How fast it goes by itself, rad/s.
    goes: [f64; 2],
    /// Yaw and pitch of the camera as they were left. What they are away from that later is
    /// the hand of the player.
    left: Option<[f64; 2]>,
    /// Range and pitch of the view from outside, to go back to.
    outside: Option<[f64; 2]>,
}

/// How a craft that stands like this looks to a head that goes along with a share of its
/// tilt. One on its roof is on its roof for any share, or the view would leap over there.
fn steadied(turn: DQuat, share: f64) -> DQuat {
    let heading = DQuat::from_xyzw(0., turn.y, 0., turn.w);
    // Upside down it has none, and needs none.
    let heading = if heading.length_squared() > f64::EPSILON {
        heading.normalize()
    } else {
        DQuat::IDENTITY
    };
    let tilt = (turn * heading.inverse()).to_scaled_axis();
    let over = tilt.length() / PI;
    DQuat::from_scaled_axis(tilt * (share + (1. - share) * over * over)) * heading
}

impl Lookout {
    /// Puts the camera to an eye of the craft. `dt` is in seconds of the player.
    pub fn look_out(&mut self, camera: &mut Orbit, on: &Mount, eye: &Eye, like: &Camera, dt: f64) {
        self.outside.get_or_insert([camera.range, camera.pitch]);
        let hand = self.left.map_or([0.; 2], |[yaw, pitch]| {
            [camera.yaw - yaw, camera.pitch - pitch]
        });
        let yaw = self.look[0] + hand[0];
        self.look = [
            yaw.sin().atan2(yaw.cos()),
            (self.look[1] + hand[1]).clamp(-STEEP, STEEP),
        ];
        camera.glance = (camera.glance - dt).max(0.);
        // Whoever goes backwards may look there for as long as they like.
        if let Some(pace) = pace(on.speed.max(0.))
            && camera.align
            && camera.glance == 0.
        {
            for (look, goes) in self.look.iter_mut().zip(&mut self.goes) {
                (*look, *goes) = eases(*look, *goes, like.follow.turns * pace, dt);
            }
        } else {
            self.goes = [0.; 2];
        }

        let [aside, down] = self.look;
        let head = steadied(on.turn, like.tilts)
            * DQuat::from_rotation_y(aside)
            * DQuat::from_rotation_x(eye.down + down);
        (camera.yaw, camera.pitch, camera.roll) = head.to_euler(EulerRot::YXZ);
        camera.range = NEAREST;
        let at = on.turn * DVec3::from_array(eye.at) + head * DVec3::Z * NEAREST;
        camera.target = on.at.translated(at.to_array());
        self.left = Some([camera.yaw, camera.pitch]);
    }
    /// The camera flies away from there. It may come back.
    pub fn fly_off(&mut self, camera: &mut Orbit) {
        camera.roll = 0.;
        if let Some([range, _]) = self.outside.filter(|_| self.left.is_some()) {
            // It turns about something in sight and flies as fast as from outside. The
            // picture stays the same.
            let eye = camera.eye();
            camera.range = range;
            let way = eye.relative_to(camera.eye());
            camera.target = camera.target.translated(way);
        }
        (self.left, self.look, self.goes) = Default::default();
    }
    /// Back to the view from outside, that looks the same way.
    pub fn leave(&mut self, camera: &mut Orbit) {
        camera.roll = 0.;
        if let Some([range, pitch]) = self.outside {
            (camera.range, camera.pitch) = (range, pitch);
        }
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        craft::{Card, FLEET},
        field::{Field, tests::drives},
        options::Options,
    };
    use clap::Parser;
    use oxel_ground::systems::clock::Simulation;
    use oxel_walker::skeleton::Joint;

    const EYE: Eye = Eye {
        name: "Cab",
        at: [0.4, 1., -0.3],
        down: 0.,
    };
    fn on(turn: DQuat, speed: f64) -> Mount {
        Mount {
            at: Location::new(3., 2., -7.),
            turn,
            speed,
        }
    }
    /// The axes of the camera, as the lens has them.
    fn axes(camera: &Orbit) -> DQuat {
        DQuat::from_euler(EulerRot::YXZ, camera.yaw, camera.pitch, camera.roll)
    }
    fn seen(turn: DQuat, share: f64) -> Orbit {
        let like = Camera {
            tilts: share,
            ..Camera::default()
        };
        let mut camera = Orbit::default();
        Lookout::default().look_out(&mut camera, &on(turn, 0.), &EYE, &like, 0.01);
        camera
    }

    #[test]
    fn the_eye_stays_at_its_place_and_takes_its_share_of_the_tilt() {
        let heading = DQuat::from_rotation_y(2.1);
        for tilt in [
            DQuat::from_rotation_x(-0.3),
            DQuat::from_rotation_z(0.3),
            DQuat::from_axis_angle(DVec3::new(0.6, 0., 0.8), 0.3),
        ] {
            let turn = heading * tilt;
            for share in [0., 0.7, 1.] {
                let camera = seen(turn, share);
                let at = DVec3::from_array(camera.eye().relative_to(on(turn, 0.).at));
                assert!((at - turn * DVec3::from_array(EYE.at)).length() < 1e-9);
                let over = (axes(&camera) * DVec3::Y).angle_between(DVec3::Y);
                assert!((over - 0.3 * share).abs() < 0.004, "{share}: {over}");
                let way = axes(&camera) * DVec3::Z;
                assert!((way.x.atan2(way.z) - 2.1).abs() < 0.05, "{way}");
            }
            assert!(axes(&seen(turn, 1.)).angle_between(turn) < 1e-6);
        }
    }
    #[test]
    fn nothing_leaps_when_it_rolls_over() {
        for axis in [DVec3::X, DVec3::Z, DVec3::new(0.6, 0.5, 0.62).normalize()] {
            for share in [0., 0.7, 1.] {
                let mut last: Option<DQuat> = None;
                for step in 0..1300 {
                    let turn = DQuat::from_axis_angle(axis, 0.01 * f64::from(step) + 0.003);
                    let now = axes(&seen(DQuat::from_rotation_y(0.4) * turn, share));
                    if let Some(last) = last {
                        let went = now.angle_between(last);
                        assert!(went < 0.08, "{went} rad about {axis} at {step}, {share}");
                    }
                    last = Some(now);
                }
            }
        }
    }
    #[test]
    fn the_head_goes_back_ahead_on_the_way_but_not_at_once_or_backwards() {
        let after = |speed: f64, seconds: f64, rate: f64| {
            let (mut out, mut camera) = (Lookout::default(), Orbit::default());
            let (on, like) = (on(DQuat::from_rotation_y(3.), speed), Camera::default());
            out.look_out(&mut camera, &on, &EYE, &like, 0.);
            camera.rotate(-200., 40.);
            for _ in 0..(seconds * rate).round() as u32 {
                out.look_out(&mut camera, &on, &EYE, &like, 1. / rate);
            }
            out.look
        };
        for (speed, seconds) in [(8., 2.), (0., 9.), (-4., 9.)] {
            let [aside, down] = after(speed, seconds, 60.);
            assert!((aside - 1.).abs() < 1e-6 && (down - 0.2).abs() < 1e-6);
        }
        let ways = [30., 60., 240.].map(|rate| after(8., 3., rate));
        for [aside, down] in ways {
            assert!((aside - ways[1][0]).abs() < 0.06 && down < 0.2, "{ways:?}");
        }
        assert!(after(8., 6., 60.)[0].abs() < 0.01);
    }
    #[test]
    fn from_outside_it_looks_as_before() {
        let mut camera = Orbit::default();
        let before = (camera.range, camera.pitch);
        let mut out = Lookout::default();
        let on = on(DQuat::from_rotation_z(0.5), 0.);
        for _ in 0..3 {
            out.look_out(&mut camera, &on, &EYE, &Camera::default(), 0.01);
        }
        assert!(camera.range < 1. && camera.roll > 0.1);
        out.leave(&mut camera);
        assert_eq!(
            (camera.range, camera.pitch, camera.roll),
            (before.0, before.1, 0.)
        );
    }
    #[test]
    fn the_free_camera_begins_where_the_eye_is_and_flies_as_fast_as_ever() {
        let mut camera = Orbit::default();
        let range = camera.range;
        let mut out = Lookout::default();
        let on = on(DQuat::from_rotation_y(0.5), 0.);
        out.look_out(&mut camera, &on, &EYE, &Camera::default(), 0.01);
        let (eye, yaw, pitch) = (camera.eye(), camera.yaw, camera.pitch);
        for _ in 0..3 {
            out.fly_off(&mut camera);
        }
        let off = DVec3::from_array(camera.eye().relative_to(eye));
        assert!(off.length() < 1e-9, "{off}");
        assert_eq!(
            (camera.range, camera.yaw, camera.pitch),
            (range, yaw, pitch)
        );
    }
    /// Every craft with eyes, on its way between two ticks. What is drawn of it stands still
    /// before the eye, also where its parts and its middle go by different ways.
    #[test]
    fn the_craft_does_not_tremble_before_the_eye() {
        for card in FLEET
            .iter()
            .filter(|c| !c.eyes.is_empty() && !c.is_pickup())
        {
            let opts = Options::parse_from(["test", "--map", "lake", "--craft", card.key]);
            let mut field = Field::new(opts.map, opts.site().unwrap(), 42, opts.craft);
            field.command(vec![drives(1.)]);
            let begins = field.state().crafts[field.report.helm].at;
            let mut out = Lookout::default();
            // The longest tick that the game takes.
            for tick in 0..80 {
                let was = field.state().crafts[field.report.helm].clone();
                field.step(1. / 30.);
                let now = field.state().crafts[field.report.helm].clone();
                for eye in card.eyes {
                    let places = [0., 0.3, 0.5, 0.8, 1.].map(|t| {
                        let shown = was.towards(&now, t);
                        let on = Mount {
                            at: shown.at,
                            turn: DQuat::from_array(shown.turn),
                            speed: 0.,
                        };
                        let mut camera = Orbit::default();
                        out.look_out(&mut camera, &on, eye, &Camera::default(), 0.01);
                        let part = &shown.parts[0];
                        DQuat::from_array(part.turn).inverse()
                            * DVec3::from_array(camera.eye().relative_to(part.at))
                    });
                    for place in places {
                        let off = (place - places[0]).length();
                        assert!(off < 1e-6, "{card:?} in tick {tick}: {off} m");
                    }
                }
            }
            let ends = field.state().crafts[field.report.helm].at;
            let way = DVec3::from_array(ends.relative_to(begins)).length();
            assert!(way > 0.5, "{card:?} went only {way} m");
        }
    }
    /// Seen from the seat the arms and the wheel are where one's own would be.
    #[test]
    fn the_seat_is_where_the_head_of_the_driver_is() {
        let (mut far, mut seats) = (vec![], 0);
        for card in FLEET.iter().filter(|c| c.only.is_none() && !c.bench) {
            let opts = Options::parse_from(["test", "--map", "lake", "--craft", card.key]);
            let mut field = Field::new(opts.map, opts.site().unwrap(), 42, opts.craft);
            field.command(vec![drives(0.)]);
            field.step(1. / 60.);
            let craft = field.state().crafts[field.report.helm].clone();
            let Some(driver) = craft.seated.first() else {
                continue;
            };
            seats += 1;
            // Between the eyes, as `oxel_walker::Shown::eye` has it.
            let head = driver.joints[Joint::Head as usize];
            let eyes = DVec3::from_array(driver.place.relative_to(craft.at))
                + DVec3::from_array(head.at)
                + DQuat::from_array(head.turn) * DVec3::new(0., 0.043, 0.1);
            let eyes = DQuat::from_array(craft.turn).inverse() * eyes;
            let seat = card.eyes.last().map(|e| DVec3::from_array(e.at));
            if seat.is_none_or(|seat| (seat - eyes).length() > 0.12) {
                far.push(format!(
                    "{card:?} has {seat:?}, and the eyes are at {eyes:.3}"
                ));
            }
        }
        assert!(far.is_empty(), "{far:#?}");
        assert!(
            seats >= oxel_vehicle::fleet::all().len(),
            "only {seats} have a driver"
        );
    }
    #[test]
    fn every_eye_is_in_or_on_its_craft() {
        let eyes = FLEET
            .iter()
            .flat_map(|c: &Card| c.eyes.iter().map(move |e| (c, e)));
        for (card, eye) in eyes {
            let far = DVec3::from_array(eye.at).length();
            assert!(far < card.reach, "{} of {card:?}", eye.name);
        }
    }
}
