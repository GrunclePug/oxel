//! Stage 2: the anchored canvas (SPEC 8.3).
//!
//! The world is rasterized onto an image plane fixed to an anchor orientation,
//! through a window centred on the anchor's axis. While the anchor holds, the
//! projection used for rasterizing doesn't change at all, so turning doesn't
//! re-rasterize anything: not even floating-point rounding differs. (A window
//! that followed the view in whole pixels would change the projection's
//! offset, and the rasterizer's sub-pixel snapping turns those rounding
//! differences into whole columns of flipped pixels along vertical edges.) The present pass maps screen pixels to canvas pixels
//! through the homography in [`Projection::screen_to_canvas`].

use oxel_core::CameraState;
use oxel_core::glam::{DMat3, DMat4, DQuat, DVec2, DVec3, DVec4};
use oxel_core::libm;

/// Stabilizer settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StabilizerConfig {
    /// Off: the canvas is the screen, re-rasterized every frame (the naive baseline).
    pub enabled: bool,
    /// Re-anchor when the view direction is this far from the anchor's (radians).
    pub theta: f64,
    /// Re-anchor when the twist about the view direction exceeds this (radians).
    pub phi: f64,
    /// Lattice step anchors snap to (radians).
    pub lattice: f64,
}

impl Default for StabilizerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            theta: 3f64.to_radians(),
            phi: 3f64.to_radians(),
            lattice: 2f64.to_radians(),
        }
    }
}

impl StabilizerConfig {
    /// Canvas margin in pixels on each side, for an internal size with focal length `f`.
    ///
    /// Canvas margins (x, y) in pixels on each side, for a screen of `screen`
    /// pixels with focal length `focal`.
    ///
    /// Measured, not estimated: every orientation the thresholds accept
    /// (swing up to `theta` in any direction combined with twist up to `phi`)
    /// is sampled, and the margin covers the furthest the screen's edge reaches
    /// on the anchor plane, plus two pixels of slack.
    pub fn margins(&self, screen: (u32, u32), focal: f64) -> (u32, u32) {
        if !self.enabled {
            return (0, 0);
        }
        let (w, h) = (f64::from(screen.0), f64::from(screen.1));
        let mut edge = Vec::new();
        for i in 0..=16 {
            let t = f64::from(i) / 16.0;
            edge.extend([(t * w, 0.0), (t * w, h), (0.0, t * h), (w, t * h)]);
        }
        let (mut ex, mut ey) = (0.0f64, 0.0f64);
        for d in 0..72 {
            let dir = f64::from(d) * 5f64.to_radians();
            let axis = DVec3::new(libm::cos(dir), libm::sin(dir), 0.0);
            for swing_amount in [self.theta * 0.5, self.theta] {
                for twist in [-self.phi, 0.0, self.phi] {
                    let camera = DQuat::from_axis_angle(axis, swing_amount)
                        * DQuat::from_axis_angle(DVec3::NEG_Z, twist);
                    let p = Projection {
                        eye: DVec3::ZERO,
                        anchor: DQuat::IDENTITY,
                        camera,
                        focal,
                        origin: (0, 0),
                        canvas: screen,
                        screen,
                    };
                    for &(x, y) in &edge {
                        if let Some(uv) = p.screen_to_plane(DVec2::new(x, y)) {
                            ex = ex.max(uv.x.abs() - w / 2.0);
                            ey = ey.max(uv.y.abs() - h / 2.0);
                        }
                    }
                }
            }
        }
        // Margins are a few dozen pixels; the clamp keeps absurd settings bounded.
        let m = |e: f64| (libm::ceil(e.max(0.0)) + 2.0).min(4096.0) as u32;
        (m(ex), m(ey))
    }
}

/// An anchor: the orientation of the image plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Orientation, from anchor space (x right, y up, -z forward) to world.
    pub rot: DQuat,
}

/// Everything needed to project into one frame's canvas, and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    /// Eye position in the realm.
    pub eye: DVec3,
    /// Anchor orientation.
    pub anchor: DQuat,
    /// True camera orientation.
    pub camera: DQuat,
    /// Focal length in pixels (same for screen and canvas).
    pub focal: f64,
    /// Plane pixel coordinates of the canvas's top-left corner.
    pub origin: (i64, i64),
    /// Canvas size in pixels.
    pub canvas: (u32, u32),
    /// Screen (internal resolution) size in pixels.
    pub screen: (u32, u32),
}

