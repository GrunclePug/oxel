//! Exact comparison with the pre-retirement stair certificate implementation.
#[path = "../../../crates/oxel-physics/tests/support/legacy_motion.rs"]
#[expect(
    dead_code,
    reason = "this harness uses a subset of the preserved certificate API"
)]
mod legacy_motion;
#[path = "../../../crates/oxel-physics/tests/support/legacy_motion_bake.rs"]
mod legacy_motion_bake;
#[path = "../../../crates/oxel-physics/tests/support/legacy_sole_emitter.rs"]
mod legacy_sole_emitter;

use legacy_motion_bake::bake_ground_motion;
use oxel_anim::{Rig, compose, sample_clip, signed_leg_flex, solve_two_bone};

#[test]
fn stair_certificate_matches_original_coefficients_and_results() {
    use legacy_motion::{GroundMotion, GroundMotionMetric};
    use oxel_core::anim_state::{StairMotion, StairMotionMetric};
    let old = bake_ground_motion();
    let new = oxel_anim::bake_stair_motion();
    assert_eq!(old.len(), 125 * 49);
    assert_eq!(new.len(), old.len());
    for (old, new) in old.iter().flatten().zip(new.iter().flatten()) {
        assert_eq!(old.to_bits(), new.to_bits());
    }
    let original = GroundMotionMetric::new(Box::leak(old.into_boxed_slice()));
    let active = StairMotionMetric::new(Box::leak(new.into_boxed_slice()));
    for pitch in -62..=62 {
        for lateral in -24..=24 {
            let old = GroundMotion {
                root: [0.001, -0.05, 0.02],
                angles: [f64::from(pitch) * 0.025, f64::from(lateral) * 0.025, 0.3],
                authored_axis: [0.0, -1.0, 0.0],
                inactive_bias: [0.01, 0.0, -0.02],
                upper: 0.45,
            };
            let next = GroundMotion {
                root: [0.002, -0.049, 0.021],
                angles: [old.angles[0] + 0.004, old.angles[1] - 0.002, 0.31],
                upper: 0.451,
                ..old
            };
            let convert = |v: GroundMotion| StairMotion {
                root: v.root,
                angles: v.angles,
                authored_axis: v.authored_axis,
                inactive_bias: v.inactive_bias,
                upper: v.upper,
            };
            assert_eq!(
                original.distance(old, next),
                active.distance(convert(old), convert(next))
            );
            assert_eq!(
                original.factor(old, next),
                active.factor(convert(old), convert(next))
            );
            assert_eq!(
                ron::to_string(&old).unwrap(),
                ron::to_string(&convert(old)).unwrap()
            );
        }
    }
}

#[test]
fn original_sole_emitter_retains_wp0088_fingerprint() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let (sources, binaries) = oxel_asset::build::read_assets(&root).unwrap();
    let text: Vec<_> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let bins: Vec<_> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let set = oxel_asset::AssetSet::build_with(&text, &bins).unwrap();
    let body = set.bodies.iter().find(|b| b.name == "woman").unwrap();
    let output = legacy_sole_emitter::bake_sole_tracks(&set, body).unwrap();
    assert_eq!(output.len(), 2_631_231);
    let hash = output.bytes().fold(14_695_981_039_346_656_037u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(1_099_511_628_211)
    });
    assert_eq!(hash, 7_379_498_428_610_215_856);
    assert_eq!(
        sole_payload(&output),
        oxel_anim::bake_sole_tracks(&set, body).unwrap()
    );
}

fn sole_payload(original: &str) -> String {
    let start = original.find("pub static SOLES:").unwrap();
    original[start..]
        .replace("motion: None, ", "")
        .replace("motion: Some(&MOTION), ", "")
}
