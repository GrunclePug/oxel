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
            MeshData::cuboid([0.002, 1.0, 0.002], [0.65, 0.65, 0.55]),
        ],
        vec![],
    )
}

pub(crate) fn append(bobbers: &[Bobber], base: usize, instances: &mut Vec<Instance>) {
    for b in bobbers {
        if b.phase == Phase::Done {
            continue;
        }
        let instance = |model, pos, rot, scale| Instance {
            key: b.who,
            model: ModelId(u32::try_from(base + model).expect("model index fits u32")),
            pos,
            rot,
            scale,
            flags: InstanceFlags::default(),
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
            instances.push(instance(
                2,
                (b.from + centre) * 0.5,
                DQuat::from_rotation_arc(DVec3::Y, delta / length),
                length as f32,
            ));
        }
    }
}