/// The stabilizer's result for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stabilized {
    /// How to project into this frame's canvas.
    pub projection: Projection,
    /// Whether the anchor changed this frame.
    pub rebased: bool,
}

/// Keeps the anchor between frames.
#[derive(Clone, Debug, Default)]
pub struct Stabilizer {
    anchor: Option<Anchor>,
}

impl Stabilizer {
    /// The anchor kept from the last frame, if any (SPEC 8.8).
    pub fn anchor(&self) -> Option<DQuat> {
        self.anchor.map(|a| a.rot)
    }

    /// A stabilizer that resumes from `anchor`, as kept by [`Stabilizer::anchor`].
    pub fn resumed(anchor: Option<DQuat>) -> Self {
        Self {
            anchor: anchor.map(|rot| Anchor { rot }),
        }
    }

    /// Chooses this frame's anchor and window for `camera` at screen size
    /// `screen`, on a canvas of size `canvas` (see [`canvas_size`]).
    pub fn update(
        &mut self,
        config: &StabilizerConfig,
        camera: &CameraState,
        screen: (u32, u32),
        canvas: (u32, u32),
    ) -> Stabilized {
        let cam_rot = camera.rotation();
        let focal = focal_length(camera.vfov, screen.1);
        if !config.enabled {
            self.anchor = None;
            // The screen sits in the middle of the canvas (which, off, is the screen).
            let mx = i64::from((canvas.0 - screen.0) / 2);
            let my = i64::from((canvas.1 - screen.1) / 2);
            let projection = Projection {
                eye: camera.pos,
                anchor: cam_rot,
                camera: cam_rot,
                focal,
                origin: (-i64::from(screen.0 / 2) - mx, -i64::from(screen.1 / 2) - my),
                canvas,
                screen,
            };
            return Stabilized {
                projection,
                rebased: true,
            };
        }
        let mut rebased = false;
        let mut anchor = match self.anchor {
            Some(a) if within(config, a.rot, cam_rot) => a,
            _ => {
                rebased = true;
                snapped(config, camera, cam_rot)
            }
        };
        let mut projection = place(camera.pos, anchor.rot, cam_rot, focal, canvas, screen);
        if projection.is_none() {
            // The view doesn't fit from this anchor: try the lattice, then the camera itself.
            rebased = true;
            anchor = snapped(config, camera, cam_rot);
            projection = place(camera.pos, anchor.rot, cam_rot, focal, canvas, screen);
            if projection.is_none() {
                anchor = Anchor { rot: cam_rot };
                projection = place(camera.pos, cam_rot, cam_rot, focal, canvas, screen);
            }
        }
        self.anchor = Some(anchor);
        let projection = projection
            .expect("a canvas at least as large as the screen fits the camera's own view");
        Stabilized {
            projection,
            rebased,
        }
    }
}

/// The canvas size for a screen of `screen` pixels and a vertical field of view `vfov`.
///
/// A camera whose field of view is narrower than `vfov` needs more margin than
/// this gives; its view then doesn't fit, and the stabilizer re-anchors more often.
pub fn canvas_size(config: &StabilizerConfig, screen: (u32, u32), vfov: f64) -> (u32, u32) {
    let (mx, my) = config.margins(screen, focal_length(vfov, screen.1));
    (screen.0 + 2 * mx, screen.1 + 2 * my)
}

/// Focal length in pixels for a vertical field of view over `height` pixels.
pub fn focal_length(vfov: f64, height: u32) -> f64 {
    f64::from(height) / 2.0 / libm::tan(vfov / 2.0)
}

/// Whether the camera is still within the anchor's thresholds.
fn within(config: &StabilizerConfig, anchor: DQuat, camera: DQuat) -> bool {
    let rel = anchor.inverse() * camera;
    let forward = rel * DVec3::NEG_Z;
    let deviation = libm::acos(forward.dot(DVec3::NEG_Z).clamp(-1.0, 1.0));
    let twist = twist_about_forward(rel);
    deviation <= config.theta && twist.abs() <= config.phi
}

/// The rotation angle of `q` about -Z (swing-twist decomposition).
fn twist_about_forward(q: DQuat) -> f64 {
    // Projecting q's vector part onto the axis leaves the twist quaternion (0, 0, z, w).
    let angle = 2.0 * libm::atan2(q.z, q.w);
    // Wrap to (-pi, pi].
    let tau = std::f64::consts::TAU;
    let mut a = angle % tau;
    if a > std::f64::consts::PI {
        a -= tau;
    } else if a <= -std::f64::consts::PI {
        a += tau;
    }
    a
}

