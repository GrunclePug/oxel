//! The viewmodel pass (SPEC 7.7, M2 step 7): the demo's woman's arms
//! holding a carried lantern in first person, drawn over the world with
//! their own field of view, lit by the lantern, on lavapipe against goldens.
//! Run with `OXEL_BLESS=1` (`make golden`) to rewrite the goldens.

use std::path::Path;

use oxel_asset::{AnimId, AssetSet, BodyId, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    AnimState, CameraState, Carry, Clip, EntityKey, Environment, Instance, InstanceFlags,
    PointLight, Skinned, Snapshot, Tick,
};
use oxel_render::{
    AdapterChoice, FrameInfo, Gpu, Image, RenderConfig, Renderer, Tolerance, check_golden,
};

/// Asset IDs, in name order.
const IDLE: AnimId = AnimId(0);
const WALK: AnimId = AnimId(1);
const WOMAN: BodyId = BodyId(0);
const LANTERN: ModelId = ModelId(0);
const FLOOR: ModelId = ModelId(1);
const WALL: ModelId = ModelId(2);
const POST: ModelId = ModelId(3);

const PLAYER: EntityKey = EntityKey(10);
const LAMP: EntityKey = EntityKey(11);

/// The demo's woman, clips and lantern, and a floor, a wall and a post.
fn assets() -> AssetSet {
    let demo = |path: &str| {
        let full = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../games/demo/assets")
            .join(path);
        std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
    };
    let names = [
        "anim/idle.ron",
        "anim/walk.ron",
        "model/lantern.ron",
        "material/brass.ron",
        "material/glow.ron",
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (mut sources, binaries) =
        oxel_asset::build::read_body(&root, "woman").unwrap_or_else(|e| panic!("{e}"));
    sources.extend(names.iter().map(|n| (n.to_string(), demo(n))));
    let text: Vec<(&str, &str)> = sources
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut set = AssetSet::build_with(&text, &bins).unwrap_or_else(|e| panic!("{e}"));
    let extra = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([8.0, 0.2, 8.0], [0.30, 0.28, 0.25]),
            MeshData::cuboid([6.0, 3.0, 0.2], [0.35, 0.35, 0.38]),
            MeshData::cuboid([0.12, 0.6, 0.12], [0.3, 0.25, 0.2]),
        ],
        Vec::new(),
    );
    set.models.extend(extra.models);
    let anims: Vec<&str> = set.anims.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(anims, ["idle", "walk"], "IDs match the constants");
    assert_eq!(set.models[0].name, "lantern");
    set
}

fn lavapipe() -> Gpu {
    Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"))
}

/// The canvas is the screen, so goldens don't depend on the anchor.
fn fixed() -> RenderConfig {
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    config
}

/// The eye, 1.6 m over the floor's middle, looking down -Z.
fn camera(yaw_deg: f64) -> CameraState {
    CameraState {
        pos: DVec3::new(0.0, 1.6, 2.0),
        yaw: yaw_deg.to_radians(),
        ..Default::default()
    }
}

fn prop(key: u64, model: ModelId, pos: DVec3, flags: InstanceFlags) -> Instance {
    Instance {
        key: EntityKey(key),
        model,
        pos,
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags,
        fade: 0,
        skinned: None,
    }
}

