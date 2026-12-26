//! Camera motion lives in a local frame. The lens never changes physical state.
use glam::{DMat4, DQuat, DVec2, DVec3, Mat4, Vec3};
use oxel_ground::{Location, TruckPose};
use std::f64::consts::TAU;

/// Metres to the nearest thing that is drawn. Well inside the glass in front of
/// the eye, see `depths.rs`: water that crosses it must not be cut away. Depth is
/// this over the distance in floating point, so it costs no precision far away.
pub const NEAR: f64 = 0.01;
pub const FAR: f64 = 8192.0;
const FOV: f64 = 48.0_f64.to_radians();

#[derive(Clone)]
pub struct Orbit {
    pub target: Location,
    pub yaw: f64,
    pub pitch: f64,
    pub range: f64,
    pub following: bool,
    /// Turn behind a moving vehicle.
    pub align: bool,
    /// Seconds left of looking around by hand before `align` resumes.
    pub glance: f64,
}

impl Orbit {
    pub fn chase(pose: TruckPose) -> Self {
        let front = DQuat::from_array(pose.orientation) * DVec3::Z;
        Self {
            target: pose.position.translated([0., 0.38, 0.]),
            yaw: front.x.atan2(front.z) - 0.62,
            pitch: 0.32,
            range: 8.4,
            following: true,
            align: true,
            glance: 0.,
        }
    }

    pub fn rotate(&mut self, dx: f64, dy: f64) {
        self.yaw -= dx * 0.005;
        // Far enough down to look up at the water from below.
        self.pitch = (self.pitch + dy * 0.005).clamp(-1.2, 1.551);
        self.glance = 2.5;
    }

    pub fn zoom(&mut self, steps: f64) {
        self.range = (self.range * (-0.13 * steps).exp()).clamp(0.16, 1250.);
    }

    pub fn pan(&mut self, dx: f64, dy: f64, pixels_high: f64) {
        let scale = 2. * self.range * (FOV * 0.5).tan() / pixels_high.max(1.);
        self.fly(dx * scale, dy * scale, 0.);
    }

    pub fn fly(&mut self, x: f64, z: f64, up: f64) {
        let (s, c) = self.yaw.sin_cos();
        self.target = self.target.translated([c * x + s * z, up, -s * x + c * z]);
        self.following = false;
    }

    pub fn follow(&mut self, pose: TruckPose, dt: f64) {
        if !self.following {
            return;
        }
        let front = DQuat::from_array(pose.orientation) * DVec3::Z;
        let v = DVec3::from_array(pose.velocity);
        self.glance = (self.glance - dt).max(0.);
        // A parked or reversing truck keeps the view it has.
        let pace = v.dot(front) / 6.;
        if self.align && self.glance == 0. && pace > 0.1 && front.x.hypot(front.z) > 0.35 {
            let a = front.x.atan2(front.z) - self.yaw;
            self.yaw += a.sin().atan2(a.cos()) * (1. - (-dt * 2.6 * pace.min(1.)).exp());
        }
        // Keep a world-up horizon through rolls. Small look-ahead grows with speed.
        let lead = DVec3::new(v.x, 0., v.z).clamp_length_max(13.) * self.range.min(9.) * 0.009;
        let d = DVec3::from_array(pose.position.relative_to(self.target)) + lead + DVec3::Y * 0.38;
        let alpha = if d.length() > 6. {
            1.
        } else {
            1. - (-dt * 22.).exp()
        };
        self.target = self.target.translated((d * alpha).to_array());
    }

    pub fn eye(&self) -> Location {
        let (s, c) = self.yaw.sin_cos();
        let (e, h) = self.pitch.sin_cos();
        self.target
            .translated((DVec3::new(-s * h, e, -c * h) * self.range).to_array())
    }

    /// How low the eye may go, in metres of elevation, for [`Self::lens`].
    /// `ground` is the elevation of the land at a place. Near a wall or a steep
    /// bank the eye rises before it gets there, one metre for each metre, so it
    /// neither looks into the wall nor jumps at its edge. Water is no obstacle.
    pub fn floor(&self, ground: impl Fn(Location) -> f64) -> f64 {
        const STEP: f64 = 0.14;
        let eye = self.eye();
        let mut floor = ground(eye);
        for ring in 1..=18 {
            let out = STEP * f64::from(ring);
            for k in 0..12 {
                let (s, c) = (TAU / 12. * f64::from(k)).sin_cos();
                floor = floor.max(ground(eye.translated([out * s, 0., out * c])) - out);
            }
        }
        floor
    }