/// The camera's yaw, pitch and roll snapped to the lattice, or the camera itself
/// if the snapped orientation is already outside the thresholds (near the poles).
fn snapped(config: &StabilizerConfig, camera: &CameraState, cam_rot: DQuat) -> Anchor {
    let snap = |a: f64| libm::round(a / config.lattice) * config.lattice;
    let lattice = CameraState {
        yaw: snap(camera.yaw),
        pitch: snap(camera.pitch),
        roll: snap(camera.roll),
        ..*camera
    }
    .rotation();
    if within(config, lattice, cam_rot) {
        Anchor { rot: lattice }
    } else {
        Anchor { rot: cam_rot }
    }
}

/// Places the canvas window on the anchor plane, centred on the anchor's axis,
/// or `None` if the camera's view doesn't fit inside it.
fn place(
    eye: DVec3,
    anchor: DQuat,
    camera: DQuat,
    focal: f64,
    canvas: (u32, u32),
    screen: (u32, u32),
) -> Option<Projection> {
    let mut p = Projection {
        eye,
        anchor,
        camera,
        focal,
        origin: (0, 0),
        canvas,
        screen,
    };
    // Fixed for the anchor's lifetime: the projection must not change between frames.
    p.origin = (-i64::from(canvas.0 / 2), -i64::from(canvas.1 / 2));
    let (w, h) = (f64::from(screen.0), f64::from(screen.1));
    let samples = [
        (0.0, 0.0),
        (w / 2.0, 0.0),
        (w, 0.0),
        (w, h / 2.0),
        (w, h),
        (w / 2.0, h),
        (0.0, h),
        (0.0, h / 2.0),
    ];
    for (x, y) in samples {
        let c = p.screen_to_canvas(DVec2::new(x, y))?;
        // One pixel of slack so the screen's edge pixels sample inside the canvas.
        let inside = c.x >= 1.0
            && c.y >= 1.0
            && c.x <= f64::from(canvas.0) - 1.0
            && c.y <= f64::from(canvas.1) - 1.0;
        if !inside {
            return None;
        }
    }
    Some(p)
}

impl Projection {
    /// The world direction of a point on the screen, in screen pixels (y down).
    pub fn screen_dir(&self, s: DVec2) -> DVec3 {
        let (w, h) = (f64::from(self.screen.0), f64::from(self.screen.1));
        self.camera * DVec3::new(s.x - w / 2.0, -(s.y - h / 2.0), -self.focal)
    }

    /// The anchor plane coordinates (pixels, y down) of world direction `dir`,
    /// or `None` if it points behind the plane.
    pub fn dir_to_plane(&self, dir: DVec3) -> Option<DVec2> {
        let a = self.anchor.inverse() * dir;
        if a.z >= -1e-9 {
            return None;
        }
        Some(DVec2::new(
            self.focal * a.x / -a.z,
            -self.focal * a.y / -a.z,
        ))
    }

    /// Plane coordinates of a screen point.
    pub fn screen_to_plane(&self, s: DVec2) -> Option<DVec2> {
        self.dir_to_plane(self.screen_dir(s))
    }

    /// Canvas coordinates (pixels from the canvas's top-left) of a screen point.
    pub fn screen_to_canvas(&self, s: DVec2) -> Option<DVec2> {
        let p = self.screen_to_plane(s)?;
        Some(p - DVec2::new(self.origin.0 as f64, self.origin.1 as f64))
    }

    /// Canvas coordinates of world point `x`, or `None` behind the eye.
    pub fn world_to_canvas(&self, x: DVec3) -> Option<DVec2> {
        let p = self.dir_to_plane(x - self.eye)?;
        Some(p - DVec2::new(self.origin.0 as f64, self.origin.1 as f64))
    }

    /// The world direction (unit length) through canvas point `c`.
    pub fn canvas_dir(&self, c: DVec2) -> DVec3 {
        let u = c.x + self.origin.0 as f64;
        let v = c.y + self.origin.1 as f64;
        (self.anchor * DVec3::new(u, -v, -self.focal)).normalize()
    }

