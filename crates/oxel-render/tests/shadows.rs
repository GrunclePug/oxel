//! Shadows land behind their casters along every axis, and are cached.

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    CameraState, EntityKey, Environment, Instance, InstanceFlags, PointLight, Snapshot, libm,
};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer};

fn lavapipe() -> Gpu {
    Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"))
}

fn place(key: u64, model: u32, pos: DVec3) -> Instance {
    Instance {
        key: EntityKey(key),
        model: ModelId(model),
        pos,
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
        fade: 0,
        skinned: None,
    }
}

/// A camera at `eye` looking at `at`.
fn look(eye: DVec3, at: DVec3) -> CameraState {
    let f = (at - eye).normalize();
    CameraState {
        pos: eye,
        yaw: libm::atan2(-f.x, -f.z),
        pitch: libm::asin(f.y),
        ..Default::default()
    }
}

fn brightness(p: [u8; 4]) -> u32 {
    u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
}

#[test]
fn shadows_fall_behind_casters_on_every_axis() {
    let gpu = lavapipe();
    let axes = [
        (DVec3::X, DVec3::Y),
        (DVec3::NEG_X, DVec3::Y),
        (DVec3::Y, DVec3::Z),
        (DVec3::NEG_Y, DVec3::Z),
        (DVec3::Z, DVec3::Y),
        (DVec3::NEG_Z, DVec3::Y),
    ];
    for (axis, up) in axes {
        // A thin wall across the axis 3 m out, and a small block 1 m out.
        let a = axis.abs().as_vec3();
        let wall = (oxel_core::glam::Vec3::ONE - a) * 6.0 + a * 0.1;
        let assets = AssetSet::from_meshes(
            vec![
                MeshData::cuboid([0.4, 0.4, 0.4], [0.8, 0.8, 0.8]),
                MeshData::cuboid(wall.to_array(), [0.8, 0.8, 0.8]),
            ],
            Vec::new(),
        );
        let side = axis.cross(up);
        let target = axis * 2.95;
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        let snapshot = Snapshot {
            camera: look(axis * 0.6 + side * 1.4 + up * 0.3, target),
            instances: vec![place(1, 0, axis), place(2, 1, axis * 3.0)],
            lights: vec![PointLight {
                key: EntityKey(9),
                pos: DVec3::ZERO,
                color: [1.5, 1.5, 1.5],
                radius: 12.0,
                shadows: true,
            }],
            environment: Environment {
                ambient: [0.05, 0.05, 0.05],
                bands: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        assert_eq!(info.shadow_redraws, 1);
        let image = renderer.capture_canvas(&gpu).expect("capture");
        let pixel = |p: DVec3| {
            let c = info.projection.world_to_canvas(p).expect("in front");
            // Projections land inside the 320x180 canvas.
            image.get(c.x as u32, c.y as u32)
        };
        let shadowed = brightness(pixel(target));
        let lit = brightness(pixel(target + up * 1.8));
        assert!(
            shadowed * 3 < lit,
            "axis {axis}: shadow {shadowed}, lit {lit}"
        );

        // Nothing moved: the shadow map is reused.
        let again = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        assert_eq!(again.shadow_redraws, 0, "axis {axis}");
        // A caster moved: it's redrawn.
        let mut moved = snapshot.clone();
        moved.instances[0].pos += up * 0.1;
        assert_eq!(renderer.render(&gpu, &moved, &moved, 1.0).shadow_redraws, 1);
        // The camera moved: still cached.
        let mut turned = moved.clone();
        turned.camera.pos += side * 0.3;
        assert_eq!(
            renderer.render(&gpu, &turned, &turned, 1.0).shadow_redraws,
            0
        );
    }
}

fn floor_scene(light_height: f64, shadows: bool) -> (AssetSet, Snapshot) {
    let assets = AssetSet::from_meshes(
        vec![MeshData::cuboid([12.0, 0.2, 12.0], [0.8, 0.8, 0.8])],
        Vec::new(),
    );
    let snapshot = Snapshot {
        camera: look(DVec3::new(0.0, 2.0, 4.0), DVec3::new(0.0, 0.0, 0.0)),
        instances: vec![place(1, 0, DVec3::new(0.0, -0.1, 0.0))],
        lights: vec![PointLight {
            key: EntityKey(9),
            pos: DVec3::new(0.3, light_height, -0.5),
            color: [1.5, 1.2, 0.9],
            radius: 6.0,
            shadows,
        }],
        environment: Environment {
            ambient: [0.0, 0.0, 0.0],
            bands: 4,
            ..Default::default()
        },
        ..Default::default()
    };
    (assets, snapshot)
}

#[test]
fn a_lone_floor_has_no_self_shadow_even_under_a_low_light() {
    // A floor is its own only caster: every pixel darker with shadows on is acne.
    let gpu = lavapipe();
    for height in [3.0, 1.0, 0.3] {
        let mut images = Vec::new();
        for shadows in [false, true] {
            let (assets, snapshot) = floor_scene(height, shadows);
            let mut config = RenderConfig::default();
            config.stabilizer.enabled = false;
            let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
            renderer.render(&gpu, &snapshot, &snapshot, 1.0);
            images.push(renderer.capture_canvas(&gpu).expect("capture"));
        }
        let darker = (0..320u32)
            .flat_map(|x| (0..180u32).map(move |y| (x, y)))
            .filter(|&(x, y)| brightness(images[1].get(x, y)) < brightness(images[0].get(x, y)))
            .count();
        assert_eq!(darker, 0, "light at {height} m: {darker} pixels of acne");
    }
}

#[test]
fn static_scenes_keep_their_shadows_between_ticks() {
    let gpu = lavapipe();
    let (assets, snapshot) = floor_scene(1.0, true);
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
    renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    // Interpolating between identical snapshots changes nothing.
    for alpha in [0.3, 0.6, 0.95] {
        assert_eq!(
            renderer
                .render(&gpu, &snapshot, &snapshot, alpha)
                .shadow_redraws,
            0
        );
    }
    // A light jittering a few millimetres across a grid line keeps its grid point.
    let mut jitter = snapshot.clone();
    for (i, dx) in [0.0312, 0.0313, 0.0309, 0.0316, 0.0311]
        .into_iter()
        .enumerate()
    {
        jitter.lights[0].pos.x = 0.3 + dx;
        let info = renderer.render(&gpu, &jitter, &jitter, 1.0);
        if i > 0 {
            assert_eq!(info.shadow_redraws, 0, "jitter step {i}");
        }
    }
    // A flickering radius doesn't redraw shadows either.
    jitter.lights[0].radius = 5.5;
    assert_eq!(
        renderer.render(&gpu, &jitter, &jitter, 1.0).shadow_redraws,
        0
    );
}
