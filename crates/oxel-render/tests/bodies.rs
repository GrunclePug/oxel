//! Skinned bodies (SPEC 5.15, M2 step 4): the demo's woman at rest, posed by
//! test animations, crossfading, at three distances and casting shadows, on
//! lavapipe against goldens. Run with `OXEL_BLESS=1` (`make golden`) to
//! rewrite the goldens.

use std::path::Path;

use oxel_asset::{AnimId, AssetSet, BodyId, MeshData, ModelId, PaletteId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    AnimState, CameraState, Clip, EntityKey, Environment, Instance, InstanceFlags, PointLight,
    Skinned, Snapshot, Tick,
};
use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, Renderer, Tolerance, check_golden};

/// Raises her left arm out to the side and over her head, and lifts her right
/// thigh forward with the knee bent back, over 40 ticks; then holds.
const RAISE: &str = r#"Anim(
    skeleton: "woman",
    length: 40,
    looped: false,
    interp: Linear,
    tracks: [
        (bone: "upperarm_l", rot: [(0, (0.0, 0.0, 0.0)), (40, (0.0, 0.0, 130.0))]),
        (bone: "thigh_r", rot: [(0, (0.0, 0.0, 0.0)), (40, (0.0, 50.0, 0.0))]),
        (bone: "calf_r", rot: [(0, (0.0, 0.0, 0.0)), (40, (0.0, -90.0, 0.0))]),
    ],
)"#;

/// The mirror of `RAISE`, held from the start: right arm up, left knee bent.
const MIRROR: &str = r#"Anim(
    skeleton: "woman",
    length: 1,
    looped: false,
    interp: Linear,
    tracks: [
        (bone: "upperarm_r", rot: [(0, (0.0, 0.0, -130.0))]),
        (bone: "thigh_l", rot: [(0, (0.0, 50.0, 0.0))]),
        (bone: "calf_l", rot: [(0, (0.0, -90.0, 0.0))]),
    ],
)"#;

/// Animation IDs, in name order.
const MIRROR_ID: AnimId = AnimId(0);
const RAISE_ID: AnimId = AnimId(1);
const WOMAN: BodyId = BodyId(0);
const FLOOR: ModelId = ModelId(0);
const KEY: EntityKey = EntityKey(10);

/// The demo's woman and palette, the test animations, and a floor.
fn assets() -> AssetSet {
    let mut set = AssetSet::build_with(
        &[
            (
                "body/woman.ron",
                include_str!("../../../games/demo/assets/body/woman.ron"),
            ),
            (
                "material/skin.ron",
                include_str!("../../../games/demo/assets/material/skin.ron"),
            ),
            (
                "texture/skin.ron",
                include_str!("../../../games/demo/assets/texture/skin.ron"),
            ),
            (
                "palette/demo.ron",
                include_str!("../../../games/demo/assets/palette/demo.ron"),
            ),
            ("anim/mirror.ron", MIRROR),
            ("anim/raise.ron", RAISE),
        ],
        &[(
            "body/woman.glb",
            include_bytes!("../../../games/demo/assets/body/woman.glb"),
        )],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let floor = MeshData::cuboid([8.0, 0.2, 8.0], [0.30, 0.28, 0.25]);
    set.models = AssetSet::from_meshes(vec![floor], Vec::new()).models;
    let names: Vec<&str> = set.anims.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["mirror", "raise"], "IDs match the constants");
    assert_eq!(set.bodies[0].name, "woman");
    set
}

fn lavapipe() -> Gpu {
    Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"))
}

/// The canvas is the screen, so goldens don't depend on the anchor.
fn config() -> RenderConfig {
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    config
}

/// The woman at `pos` turned three-quarters towards the camera (+Z), so
/// both arm and leg movements show, playing `anim`. Her body faces -Z.
fn woman(pos: DVec3, anim: AnimState, flags: InstanceFlags) -> Instance {
    Instance {
        key: KEY,
        model: ModelId(0),
        pos,
        rot: DQuat::from_rotation_y(std::f64::consts::PI - 0.7),
        scale: 1.0,
        flags,
        fade: 0,
        skinned: Some(Skinned { body: WOMAN, anim }),
    }
}

fn playing(anim: AnimId) -> AnimState {
    AnimState::new(Clip::new(anim, Tick(0)))
}