/// First person at `tick`, the arms playing `anim`: the floor, the wall
/// `wall` metres ahead of the eye, a dim fixed light, and the carried
/// lantern's light where [`Carry`] puts it if `carried`.
fn scene(tick: u64, cam: CameraState, anim: AnimId, wall: f64, carried: bool) -> Snapshot {
    // The demo's first-person offsets (games/demo/src/carry.rs).
    let carry = Carry {
        eye: DVec3::new(0.18, -0.19, -0.51),
        arms: DVec3::new(0.0483, -1.4791, -0.0804),
        body: DVec3::ZERO,
        clips: &[],
        in_hand: DVec3::new(-0.0889, 0.0165, -0.0366),
        in_hand_rot: DQuat::from_xyzw(0.425050, 0.336437, -0.388292, 0.745234).normalize(),
    };
    let world = InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW;
    let mut lights = vec![PointLight {
        key: EntityKey(1),
        pos: DVec3::new(-2.5, 2.6, 0.0),
        color: [0.5, 0.5, 0.6],
        radius: 8.0,
        shadows: false,
    }];
    if carried {
        lights.push(PointLight {
            key: LAMP,
            pos: carry.first_person(&cam),
            color: [1.5, 0.85, 0.4],
            radius: 5.0,
            shadows: true,
        });
    }
    Snapshot {
        tick: Tick(tick),
        camera: cam,
        instances: vec![
            prop(20, FLOOR, DVec3::new(0.0, -0.1, 0.0), world),
            prop(
                21,
                WALL,
                DVec3::new(0.0, 1.5, cam.pos.z - wall - 0.1),
                world,
            ),
        ],
        viewmodel: vec![
            Instance {
                key: PLAYER,
                model: ModelId(0),
                pos: carry.arms,
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::ARMS | InstanceFlags::HOLD | InstanceFlags::STEADY,
                fade: 0,
                skinned: Some(Skinned {
                    ground: None,
                    body: WOMAN,
                    anim: AnimState::new(Clip::new(anim, Tick(0))),
                    garments: None,
                }),
            },
            prop(LAMP.0, LANTERN, carry.eye, InstanceFlags::default()),
        ],
        lights,
        environment: Environment {
            ambient: [0.12, 0.12, 0.15],
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A renderer that has drawn `curr` from `prev` at `alpha`.
fn draw(gpu: &Gpu, set: &AssetSet, config: RenderConfig, s: &Snapshot) -> (Renderer, FrameInfo) {
    let mut renderer = Renderer::new(gpu, config, set).expect("renderer");
    let info = renderer.render(gpu, s, s, 1.0);
    (renderer, info)
}

fn render(gpu: &Gpu, set: &AssetSet, s: &Snapshot) -> Image {
    draw(gpu, set, fixed(), s).0.capture(gpu).expect("capture")
}

/// Renders `s` twice in fresh renderers, checks the two agree exactly, and
/// checks the image against golden `name`.
fn golden(gpu: &Gpu, set: &AssetSet, name: &str, s: &Snapshot) -> Image {
    let a = render(gpu, set, s);
    let b = render(gpu, set, s);
    assert!(a == b, "{name}: two runs differ");
    check(name, &a);
    a
}

fn check(name: &str, image: &Image) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    check_golden(&path, image, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
}

/// Canvas pixels nearer than a metre: the viewmodel (the floor and a wall
/// two metres off are further).
fn viewmodel_pixels(gpu: &Gpu, renderer: &Renderer) -> Vec<bool> {
    let (dist, _) = renderer.capture_debug(gpu).expect("debug");
    dist.iter().map(|&d| d > 0.0 && d < 1.0).collect()
}

fn pixels(image: &Image) -> &[[u8; 4]] {
    image.rgba.as_chunks::<4>().0
}

/// Pixels lighter in `a` than in `b` by more than a few levels, and darker.
fn lighter_darker(a: &Image, b: &Image) -> (usize, usize) {
    let sum = |p: &[u8; 4]| i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2]);
    let mut out = (0, 0);
    for (p, q) in pixels(a).iter().zip(pixels(b)) {
        let d = sum(p) - sum(q);
        if d > 6 {
            out.0 += 1;
        } else if d < -6 {
            out.1 += 1;
        }
    }
    out
}

/// The viewmodel's brightest pixel (by channel sum) and how many of its
/// pixels are clipped white (every channel at 250 or more).
fn brightest(image: &Image, vm: &[bool]) -> ([u8; 4], usize) {
    let sum = |p: &[u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    let mut max = [0; 4];
    let mut clipped = 0;
    for (p, _) in pixels(image).iter().zip(vm).filter(|&(_, &v)| v) {
        if sum(p) > sum(&max) {
            max = *p;
        }
        if p[..3].iter().all(|&c| c >= 250) {
            clipped += 1;
        }
    }
    (max, clipped)
}

/// The carried lamp, a hand's breadth from the hand, lights the arm and
/// lantern as a fill (SPEC 7.7): shaded, not clipped white. Before the fill
/// the brightest viewmodel pixel was clipped (255, 255, 250); with it, 245, 232, 206. Another
/// lamp hanging as close to the eye lights the arm in full, and still
/// doesn't clip it.
#[test]
fn the_carried_light_does_not_blow_out_the_hand() {
    let gpu = lavapipe();
    let set = assets();
    let rest = scene(0, camera(0.0), IDLE, 2.0, true);
    let mut hanging = rest.clone();
    hanging.lights.push(PointLight {
        key: EntityKey(2),
        pos: rest.camera.pos + DVec3::new(0.0, 0.6, -0.35),
        color: [1.3, 0.81, 0.4],
        radius: 9.0,
        shadows: true,
    });
    let mut sums = Vec::new();
    for (name, s) in [("rest", &rest), ("hanging lamp", &hanging)] {
        let (renderer, _) = draw(&gpu, &set, fixed(), s);
        let vm = viewmodel_pixels(&gpu, &renderer);
        let image = renderer.capture(&gpu).expect("capture");
        let (max, clipped) = brightest(&image, &vm);
        eprintln!("{name}: brightest {max:?}, {clipped} clipped");
        assert_eq!(clipped, 0, "{name}: brightest {max:?}");
        assert!(max[..3].iter().any(|&c| c < 250), "{name}: {max:?}");
        sums.push(
            pixels(&image)
                .iter()
                .zip(&vm)
                .filter(|&(_, &v)| v)
                .map(|(p, _)| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
                .sum::<u64>(),
        );
    }
    // The hanging lamp isn't carried: it brightens the arm.
    assert!(sums[1] > sums[0], "{sums:?}");
}

/// At rest (idle) and walking, her arms hold the lantern in the lower
/// right; the held right arm stays put while the gait plays.
#[test]
fn arms_and_lantern_at_rest_and_walking() {
    let gpu = lavapipe();
    let set = assets();
    let rest = scene(0, camera(0.0), IDLE, 2.0, true);
    let (renderer, info) = draw(&gpu, &set, fixed(), &rest);
    // The floor, the wall, the arms and the lantern.
    assert_eq!(info.drawn, 4);
    let vm = viewmodel_pixels(&gpu, &renderer);
    let covered = vm.iter().filter(|&&v| v).count();
    assert!(covered > 1500, "the arms and lantern cover {covered} px");
    // Lower right: the lantern is held right of centre and below the eye.
    let config = fixed();
    let (w, h) = (config.width as usize, config.height as usize);
    let right_low = vm
        .iter()
        .enumerate()
        .filter(|&(i, &v)| v && i % w > w / 2 && i / w > h / 2)
        .count();
    assert!(
        right_low * 2 > covered,
        "{right_low} of {covered} px lower right"
    );
    let at_rest = golden(&gpu, &set, "vm-rest", &rest);
    let walking = golden(
        &gpu,
        &set,
        "vm-walk",
        &scene(20, camera(0.0), WALK, 2.0, true),
    );
    // The left arm swings out of view at her side; the hold pose rests the
    // right arm's ancestors, so the gait's sway doesn't shake the lantern.
    assert!(
        at_rest == walking,
        "the held lantern stays still while she walks"
    );
    // Unheld, and set up and ahead so her hanging arms are in view, the walk
    // clip swings them: the arms are sampled from her clip.
    let unheld = |s: &Snapshot| {
        let mut s = s.clone();
        s.viewmodel[0].flags = InstanceFlags::ARMS;
        s.viewmodel[0].pos = DVec3::new(0.0, -1.0, -0.6);
        render(&gpu, &set, &s)
    };
    let unheld_rest = unheld(&rest);
    let unheld = unheld(&scene(20, camera(0.0), WALK, 2.0, true));
    let (l, d) = lighter_darker(&unheld, &unheld_rest);
    assert!(
        l + d > 50,
        "unheld, walking differs from rest by {l}+{d} px"
    );
}

/// The lantern lights the wall in front of her, and a post between them
/// casts its shadow on the wall.
#[test]
fn the_lantern_lights_a_wall_and_casts_shadows() {
    let gpu = lavapipe();
    let set = assets();
    let mut lit = scene(0, camera(0.0), IDLE, 1.6, true);
    let post = prop(
        22,
        POST,
        DVec3::new(0.25, 1.4, 2.0 - 1.1),
        InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
    );
    lit.instances.push(post);
    let with = golden(&gpu, &set, "vm-wall", &lit);
    let mut unlit = lit.clone();
    unlit.lights.retain(|l| l.key != LAMP);
    let without = render(&gpu, &set, &unlit);
    let (lighter, darker) = lighter_darker(&with, &without);
    assert!(lighter > 8000, "the lantern lights {lighter} px");
    assert_eq!(darker, 0, "light only adds");
    // The post's shadow: unshadowed, the wall behind it is lit too.
    let mut no_shadow = lit.clone();
    no_shadow.instances[2].flags = InstanceFlags::STATIC;
    let open = render(&gpu, &set, &no_shadow);
    let (_, shadowed) = lighter_darker(&with, &open);
    assert!(shadowed > 100, "the post shadows {shadowed} px of the wall");
}

/// A wall closer than the lantern doesn't hide it: the viewmodel draws over
/// it with depth cleared, every viewmodel pixel as without the wall.
#[test]
fn walls_never_clip_the_viewmodel() {
    let gpu = lavapipe();
    let set = assets();
    // The lantern hangs half a metre ahead; this wall is at 0.3 m. Lit only
    // by the fixed light, so the wall's distance doesn't change the arms' light.
    let open = scene(0, camera(0.0), IDLE, 3.0, false);
    let close = scene(0, camera(0.0), IDLE, 0.3, false);
    let (r_open, _) = draw(&gpu, &set, fixed(), &open);
    let vm = viewmodel_pixels(&gpu, &r_open);
    let a = r_open.capture_canvas(&gpu).expect("capture");
    let (r_close, _) = draw(&gpu, &set, fixed(), &close);
    let b = r_close.capture_canvas(&gpu).expect("capture");
    let mut same = 0;
    for ((p, q), &v) in pixels(&a).iter().zip(pixels(&b)).zip(&vm) {
        if v {
            assert_eq!(p, q, "a viewmodel pixel changed behind the wall");
            same += 1;
        }
    }
    assert!(same > 1500, "{same} viewmodel px");
    // The viewmodel writes debug_mask bit 1 (SPEC 7.1), and clears bit 0
    // even where it covers the static wall.
    let (_, mask_open) = r_open.capture_debug(&gpu).expect("debug");
    let (_, mask_close) = r_close.capture_debug(&gpu).expect("debug");
    for ((&m, &c), &v) in mask_open.iter().zip(&mask_close).zip(&vm) {
        assert_eq!(m & 2 != 0, v, "mask bit 1 marks exactly the viewmodel");
        if v {
            assert_eq!(c, 2, "a viewmodel pixel over the wall");
        }
    }
    check("vm-close-wall", &r_close.capture(&gpu).expect("capture"));
}

/// Turning by a fraction of a degree within one anchor (SPEC 8): the world
/// stays on the canvas pixel for pixel, while the camera-locked viewmodel
/// moves across it, and on screen the world shifts while she holds still.
#[test]
fn turning_keeps_the_world_on_the_canvas() {
    let gpu = lavapipe();
    let set = assets();
    let config = RenderConfig::default();
    assert!(config.stabilizer.enabled);
    let mut renderer = Renderer::new(&gpu, config, &set).expect("renderer");
    let mut frames = Vec::new();
    for (i, yaw) in [0.0, 0.4].into_iter().enumerate() {
        let s = scene(i as u64, camera(yaw), IDLE, 2.0, false);
        let info = renderer.render(&gpu, &s, &s, 1.0);
        if i == 1 {
            assert!(!info.rebased, "a small turn keeps the anchor");
        }
        let canvas = renderer.capture_canvas(&gpu).expect("capture");
        let vm = viewmodel_pixels(&gpu, &renderer);
        let screen = renderer.capture(&gpu).expect("capture");
        check(&format!("vm-turn-{i}"), &screen);
        frames.push((canvas, vm, screen));
    }
    let [(a, vm_a, _), (b, vm_b, _)] = &frames[..] else {
        unreachable!("two frames")
    };
    let mut world = 0;
    for (((p, q), &u), &v) in pixels(a).iter().zip(pixels(b)).zip(vm_a).zip(vm_b) {
        if !u && !v {
            assert_eq!(p, q, "a world pixel moved on the canvas");
            world += 1;
        }
    }
    assert!(world > 40_000, "{world} world px compared");
    assert!(vm_a != vm_b, "the viewmodel turns with the camera");
}
