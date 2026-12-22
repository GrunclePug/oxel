//! Preserved pre-retirement differential bake.
use oxel_core::glam::DVec3;
/// Bakes the universal reach-surface differential field for
/// [`super::legacy_motion::GroundMotionMetric`]. Call from a game's build
/// script; runtime only interpolates this field and evaluates a scalar metric.
pub fn bake_ground_motion() -> Vec<[f64; 18]> {
    use super::legacy_motion::GroundMotionMetric as Metric;
    let axes = |pitch: f64, lateral: f64| {
        let d = DVec3::new(
            oxel_core::libm::sin(lateral),
            -oxel_core::libm::cos(lateral) * oxel_core::libm::cos(pitch),
            oxel_core::libm::cos(lateral) * oxel_core::libm::sin(pitch),
        );
        [d, (-DVec3::Z + d * d.z).normalize()]
    };
    let mut basis = Vec::with_capacity(Metric::PITCH_COUNT * Metric::LATERAL_COUNT);
    for i in 0..Metric::PITCH_COUNT {
        let pitch = Metric::PITCH_MIN
            + f64::from(u32::try_from(i).expect("pitch table index fits u32")) * Metric::STEP;
        for j in 0..Metric::LATERAL_COUNT {
            let lateral = Metric::LATERAL_MIN
                + f64::from(u32::try_from(j).expect("lateral table index fits u32")) * Metric::STEP;
            let [d, b] = axes(pitch, lateral);
            let [dp, bp] = axes(pitch + 1e-6, lateral);
            let [dm, bm] = axes(pitch - 1e-6, lateral);
            let [dl, bl] = axes(pitch, lateral + 1e-6);
            let [dr, br] = axes(pitch, lateral - 1e-6);
            let vectors = [
                d,
                b,
                (dp - dm) / 2e-6,
                (bp - bm) / 2e-6,
                (dl - dr) / 2e-6,
                (bl - br) / 2e-6,
            ];
            basis.push(std::array::from_fn(|k| vectors[k / 3][k % 3]));
        }
    }
    basis
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn baked_metric_measures_bending_and_inactive_plane_bias() {
        use super::super::legacy_motion::{GroundMotion, GroundMotionMetric};
        let basis = Box::leak(bake_ground_motion().into_boxed_slice());
        let metric = GroundMotionMetric::new(basis);
        let old = GroundMotion {
            upper: 1.0,
            authored_axis: [0.0, -1.0, 0.0],
            ..Default::default()
        };
        let mut new = old;
        new.angles[2] = 0.05;
        let expected = 2.0 * oxel_core::libm::sin(0.025);
        assert!((metric.distance(old, new).unwrap() - expected).abs() < 1e-8);
        let biased = GroundMotion {
            authored_axis: [0.01, -1.0, 0.0],
            inactive_bias: [0.01, 0.0, 0.0],
            ..old
        };
        let active = GroundMotion {
            inactive_bias: [0.0; 3],
            ..biased
        };
        assert!((metric.distance(biased, active).unwrap() - 0.01).abs() < 1e-10);
        new.angles[0] = 2.0;
        assert!(metric.distance(old, new).is_none());
        new.angles[0] = f64::NAN;
        assert!(metric.distance(old, new).is_none());
    }
}