    /// The camera seen from the same side with its eye at another elevation.
    pub fn with_eye_at(&self, elevation: f64) -> Self {
        let mut way = DVec3::from_array(self.eye().relative_to(self.target));
        way.y = elevation - self.target.local[1];
        let range = way.length().max(0.16);
        Self {
            range,
            pitch: (way.y / range).asin(),
            ..self.clone()
        }
    }

    pub fn lens(&self, anchor: Location, size: [u32; 2], floor_y: f64) -> Lens {
        let focus = DVec3::from_array(self.target.relative_to(anchor));
        let mut eye = DVec3::from_array(self.eye().relative_to(anchor));
        eye.y = eye.y.max(floor_y - anchor.local[1] + 0.105);
        let view = glam::dcamera::rh::view::look_at_mat4(eye, focus, DVec3::Y);
        let proj = glam::dcamera::rh::proj::directx::perspective_infinite_reverse(
            FOV,
            f64::from(size[0].max(1)) / f64::from(size[1].max(1)),
            NEAR,
        );
        let vp = proj * view;
        Lens {
            anchor,
            range: self.range as f32,
            eye: eye.as_vec3(),
            focus: focus.as_vec3(),
            view_proj: vp.as_mat4(),
            view_proj_f64: vp,
            inverse: vp.inverse(),
            size,
        }
    }
}

pub struct Lens {
    pub anchor: Location,
    pub range: f32,
    pub eye: Vec3,
    pub focus: Vec3,
    pub view_proj: Mat4,
    pub view_proj_f64: DMat4,
    pub inverse: DMat4,
    pub size: [u32; 2],
}
impl Lens {
    /// Height of a pixel on something at a distance, in metres.
    pub fn pixel_at(&self, distance_m: f32) -> f32 {
        2. * (FOV * 0.5).tan() as f32 * distance_m / self.size[1].max(1) as f32
    }

    pub fn ray(&self, pixels: [f64; 2]) -> (Location, DVec3) {
        let uv = DVec2::from_array(pixels) / DVec2::from(self.size.map(|s| f64::from(s.max(1))));
        let ndc = (uv - DVec2::splat(0.5)) * DVec2::new(2., -2.);
        let a = self.inverse.project_point3(ndc.extend(1.));
        let b = self.inverse.project_point3(ndc.extend(0.01));
        (self.anchor.translated(a.to_array()), (b - a).normalize())
    }