/// `body` over the floor at tick `tick`, seen from 2.6 m in front at chest
/// height, lit by one shadowed light above and to her right.
fn scene(tick: u64, body: Instance, camera_z: f64) -> Snapshot {
    Snapshot {
        tick: Tick(tick),
        camera: CameraState {
            pos: DVec3::new(0.0, 1.0, camera_z),
            pitch: -4f64.to_radians(),
            ..Default::default()
        },
        instances: vec![
            body,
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
            ambient: [0.25, 0.25, 0.3],
            bands: 4,
            palette: Some(PaletteId(0)),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Renders `curr` interpolated from `prev` at `alpha` in a fresh renderer.
fn render(gpu: &Gpu, set: &AssetSet, prev: &Snapshot, curr: &Snapshot, alpha: f64) -> Image {
    let mut renderer = Renderer::new(gpu, config(), set).expect("renderer");
    renderer.render(gpu, prev, curr, alpha);
    renderer.capture(gpu).expect("capture")
}

/// Renders `snapshot` twice in fresh renderers, checks the two agree
/// exactly, and checks the image against golden `name`.
fn golden(gpu: &Gpu, set: &AssetSet, name: &str, snapshot: &Snapshot) -> Image {
    let a = render(gpu, set, snapshot, snapshot, 1.0);
    let b = render(gpu, set, snapshot, snapshot, 1.0);
    assert!(a == b, "{name}: two runs differ");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    check_golden(&path, &a, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
    a
}

const NEAR: f64 = 2.6;

#[test]
fn woman_at_rest() {
    let gpu = lavapipe();
    let set = assets();
    let s = scene(
        0,
        woman(DVec3::ZERO, playing(RAISE_ID), InstanceFlags::CASTS_SHADOW),
        NEAR,
    );
    golden(&gpu, &set, "body-rest", &s);
}

#[test]
fn woman_posed_at_two_ticks() {
    let gpu = lavapipe();
    let set = assets();
    for tick in [20, 40] {
        let s = scene(
            tick,
            woman(DVec3::ZERO, playing(RAISE_ID), InstanceFlags::CASTS_SHADOW),
            NEAR,
        );
        golden(&gpu, &set, &format!("body-raise-{tick}"), &s);
    }
}

#[test]
fn woman_crossfading() {
    let gpu = lavapipe();
    let set = assets();
    let mut anim = playing(RAISE_ID);
    anim.play(Clip::new(MIRROR_ID, Tick(40)), 20);
    let s = scene(
        50,
        woman(DVec3::ZERO, anim, InstanceFlags::CASTS_SHADOW),
        NEAR,
    );
    golden(&gpu, &set, "body-crossfade", &s);
}

/// Her LOD level in a fresh renderer for `snapshot`.
fn level(gpu: &Gpu, set: &AssetSet, snapshot: &Snapshot) -> Option<usize> {
    let mut renderer = Renderer::new(gpu, config(), set).expect("renderer");
    renderer.render(gpu, snapshot, snapshot, 1.0);
    renderer.lod_level(KEY)
}

/// Near, middle and far, she draws levels 0, 1 and 2, chosen by her
/// projected size.
#[test]
fn woman_at_three_distances() {
    let gpu = lavapipe();
    let set = assets();
    for (name, distance, want) in [("near", NEAR, 0), ("mid", 6.0, 1), ("far", 12.0, 2)] {
        let s = scene(
            40,
            woman(DVec3::ZERO, playing(RAISE_ID), InstanceFlags::CASTS_SHADOW),
            distance,
        );
        assert_eq!(level(&gpu, &set, &s), Some(want), "{name}");
        golden(&gpu, &set, &format!("body-{name}"), &s);
    }
}

/// Pixels darker in `with` than in `without` by more than a few levels, and
/// pixels lighter.
fn darker_lighter(with: &Image, without: &Image) -> (usize, usize) {
    let sum = |p: &[u8; 4]| i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2]);
    let (a, b) = (
        with.rgba.as_chunks::<4>().0,
        without.rgba.as_chunks::<4>().0,
    );
    let mut out = (0, 0);
    for (p, q) in a.iter().zip(b) {
        let d = sum(p) - sum(q);
        if d < -6 {
            out.0 += 1;
        } else if d > 6 {
            out.1 += 1;
        }
    }
    out
}

/// She casts a shadow on the floor, also when only her shadow is drawn.
#[test]
fn woman_casts_a_shadow() {
    let gpu = lavapipe();
    let set = assets();
    let at = |flags| scene(40, woman(DVec3::ZERO, playing(RAISE_ID), flags), NEAR);
    let shadowed = at(InstanceFlags::CASTS_SHADOW);
    let casting = render(&gpu, &set, &shadowed, &shadowed, 1.0);
    let shadowless = at(InstanceFlags::default());
    let plain = render(&gpu, &set, &shadowless, &shadowless, 1.0);
    let (darker, lighter) = darker_lighter(&casting, &plain);
    assert!(darker > 200, "her shadow darkens the floor ({darker} px)");
    assert_eq!(lighter, 0, "a shadow only darkens");

    let mut empty = at(InstanceFlags::default());
    empty.instances.remove(0);
    let floor = render(&gpu, &set, &empty, &empty, 1.0);
    let only = at(InstanceFlags::CASTS_SHADOW | InstanceFlags::SHADOW_ONLY);
    // The golden shows her shadow alone on the floor.
    let shadow_only = golden(&gpu, &set, "body-shadow", &only);
    let (darker, lighter) = darker_lighter(&shadow_only, &floor);
    assert!(darker > 200, "a shadow-only body still casts ({darker} px)");
    assert_eq!(lighter, 0, "and isn't drawn");
}

/// Between snapshots at ticks 10 and 11, alpha 0.5 poses her at tick 10.5:
/// the same image as a clip at half speed seen exactly at tick 21, and
/// unlike either snapshot's own pose.
#[test]
fn pose_is_sampled_at_the_render_tick() {
    let gpu = lavapipe();
    let set = assets();
    let at = |tick, speed: f32| {
        let mut anim = playing(RAISE_ID);
        anim.current.speed = speed;
        scene(
            tick,
            woman(DVec3::ZERO, anim, InstanceFlags::CASTS_SHADOW),
            NEAR,
        )
    };
    let (prev, curr) = (at(10, 1.0), at(11, 1.0));
    let between = render(&gpu, &set, &prev, &curr, 0.5);
    let half_speed = at(21, 0.5);
    let want = render(&gpu, &set, &half_speed, &half_speed, 1.0);
    assert!(between == want, "alpha 0.5 poses her at tick 10.5");
    let at_prev = render(&gpu, &set, &prev, &prev, 1.0);
    let at_curr = render(&gpu, &set, &curr, &curr, 1.0);
    assert!(
        between != at_prev && between != at_curr,
        "the pose moves between ticks"
    );
}
