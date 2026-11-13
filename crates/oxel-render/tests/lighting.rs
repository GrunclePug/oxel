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

/// Renders one wall `distance` metres in front of the camera: the image and
/// the image before fog.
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
        ambient: [0.3, 0.3, 0.3],
        fog,
        weather: Default::default(),
        sky: None,
    }
}

/// The canvas centre.
const MID: (u32, u32) = (192, 108);

#[test]
fn fog_hides_what_lies_past_its_end_and_spares_what_is_before_its_start() {
    let assets = AssetSet::from_meshes(vec![wall(0)], vec![white()]);
    let fog = Fog {
        color: [0.5, 0.0, 0.0],
        start: 5.0,
        end: 10.0,
    };
    // Far past the end the grey wall takes the fog's red; the image before
    // fog still shows it grey.
    let (far, far_prefog) = render(&assets, 40.0, env(Some(fog)));
    let [r, g, b, _] = far.get(MID.0, MID.1);
    // The tone map desaturates a little: red leads by far, not alone.
    assert!(r > 150 && r > 2 * g && r > 2 * b, "far: {:?}", [r, g, b]);
    let [r, g, b, _] = far_prefog.get(MID.0, MID.1);
    // Grey, a little warmed by the light from the ground.
    assert!(
        r > 60 && r.abs_diff(g) < 20 && r.abs_diff(b) < 20,
        "far before fog: {:?}",
        [r, g, b]
    );
    // Before the start it's untouched: the same as with no fog at all.
    let (near, _) = render(&assets, 3.0, env(Some(fog)));
    let (clear, _) = render(&assets, 3.0, env(None));
    assert_eq!(near.get(MID.0, MID.1), clear.get(MID.0, MID.1));
    // Fog thickens with distance, without steps: a wall halfway is partly red.
    let (mid, _) = render(&assets, 7.5, env(Some(fog)));
    let [r, g, _, _] = mid.get(MID.0, MID.1);
    let [far_r, ..] = far.get(MID.0, MID.1);
    assert!(
        r > g && g > 0 && r < far_r,
        "halfway: {:?}",
        mid.get(MID.0, MID.1)
    );
}

#[test]
fn the_background_takes_the_fog_colour_only_with_fog() {
    let assets = AssetSet::from_meshes(vec![wall(0)], vec![white()]);
    let fog = Fog {
        color: [0.0, 0.0, 0.5],
        start: 5.0,
        end: 10.0,
    };
    // The wall is behind the camera: the whole frame is background.
    let (fogged, _) = render(&assets, -5.0, env(Some(fog)));
    let [r, g, b, _] = fogged.get(10, 10);
    assert!(b > 150 && b > 2 * r && b > 2 * g, "{:?}", [r, g, b]);
    let (clear, _) = render(&assets, -5.0, env(None));
    assert_ne!(clear.get(10, 10), fogged.get(10, 10));
}

#[test]
fn dithered_surfaces_cover_their_share_of_texels() {
    let half = FLAG_CUTOUT | FLAG_DITHER | (8 << DITHER_SHIFT);
    let assets = AssetSet::from_meshes(vec![wall(half)], vec![white()]);
    let (img, _) = render(&assets, 2.0, env(None));
    // Behind the camera the wall leaves only background.
    let (empty, _) = render(&assets, -5.0, env(None));
    let background = empty.get(10, 10);
    let (w, h) = (img.width, img.height);
    let covered = (0..w)
        .flat_map(|x| (0..h).map(move |y| (x, y)))
        .filter(|&(x, y)| img.get(x, y) != background)
        .count();
    let share = covered as f64 / f64::from(w * h);
    assert!((0.4..0.6).contains(&share), "half coverage drew {share:.3}");
}

#[test]
fn emissive_surfaces_ignore_lighting() {
    let assets = AssetSet::from_meshes(vec![wall(FLAG_EMISSIVE)], vec![white()]);
    let lit = |ambient: f32| {
        let env = Environment {
            ambient: [ambient; 3],
            fog: None,
            weather: Default::default(),
            sky: None,
        };
        render(&assets, 2.0, env).0.get(MID.0, MID.1)
    };
    let (dark, bright) = (lit(0.0), lit(1.0));
    assert_eq!(dark, bright);
    assert!(dark[0] > 100, "{dark:?}");
}