    /// Screen coordinates of a canvas point, or `None` if it's behind the camera.
    pub fn canvas_to_screen(&self, c: DVec2) -> Option<DVec2> {
        let cam = self.camera.inverse() * self.canvas_dir(c);
        if cam.z >= -1e-9 {
            return None;
        }
        let (w, h) = (f64::from(self.screen.0), f64::from(self.screen.1));
        Some(DVec2::new(
            self.focal * cam.x / -cam.z + w / 2.0,
            -self.focal * cam.y / -cam.z + h / 2.0,
        ))
    }

    /// The canvas rectangle (origin, size) that shows the screen, in whole
    /// canvas pixels: what a screenshot of the canvas crops to.
    pub fn screen_crop(&self) -> (u32, u32) {
        let (w, h) = (f64::from(self.screen.0), f64::from(self.screen.1));
        let center = self
            .screen_to_canvas(DVec2::new(w / 2.0, h / 2.0))
            .unwrap_or(DVec2::new(
                f64::from(self.canvas.0) / 2.0,
                f64::from(self.canvas.1) / 2.0,
            ));
        let max_x = self.canvas.0 - self.screen.0;
        let max_y = self.canvas.1 - self.screen.1;
        let x = libm::round(center.x - w / 2.0).clamp(0.0, f64::from(max_x));
        let y = libm::round(center.y - h / 2.0).clamp(0.0, f64::from(max_y));
        // Clamped to the canvas, so both fit in u32.
        (x as u32, y as u32)
    }

    /// Clip space from camera-relative world space (the eye at the origin), for
    /// rasterizing this canvas: the anchor's rotation and an off-axis, infinite,
    /// reverse-Z projection of the window. `near` is the near plane distance.
    pub fn clip_from_relative(&self, near: f64) -> DMat4 {
        let (cw, ch) = (f64::from(self.canvas.0), f64::from(self.canvas.1));
        let (ox, oy) = (self.origin.0 as f64, self.origin.1 as f64);
        let f = self.focal;
        // NDC x = (u - ox) / cw * 2 - 1 and NDC y = 1 - (v - oy) / ch * 2, with
        // u = f x / -z and v = -f y / -z; w = -z and depth = near / -z.
        let proj = DMat4::from_cols(
            DVec4::new(2.0 * f / cw, 0.0, 0.0, 0.0),
            DVec4::new(0.0, 2.0 * f / ch, 0.0, 0.0),
            DVec4::new(2.0 * ox / cw + 1.0, -(1.0 + 2.0 * oy / ch), 0.0, -1.0),
            DVec4::new(0.0, 0.0, near, 0.0),
        );
        proj * DMat4::from_quat(self.anchor.inverse())
    }

