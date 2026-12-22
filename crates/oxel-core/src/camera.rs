//! Camera rigs: first person, third person with a colliding boom,
//! and the player rig that toggles between them.
//!
//! Rigs run in the simulation each tick, so the camera is deterministic and
//! recorded like everything else. They don't depend on physics: the game
//! passes a sphere cast `cast(from, to, radius)` that returns the fraction of
//! the way travelled before a hit.

use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::snapshot::CameraState;

/// Pitch limit in first person, just short of straight up and down.
pub const FIRST_PERSON_PITCH: f64 = 1.55;
/// Lowest third-person pitch (looking down), -60 degrees.
pub const THIRD_PERSON_PITCH_MIN: f64 = -60.0 * std::f64::consts::PI / 180.0;
/// Highest third-person pitch (looking up), +70 degrees.
pub const THIRD_PERSON_PITCH_MAX: f64 = 70.0 * std::f64::consts::PI / 180.0;
/// Ticks a mode change takes.
pub const BLEND_TICKS: u32 = 10;
/// Shortest and longest third-person boom.
pub const BOOM_RANGE: (f64, f64) = (0.2, 10.0);
/// The boom [`PlayerRig::zoom`] keeps to: in to a hand's width for close-ups
/// of any part of the body, out to the longest boom.
pub const ZOOM_RANGE: (f64, f64) = BOOM_RANGE;
/// How far [`PlayerRig::nudge`] moves the third-person pivot from where it started, in
/// metres: sideways either way, then down and up.
pub const NUDGE_RANGE: (f64, f64, f64) = (2.0, 1.2, 1.5);
/// The body fades as the camera nears its centre line: drawn whole beyond the
/// second distance, gone inside the first, so a close-up keeps it and only a
/// camera about to pass inside it loses it.
pub const FADE_RANGE: (f64, f64) = (0.12, 0.22);
/// How far the shoulder stays off a wall it was cast into, so the boom cast
/// that starts there doesn't graze the wall.
const SKIN: f64 = 0.01;

/// A camera at the eyes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonRig {
    /// Eye height above the feet.
    pub eye_height: f64,
    /// Rotation about +Y; 0 looks down -Z.
    pub yaw: f64,
    /// Up and down; positive looks up.
    pub pitch: f64,
}

