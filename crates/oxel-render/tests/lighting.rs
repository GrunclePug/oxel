//! Fog, dither and emissive surfaces, on lavapipe.

use oxel_asset::mesh::{DITHER_SHIFT, FLAG_CUTOUT, FLAG_DITHER, FLAG_EMISSIVE};
use oxel_asset::{AssetSet, MeshData, ModelId, Surface, TextureData};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{CameraState, EntityKey, Environment, Fog, Instance, InstanceFlags, Snapshot};
use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, Renderer};

fn lavapipe() -> Gpu {
    Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"))
}

fn wall(flags: u32) -> MeshData {
    let mut s = Surface::textured(0, 16.0);
    s.flags = flags;
    MeshData::cuboid_surfaced([20.0, 20.0, 0.1], s)
}

fn white() -> TextureData {
    TextureData {
        width: 8,
        height: 8,
        pixels: vec![[200, 200, 200, 255]; 64],
    }
}

/// Renders one wall `distance` metres in front of the camera.
fn render(assets: &AssetSet, distance: f64, env: Environment) -> (Image, Image) {
    let gpu = lavapipe();
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, assets).expect("renderer");
    let snapshot = Snapshot {
        camera: CameraState::default(),
        instances: vec![Instance {
            key: EntityKey(1),
            model: ModelId(0),
            pos: DVec3::new(0.0, 0.0, -distance),
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::STATIC,
            fade: 0,
            skinned: None,
        }],
        environment: env,
        ..Default::default()
    };
    renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    (
        renderer.capture(&gpu).expect("capture"),
        renderer.capture_prefog(&gpu).expect("capture"),
    )
}

fn env(fog: Option<Fog>) -> Environment {
    Environment {
        ambient: [1.0, 1.0, 1.0],
        bands: 0,
        fog,
        ..Default::default()
    }
}

#[test]
fn fog_is_complete_past_its_end_and_absent_before_its_start() {
    let assets = AssetSet::from_meshes(vec![wall(0)], vec![white()]);
    let fog = Fog {
        color: [0.5, 0.0, 0.0],
        start: 5.0,
        end: 10.0,
        steps: 4,
    };
    let (far, far_prefog) = render(&assets, 15.0, env(Some(fog)));
    // Linear 0.5 red is sRGB 187.5, rounded either way.
    let red = far.get(160, 90);
    assert!(matches!(red, [187 | 188, 0, 0, 255]), "{red:?}");
    assert_eq!(far_prefog.get(160, 90), [200, 200, 200, 255]);
    let (near, _) = render(&assets, 3.0, env(Some(fog)));
    assert_eq!(near.get(160, 90), [200, 200, 200, 255]);
    // Halfway, fog is between steps 2 and 3 of 4: exactly those two levels, dithered.
    let (mid, _) = render(&assets, 7.5, env(Some(fog)));
    let reds: std::collections::BTreeSet<u8> = (100..220).map(|x| mid.get(x, 90)[0]).collect();
    assert_eq!(reds.len(), 2, "two neighbouring fog steps: {reds:?}");
}

#[test]
fn the_background_takes_the_fog_colour_only_with_fog() {
    let assets = AssetSet::from_meshes(vec![wall(0)], vec![white()]);
    let fog = Fog {
        color: [0.0, 0.0, 0.5],
        start: 5.0,
        end: 10.0,
        steps: 4,
    };
    // The wall is behind the camera: the whole frame is background.
    let (fogged, _) = render(&assets, -5.0, env(Some(fog)));
    let blue = fogged.get(10, 10);
    assert!(matches!(blue, [0, 0, 187 | 188, 255]), "{blue:?}");
    let (clear, _) = render(&assets, -5.0, env(None));
    assert_ne!(clear.get(10, 10), blue);
    assert_ne!(
        clear.get(10, 10),
        [0, 0, 0, 255],
        "the background isn't black without fog"
    );
}

