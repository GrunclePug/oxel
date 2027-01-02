//! Camera motion lives in a local frame. The lens never changes physical state.
pub mod capture;
pub mod replay;
use glam::{DMat4, DQuat, DVec2, DVec3, Mat4, Vec3};
use oxel_systems::{Location, params, params::unit};
use std::f64::consts::TAU;

pub mod chase;
pub mod sight;

/// The part of a moving object the camera follows, in metres, local-to-world
/// rotation (x, y, z, w) and metres per second in the world.
#[derive(Clone, Copy, Debug)]
pub struct Subject {
    pub position: Location,
    pub orientation: [f64; 4],
    pub velocity: [f64; 3],
}

impl Default for Subject {
    fn default() -> Self {
        Self {
            position: Location::ZERO,
            orientation: DQuat::IDENTITY.to_array(),
            velocity: [0.; 3],
        }
    }
}

#[cfg(feature = "ground")]
impl From<oxel_ground::TruckPose> for Subject {
    fn from(pose: oxel_ground::TruckPose) -> Self {
        Self {
            position: pose.position,
            orientation: pose.orientation,
            velocity: pose.velocity,
        }
    }
}
params! {
    #[derive(Clone, Debug)]
    pub struct Follow {
        /// Share of a slope that the view goes along with. All of it would hide that there
        /// is one.
        pub slope: f64 = 0.6, "along a slope" [0.0..=1., unit::PERCENT, 0.05];
        /// How long the view takes for about two thirds of a slope.
        pub settles: f64 = 0.6, "time for a slope" [0.05..=5., "s", 0.05];
        /// How quickly the view comes round behind the craft.
        pub turns: f64 = 3.2, "turn behind" [0.2..=20., "1/s", 0.1];
        /// Faster backwards than this, and the view goes round to look there.
        pub reverse: f64 = 2.2, "reverse speed" [0.5..=50., unit::KMH];
        /// How long the craft has to go backwards until then.
        pub patience: f64 = 0.8, "reverse time" [0.0..=10., "s", 0.1];
        /// How quickly the view takes up the steps of somebody who walks.
        pub steps: f64 = 5., "steps of a walk" [1.0..=60., "1/s", 0.5];
        /// The view is never farther than this below or above where it should be.
        pub lags: f64 = 0.3, "late on a walk" [0.0..=2., "m", 0.05];
    }
}
params! {
    #[derive(Clone, Debug)]
    pub struct Clear {
        /// Room between the eye and a wall behind it.
        pub room: f64 = 0.35, "room" [0.05..=2., "m", 0.05];
        /// Half the width of a post or a trunk that may stand in the way.
        pub slim: f64 = 0.35, "slim" [0.0..=5., "m", 0.05];
        /// How quickly the view comes nearer when something is in the way.
        pub nears: f64 = 14., "nearer" [1.0..=60., "1/s", 0.5];
        /// How quickly it goes back once the way is free.
        pub backs: f64 = 2.5, "and back" [0.2..=60., "1/s", 0.1];
    }
}

/// Metres to the nearest thing that is drawn. Well inside the glass in front of
/// the eye, see `depths.rs`: water that crosses it must not be cut away. Depth is
/// this over the distance in floating point, so it costs no precision far away.
pub const NEAR: f64 = 0.01;
pub const FAR: f64 = 8192.0;
/// What a camera sees from the bottom to the top of the picture, unless told otherwise.
pub const FOV: f64 = 48.0_f64.to_radians();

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
    /// The field of view, from the bottom to the top of the picture, rad.
    pub fov: f64,
    /// How far the eye leans to its right, rad.
    pub roll: f64,
}

impl Default for Orbit {
    fn default() -> Self {
        Self::chase(Subject::default())
    }
}

impl Orbit {
    pub fn chase(pose: impl Into<Subject>) -> Self {
        let pose = pose.into();
        let front = DQuat::from_array(pose.orientation) * DVec3::Z;
        Self {
            target: pose.position.translated([0., 0.38, 0.]),
            yaw: front.x.atan2(front.z) - 0.62,
            pitch: 0.32,
            range: 8.4,
            following: true,
            align: true,
            glance: 0.,
            fov: FOV,
            roll: 0.,
        }
    }

    pub fn rotate(&mut self, dx: f64, dy: f64) {
        self.turn(-dx * 0.005, dy * 0.005);
    }
    /// By hand, in radians.
    pub fn turn(&mut self, yaw: f64, pitch: f64) {
        self.yaw += yaw;
        // Far enough down to look up at the water from below.
        // One that already looks farther goes on from there.
        let (up, down) = (self.pitch.min(-1.2), self.pitch.max(1.551));
        self.pitch = (self.pitch + pitch).clamp(up, down);
        self.glance = 2.5;
    }

