//! Golden-image test: a few boxes from a fixed camera, rendered on lavapipe.
//! Run with `OXEL_BLESS=1` (`make golden`) to rewrite the golden.

use std::path::Path;

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{CameraState, EntityKey, Instance, InstanceFlags, PointLight, Snapshot};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};

fn scene() -> (AssetSet, Snapshot) {
    let meshes = vec![
        MeshData::cuboid([12.0, 0.2, 12.0], [0.30, 0.28, 0.25]),
        MeshData::cuboid([1.0, 1.0, 1.0], [0.70, 0.35, 0.15]),
        MeshData::cuboid([0.4, 2.5, 0.4], [0.45, 0.45, 0.55]),
    ];
    let place = |key, model, pos: DVec3, yaw: f64| Instance {
        key: EntityKey(key),
        model: ModelId(model),
        pos,
        rot: DQuat::from_rotation_y(yaw.to_radians()),
        scale: 1.0,
        flags: InstanceFlags::STATIC,
        fade: 0,
        skinned: None,
    };
    let snapshot = Snapshot {
        camera: CameraState {
            pos: DVec3::new(0.0, 1.6, 4.0),
            pitch: -10f64.to_radians(),
            ..Default::default()
        },
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0), 0.0),
            place(2, 1, DVec3::new(-1.2, 0.5, 0.0), 20.0),
            place(3, 1, DVec3::new(1.0, 0.5, -1.5), -35.0),
            place(4, 2, DVec3::new(0.0, 1.25, -3.0), 0.0),
        ],
        lights: vec![PointLight {
            key: EntityKey(9),
            pos: DVec3::new(1.5, 2.5, 1.0),
            color: [1.6, 1.2, 0.8],
            radius: 9.0,
            shadows: false,
        }],
        ..Default::default()
    };
    let assets = AssetSet::from_meshes(meshes, Vec::new());
    (assets, snapshot)
}

/// These tests check basic drawing and readback, so the canvas is the screen.
fn naive() -> RenderConfig {
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    config
}

fn lavapipe() -> Gpu {
    Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn boxes_match_golden() {
    let gpu = lavapipe();
    let (meshes, snapshot) = scene();
    let mut renderer = Renderer::new(&gpu, naive(), &meshes).expect("renderer");
    let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    assert_eq!(info.drawn, 4);
    let image = renderer.capture(&gpu).expect("capture");
    assert_eq!((image.width, image.height), (384, 216));
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/boxes.png");
    check_golden(&golden, &image, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn far_from_origin_matches_near_origin() {
    // The same scene shifted 10,000 km renders identically, because every
    // transform is relative to the camera before it reaches f32.
    let gpu = lavapipe();
    let (meshes, near) = scene();
    let mut far = near.clone();
    let shift = DVec3::new(1e7, 0.0, -3e6);
    far.camera.pos += shift;
    for inst in &mut far.instances {
        inst.pos += shift;
    }
    for light in &mut far.lights {
        light.pos += shift;
    }
    let mut renderer = Renderer::new(&gpu, naive(), &meshes).expect("renderer");
    renderer.render(&gpu, &near, &near, 1.0);
    let a = renderer.capture(&gpu).expect("capture");
    renderer.render(&gpu, &far, &far, 1.0);
    let b = renderer.capture(&gpu).expect("capture");
    let cmp = oxel_render::compare(&a, &b, 0).expect("same size");
    assert_eq!(cmp.differing, 0);
}

#[test]
fn unaligned_widths_read_back_without_shear() {
    // 102 pixels * 4 bytes isn't a multiple of wgpu's 256-byte row alignment.
    let gpu = lavapipe();
    let (meshes, mut snapshot) = scene();
    // Unlit, so the floor is uniform across each row.
    snapshot.lights.clear();
    let small = RenderConfig {
        width: 102,
        height: 58,
        ..naive()
    };
    let mut renderer = Renderer::new(&gpu, small, &meshes).expect("renderer");
    renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    let image = renderer.capture(&gpu).expect("capture");
    assert_eq!((image.width, image.height), (102, 58));
    // The floor is level and centred, so each row is symmetric about the middle
    // column; a sheared readback breaks that.
    let floor_row = 50;
    let left = image.get(0, floor_row);
    let right = image.get(101, floor_row);
    assert_eq!(left, right);
    assert_eq!(image.get(50, 0), image.get(51, 0), "sky row is uniform");
}

#[test]
fn odd_sizes_are_rejected() {
    let gpu = lavapipe();
    let (assets, _) = scene();
    let odd = RenderConfig {
        width: 321,
        ..naive()
    };
    let err = Renderer::new(&gpu, odd, &assets).err().expect("odd width");
    assert!(err.to_string().contains("even"), "{err}");
}

#[test]
fn many_instances_grow_the_instance_buffer() {
    let gpu = lavapipe();
    let (meshes, mut snapshot) = scene();
    let template = snapshot.instances[1];
    snapshot.instances = (0..300u32)
        .map(|i| Instance {
            key: EntityKey(100 + u64::from(i)),
            pos: DVec3::new(
                f64::from(i % 20) - 10.0,
                0.5,
                -f64::from(i / 20) * 1.5 - 2.0,
            ),
            ..template
        })
        .collect();
    let mut renderer = Renderer::new(&gpu, naive(), &meshes).expect("renderer");
    let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    assert_eq!(info.drawn, 300);
    let image = renderer.capture(&gpu).expect("capture");
    // The far rows of boxes are drawn: the box colour appears near the horizon.
    let (w, h) = (image.width, image.height);
    let crate_rows = (h / 3..h / 2)
        .filter(|&y| (0..w).any(|x| image.get(x, y)[0] > image.get(x, y)[2] + 40))
        .count();
    assert!(crate_rows > 10, "{crate_rows} rows show boxes");
}

#[test]
fn rendering_the_same_snapshot_twice_is_identical() {
    // Anchored, so the anchor carries over from the first frame to the second.
    let gpu = lavapipe();
    let (assets, snapshot) = scene();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).expect("renderer");
    renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    let a = renderer.capture_canvas(&gpu).expect("capture");
    let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    assert!(!info.rebased);
    let b = renderer.capture_canvas(&gpu).expect("capture");
    assert!(a == b, "idle frames differ");
}
