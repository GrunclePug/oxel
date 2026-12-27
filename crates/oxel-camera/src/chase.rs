//! How the view behind a craft moves by itself: it turns behind the way the craft goes,
//! also backwards, and looks along a slope and not into it. The hand of the player always
//! goes first, and what they turned stays turned.
use crate::tuning::Follow;
use glam::{DQuat, DVec3};
use oxel_ground::TruckPose;
use oxel_ground_render::camera::Orbit;
use std::f64::consts::PI;

/// How much of its speed a view has that turns by itself beside a craft this fast, m/s.
/// With a parked one it stays as it is.
pub fn pace(speed: f64) -> Option<f64> {
    let pace = (speed.abs() / 6.).min(1.);
    (pace >= 0.1).then_some(pace)
}
/// What is left of a way after `dt` seconds, and how fast it changes then. Quicker for a
/// larger `w`. Exact for any step, see Lowe 2004, "Critically damped ease-in/ease-out
/// smoothing".
pub fn eases(way: f64, rate: f64, w: f64, dt: f64) -> (f64, f64) {
    let b = rate + w * way;
    let fades = (-w * dt).exp();
    ((way + b * dt) * fades, (b - w * (way + b * dt)) * fades)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Chase {
    /// Radians by which a slope has tilted the view.
    leans: f64,
    /// Radians a second.
    swings: f64,
    /// How long the craft has gone backwards, s, and whether the view looks there.
    backing: f64,
    behind: bool,
}
impl Chase {
    /// Moves a view that follows and stays behind. `dt` is in seconds of the player.
    pub fn go(&mut self, camera: &mut Orbit, pose: &TruckPose, like: &Follow, dt: f64) {
        let front = DQuat::from_array(pose.orientation) * DVec3::Z;
        let speed = DVec3::from_array(pose.velocity).dot(front);
        let flat = front.x.hypot(front.z);
        // One that lies on its side or its roof has no slope and no way.
        let upright = flat > 0.35;
        let free = camera.following && camera.align && camera.glance == 0. && upright;

        self.backing = if speed < -like.reverse {
            self.backing + dt
        } else {
            0.
        };
        self.behind = self.backing > like.patience || self.behind && speed < 0.3;

        let slope = if upright { front.y.atan2(flat) } else { 0. };
        let slope = if self.behind { -slope } else { slope };
        let wants = if free {
            -like.slope * slope
        } else {
            self.leans
        };
        let step = (wants - self.leans) * (1. - (-dt / like.settles).exp());
        // Only what the view did goes back later.
        let pitch = (camera.pitch + step).clamp(-1.2, 1.551);
        self.leans += pitch - camera.pitch;
        camera.pitch = pitch;

        let Some(pace) = pace(speed).filter(|_| free) else {
            self.swings = 0.;
            return;
        };
        let way = front.x.atan2(front.z) + if self.behind { PI } else { 0. };
        let off = way - camera.yaw;
        let off = off.sin().atan2(off.cos());
        let w = like.turns * pace;
        // A craft that brakes slows its view down too, or the view would swing past it.
        if self.swings * off > 0. {
            let most = w * off.abs();
            self.swings = self.swings.clamp(-most, most);
        }
        let left;
        (left, self.swings) = eases(-off, self.swings, w, dt);
        camera.yaw += left + off;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn going(speed: f64, slope: f64, heading: f64) -> TruckPose {
        let turn = DQuat::from_rotation_y(heading) * DQuat::from_rotation_x(-slope);
        TruckPose {
            orientation: turn.to_array(),
            velocity: (turn * DVec3::Z * speed).to_array(),
            ..TruckPose::default()
        }
    }
    fn view(pose: &TruckPose) -> Orbit {
        let mut camera = Orbit::chase(*pose);
        camera.yaw = 0.;
        camera
    }
    /// The same drive at 30, 60 and 240 frames a second.
    fn after(pose: TruckPose, seconds: f64) -> [(f64, f64); 3] {
        [30., 60., 240.].map(|rate: f64| {
            let (mut chase, mut camera) = (Chase::default(), view(&pose));
            for _ in 0..(seconds * rate).round() as u32 {
                chase.go(&mut camera, &pose, &Follow::default(), 1. / rate);
            }
            (camera.yaw, camera.pitch)
        })
    }

    #[test]
    fn uphill_the_view_looks_up_the_road_and_on_the_flat_it_is_as_before() {
        let flat = view(&going(8., 0., 0.)).pitch;
        for (slope, wanted) in [(0., 0.), (0.35, -0.21), (-0.35, 0.21)] {
            for (_, pitch) in after(going(8., slope, 0.), 4.) {
                assert!((pitch - flat - wanted).abs() < 0.01, "{slope}: {pitch}");
            }
        }
    }
    #[test]
    fn a_view_that_comes_round_stops_with_a_craft_that_brakes() {
        let (mut chase, mut camera) = (Chase::default(), view(&going(6., 0., 1.5)));
        for frame in 0..600 {
            let speed = if frame < 18 { 6. } else { 0.7 };
            let pose = going(speed, 0., 1.5);
            chase.go(&mut camera, &pose, &Follow::default(), 1. / 60.);
            assert!(camera.yaw < 1.5 + 1e-6, "past it: {}", camera.yaw);
        }
        assert!(camera.yaw > 1.4, "{}", camera.yaw);
    }
    #[test]
    fn a_hill_leaves_the_view_as_the_player_had_it() {
        let mut camera = view(&going(8., 0., 0.));
        camera.pitch = -1.1;
        let mut chase = Chase::default();
        for slope in [0.5, 0.] {
            for _ in 0..600 {
                let pose = going(8., slope, 0.);
                chase.go(&mut camera, &pose, &Follow::default(), 1. / 60.);
            }
        }
        assert!((camera.pitch + 1.1).abs() < 0.01, "{}", camera.pitch);
    }
    #[test]
    fn it_comes_round_without_a_jerk_or_overshoot_at_any_rate() {
        let pose = going(8., 0., 1.5);
        let all = after(pose, 0.7);
        for (yaw, _) in all {
            assert!((yaw - all[1].0).abs() < 1e-6, "{all:?}");
        }
        let (mut chase, mut camera, mut last) = (Chase::default(), view(&pose), 0.);
        let mut most = 0_f64;
        for frame in 0..240 {
            chase.go(&mut camera, &pose, &Follow::default(), 1. / 60.);
            let rate = 60. * (camera.yaw - last);
            if frame == 0 {
                assert!(rate < 0.4, "it leaps off at {rate} rad/s");
            }
            assert!(camera.yaw < 1.5 + 1e-6, "too far: {}", camera.yaw);
            (most, last) = (most.max(rate), camera.yaw);
        }
        assert!(most < 2.2 && (camera.yaw - 1.5).abs() < 0.01, "{most}");
    }
    #[test]
    fn backwards_it_goes_round_but_not_for_a_short_push() {
        let back = going(-5., 0., 0.);
        for (yaw, _) in after(back, 0.7) {
            assert!(yaw.abs() < 1e-9, "at once: {yaw}");
        }
        for (yaw, _) in after(back, 5.) {
            assert!((yaw.abs() - PI).abs() < 0.02, "{yaw}");
        }
    }
    #[test]
    fn the_hand_goes_first() {
        let pose = going(8., 0.3, 1.);
        let (mut chase, mut camera) = (Chase::default(), view(&pose));
        camera.glance = 1.;
        let before = (camera.yaw, camera.pitch);
        chase.go(&mut camera, &pose, &Follow::default(), 0.1);
        assert_eq!((camera.yaw, camera.pitch), before);
    }
}
