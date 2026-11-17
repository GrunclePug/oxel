//! Preserved pre-retirement differential certificate.
use serde::{Deserialize, Serialize};

/// Scalar state used to measure correction motion with a baked differential
/// field. It contains no evaluated bone transforms or posed joint positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GroundMotion {
    /// Pelvis translation in body metres.
    pub root: [f64; 3],
    /// Absolute reach pitch, lateral direction and thigh bend angle.
    pub angles: [f64; 3],
    /// Authored upper-leg unit axis, sampled from the build-time table.
    pub authored_axis: [f64; 3],
    /// Baked neutral-plane residual when IK is inactive.
    pub inactive_bias: [f64; 3],
    /// Upper-leg length in body metres.
    pub upper: f64,
}

/// Build-time differential field for correction-motion validation. Games
/// obtain its basis with `oxel_anim::bake_ground_motion` alongside sole tracks.
#[derive(Clone, Copy, Debug)]
pub struct GroundMotionMetric {
    basis: &'static [[f64; 18]],
}

impl GroundMotionMetric {
    /// Pitch samples across the reachable humanoid-leg domain.
    pub const PITCH_COUNT: usize = 125;
    /// Lateral samples across the reachable humanoid-leg domain.
    pub const LATERAL_COUNT: usize = 49;
    /// First pitch sample, in radians.
    pub const PITCH_MIN: f64 = -1.55;
    /// First lateral sample, in radians.
    pub const LATERAL_MIN: f64 = -0.6;
    /// Sample spacing in radians.
    pub const STEP: f64 = 0.025;

    /// Wraps baked basis data. Invalid dimensions are rejected by `distance`.
    pub const fn new(basis: &'static [[f64; 18]]) -> Self {
        Self { basis }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "Coordinates are checked inside the finite table before indexing"
    )]
    fn jacobian(&self, q: [f64; 3]) -> Option<[oxel_core::glam::DVec3; 3]> {
        use oxel_core::glam::DVec3;
        let x = (q[0] - Self::PITCH_MIN) / Self::STEP;
        let y = (q[1] - Self::LATERAL_MIN) / Self::STEP;
        if !(0.0..=124.0).contains(&x) || !(0.0..=48.0).contains(&y) {
            return None;
        }
        let i = (x as usize).min(Self::PITCH_COUNT - 2);
        let j = (y as usize).min(Self::LATERAL_COUNT - 2);
        let a = x - f64::from(u32::try_from(i).ok()?);
        let b = y - f64::from(u32::try_from(j).ok()?);
        let lookup = |i: usize, j: usize| self.basis.get(i * Self::LATERAL_COUNT + j);
        let corners = [
            lookup(i, j)?,
            lookup(i + 1, j)?,
            lookup(i, j + 1)?,
            lookup(i + 1, j + 1)?,
        ];
        let basis: [DVec3; 6] = std::array::from_fn(|k| {
            let v = |c: usize| {
                DVec3::new(
                    corners[c][k * 3],
                    corners[c][k * 3 + 1],
                    corners[c][k * 3 + 2],
                )
            };
            v(0).lerp(v(1), a).lerp(v(2).lerp(v(3), a), b)
        });
        let cosine = oxel_core::libm::cos(q[2]);
        let sine = oxel_core::libm::sin(q[2]);
        Some([
            basis[2] * cosine + basis[3] * sine,
            basis[4] * cosine + basis[5] * sine,
            -basis[0] * sine + basis[1] * cosine,
        ])
    }

    /// Integrates a scalar motion metric with two Gauss points. Returns no
    /// estimate outside the baked domain or for non-finite data.
    pub fn distance(&self, old: GroundMotion, new: GroundMotion) -> Option<f64> {
        use oxel_core::glam::DVec3;
        if self.basis.len() != Self::PITCH_COUNT * Self::LATERAL_COUNT {
            return None;
        }
        let delta: [f64; 3] = std::array::from_fn(|i| new.angles[i] - old.angles[i]);
        let middle: [f64; 3] = std::array::from_fn(|i| (new.angles[i] + old.angles[i]) * 0.5);
        let offset = 0.5 / oxel_core::libm::sqrt(3.0);
        let first = self.jacobian(std::array::from_fn(|i| middle[i] - delta[i] * offset))?;
        let second = self.jacobian(std::array::from_fn(|i| middle[i] + delta[i] * offset))?;
        let j: [DVec3; 3] = std::array::from_fn(|i| (first[i] + second[i]) * 0.5);
        let a = new.upper;
        let base = DVec3::from_array(new.root)
            - DVec3::from_array(old.root)
            - a * (DVec3::from_array(new.authored_axis) - DVec3::from_array(old.authored_axis))
            + a * (DVec3::from_array(new.inactive_bias) - DVec3::from_array(old.inactive_bias));
        let mut squared = base.length_squared();
        for i in 0..3 {
            squared += 2.0 * a * base.dot(j[i]) * delta[i];
            for k in 0..3 {
                squared += a * a * j[i].dot(j[k]) * delta[i] * delta[k];
            }
        }
        let distance = oxel_core::libm::sqrt(squared.max(0.0)) + (new.upper - old.upper).abs();
        (squared.is_finite() && distance.is_finite()).then_some(distance)
    }

    /// Vector factor of the differential metric, preserving its norm ball
    /// when linearizing contact constraints. This is not a posed joint.
    /// Returns `None` outside the baked domain or for non-finite data.
    pub fn factor(&self, old: GroundMotion, new: GroundMotion) -> Option<oxel_core::glam::DVec3> {
        use oxel_core::glam::DVec3;
        if self.basis.len() != Self::PITCH_COUNT * Self::LATERAL_COUNT {
            return None;
        }
        let delta: [f64; 3] = std::array::from_fn(|i| new.angles[i] - old.angles[i]);
        let middle: [f64; 3] = std::array::from_fn(|i| (new.angles[i] + old.angles[i]) * 0.5);
        let offset = 0.5 / oxel_core::libm::sqrt(3.0);
        let first = self.jacobian(std::array::from_fn(|i| middle[i] - delta[i] * offset))?;
        let second = self.jacobian(std::array::from_fn(|i| middle[i] + delta[i] * offset))?;
        let mut value = DVec3::from_array(new.root)
            - DVec3::from_array(old.root)
            - new.upper
                * (DVec3::from_array(new.authored_axis) - DVec3::from_array(old.authored_axis))
            + new.upper
                * (DVec3::from_array(new.inactive_bias) - DVec3::from_array(old.inactive_bias));
        for i in 0..3 {
            value += new.upper * (first[i] + second[i]) * 0.5 * delta[i];
        }
        value.is_finite().then_some(value)
    }
}

/// Restores the original metric association for archived planner inputs.
pub fn track_metric(
    track: &oxel_core::anim_state::SoleTrack,
) -> Option<&'static GroundMotionMetric> {
    static METRIC: std::sync::LazyLock<GroundMotionMetric> = std::sync::LazyLock::new(|| {
        GroundMotionMetric::new(Box::leak(
            super::legacy_motion_bake::bake_ground_motion().into_boxed_slice(),
        ))
    });
    (!track.legs.is_empty()).then_some(&*METRIC)
}
