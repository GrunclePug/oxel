//! Small opaque bobbers and straight fishing lines, drawn through the world pass.
use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::{
    Instance, InstanceFlags,
    fishing::{Bobber, Phase},
    glam::{DQuat, DVec3},
};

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
            && !(b.phase == Phase::Casting && b.pos == b.from)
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
        let delta = centre - b.from;
        let length = delta.length();
        if length > 0.0 {
            // Overlapping pixel-sized cubes keep the entire segment covered.
            let forward = camera.rotation() * -DVec3::Z;
            let pixel_at = |pos: DVec3| {
                (2.0 * oxel_core::libm::tan(camera.vfov * 0.5)
                    * (pos - camera.pos).dot(forward).max(0.01)
                    / f64::from(height))
                .max(0.00001)
            };
            let mut distance = 0.0;
            loop {
                let pos = b.from.lerp(centre, distance / length);
                let pixel = pixel_at(pos);
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "camera-relative pixel scale is bounded by visible scene depth"
                )]
                let scale = pixel as f32;
                instances.push(instance(
                    2,
                    pos,
                    DQuat::from_rotation_arc(DVec3::Y, delta / length),
                    scale,
                ));
                if distance == length {
                    break;
                }
                distance = (distance + pixel * 0.5).min(length);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoints_interpolate_by_key_and_disappear_with_current_snapshot() {
        let old = Bobber {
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
        let camera = oxel_core::CameraState::default();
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
            who: oxel_core::EntityKey(1),
            from: DVec3::ZERO,
            pos: -DVec3::Z * 5.0,
            phase: Phase::Waiting,
        };
        let new = Bobber {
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