    /// The homography from screen pixels to canvas pixels, as a 3x3 matrix on
    /// homogeneous (x, y, 1). Used by the present pass.
    pub fn screen_to_canvas_matrix(&self) -> DMat3 {
        let (w, h) = (f64::from(self.screen.0), f64::from(self.screen.1));
        let f = self.focal;
        // Screen pixel -> camera-space direction.
        let k_screen_inv = DMat3::from_cols(
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(0.0, -1.0, 0.0),
            DVec3::new(-w / 2.0, h / 2.0, -f),
        );
        let rel = DMat3::from_quat(self.anchor.inverse() * self.camera);
        // Anchor-space direction (x, y, z) -> canvas (u - ox, v - oy) on homogeneous -z.
        let (ox, oy) = (self.origin.0 as f64, self.origin.1 as f64);
        let k_canvas = DMat3::from_cols(
            DVec3::new(f, 0.0, 0.0),
            DVec3::new(0.0, -f, 0.0),
            DVec3::new(ox, oy, -1.0),
        );
        k_canvas * rel * k_screen_inv
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(yaw_deg: f64, pitch_deg: f64, roll_deg: f64) -> CameraState {
        CameraState {
            pos: DVec3::new(1.0, 2.0, 3.0),
            yaw: yaw_deg.to_radians(),
            pitch: pitch_deg.to_radians(),
            roll: roll_deg.to_radians(),
            vfov: 60f64.to_radians(),
        }
    }

    const SCREEN: (u32, u32) = (320, 180);

    fn canvas(config: &StabilizerConfig) -> (u32, u32) {
        canvas_size(config, SCREEN, 60f64.to_radians())
    }

    #[test]
    fn naive_mode_maps_the_screen_onto_the_canvas() {
        let config = StabilizerConfig {
            enabled: false,
            ..Default::default()
        };
        let mut st = Stabilizer::default();
        let p = st
            .update(&config, &cam(10.0, 5.0, 0.0), SCREEN, canvas(&config))
            .projection;
        assert_eq!(p.canvas, SCREEN);
        for (x, y) in [(0.5, 0.5), (160.25, 90.75), (319.5, 179.5)] {
            let c = p.screen_to_canvas(DVec2::new(x, y)).expect("in front");
            assert!((c - DVec2::new(x, y)).length() < 1e-9, "{c}");
        }
        assert_eq!(p.screen_crop(), (0, 0));
    }

    #[test]
    fn at_rest_on_the_lattice_the_display_is_a_whole_pixel_shift() {
        let mut st = Stabilizer::default();
        let config = StabilizerConfig::default();
        let s = st.update(&config, &cam(4.0, -2.0, 0.0), SCREEN, canvas(&config));
        assert!(s.rebased);
        let p = s.projection;
        let (mx, my) = ((p.canvas.0 - p.screen.0) / 2, (p.canvas.1 - p.screen.1) / 2);
        for (x, y) in [(0.5, 0.5), (100.5, 30.5), (319.5, 179.5)] {
            let c = p.screen_to_canvas(DVec2::new(x, y)).expect("in front");
            let want = DVec2::new(x + f64::from(mx), y + f64::from(my));
            assert!((c - want).length() < 1e-9, "{c}");
        }
        assert_eq!(p.screen_crop(), (mx, my));
    }

    #[test]
    fn the_view_fits_everywhere_the_thresholds_accept() {
        // Every accepted orientation must fit the canvas from its anchor, or the
        // stabilizer would fall back and re-anchor more often than theta says.
        for theta_deg in [2.0f64, 3.0, 5.0, 8.0] {
            for vfov_deg in [50.0f64, 60.0, 75.0, 90.0] {
                let config = StabilizerConfig {
                    theta: theta_deg.to_radians(),
                    phi: theta_deg.to_radians(),
                    lattice: (theta_deg * 2.0 / 3.0).to_radians(),
                    enabled: true,
                };
                let vfov = vfov_deg.to_radians();
                let canvas = canvas_size(&config, SCREEN, vfov);
                let focal = focal_length(vfov, SCREEN.1);
                for d in 0..36 {
                    let dir = f64::from(d) * 10f64.to_radians() + 0.05;
                    let axis = DVec3::new(libm::cos(dir), libm::sin(dir), 0.0);
                    for twist in [-0.999, 0.0, 0.999] {
                        let anchor = DQuat::from_rotation_y(0.3) * DQuat::from_rotation_x(-0.2);
                        let camera = anchor
                            * DQuat::from_axis_angle(axis, config.theta * 0.999)
                            * DQuat::from_axis_angle(DVec3::NEG_Z, config.phi * twist);
                        if !within(&config, anchor, camera) {
                            continue;
                        }
                        let fits = place(DVec3::ZERO, anchor, camera, focal, canvas, SCREEN);
                        assert!(
                            fits.is_some(),
                            "theta {theta_deg} vfov {vfov_deg} dir {d} twist {twist} doesn't fit"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_turn_near_the_poles_and_with_roll_stays_on_the_lattice() {
        let config = StabilizerConfig::default();
        let mut st = Stabilizer::default();
        let mut rebases = 0;
        for i in 0..400 {
            let yaw = f64::from(i) * 0.4;
            let s = st.update(&config, &cam(yaw, -80.0, 7.0), SCREEN, canvas(&config));
            if s.rebased {
                rebases += 1;
                // Anchors come from the lattice, so returning brings them back.
                let mut again = Stabilizer::default();
                let a = again.update(&config, &cam(yaw, -80.0, 7.0), SCREEN, canvas(&config));
                assert_eq!(a.projection.anchor, s.projection.anchor);
            }
        }
        // Looking down, yaw is mostly twist: 0.4 * sin(80) = 0.39 degrees per frame.
        // Snapping yaw and roll to the 2-degree lattice leaves at least 2 degrees of
        // twist budget, so a re-anchor comes at most every 5 frames.
        assert!(rebases <= 400 / 5, "{rebases} rebases");
    }

    #[test]
    fn turning_within_a_cell_keeps_every_canvas_pixel_on_its_direction() {
        let config = StabilizerConfig::default();
        let mut st = Stabilizer::default();
        let first = st
            .update(&config, &cam(4.0, 0.0, 0.0), SCREEN, canvas(&config))
            .projection;
        // Pixel (i, j) of plane coordinates must keep its world direction.
        let plane_dir = |p: &Projection, u: f64, v: f64| {
            p.canvas_dir(DVec2::new(u - p.origin.0 as f64, v - p.origin.1 as f64))
        };
        for step in 1..=20 {
            let yaw = 4.0 + f64::from(step) * 0.11;
            let s = st.update(&config, &cam(yaw, 0.7, 0.0), SCREEN, canvas(&config));
            assert!(!s.rebased, "step {step} rebased");
            for (u, v) in [(0.5, 0.5), (-80.5, 40.5), (150.5, -60.5)] {
                let a = plane_dir(&first, u, v);
                let b = plane_dir(&s.projection, u, v);
                assert!(
                    a.angle_between(b) < 1e-12,
                    "plane pixel moved at step {step}"
                );
            }
            assert_eq!(s.projection.anchor, first.anchor);
        }
    }

    #[test]
    fn rebases_past_theta_and_on_twist() {
        let config = StabilizerConfig::default();
        let cases = [
            (cam(4.0, 0.0, 0.0), cam(4.0 + 3.5, 0.0, 0.0), true),
            (cam(4.0, 0.0, 0.0), cam(4.0 + 2.5, 0.0, 0.0), false),
            (cam(4.0, 0.0, 0.0), cam(4.0, 0.0, 3.5), true),
            (cam(4.0, 0.0, 0.0), cam(4.0, 0.0, 2.5), false),
            (cam(0.0, 60.0, 0.0), cam(0.0, 62.5, 0.0), false),
        ];
        for (i, (a, b, want)) in cases.into_iter().enumerate() {
            let mut st = Stabilizer::default();
            st.update(&config, &a, SCREEN, canvas(&config));
            assert_eq!(
                st.update(&config, &b, SCREEN, canvas(&config)).rebased,
                want,
                "case {i}"
            );
        }
    }

    #[test]
    fn returning_to_an_orientation_returns_the_same_anchor() {
        let config = StabilizerConfig::default();
        let mut st = Stabilizer::default();
        let start = st
            .update(&config, &cam(31.0, 7.0, 0.0), SCREEN, canvas(&config))
            .projection;
        st.update(&config, &cam(60.0, 7.0, 0.0), SCREEN, canvas(&config));
        let back = st
            .update(&config, &cam(31.0, 7.0, 0.0), SCREEN, canvas(&config))
            .projection;
        assert_eq!(start, back);
    }

    #[test]
    fn screen_and_canvas_round_trip_and_the_matrix_agrees() {
        let config = StabilizerConfig::default();
        let mut st = Stabilizer::default();
        st.update(&config, &cam(10.0, 20.0, 1.0), SCREEN, canvas(&config));
        let p = st
            .update(&config, &cam(11.7, 21.1, 2.2), SCREEN, canvas(&config))
            .projection;
        let h = p.screen_to_canvas_matrix();
        for (x, y) in [(0.0, 0.0), (160.0, 90.0), (320.0, 180.0), (12.3, 170.9)] {
            let s = DVec2::new(x, y);
            let c = p.screen_to_canvas(s).expect("in front");
            let back = p.canvas_to_screen(c).expect("in front");
            assert!((back - s).length() < 1e-9);
            let m = h * DVec3::new(x, y, 1.0);
            assert!((DVec2::new(m.x / m.z, m.y / m.z) - c).length() < 1e-9);
        }
    }

    #[test]
    fn clip_matrix_agrees_with_canvas_projection() {
        let config = StabilizerConfig::default();
        let mut st = Stabilizer::default();
        st.update(&config, &cam(0.0, 0.0, 0.0), SCREEN, canvas(&config));
        let p = st
            .update(&config, &cam(1.9, -1.2, 0.5), SCREEN, canvas(&config))
            .projection;
        let clip = p.clip_from_relative(0.05);
        let world = p.eye + DVec3::new(0.7, -0.4, -5.0);
        let c = p.world_to_canvas(world).expect("in front");
        let h = clip * (world - p.eye).extend(1.0);
        let ndc = DVec2::new(h.x / h.w, h.y / h.w);
        let (cw, ch) = (f64::from(p.canvas.0), f64::from(p.canvas.1));
        let from_ndc = DVec2::new((ndc.x + 1.0) / 2.0 * cw, (1.0 - ndc.y) / 2.0 * ch);
        assert!((from_ndc - c).length() < 1e-9, "{from_ndc} vs {c}");
        assert!((h.z / h.w - 0.05 / 5.0).abs() < 1e-12, "reverse-Z depth");
    }
}