    /// How much smaller some steps of the wheel make what the picture covers.
    pub fn nearer(steps: f64) -> f64 {
        (-0.13 * steps).exp()
    }
    pub fn zoom(&mut self, steps: f64) {
        self.range = (self.range * Self::nearer(steps)).clamp(0.16, 1250.);
    }

    pub fn pan(&mut self, dx: f64, dy: f64, pixels_high: f64) {
        let scale = 2. * self.range * (self.fov * 0.5).tan() / pixels_high.max(1.);
        self.fly(dx * scale, dy * scale, 0.);
    }

    pub fn fly(&mut self, x: f64, z: f64, up: f64) {
        let (s, c) = self.yaw.sin_cos();
        self.target = self.target.translated([c * x + s * z, up, -s * x + c * z]);
        self.following = false;
    }

    /// Follow a subject moving at its current velocity over this interval.
    pub fn follow(&mut self, pose: impl Into<Subject>, dt: f64) {
        let pose = pose.into();
        let distance = if dt.is_finite() {
            DVec3::from_array(pose.velocity) * dt
        } else {
            DVec3::ZERO
        };
        self.track(pose, distance, dt);
    }

    /// When the two shown poses are available, follow their actual path.
    /// The camera keeps responding in wall seconds, including in a pause.
    pub fn follow_between(&mut self, previous: Subject, pose: Subject, dt: f64) {
        let distance = DVec3::from_array(pose.position.relative_to(previous.position))
            + self.lead(pose.velocity)
            - self.lead(previous.velocity);
        self.track(pose, distance, dt);
    }

    fn lead(&self, [x, _, z]: [f64; 3]) -> DVec3 {
        DVec3::new(x, 0., z).clamp_length_max(13.) * self.range.min(9.) * 0.009
    }

    fn track(&mut self, pose: Subject, distance: DVec3, dt: f64) {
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
        let d = DVec3::from_array(pose.position.relative_to(self.target))
            + self.lead(pose.velocity)
            + DVec3::Y * 0.38;
        let travel = if d.length() > 6. || dt == f64::INFINITY {
            d
        } else if dt > 0. {
            // Integrate x' = k (aim - x) with a linearly moving aim. Holding
            // the final pose for the whole frame puts a long frame ahead
            // and a short one behind, even at perfectly constant speed.
            let span = dt * 22.;
            let alpha = -(-span).exp_m1();
            let drift = if span > 1e-6 {
                1. - alpha - alpha / span
            } else {
                -0.5 * span
            };
            d * alpha + distance * drift
        } else {
            DVec3::ZERO
        };
        self.target = self.target.translated(travel.to_array());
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
        let level = glam::dcamera::rh::view::look_at_mat4(eye, focus, DVec3::Y);
        let view = DMat4::from_rotation_z(self.roll) * level;
        let proj = glam::dcamera::rh::proj::directx::perspective_infinite_reverse(
            self.fov,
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
            fov: self.fov,
        }
    }
}

#[derive(Clone)]
pub struct Lens {
    pub anchor: Location,
    pub range: f32,
    pub eye: Vec3,
    pub focus: Vec3,
    pub view_proj: Mat4,
    pub view_proj_f64: DMat4,
    pub inverse: DMat4,
    pub size: [u32; 2],
    /// The field of view, from the bottom to the top of the picture, rad.
    pub fov: f64,
}
impl Lens {
    /// Height of a pixel on something at a distance, in metres.
    pub fn pixel_at(&self, distance_m: f32) -> f32 {
        2. * (self.fov * 0.5).tan() as f32 * distance_m / self.size[1].max(1) as f32
    }

    /// How much more one sees than with [`FOV`], as a ratio of lengths. Shaders know the
    /// pixels of that one.
    pub fn wider(&self) -> f32 {
        ((self.fov * 0.5).tan() / (FOV * 0.5).tan()) as f32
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
    fn following_a_moving_pickup_does_not_surge_on_uneven_frames() {
        for display in [30., 60., 144.] {
            for speed in [60., 82., 100.] {
                let mut subject = Subject {
                    velocity: [0., 0., speed / 3.6],
                    ..Default::default()
                };
                let mut camera = Orbit {
                    align: false,
                    ..Orbit::chase(subject)
                };
                for i in 0..(display * 3.) as usize {
                    let dt = [0.84, 1.04, 1.31, 0.81][i % 4] / display;
                    let forward = subject.velocity[2] * dt;
                    subject.position = subject.position.translated([0., 0., forward]);
                    let previous = camera.eye();
                    camera.follow(subject, dt);
                    if i > display as usize {
                        let error = (camera.eye().relative_to(previous)[2] - forward).abs();
                        assert!(
                            error < 0.001,
                            "{speed} km/h, {display} Hz: {error} m in {dt} s"
                        );
                    }
                }
            }
        }
    }
}
