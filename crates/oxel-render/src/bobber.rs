//! Small opaque bobbers and straight fishing lines, drawn through the world pass.
use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::{
    Instance, InstanceFlags,
    fishing::{Bobber, Phase},
    glam::{DQuat, DVec3},
};

// Half-pixel spacing covers even a diagonal across the 384x216 canvas.
// Leave ample room for perspective sampling outside its edges, but bound work.
const MAX_LINE_CUBES: usize = 16_384;

pub(crate) fn assets() -> AssetSet {
    AssetSet::from_meshes(
        vec![
            MeshData::cuboid([0.16, 0.18, 0.16], [0.95, 0.12, 0.025]),
            MeshData::cuboid([0.16, 0.18, 0.16], [0.95, 0.8, 0.15]),
            MeshData::cuboid([1.0, 1.0, 1.0], [0.65, 0.65, 0.55]),
        ],
        vec![],
    )
}

pub(crate) fn append(
    previous: &[Bobber],
    bobbers: &[Bobber],
    alpha: f64,
    camera: oxel_core::CameraState,
    height: u32,
    base: usize,
    instances: &mut Vec<Instance>,
) {
    for current in bobbers {
        let mut b = *current;
        if let Some(old) = previous.iter().find(|old| old.who == b.who)
            && old.cast_serial == b.cast_serial
        {
            let t = alpha.clamp(0.0, 1.0);
            b.from = old.from.lerp(b.from, t);
            b.pos = old.pos.lerp(b.pos, t);
        }
        if b.phase == Phase::Done {
            continue;
        }
        let instance = |model, pos, rot, scale| Instance {
            key: b.who,
            model: ModelId(u32::try_from(base + model).expect("model index fits u32")),
            pos,
            rot,
            scale,
            flags: if matches!(b.phase, Phase::Waiting | Phase::Bite) {
                InstanceFlags::STATIC
            } else {
                InstanceFlags::default()
            },
            fade: 0,
            skinned: None,
        };
        let centre = b.pos + DVec3::Y * 0.07;
        instances.push(instance(
            usize::from(b.phase == Phase::Bite),
            centre,
            DQuat::IDENTITY,
            1.0,
        ));
        let forward = camera.rotation() * -DVec3::Z;
        let near = crate::renderer::NEAR; // The world pass's near plane.
        let from_depth = (b.from - camera.pos).dot(forward);
        let end_depth = (centre - camera.pos).dot(forward);
        if from_depth < near && end_depth < near {
            continue;
        }
        let mut start = b.from;
        let mut end = centre;
        if from_depth < near {
            start = b
                .from
                .lerp(centre, (near - from_depth) / (end_depth - from_depth));
        } else if end_depth < near {
            end = b
                .from
                .lerp(centre, (near - from_depth) / (end_depth - from_depth));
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
                instances.push(instance(2, pos, rotation, scale));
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
    #[test]
    fn line_beside_camera_is_bounded_and_clipped() {
        let b = Bobber {
            cast_serial: 1,
            who: oxel_core::EntityKey(1),
            from: DVec3::new(0.2, 0.0, 1.0),
            pos: DVec3::new(0.2, 0.0, -8.0),
            phase: Phase::Waiting,
        };
        let mut instances = vec![];
        append(
            &[],
            &[b],
            1.0,
            oxel_core::CameraState::default(),
            216,
            0,
            &mut instances,
        );
        assert!(instances.len() > 1);
        assert!(instances.len() <= MAX_LINE_CUBES + 1);
        assert!(instances[1..].iter().all(|i| i.pos.z <= -0.05 + 1e-12));
        assert!(
            instances
                .last()
                .unwrap()
                .pos
                .distance(b.pos + DVec3::Y * 0.07)
                < 1e-9
        );
    }
    #[test]
    fn endpoints_interpolate_by_key_and_disappear_with_current_snapshot() {
        let old = Bobber {
            cast_serial: 1,
            who: oxel_core::EntityKey(1),
            from: DVec3::ZERO,
            pos: DVec3::Y,
            phase: Phase::Casting,
        };
        let new = Bobber {
            from: DVec3::X,
            pos: DVec3::Y * 3.0,
            ..old
        };
        let camera = oxel_core::CameraState {
            pos: DVec3::Z * 5.0,
            ..Default::default()
        };
        let mut instances = vec![];
        append(&[old], &[new], 0.5, camera, 216, 0, &mut instances);
        assert_eq!(instances[0].pos, DVec3::Y * 2.0 + DVec3::Y * 0.07);
        assert_eq!(instances[1].pos, DVec3::X * 0.5);
        instances.clear();
        append(&[old], &[], 0.5, camera, 216, 0, &mut instances);
        assert!(instances.is_empty());
    }

    #[test]
    fn new_cast_does_not_blend_with_cancelled_cast() {
        let old = Bobber {
            cast_serial: 1,
            who: oxel_core::EntityKey(1),
            from: DVec3::ZERO,
            pos: -DVec3::Z * 5.0,
            phase: Phase::Waiting,
        };
        let new = Bobber {
            cast_serial: 2,
            pos: old.from,
            phase: Phase::Casting,
            ..old
        };
        let mut instances = vec![];
        append(
            &[old],
            &[new],
            0.5,
            oxel_core::CameraState::default(),
            216,
            0,
            &mut instances,
        );
        assert_eq!(instances[0].pos, new.pos + DVec3::Y * 0.07);
    }
}