impl Default for FirstPersonRig {
    fn default() -> Self {
        Self {
            eye_height: 1.6,
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

impl FirstPersonRig {
    /// The camera for a body whose feet are at `body`.
    pub fn camera(&self, body: DVec3) -> CameraState {
        CameraState {
            pos: body + DVec3::Y * self.eye_height,
            yaw: self.yaw,
            pitch: self.pitch,
            ..CameraState::default()
        }
    }
}

/// A camera behind the shoulder on a boom that shortens when it would pass
/// through something.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThirdPersonRig {
    /// Offset from the feet, in the body's yaw frame: shoulder (+x right) and head height.
    pub pivot: DVec3,
    /// Rotation about +Y.
    pub yaw: f64,
    /// Up and down, within the third-person limits.
    pub pitch: f64,
    /// Desired distance behind the pivot, within [`BOOM_RANGE`].
    pub boom: f64,
    /// Radius of the camera's collision sphere.
    pub radius: f64,
    /// How far the boom grows back per tick after a hit.
    pub recover: f64,
    #[serde(default)]
    pub current: f64,
}

impl Default for ThirdPersonRig {
    fn default() -> Self {
        Self {
            pivot: DVec3::new(0.35, 1.6, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            boom: 3.0,
            radius: 0.2,
            recover: 0.1,
            current: 0.0,
        }
    }
}

impl ThirdPersonRig {
    /// Steps the boom one tick and returns the camera for a body at `body`.
    pub fn update(
        &mut self,
        body: DVec3,
        cast: impl FnMut(DVec3, DVec3, f64) -> Option<f64>,
    ) -> CameraState {
        self.update_blended(body, 1.0, self.recover, cast)
    }

    /// The boom length after collision and recovery.
    pub fn current(&self) -> f64 {
        self.current
    }

    /// As [`Self::update`], with the shoulder offset and boom scaled by `t`
    /// (0 is the eye at head height, 1 is full third person), and the boom
    /// growing by at most `grow` this tick.
    fn update_blended(
        &mut self,
        body: DVec3,
        t: f64,
        grow: f64,
        mut cast: impl FnMut(DVec3, DVec3, f64) -> Option<f64>,
    ) -> CameraState {
        let turn = DQuat::from_rotation_y(self.yaw);
        let rot = turn * DQuat::from_rotation_x(self.pitch);
        let mut head = body + DVec3::Y * self.pivot.y;
        // The pivot can be in a low ceiling. Cast up to it from a point a
        // radius and a skin above the feet: that sphere sits inside any
        // capsule at least a radius wide, so the cast starts clear.
        let low = body + DVec3::Y * (self.radius + SKIN);
        let rise = self.pivot.y - (self.radius + SKIN);
        if rise > 0.0
            && let Some(f) = cast(low, head, self.radius)
        {
            head = low + DVec3::Y * (f * rise - SKIN).max(0.0);
        }
        // The shoulder can be in a wall when the body stands against one.
        let side = turn * DVec3::new(self.pivot.x, 0.0, self.pivot.z) * t;
        let reach_side = side.length();
        let shoulder = if reach_side > 0.0 {
            let f = cast(head, head + side, self.radius)
                .map_or(1.0, |f| (f - SKIN / reach_side).max(0.0));
            head + side * f
        } else {
            head
        };
        let boom = self.boom.clamp(BOOM_RANGE.0, BOOM_RANGE.1) * t;
        let back = rot * DVec3::Z;
        let reach = cast(shoulder, shoulder + back * boom, self.radius).map_or(boom, |f| f * boom);
        // Shorten at once; grow back at a capped rate.
        self.current = reach.min(self.current + grow).max(0.0);
        CameraState {
            pos: shoulder + back * self.current,
            yaw: self.yaw,
            pitch: self.pitch,
            ..CameraState::default()
        }
    }
}

/// Which rig the player sees through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraMode {
    /// At the eyes.
    #[default]
    FirstPerson,
    /// Behind the shoulder.
    ThirdPerson,
}

/// How the player's body should be drawn this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyView {
    /// Not drawn, but casting shadows; the viewmodel is drawn instead.
    ShadowOnly,
    /// Drawn, faded out over `fade` of 16 texels (0 is solid).
    Drawn {
        /// Texels of 16 left out.
        fade: u8,
    },
}

/// The player's camera: both rigs, one look direction, and a mode toggle that
/// blends over [`BLEND_TICKS`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerRig {
    /// The first-person rig; its yaw and pitch are the player's look.
    pub first: FirstPersonRig,
    /// The third-person rig.
    pub third: ThirdPersonRig,
    pub mode: CameraMode,
    pub toggled: bool,
    // 0 is first person, BLEND_TICKS full third person.
    pub blend: u32,
    /// The third-person pivot and boom before [`Self::zoom`] or [`Self::nudge`]
    /// changed them; going back to third person restores them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<(DVec3, f64)>,
    #[serde(skip)]
    pub view: Option<CameraState>,
}

impl PlayerRig {
    /// Turns the look by `yaw` and `pitch` radians, within the current mode's pitch limits.
    pub fn look(&mut self, yaw: f64, pitch: f64) {
        self.first.yaw += yaw;
        let (lo, hi) = self.pitch_limits();
        self.first.pitch = (self.first.pitch + pitch).clamp(lo, hi);
    }

    /// Zooms the third-person camera: each step in shortens the boom by a
    /// sixth, each step out (negative) lengthens it, within [`ZOOM_RANGE`].
    pub fn zoom(&mut self, steps: f64) {
        self.keep_home();
        let boom = self.third.boom * libm::pow(5.0 / 6.0, steps);
        self.third.boom = boom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
    }

