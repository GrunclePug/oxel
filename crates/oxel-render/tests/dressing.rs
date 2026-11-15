//! Garment sets drawn at runtime (SPEC 5.15, 5.18): the demo's woman in
//! each set of her garments, in third person and as the first-person arms,
//! on lavapipe. Run with `OXEL_BLESS=1` (`make golden`) to rewrite the goldens.

use std::path::Path;

use oxel_asset::{AnimId, AssetSet, BodyId, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    AnimState, CameraState, Clip, EntityKey, Environment, Garments, Instance, InstanceFlags,
    PointLight, Skinned, Snapshot, Tick,
};
use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, Renderer, Tolerance, check_golden};

/// Holds still at rest.
const REST: &str =
    r#"Anim(skeleton: "woman", length: 1, looped: false, interp: Linear, tracks: [])"#;

const REST_ID: AnimId = AnimId(0);
const WOMAN: BodyId = BodyId(0);
const FLOOR: ModelId = ModelId(0);
const KEY: EntityKey = EntityKey(10);

/// The demo's woman, a rest clip and a floor. With `outfit` false her body
/// file names no outfit, so her built levels are bare.
fn assets(outfit: bool) -> AssetSet {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (mut sources, binaries) =
        oxel_asset::build::read_body(&root, "woman").unwrap_or_else(|e| panic!("{e}"));
    if !outfit {
        for (name, text) in &mut sources {
            if name.ends_with("woman.ron") {
                assert!(
                    text.contains("outfit: \"travel\","),
                    "her file names travel"
                );
                *text = text.replace("outfit: \"travel\",", "");
            }
        }
    }
    let mut text: Vec<(&str, &str)> = sources
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    text.push(("anim/rest.ron", REST));
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut set = AssetSet::build_with(&text, &bins).unwrap_or_else(|e| panic!("{e}"));
    let floor = MeshData::cuboid([8.0, 0.2, 8.0], [0.30, 0.28, 0.25]);
    set.models = AssetSet::from_meshes(vec![floor], Vec::new()).models;
    assert_eq!(set.bodies[0].garments, ["boots", "dress", "leggings"]);
    set
}

const BOOTS: Garments = Garments(1);
const DRESS: Garments = Garments(2);
const LEGGINGS: Garments = Garments(4);
const TRAVEL: Garments = Garments(7);

fn lavapipe() -> Gpu {
    Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"))
}

fn config() -> RenderConfig {
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    config.look.exposure = 6.0;
    config
}

/// Her at the origin, turned three-quarters towards the camera, wearing `garments`.
fn woman(garments: Option<Garments>) -> Instance {
    Instance {
        key: KEY,
        model: ModelId(0),
        pos: DVec3::ZERO,
        rot: DQuat::from_rotation_y(std::f64::consts::PI - 0.7),
        scale: 1.0,
        flags: InstanceFlags::CASTS_SHADOW,
        fade: 0,
        skinned: Some(Skinned {
            ground: None,
            body: WOMAN,
            anim: AnimState::new(Clip::new(REST_ID, Tick(0))),
            garments,
        }),
    }
}

/// Her over the floor from 2.6 m in front, lit from above and to her right.
fn scene(garments: Option<Garments>) -> Snapshot {
    Snapshot {
        tick: Tick(0),
        camera: CameraState {
            pos: DVec3::new(0.0, 1.0, 2.6),
            pitch: -4f64.to_radians(),
            ..Default::default()
        },
        instances: vec![
            woman(garments),
            Instance {
                key: EntityKey(20),
                model: FLOOR,
                pos: DVec3::new(0.0, -0.1, 0.0),
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: None,
            },
        ],
        lights: vec![PointLight {
            key: EntityKey(1),
            pos: DVec3::new(-1.6, 3.0, 1.8),
            color: [1.7, 1.5, 1.3],
            radius: 20.0,
            shadows: true,
        }],
        environment: Environment {
            ambient: [0.025, 0.025, 0.03],
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Only her first-person arms (SPEC 7.7), held up in front of the camera.
fn arms(garments: Option<Garments>) -> Snapshot {
    let mut s = scene(garments);
    s.instances.remove(0);
    s.camera.pos = DVec3::new(0.0, 1.6, 0.0);
    s.camera.pitch = 0.0;
    s.viewmodel = vec![Instance {
        key: KEY,
        // Where the demo's viewmodel stands her (Carry::arms).
        pos: DVec3::new(0.0483, -1.4791, -0.0804),
        rot: DQuat::IDENTITY,
        flags: InstanceFlags::ARMS | InstanceFlags::HOLD | InstanceFlags::STEADY,
        ..woman(garments)
    }];
    s
}

fn render(gpu: &Gpu, set: &AssetSet, s: &Snapshot) -> Image {
    let mut renderer = Renderer::new(gpu, config(), set).expect("renderer");
    renderer.render(gpu, s, s, 1.0);
    renderer.capture(gpu).expect("capture")
}

fn golden(name: &str, image: &Image) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    check_golden(&path, image, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
}

/// Pixels that differ between two images by more than a few levels.
fn changed(a: &Image, b: &Image) -> usize {
    let sum = |p: &[u8; 4]| i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2]);
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| (sum(p) - sum(q)).abs() > 6)
        .count()
}

