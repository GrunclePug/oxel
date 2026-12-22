//! World-space lines built from overlapping copies of a unit model.
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{CameraState, Instance, InstanceFlags, Line};

// Half-pixel spacing covers even a diagonal across the 384x216 canvas.
// Leave ample room for perspective sampling outside its edges, but bound work.
const MAX_LINE_CUBES: usize = 16_384;

/// Renderer-only marker. All parts share the owner's key, never its LOD history.
pub(crate) const PART: u32 = 1 << 19;

pub(crate) fn append(
    previous: &[Line],
    lines: &[Line],
    alpha: f64,
    camera: CameraState,
    height: u32,
    instances: &mut Vec<Instance>,
) {
    let t = alpha.clamp(0.0, 1.0);
    for line in lines {
        let (mut from, mut to) = (line.from, line.to);
        if t < 1.0
            && !line.flags.contains(InstanceFlags::TELEPORTED)
            && let Some(old) = previous
                .iter()
                .find(|old| (old.key, old.serial) == (line.key, line.serial))
        {
            from = old.from.lerp(from, t);
            to = old.to.lerp(to, t);
        }
        let instance = |model, pos, rot, scale| Instance {
            key: line.key,
            model,
            pos,
            rot,
            scale,
            flags: line.flags | InstanceFlags(PART),
            fade: 0,
            skinned: None,
        };
        if let Some(model) = line.end_model {
            instances.push(instance(model, to, DQuat::IDENTITY, 1.0));
        }
        let forward = camera.rotation() * -DVec3::Z;
        let near = crate::renderer::NEAR; // The world pass's near plane.
        let from_depth = (from - camera.pos).dot(forward);
        let end_depth = (to - camera.pos).dot(forward);
        if from_depth < near && end_depth < near {
            continue;
        }
        let mut start = from;
        let mut end = to;
        if from_depth < near {
            start = from.lerp(to, (near - from_depth) / (end_depth - from_depth));
        } else if end_depth < near {
            end = from.lerp(to, (near - from_depth) / (end_depth - from_depth));
        }
        let delta = end - start;
        let length = delta.length();
        if length > 0.0 {
            // Overlapping pixel-sized cubes keep the entire segment covered.
            let rotation = DQuat::from_rotation_arc(DVec3::Y, delta / length);
            let pixel_at = |pos: DVec3| {
                (2.0 * oxel_core::libm::tan(camera.vfov * 0.5)
                    * (pos - camera.pos).dot(forward).max(0.01)
                    / f64::from(height))
                .max(0.00001)
            };
            let mut distance = 0.0;
            for _ in 0..MAX_LINE_CUBES {
                let pos = start.lerp(end, distance / length);
                let pixel = pixel_at(pos);
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "camera-relative pixel scale is bounded by visible scene depth"
                )]
                let scale = pixel as f32;
                instances.push(instance(line.model, pos, rotation, scale));
                if distance == length {
                    break;
                }
                distance = (distance + (pixel * 0.5).max(length / 16_382.0)).min(length);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_asset::ModelId;
    use oxel_core::{EntityKey, glam::DVec3};

    fn line() -> Line {
        Line {
            key: EntityKey(1),
            serial: 1,
            from: DVec3::ZERO,
            to: DVec3::Y,
            model: ModelId(42),
            end_model: Some(ModelId(43)),
            flags: InstanceFlags::default(),
        }
    }

    #[test]
    fn line_beside_camera_is_bounded_and_clipped() {
        let line = Line {
            from: DVec3::new(0.2, 0.0, 1.0),
            to: DVec3::new(0.2, 0.0, -8.0),
            end_model: None,
            ..line()
        };
        let mut instances = vec![];
        append(
            &[],
            &[line],
            1.0,
            CameraState::default(),
            216,
            &mut instances,
        );
        assert!(!instances.is_empty());
        assert!(instances.len() <= MAX_LINE_CUBES);
        assert!(
            instances
                .iter()
                .all(|i| i.pos.z <= -0.05 + 1e-12 && i.model == line.model)
        );
        assert!(instances.last().unwrap().pos.distance(line.to) < 1e-9);
    }

    #[test]
    fn endpoints_interpolate_by_identity_and_disappear_with_current_snapshot() {
        let old = line();
        let new = Line {
            from: DVec3::X,
            to: DVec3::Y * 3.0,
            model: ModelId(50),
            end_model: Some(ModelId(51)),
            flags: InstanceFlags::STATIC,
            ..old
        };
        let camera = CameraState {
            pos: DVec3::Z * 5.0,
            ..Default::default()
        };
        for (current, blend) in [
            (new, true),
            (
                Line {
                    key: EntityKey(2),
                    ..new
                },
                false,
            ),
            (Line { serial: 2, ..new }, false),
            (
                Line {
                    flags: InstanceFlags::TELEPORTED,
                    ..new
                },
                false,
            ),
        ] {
            let mut instances = vec![];
            append(&[old], &[current], 0.5, camera, 216, &mut instances);
            assert_eq!(Some(instances[0].model), current.end_model);
            assert!(
                instances
                    .iter()
                    .all(|i| i.flags.0 & !PART == current.flags.0)
            );
            assert_eq!(
                instances[0].pos,
                if blend { DVec3::Y * 2.0 } else { new.to }
            );
            assert_eq!(instances[1].model, new.model);
            assert_eq!(
                instances[1].pos,
                if blend { DVec3::X * 0.5 } else { new.from }
            );
        }
        let mut instances = vec![];
        append(&[old], &[], 0.5, camera, 216, &mut instances);
        assert!(instances.is_empty());
    }
}