    /// Moves the third-person pivot `right` and `up` metres in the body's
    /// frame, within [`NUDGE_RANGE`] of where it started.
    pub fn nudge(&mut self, right: f64, up: f64) {
        let (home, _) = self.keep_home();
        let (side, down, high) = NUDGE_RANGE;
        let pivot = &mut self.third.pivot;
        pivot.x = (pivot.x + right).clamp(home.x - side, home.x + side);
        pivot.y = (pivot.y + up).clamp(home.y - down, home.y + high);
    }

    /// Remembers the pivot and boom before the first zoom or nudge.
    fn keep_home(&mut self) -> (DVec3, f64) {
        *self.home.get_or_insert((self.third.pivot, self.third.boom))
    }

    /// The look direction about +Y.
    pub fn yaw(&self) -> f64 {
        self.first.yaw
    }

    /// The look direction up and down.
    pub fn pitch(&self) -> f64 {
        self.first.pitch
    }

    /// Switches mode. Entering third person grows the boom over the next
    /// ticks; leaving shrinks it, then switches.
    pub fn toggle(&mut self) {
        self.toggled = !self.toggled;
    }

    /// The mode the camera shows: third person from the tick it starts to
    /// grow the boom until the tick it has shrunk back to the eyes.
    pub fn mode(&self) -> CameraMode {
        if self.mode == CameraMode::ThirdPerson || self.blend > 0 {
            CameraMode::ThirdPerson
        } else {
            CameraMode::FirstPerson
        }
    }

    /// The camera state from the last update, if one has run.
    pub fn view(&self) -> Option<CameraState> {
        self.view
    }

    /// Sets the camera state from the last update, for restoring saves.
    pub fn set_view(&mut self, view: Option<CameraState>) {
        self.view = view;
    }

    fn pitch_limits(&self) -> (f64, f64) {
        if self.mode() == CameraMode::ThirdPerson || self.toggled {
            (THIRD_PERSON_PITCH_MIN, THIRD_PERSON_PITCH_MAX)
        } else {
            (-FIRST_PERSON_PITCH, FIRST_PERSON_PITCH)
        }
    }

    /// Steps one tick for a body whose feet are at `body` and returns the camera.
    pub fn update(
        &mut self,
        body: DVec3,
        cast: impl FnMut(DVec3, DVec3, f64) -> Option<f64>,
    ) -> CameraState {
        if self.toggled {
            self.toggled = false;
            self.mode = match self.mode {
                CameraMode::FirstPerson => CameraMode::ThirdPerson,
                CameraMode::ThirdPerson => CameraMode::FirstPerson,
            };
            // Coming back to third person starts from the camera's own place again.
            if self.mode == CameraMode::ThirdPerson
                && let Some((pivot, boom)) = self.home.take()
            {
                self.third.pivot = pivot;
                self.third.boom = boom;
            }
            let (lo, hi) = self.pitch_limits();
            self.first.pitch = self.first.pitch.clamp(lo, hi);
        }
        // Third person counts up while it's the mode; leaving counts down.
        let entering = self.mode == CameraMode::ThirdPerson && self.blend < BLEND_TICKS;
        self.blend = match self.mode {
            CameraMode::ThirdPerson => (self.blend + 1).min(BLEND_TICKS),
            CameraMode::FirstPerson => self.blend.saturating_sub(1),
        };
        self.third.yaw = self.first.yaw;
        self.third.pitch = self.first.pitch;
        let camera = if self.blend == 0 {
            self.third.current = 0.0;
            self.first.camera(body)
        } else {
            // From the eye (shoulder 0, boom 0) out to the full rig.
            let mut third = self.third;
            third.pivot.y =
                self.first.eye_height + (self.third.pivot.y - self.first.eye_height) * self.t();
            // While blending in, the boom keeps pace with the blend.
            let grow = if entering {
                self.third
                    .recover
                    .max(self.third.boom / f64::from(BLEND_TICKS))
            } else {
                self.third.recover
            };
            let camera = third.update_blended(body, self.t(), grow, cast);
            self.third.current = third.current;
            camera
        };
        self.view = Some(camera);
        camera
    }