/// A garment set drawn from the wardrobe matches the same set built into
/// the body: bare from the wardrobe is the body built with no outfit, and
/// travel from a bare-built body's wardrobe is the body built in travel.
/// Her own outfit (`None`) and the same set named are one image.
#[test]
fn wardrobe_sets_match_built_outfits() {
    let gpu = lavapipe();
    let (dressed, bare) = (assets(true), assets(false));
    let built_travel = render(&gpu, &dressed, &scene(None));
    let built_bare = render(&gpu, &bare, &scene(None));
    assert!(
        changed(&built_travel, &built_bare) > 500,
        "her clothes show"
    );
    let wardrobe_bare = render(&gpu, &dressed, &scene(Some(Garments::NONE)));
    assert!(wardrobe_bare == built_bare, "bare from the wardrobe");
    let wardrobe_travel = render(&gpu, &bare, &scene(Some(TRAVEL)));
    assert!(wardrobe_travel == built_travel, "travel from the wardrobe");
    let named = render(&gpu, &dressed, &scene(Some(TRAVEL)));
    assert!(named == built_travel, "her outfit named is her outfit");
}

/// Each garment set looks different: taking off the dress, then the boots,
/// then the leggings changes her each time, and putting everything back on
/// in the same renderer draws her as she was.
#[test]
fn garments_change_her_look_and_come_off() {
    let gpu = lavapipe();
    let set = assets(true);
    let mut renderer = Renderer::new(&gpu, config(), &set).expect("renderer");
    let mut shot = |g: Garments| {
        let s = scene(Some(g));
        renderer.render(&gpu, &s, &s, 1.0);
        renderer.capture(&gpu).expect("capture")
    };
    let steps = [
        ("travel", TRAVEL),
        ("no-dress", Garments(BOOTS.0 | LEGGINGS.0)),
        ("leggings", LEGGINGS),
        ("bare", Garments::NONE),
    ];
    let images: Vec<(&str, Image)> = steps.iter().map(|&(n, g)| (n, shot(g))).collect();
    for pair in images.windows(2) {
        let n = changed(&pair[0].1, &pair[1].1);
        assert!(n > 100, "{} to {}: {n} px change", pair[0].0, pair[1].0);
    }
    let again = shot(TRAVEL);
    assert!(again == images[0].1, "dressed again, she looks as before");
    let dress_only = shot(DRESS);
    assert!(changed(&dress_only, &images[0].1) > 50, "dress alone");
    for (name, image) in &images[1..] {
        golden(&format!("dressing-{name}"), image);
    }
}

/// Her first-person arms show the sleeves of what she wears: bare arms
/// without the dress, sleeved arms with it.
#[test]
fn arms_follow_the_chest_garment() {
    let gpu = lavapipe();
    let set = assets(true);
    let sleeved = render(&gpu, &set, &arms(Some(TRAVEL)));
    let own = render(&gpu, &set, &arms(None));
    assert!(sleeved == own, "her outfit's arms");
    let bare = render(&gpu, &set, &arms(Some(Garments(BOOTS.0 | LEGGINGS.0))));
    let n = changed(&sleeved, &bare);
    assert!(n > 100, "the sleeves come off with the dress ({n} px)");
    golden("dressing-arms-bare", &bare);
}
