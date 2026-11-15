//! Manual native-resolution playback captures of the measured physics paths.
use oxel_core::anim_state::GroundPose;
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, EntityKey, Instance, InstanceFlags, Skinned, Snapshot, Tick};
use oxel_demo::assets;
use oxel_physics::Walker;
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer};

#[expect(
    clippy::cast_possible_truncation,
    reason = "Renderer scales are f32; fixture scales lie between 0.7 and 1.2"
)]
pub(super) fn capture(
    frames: Vec<(u32, Walker, Option<GroundPose>, AnimState)>,
    scale: f64,
    prefix: &str,
) {
    assert!(
        !frames.is_empty(),
        "native playback requires measured frames"
    );
    let mut set = assets::asset_set();
    let floor = oxel_asset::ModelId(u32::try_from(set.models.len()).unwrap());
    set.models.extend(
        oxel_asset::AssetSet::from_meshes(
            vec![oxel_asset::MeshData::cuboid(
                [40.0, 0.2, 40.0],
                [0.3, 0.28, 0.25],
            )],
            Vec::new(),
        )
        .models,
    );
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &set).unwrap();
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/grounding-playback");
    for (tick, walker, ground, state) in frames {
        let mut snapshot = Snapshot {
            tick: Tick(u64::from(tick)),
            camera: oxel_demo::walk::look_at(
                walker.body.feet + DVec3::new(2.5, 1.5, 2.5),
                walker.body.feet + DVec3::Y * 0.8,
            ),
            lights: vec![oxel_core::PointLight {
                key: EntityKey(1000),
                pos: walker.body.feet + DVec3::new(0.0, 3.0, -2.0),
                color: [3.0, 2.7, 2.4],
                radius: 12.0,
                shadows: true,
            }],
            ..Default::default()
        };
        snapshot.instances.push(Instance {
            key: EntityKey(0),
            model: floor,
            pos: DVec3::new(0.0, -0.1, 0.0),
            rot: DQuat::from_rotation_x(20f64.to_radians()),
            scale: 1.0,
            flags: InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: None,
        });
        snapshot.instances.push(Instance {
            key: EntityKey(999),
            model: floor,
            pos: walker.body.feet,
            rot: DQuat::from_rotation_y(walker.facing),
            scale: scale as f32,
            flags: InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: Some(Skinned {
                body: assets::body::WOMAN,
                anim: state,
                garments: None,
                ground,
            }),
        });
        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        renderer
            .capture(&gpu)
            .unwrap()
            .write_png(&directory.join(format!("{prefix}-{tick:03}.png")))
            .unwrap();
    }
}