    /// Advance along the camera ray and bisect the first bracketed surface.
    pub fn intersect(
        &self,
        pixels: [f64; 2],
        elevation: impl Fn(Location) -> f64,
    ) -> Option<Location> {
        let (from, dir) = self.ray(pixels);
        let at = |d: f64| from.translated((dir * d).to_array());
        let mut lo = 0.;
        let mut hi = 0.;
        for _ in 0..240 {
            let p = at(hi);
            let dy = p.local[1] - elevation(p);
            if dy <= 0. {
                for _ in 0..16 {
                    let mid = (hi + lo) * 0.5;
                    let p = at(mid);
                    if p.local[1] > elevation(p) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                return Some(at(hi));
            }
            lo = hi;
            hi += (dy * 0.45).clamp(0.03, 0.23 + 0.08 * hi);
            if hi > FAR {
                break;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_and_view_agree_across_remote_frames() {
        for cell in [-1_i128 << 90, -1, 0, 1_i128 << 90] {
            let origin = Location::at_cell(cell, -cell);
            let target = origin.translated([-0.97, 0., 1.62]);
            let mut camera = Orbit::chase(TruckPose::default());
            camera.target = target;
            let lens = camera.lens(origin, [1920, 1080], 0.);
            let hit = lens.intersect([960., 540.], |_| 0.).unwrap();
            assert!(DVec3::from_array(hit.relative_to(target)).length() < 1e-5);
            let p = Vec3::from_array(target.relative_to(origin).map(|v| v as f32));
            assert!(lens.view_proj.project_point3(p).truncate().length() < 1e-6);
            let left = lens.intersect([700., 520.], |_| 0.).unwrap();
            let ndc = lens
                .view_proj
                .project_point3(Vec3::from_array(left.relative_to(origin).map(|v| v as f32)));
            assert!((960. * (ndc.x + 1.) - 700.).abs() < 0.001);
        }
    }
    #[test]
    fn flipping_does_not_invert_camera() {
        let mut pose = TruckPose {
            orientation: DQuat::IDENTITY.to_array(),
            ..Default::default()
        };
        let mut camera = Orbit::chase(pose);
        for i in 0..100 {
            pose.orientation = DQuat::from_rotation_z(i as f64 * 0.04).to_array();
            camera.follow(pose, 1. / 60.);
            assert!(camera.eye().local[1] > pose.position.local[1]);
        }
        camera.fly(2., 10., 0.);
        let target = camera.target;
        camera.follow(pose, 1.);
        assert_eq!(target, camera.target);
    }

    #[test]
    fn the_view_swings_behind_a_moving_truck_but_not_against_the_player() {
        let heading = DQuat::from_rotation_y(1.2);
        let driving = |speed: f64| TruckPose {
            orientation: heading.to_array(),
            velocity: (heading * DVec3::Z * speed).to_array(),
            ..Default::default()
        };
        let after = |mut camera: Orbit, speed: f64, seconds: f64| {
            for _ in 0..(seconds * 60.) as usize {
                camera.follow(driving(speed), 1. / 60.);
            }
            camera.yaw - 1.2
        };
        let camera = Orbit::chase(driving(0.));
        assert!((camera.yaw - 1.2 + 0.62).abs() < 1e-12);
        assert!(after(camera.clone(), 8., 3.).abs() < 0.01);
        for still in [0., -4.] {
            assert_eq!(after(camera.clone(), still, 3.), camera.yaw - 1.2);
        }
        let mut looking = camera.clone();
        looking.rotate(-100., 0.);
        let aside = looking.yaw - 1.2;
        assert_eq!(after(looking.clone(), 8., 2.), aside);
        assert!(after(looking, 8., 6.).abs() < 0.01);
    }

    #[test]
    fn millimetre_water_film_retains_depth_at_one_kilometre() {
        let mut camera = Orbit::chase(TruckPose::default());
        camera.yaw = 0.;
        camera.pitch = 0.;
        camera.range = 1000.;
        let lens = camera.lens(camera.target, [1920, 1080], -10.);
        let bed = lens.view_proj.project_point3(Vec3::ZERO).z;
        let film = lens.view_proj.project_point3(-Vec3::Z * 0.001).z;
        assert!(film > bed && bed > 0., "film {film}, bed {bed}");
    }

    #[test]
    fn the_eye_goes_under_water_and_rises_in_time_before_a_wall() {
        // A quay of 3 m, its foot under water that does not count.
        let quay = |p: Location| {
            if p.relative_to(Location::ZERO)[2] < 0. {
                0.
            } else {
                -3.
            }
        };
        let mut camera = Orbit {
            target: Location::new(0., -1., 20.),
            range: 6.,
            ..Orbit::chase(TruckPose::default())
        };
        (camera.yaw, camera.pitch) = (0., -0.2);
        let mut before = f64::NAN;
        for step in 0..760 {
            camera.target = Location::new(0., -1., 20. - 0.02 * f64::from(step));
            let eye = camera
                .lens(Location::ZERO, [1920, 1080], camera.floor(quay))
                .eye;
            assert!(
                f64::from(eye.y) > quay(Location::new(0., 0., eye.z.into())) + 0.1,
                "in the wall at {eye}"
            );
            let rise = (f64::from(eye.y) - before).abs();
            assert!(rise.is_nan() || rise < 0.16, "a jump of {rise} m at {eye}");
            before = eye.y.into();
        }
        assert!(before > 0.1, "it never came up");
    }

    #[test]
    fn an_eye_at_a_height_sees_the_same_from_the_same_side() {
        let camera = Orbit {
            yaw: 0.7,
            pitch: 0.4,
            ..Orbit::chase(TruckPose::default())
        };
        let placed = camera.with_eye_at(-0.5);
        let ([x, _, z], [a, y, b]) = (camera.eye().local, placed.eye().local);
        assert!((y + 0.5).abs() < 1e-9 && (x - a).abs() < 1e-9 && (z - b).abs() < 1e-9);
        assert_eq!(placed.target, camera.target);
    }
}