#[test]
fn the_palette_lut_maps_every_colour_into_the_palette() {
    let mut assets = AssetSet::from_meshes(vec![wall(0)], vec![white()]);
    let red = [200, 30, 30, 255];
    let green = [30, 200, 30, 255];
    assets.palettes = vec![
        oxel_asset::PaletteData {
            name: "reds".into(),
            colors: vec![[10, 0, 0, 255], red],
        },
        oxel_asset::PaletteData {
            name: "greens".into(),
            colors: vec![[0, 10, 0, 255], green],
        },
    ];
    let with = |p: u32| Environment {
        palette: Some(oxel_asset::PaletteId(p)),
        ..env(None)
    };
    // A light grey wall maps to the nearest colour of each palette, and so does the background.
    let (a, _) = render(&assets, 2.0, with(0));
    let (b, _) = render(&assets, 2.0, with(1));
    assert_eq!(a.get(160, 90), red);
    assert_eq!(b.get(160, 90), green);
    assert!(
        [[10, 0, 0, 255], red].contains(&a.get(0, 0)),
        "{:?}",
        a.get(0, 0)
    );
    assert!(
        [[0, 10, 0, 255], green].contains(&b.get(0, 0)),
        "{:?}",
        b.get(0, 0)
    );
}

#[test]
fn band_dither_mixes_neighbouring_bands_per_texel() {
    let assets = AssetSet::from_meshes(vec![wall(0)], vec![white()]);
    let lit = |dither: bool| {
        let gpu = lavapipe();
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        let snapshot = Snapshot {
            camera: CameraState::default(),
            instances: vec![Instance {
                key: EntityKey(1),
                model: ModelId(0),
                pos: DVec3::new(0.0, 0.0, -3.0),
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::STATIC,
                fade: 0,
                skinned: None,
            }],
            lights: vec![oxel_core::PointLight {
                key: EntityKey(2),
                pos: DVec3::new(0.0, 0.0, -1.0),
                color: [1.0, 1.0, 1.0],
                radius: 6.0,
                shadows: false,
            }],
            environment: Environment {
                ambient: [0.0, 0.0, 0.0],
                bands: 2,
                band_dither: dither,
                ..Default::default()
            },
            ..Default::default()
        };
        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        renderer.capture(&gpu).expect("capture")
    };
    // Along a row through the falloff, hard bands change level only at band
    // edges; dithered bands alternate many times.
    let changes = |img: &Image| {
        (1..320)
            .filter(|&x| img.get(x, 90) != img.get(x - 1, 90))
            .count()
    };
    let (hard, soft) = (lit(false), lit(true));
    assert!(changes(&hard) <= 4, "{}", changes(&hard));
    assert!(
        changes(&soft) > 3 * changes(&hard),
        "{} vs {}",
        changes(&soft),
        changes(&hard)
    );
}

#[test]
fn dithered_surfaces_cover_their_share_of_texels() {
    let half = FLAG_CUTOUT | FLAG_DITHER | (8 << DITHER_SHIFT);
    let assets = AssetSet::from_meshes(vec![wall(half)], vec![white()]);
    let (img, _) = render(&assets, 2.0, env(None));
    let covered = (0..320)
        .flat_map(|x| (0..180).map(move |y| (x, y)))
        .filter(|&(x, y)| img.get(x, y) == [200, 200, 200, 255])
        .count();
    let share = covered as f64 / (320.0 * 180.0);
    assert!((0.4..0.6).contains(&share), "half coverage drew {share:.3}");
}

#[test]
fn emissive_surfaces_ignore_lighting() {
    let assets = AssetSet::from_meshes(vec![wall(FLAG_EMISSIVE)], vec![white()]);
    let dark = Environment {
        ambient: [0.0, 0.0, 0.0],
        bands: 0,
        ..Default::default()
    };
    let (img, _) = render(&assets, 2.0, dark);
    assert_eq!(img.get(160, 90), [200, 200, 200, 255]);
}