    fn t(&self) -> f64 {
        f64::from(self.blend) / f64::from(BLEND_TICKS)
    }

    /// How to draw the body for the camera of the last update: shadow-only at
    /// the eyes, otherwise drawn and faded out when the camera is within
    /// [`FADE_RANGE`] of the body (the line from the feet to the head).
    pub fn body_view(&self, body: DVec3) -> BodyView {
        if self.blend == 0 {
            return BodyView::ShadowOnly;
        }
        // Her whole height, wherever the pivot was slid to: the top of the head
        // is a little above the eyes.
        let top = self.third.pivot.y.max(self.first.eye_height + 0.15);
        let head = body + DVec3::Y * top;
        let d = self.view.map_or(0.0, |c| {
            let along = (c.pos - body).dot(head - body) / (head - body).length_squared().max(1e-12);
            c.pos.distance(body + (head - body) * along.clamp(0.0, 1.0))
        });
        let (inside, near) = FADE_RANGE;
        let hidden = ((near - d) / (near - inside)).clamp(0.0, 1.0);
        // At most 16, so the cast can't truncate.
        BodyView::Drawn {
            fade: (hidden * 16.0).ceil() as u8,
        }
    }
}

/// Turns `from` toward `to` (radians about +Y) by at most `max`, the short way round.
pub fn turn_toward(from: f64, to: f64, max: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let mut d = (to - from) % tau;
    if d > tau / 2.0 {
        d -= tau;
    } else if d < -tau / 2.0 {
        d += tau;
    }
    from + d.clamp(-max, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall across +Z at z = `wall`: casts heading for it stop where the sphere touches it.
    fn wall_behind(wall: f64) -> impl FnMut(DVec3, DVec3, f64) -> Option<f64> {
        move |from: DVec3, to: DVec3, r: f64| {
            let stop = wall - r;
            if to.z > stop && to.z > from.z {
                Some(((stop - from.z) / (to.z - from.z)).clamp(0.0, 1.0))
            } else {
                None
            }
        }
    }

    fn clear(_: DVec3, _: DVec3, _: f64) -> Option<f64> {
        None
    }

    #[test]
    fn first_person_is_at_the_eyes() {
        let rig = FirstPersonRig {
            eye_height: 1.6,
            yaw: 0.5,
            pitch: -0.2,
        };
        let cam = rig.camera(DVec3::new(1.0, 2.0, 3.0));
        assert_eq!(cam.pos, DVec3::new(1.0, 3.6, 3.0));
        assert_eq!((cam.yaw, cam.pitch), (0.5, -0.2));
    }

    #[test]
    fn the_boom_sits_behind_the_shoulder() {
        let mut rig = ThirdPersonRig::default();
        let mut cam = rig.update(DVec3::ZERO, clear);
        // Recovering from 0 at 0.1 m per tick reaches the 3 m boom in 30 ticks.
        for _ in 0..30 {
            cam = rig.update(DVec3::ZERO, clear);
        }
        assert!((rig.current() - 3.0).abs() < 1e-12);
        assert!(
            (cam.pos - DVec3::new(0.35, 1.6, 3.0)).length() < 1e-12,
            "{}",
            cam.pos
        );
    }

    #[test]
    fn zoom_and_nudge_stay_in_range_and_reset_on_return_to_third_person() {
        let mut rig = PlayerRig::default();
        rig.toggle();
        rig.update(DVec3::ZERO, clear);
        let (pivot, boom) = (rig.third.pivot, rig.third.boom);
        rig.zoom(1.0);
        assert!((rig.third.boom - boom * 5.0 / 6.0).abs() < 1e-12);
        rig.zoom(-100.0);
        assert_eq!(rig.third.boom, ZOOM_RANGE.1);
        rig.zoom(100.0);
        assert_eq!(rig.third.boom, ZOOM_RANGE.0);
        // In open space the camera really gets that close.
        for _ in 0..40 {
            rig.update(DVec3::ZERO, clear);
        }
        assert!(
            (rig.third.current() - ZOOM_RANGE.0).abs() < 1e-9,
            "{}",
            rig.third.current()
        );
        assert!(ZOOM_RANGE.0 < 0.25, "close-ups reach a hand's width");
        rig.nudge(10.0, -10.0);
        assert_eq!(rig.third.pivot.x, pivot.x + NUDGE_RANGE.0);
        assert_eq!(rig.third.pivot.y, pivot.y - NUDGE_RANGE.1);
        rig.nudge(-0.5, 0.25);
        assert_eq!(rig.home, Some((pivot, boom)), "home is the first place");
        let saved = ron::to_string(&rig).unwrap();
        let mut rig: PlayerRig = ron::from_str(&saved).unwrap();
        assert_eq!(rig.home, Some((pivot, boom)));
        // To first person and back: the camera is where it started.
        rig.toggle();
        rig.update(DVec3::ZERO, clear);
        rig.toggle();
        rig.update(DVec3::ZERO, clear);
        assert_eq!((rig.third.pivot, rig.third.boom), (pivot, boom));
        assert_eq!(rig.home, None);
        assert!(!ron::to_string(&rig).unwrap().contains("home:"));
    }

    #[test]
    fn the_boom_shortens_at_once_and_recovers_slowly() {
        let mut rig = ThirdPersonRig::default();
        for _ in 0..40 {
            rig.update(DVec3::ZERO, clear);
        }
        // A wall 1.2 m behind: the sphere stops 1.0 m back, at once.
        let cam = rig.update(DVec3::ZERO, wall_behind(1.2));
        assert!((cam.pos.z - 1.0).abs() < 1e-12, "{}", cam.pos);
        // Clear again: 0.1 m back per tick.
        let cam = rig.update(DVec3::ZERO, clear);
        assert!((cam.pos.z - 1.1).abs() < 1e-12, "{}", cam.pos);
        for _ in 0..19 {
            rig.update(DVec3::ZERO, clear);
        }
        assert!((rig.current() - 3.0).abs() < 1e-12);
    }

    #[test]
    fn the_camera_never_passes_the_wall() {
        let mut rig = ThirdPersonRig::default();
        for tick in 0..120 {
            // The wall approaches and backs off again.
            let wall = 0.5 + (f64::from(tick % 60) - 30.0).abs() / 10.0;
            let cam = rig.update(DVec3::ZERO, wall_behind(wall));
            assert!(
                cam.pos.z <= wall - rig.radius + 1e-12,
                "tick {tick}: {} vs {wall}",
                cam.pos.z
            );
        }
    }

    #[test]
    fn toggling_blends_out_and_back_over_ten_ticks() {
        let mut rig = PlayerRig::default();
        let body = DVec3::new(2.0, 0.0, 0.0);
        let eye = rig.update(body, clear).pos;
        assert_eq!(eye, DVec3::new(2.0, 1.6, 0.0));
        assert_eq!(rig.body_view(body), BodyView::ShadowOnly);
        rig.toggle();
        // Still at the eyes until the next update moves the camera.
        assert_eq!(rig.mode(), CameraMode::FirstPerson);
        let mut last = 0.0;
        for tick in 1..=BLEND_TICKS {
            let cam = rig.update(body, clear);
            assert_eq!(rig.mode(), CameraMode::ThirdPerson);
            let d = cam.pos.distance(eye);
            assert!(d > last, "tick {tick}: grows");
            last = d;
            // The boom keeps pace with the blend: 0.3 m a tick to 3 m.
            let want = 3.0 * f64::from(tick) / f64::from(BLEND_TICKS);
            assert!((rig.third.current() - want).abs() < 1e-9, "tick {tick}");
        }
        // Full rig after ten ticks.
        let full = DVec3::new(2.35, 1.6, 3.0);
        assert!((rig.update(body, clear).pos - full).length() < 1e-9);
        assert_eq!(rig.body_view(body), BodyView::Drawn { fade: 0 });
        rig.toggle();
        // Leaving shrinks the boom while staying in third person, then switches.
        for tick in 1..BLEND_TICKS {
            rig.update(body, clear);
            assert_eq!(rig.mode(), CameraMode::ThirdPerson, "tick {tick}");
            assert!(
                matches!(rig.body_view(body), BodyView::Drawn { .. }),
                "tick {tick}"
            );
        }
        assert_eq!(rig.update(body, clear).pos, eye);
        assert_eq!(rig.mode(), CameraMode::FirstPerson);
        assert_eq!(rig.body_view(body), BodyView::ShadowOnly);
    }

    /// A ceiling at y = `top`: casts reaching above `top - r` stop there; a
    /// cast starting in contact always hits.
    fn ceiling(top: f64) -> impl FnMut(DVec3, DVec3, f64) -> Option<f64> {
        move |from: DVec3, to: DVec3, r: f64| {
            let stop = top - r;
            if from.y > stop - 1e-12 {
                Some(0.0)
            } else if to.y > stop {
                Some(((stop - from.y) / (to.y - from.y)).clamp(0.0, 1.0))
            } else {
                None
            }
        }
    }

    fn short_rig() -> ThirdPersonRig {
        let mut rig = ThirdPersonRig::default();
        rig.pivot.y = 1.5;
        rig.radius = 0.2;
        rig
    }

    #[test]
    fn a_low_ceiling_lowers_the_pivot() {
        let mut rig = short_rig();
        let body = DVec3::new(1.0, 0.0, -2.0);
        for tick in 0..40 {
            let cam = rig.update(body, ceiling(1.6));
            assert!(cam.pos.y + rig.radius <= 1.6, "tick {tick}: {}", cam.pos);
            assert!(
                (cam.pos.y - (1.4 - SKIN)).abs() < 1e-9,
                "tick {tick}: {}",
                cam.pos
            );
        }
        // The boom is unaffected: the ceiling only bounds upward casts.
        assert!((rig.current() - 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_ceiling_at_the_pivot_lowers_it_by_a_radius() {
        let mut rig = short_rig();
        let cam = rig.update(DVec3::ZERO, ceiling(1.5));
        assert!((cam.pos.y - (1.3 - SKIN)).abs() < 1e-9, "{}", cam.pos);
    }

    #[test]
    fn the_pivot_returns_on_the_first_clear_tick() {
        let mut rig = short_rig();
        for _ in 0..40 {
            rig.update(DVec3::ZERO, ceiling(1.6));
        }
        let cam = rig.update(DVec3::ZERO, clear);
        assert_eq!(cam.pos.y, 1.5);
    }

    #[test]
    fn nothing_overhead_matches_the_old_formula() {
        // Recorded from the code before the pivot cast: the default rig at
        // yaw 0.4, pitch -0.3 from (1, 2, 3) after 40 clear ticks.
        let mut rig = ThirdPersonRig {
            yaw: 0.4,
            pitch: -0.3,
            ..ThirdPersonRig::default()
        };
        let body = DVec3::new(1.0, 2.0, 3.0);
        let mut cam = rig.update(body, clear);
        for _ in 0..40 {
            cam = rig.update(body, clear);
        }
        let turn = DQuat::from_rotation_y(0.4);
        let old = body
            + DVec3::Y * 1.6
            + turn * DVec3::new(0.35, 0.0, 0.0)
            + turn * DQuat::from_rotation_x(-0.3) * DVec3::Z * 3.0;
        assert_eq!(cam.pos, old);
    }

    #[test]
    fn a_shoulder_against_a_wall_keeps_its_boom() {
        // A wall on the right at x = 0.32 that only stops motion into it
        // (casts that start touching and move along it are clear).
        let mut wall = |from: DVec3, to: DVec3, r: f64| {
            let stop = 0.32 - r;
            if to.x > stop && to.x > from.x {
                Some(((stop - from.x) / (to.x - from.x)).clamp(0.0, 1.0))
            } else if from.x > stop - 1e-9 {
                // Grazing: a cast that starts in contact always hits.
                Some(0.0)
            } else {
                None
            }
        };
        let mut rig = ThirdPersonRig::default();
        let mut cam = rig.update(DVec3::ZERO, &mut wall);
        for _ in 0..40 {
            cam = rig.update(DVec3::ZERO, &mut wall);
        }
        assert!((rig.current() - 3.0).abs() < 1e-9, "{}", rig.current());
        // The shoulder stops a skin short of the wall.
        assert!((cam.pos.x - (0.12 - SKIN)).abs() < 1e-9, "{}", cam.pos);
    }

    #[test]
    fn look_carries_over_and_pitch_limits_follow_the_mode() {
        let mut rig = PlayerRig::default();
        rig.look(0.3, -1.4);
        assert_eq!((rig.yaw(), rig.pitch()), (0.3, -1.4));
        rig.toggle();
        // A pending toggle into third person already limits the look.
        rig.look(0.0, -0.1);
        assert_eq!(rig.pitch(), THIRD_PERSON_PITCH_MIN);
        rig.update(DVec3::ZERO, clear);
        // Third person clamps to -60 degrees and keeps the yaw.
        assert_eq!((rig.yaw(), rig.pitch()), (0.3, THIRD_PERSON_PITCH_MIN));
        rig.look(0.0, 3.0);
        assert_eq!(rig.pitch(), THIRD_PERSON_PITCH_MAX);
        let cam = rig.update(DVec3::ZERO, clear);
        assert_eq!((cam.yaw, cam.pitch), (0.3, THIRD_PERSON_PITCH_MAX));
    }

    #[test]
    fn the_body_fades_only_when_the_camera_is_about_to_enter_it() {
        let fade = |shoulder: f64, wall: f64| {
            let mut rig = PlayerRig::default();
            rig.toggle();
            rig.third.pivot.x = shoulder;
            for _ in 0..20 {
                rig.update(DVec3::ZERO, wall_behind(wall));
            }
            let BodyView::Drawn { fade } = rig.body_view(DVec3::ZERO) else {
                panic!("third person draws the body");
            };
            fade
        };
        // A pivot slid down to the knees and a camera at the eyes, just behind
        // the head: measured against her whole height, so she fades.
        let mut rig = PlayerRig::default();
        rig.toggle();
        rig.third.pivot = DVec3::new(0.0, 0.3, 0.0);
        rig.update(DVec3::ZERO, clear);
        rig.view = Some(CameraState {
            pos: DVec3::new(0.0, rig.first.eye_height, 0.05),
            ..CameraState::default()
        });
        assert_eq!(rig.body_view(DVec3::ZERO), BodyView::Drawn { fade: 16 });
        // Pushed in behind the shoulder, 0.35 m from the centre line: still whole.
        assert_eq!(fade(0.35, 0.3), 0);
        // Centred and pushed right against the head: gone.
        assert_eq!(fade(0.0, 0.05), 16);
        // Centred, 0.17 m back: half way.
        assert!((6..=10).contains(&fade(0.0, 0.37)), "{}", fade(0.0, 0.37));
    }

    #[test]
    fn turning_takes_the_short_way_and_caps_the_rate() {
        let pi = std::f64::consts::PI;
        let cases = [
            (0.0, 1.0, 0.2, 0.2),
            (0.0, -1.0, 0.2, -0.2),
            (0.0, 0.1, 0.2, 0.1),
            // From just under +pi to just over -pi is a short step forward.
            (pi - 0.05, -pi + 0.05, 0.2, pi + 0.05),
            (-pi + 0.05, pi - 0.05, 0.2, -pi - 0.05),
        ];
        for (from, to, max, want) in cases {
            let got = turn_toward(from, to, max);
            assert!(
                (got - want).abs() < 1e-12,
                "{from} -> {to}: {got}, want {want}"
            );
        }
    }
}
