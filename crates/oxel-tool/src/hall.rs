//! The crawl hall (SPEC 8.5): textured walls, floor and pillars, a narrow
//! corridor, and towers from 40 to 120 m away, under one static light.
//! Built from engine primitives and seeded textures, not the asset formats.

use oxel_asset::{AssetSet, MeshData, ModelId, Surface, TextureData};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{EntityKey, Environment, Instance, InstanceFlags, PointLight, Rng, Snapshot};

const STONE: u32 = 0;
const CHECKER: u32 = 1;
const FLAGS: u32 = 2;
const WOOD: u32 = 3;
const DENSITY: f32 = 16.0;

/// The pivot of third-person orbits inside the corridor.
pub const CORRIDOR_PIVOT: DVec3 = DVec3::new(0.0, 1.6, -29.0);
/// Half the corridor's inner width.
pub const CORRIDOR_HALF_WIDTH: f64 = 0.9;

/// The hall's textures and meshes, and a snapshot of its static instances and light.
pub fn hall() -> (AssetSet, Snapshot) {
    let textures = vec![stone(), checker(), flagstones(), wood()];
    let mut meshes = Vec::new();
    let mut instances = Vec::new();
    let mut add = |size: [f32; 3], layer: u32, pos: [f64; 3], yaw_deg: f64| {
        let model = ModelId(u32::try_from(meshes.len()).expect("few meshes"));
        meshes.push(MeshData::cuboid_surfaced(
            size,
            Surface::textured(layer, DENSITY),
        ));
        let key = EntityKey(u64::try_from(instances.len()).expect("few instances") + 1);
        instances.push(Instance {
            key,
            model,
            pos: DVec3::from_array(pos),
            rot: DQuat::from_rotation_y(yaw_deg.to_radians()),
            scale: 1.0,
            flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: None,
        });
    };
    // Ground, far larger than the hall, for the distant mip test.
    add([400.0, 0.2, 400.0], FLAGS, [0.0, -0.1, -60.0], 0.0);
    // Hall walls.
    add([0.4, 4.0, 30.0], STONE, [-6.2, 2.0, -5.0], 0.0);
    add([0.4, 4.0, 30.0], STONE, [6.2, 2.0, -5.0], 0.0);
    // Pillars in checker, the worst case for aliasing.
    for z in [-14.0, -8.0, -2.0, 4.0] {
        add([0.6, 3.5, 0.6], CHECKER, [-3.0, 1.75, z], 0.0);
        add([0.6, 3.5, 0.6], CHECKER, [3.0, 1.75, z], 0.0);
    }
    // Crates and a low wall near the camera paths.
    add([0.8, 0.8, 0.8], WOOD, [-1.5, 0.4, 2.0], 20.0);
    add([0.8, 0.8, 0.8], WOOD, [1.8, 0.4, -4.0], -35.0);
    add([3.0, 1.0, 0.4], STONE, [0.0, 0.5, -10.0], 0.0);
    // The corridor: 2 m wide, beyond the hall.
    add([0.2, 3.0, 12.0], STONE, [-1.0, 1.5, -29.0], 0.0);
    add([0.2, 3.0, 12.0], STONE, [1.0, 1.5, -29.0], 0.0);
    // Towers from 40 to 120 m away.
    for (i, (x, z)) in [
        (-30.0, -40.0),
        (25.0, -60.0),
        (-10.0, -90.0),
        (40.0, -120.0),
        (-60.0, 20.0),
        (70.0, 10.0),
    ]
    .into_iter()
    .enumerate()
    {
        add(
            [8.0, 24.0, 8.0],
            if i % 2 == 0 { STONE } else { CHECKER },
            [x, 12.0, z],
            15.0 * f64::from(u8::try_from(i).expect("few towers")),
        );
    }
    let snapshot = Snapshot {
        instances,
        lights: vec![PointLight {
            key: EntityKey(1000),
            pos: DVec3::new(0.0, 3.5, -5.0),
            color: [1.6, 1.25, 0.9],
            radius: 18.0,
            shadows: true,
        }],
        environment: Environment {
            ambient: [0.35, 0.35, 0.4],
            bands: 4,
            palette: Some(oxel_asset::PaletteId(0)),
            ..Default::default()
        },
        ..Default::default()
    };
    // A palette of the textures' own colours plus near-black, so lighting
    // goes through the palette LUT as it does in a game.
    let mut colors: Vec<[u8; 4]> = textures
        .iter()
        .flat_map(|t| t.pixels.iter().copied())
        .collect();
    colors.push([12, 10, 16, 255]);
    colors.sort_unstable();
    colors.dedup_by(|a, b| a[..3].iter().zip(&b[..3]).all(|(x, y)| x >> 3 == y >> 3));
    let mut assets = AssetSet::from_meshes(meshes, textures);
    assets.palettes = vec![oxel_asset::PaletteData {
        name: "hall".into(),
        colors,
    }];
    (assets, snapshot)
}

fn tex(size: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> TextureData {
    let pixels = (0..size * size).map(|i| f(i % size, i / size)).collect();
    TextureData {
        width: size,
        height: size,
        pixels,
    }
}

/// Stone blocks: 8x4-texel blocks in running bond, mortar lines, four shades.
pub(crate) fn stone() -> TextureData {
    let mut rng = Rng::new(11);
    let noise: Vec<u32> = (0..256).map(|_| rng.below(4)).collect();
    let shades = [
        [70, 66, 76, 255],
        [88, 84, 94, 255],
        [104, 99, 110, 255],
        [120, 115, 126, 255],
    ];
    tex(16, |x, y| {
        let row = y / 4;
        let shifted = (x + if row % 2 == 0 { 0 } else { 4 }) % 16;
        if y % 4 == 3 || shifted % 8 == 7 {
            [44, 40, 48, 255]
        } else {
            let block = row * 2 + shifted / 8;
            let n = noise[usize::try_from(y * 16 + x).expect("small")];
            let b = noise[usize::try_from(block).expect("small")];
            shades[usize::try_from((n + b * 2) % 4).expect("small")]
        }
    })
}

/// A one-texel checkerboard.
fn checker() -> TextureData {
    tex(16, |x, y| {
        if (x + y) % 2 == 0 {
            [180, 172, 150, 255]
        } else {
            [60, 56, 70, 255]
        }
    })
}

/// Floor flagstones: 4x4-texel slabs with joints.
pub(crate) fn flagstones() -> TextureData {
    let mut rng = Rng::new(23);
    let slab: Vec<u32> = (0..16).map(|_| rng.below(3)).collect();
    let shades = [[96, 88, 78, 255], [110, 101, 89, 255], [124, 114, 100, 255]];
    tex(16, |x, y| {
        if x % 4 == 0 || y % 4 == 0 {
            [62, 56, 50, 255]
        } else {
            shades[usize::try_from(slab[usize::try_from((y / 4) * 4 + x / 4).expect("small")])
                .expect("small")]
        }
    })
}

/// Wood planks: 3-texel planks with grain.
pub(crate) fn wood() -> TextureData {
    let mut rng = Rng::new(31);
    let grain: Vec<bool> = (0..256).map(|_| rng.chance(0.2)).collect();
    tex(16, |x, y| {
        if x % 4 == 3 {
            [52, 32, 20, 255]
        } else if grain[usize::try_from(y * 16 + x).expect("small")] {
            [96, 62, 38, 255]
        } else {
            [126, 84, 50, 255]
        }
    })
}
