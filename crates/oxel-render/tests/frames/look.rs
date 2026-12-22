//! The renderer's physically based path (docs/rendering.md): deterministic, full
//! colour, and every look setting reaches the image.

use std::collections::BTreeSet;

use oxel_asset::mesh::{FLAG_PBR, Surface};
use oxel_asset::{AssetSet, MATERIAL_DENSITY, MaterialMaps, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    CameraState, EntityKey, Environment, Fog, Instance, InstanceFlags, PointLight, Snapshot,
};
use oxel_render::{AdapterChoice, Gpu, Image, Look, RenderConfig, Renderer};

/// A 512-texel material with a cheap hash pattern in every map, so the
/// look's shading has detail to show.
fn noisy(name: &str, tint: [u8; 3], metallic: u8) -> MaterialMaps {
    let mut m = MaterialMaps::filled(name, tint, 160, metallic);
    let size = m.size as usize;
    for i in 0..size * size {
        let (x, y) = ((i % size) as u32, (i / size) as u32);
        let h = (x / 8).wrapping_mul(73_856_093) ^ (y / 8).wrapping_mul(19_349_663);
        let h = h.wrapping_mul(2_654_435_761) >> 24;
        let k = 0.6 + 0.4 * (h as f32 / 255.0);
        m.albedo[i] = tint.map(|c| (f32::from(c) * k) as u8);
        m.roughness[i] = 90 + (h as u8 / 2);
        m.ao[i] = if x % 64 < 3 || y % 64 < 3 { 120 } else { 255 };
        let nx = if x % 64 < 3 { 90 } else { 128 };
        m.normal[i] = [nx, 128, 250];
    }
    m
}

fn scene() -> (AssetSet, Vec<MaterialMaps>, Snapshot) {
    scene_at(0)
}

fn scene_at(first_layer: u32) -> (AssetSet, Vec<MaterialMaps>, Snapshot) {
    let pbr = |layer| Surface {
        flags: FLAG_PBR,
        ..Surface::textured(layer + first_layer, MATERIAL_DENSITY)
    };
    let meshes = vec![
        MeshData::cuboid_surfaced([12.0, 0.2, 12.0], pbr(0)),
        MeshData::cuboid_surfaced([1.0, 1.0, 1.0], pbr(1)),
        MeshData::cuboid_surfaced([0.4, 2.5, 0.4], pbr(2)),
    ];
    let materials = vec![
        noisy("floor", [150, 140, 125], 0),
        noisy("wood", [140, 90, 50], 0),
        noisy("metal", [180, 170, 160], 255),
    ];
    let place = |key, model, pos: DVec3, yaw: f64| Instance {
        key: EntityKey(key),
        model: ModelId(model),
        pos,
        rot: DQuat::from_rotation_y(yaw.to_radians()),
        scale: 1.0,
        flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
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
            color: [8.0, 5.5, 3.0],
            radius: 9.0,
            shadows: true,
        }],
        environment: Environment {
            ambient: [0.02, 0.022, 0.026],
            fog: Some(Fog {
                color: [0.02, 0.025, 0.03],
                start: 2.0,
                end: 12.0,
            }),
            weather: Default::default(),
            sky: None,
        },
        ..Default::default()
    };
    (
        AssetSet::from_meshes(meshes, Vec::new()),
        materials,
        snapshot,
    )
}

#[test]
fn maps_above_layer_64_draw_their_texture() {
    let gpu = lavapipe();
    let draw = |first| {
        let (mut assets, maps, snapshot) = scene_at(first);
        assets.maps = (0..first)
            .map(|_| MaterialMaps::flat("unused", [255, 0, 255], 255, 0))
            .chain(maps)
            .collect();
        let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        renderer.capture_canvas(&gpu).unwrap()
    };
    let low = draw(0);
    let high = draw(65);
    assert!(colours(&low) > 1000);
    assert_eq!(low, high, "high layers must sample the same detailed maps");
    high.write_png(std::path::Path::new("../../target/map-layers.png"))
        .unwrap();
}

fn lavapipe() -> Gpu {
    Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"))
}

fn render(gpu: &Gpu, look: Look) -> Image {
    let (mut assets, materials, snapshot) = scene();
    assets.maps = materials;
    let config = RenderConfig {
        look,
        ..RenderConfig::default()
    };
    let mut renderer = Renderer::new(gpu, config, &assets).expect("renderer");
    renderer.render(gpu, &snapshot, &snapshot, 1.0);
    renderer.capture_canvas(gpu).expect("capture")
}

fn colours(image: &Image) -> usize {
    image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect::<BTreeSet<_>>()
        .len()
}

#[test]
fn look_renders_are_identical_across_renderers() {
    // Two separate renderers, so nothing carries over between them.
    let gpu = lavapipe();
    let a = render(&gpu, Look::default());
    let b = render(&gpu, Look::default());
    assert!(a == b, "look renders differ");
}

#[test]
fn look_draws_in_full_colour() {
    // Maps, specular light, soft shadows and fog in well over a thousand
    // colours: no palette or light bands limit them.
    let gpu = lavapipe();
    let look = colours(&render(&gpu, Look::default()));
    assert!(look > 1000, "look: {look} colours");
}

#[test]
fn look_settings_change_the_image() {
    // Each setting reaches the GPU: no fog, no ambient occlusion and hard
    // shadows each give a different image from the default.
    let gpu = lavapipe();
    let base = render(&gpu, Look::default());
    let cases = [
        (
            "no fog",
            Look {
                fog: None,
                ..Look::default()
            },
        ),
        (
            "no ssao",
            Look {
                ssao: 0.0,
                ..Look::default()
            },
        ),
        (
            "hard shadows",
            Look {
                light_size: 0.0,
                ..Look::default()
            },
        ),
        (
            "aces",
            Look {
                tonemap: oxel_render::Tonemap::Aces,
                ..Look::default()
            },
        ),
    ];
    for (name, look) in cases {
        let other = render(&gpu, look);
        let cmp = oxel_render::compare(&base, &other, 0).expect("same size");
        assert!(
            cmp.differing > 50,
            "{name}: {} pixels differ",
            cmp.differing
        );
    }
}
