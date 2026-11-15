//! Skinned bodies (SPEC 5.15, M2 step 4): the demo's woman at rest, posed by
//! test animations, crossfading, at three distances and casting shadows, on
//! lavapipe against goldens. Run with `OXEL_BLESS=1` (`make golden`) to
//! rewrite the goldens.

use std::path::Path;

use oxel_asset::{AnimId, AssetSet, BodyId, MeshData, ModelId};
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

/// The demo's woman and her skin, the test animations, and a floor.
fn assets() -> AssetSet {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, binaries) =
        oxel_asset::build::read_body(&root, "woman").unwrap_or_else(|e| panic!("{e}"));
    let mut text: Vec<(&str, &str)> = sources
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    text.extend([("anim/mirror.ron", MIRROR), ("anim/raise.ron", RAISE)]);
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut set = AssetSet::build_with(&text, &bins).unwrap_or_else(|e| panic!("{e}"));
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
    config.look.exposure = 6.0;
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
        skinned: Some(Skinned {
            ground: None,
            body: WOMAN,
            anim,
            garments: None,
        }),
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
            ambient: [0.025, 0.025, 0.03],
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
fn creature_at_rest() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, binaries) = oxel_asset::build::read_body(&root, "yard_wolf").unwrap();
    let mut text: Vec<_> = sources
        .iter()
        .map(|(p, s)| (p.as_str(), s.as_str()))
        .collect();
    text.push((
        "anim/rest.ron",
        "Anim(skeleton: \"yard_wolf\", length: 1, looped: true, interp: Linear, tracks: [])",
    ));
    let bins: Vec<_> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let mut set = AssetSet::build_with(&text, &bins).unwrap();
    set.models = AssetSet::from_meshes(
        vec![MeshData::cuboid([8.0, 0.2, 8.0], [0.30, 0.28, 0.25])],
        Vec::new(),
    )
    .models;
    let gpu = lavapipe();
    let mut s = scene(
        0,
        woman(DVec3::ZERO, playing(AnimId(0)), InstanceFlags::CASTS_SHADOW),
        3.2,
    );
    s.camera.pos.y = 0.85;
    let image = golden(&gpu, &set, "creature-rest", &s);
    s.instances.remove(0);
    let floor = render(&gpu, &set, &s, &s, 1.0);
    let (dark, light) = darker_lighter(&image, &floor);
    assert!(dark + light > 1000, "the creature must occupy the image");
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
/// projected size. Far, 12 m away, she is posed at 20 Hz (SPEC 7.9): tick
/// 40 samples tick 39, a few pixels from the golden, within tolerance.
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

/// Four women, one in each animation band (4, 12, 28 and 60 m away), all
/// raising an arm at tick `tick`, seen from the origin looking down -Z.
fn crowd(tick: u64) -> Snapshot {
    let mut s = scene(
        tick,
        woman(DVec3::ZERO, playing(RAISE_ID), InstanceFlags::default()),
        0.0,
    );
    s.instances = CROWD
        .iter()
        .map(|&(key, x, z)| Instance {
            key,
            ..woman(
                DVec3::new(x, 0.0, z),
                playing(RAISE_ID),
                InstanceFlags::CASTS_SHADOW,
            )
        })
        .collect();
    s.lights.clear();
    s
}

/// Key, x and z of each woman in [`crowd`], nearest first.
const CROWD: [(EntityKey, f64, f64); 4] = [
    (EntityKey(31), -0.8, -4.0),
    (EntityKey(32), 0.5, -12.0),
    (EntityKey(33), -2.0, -28.0),
    (EntityKey(34), 3.0, -60.0),
];

/// Over 24 consecutive ticks the women in the 60, 20, 10 and 5 Hz bands get
/// a new palette on every tick, every 3rd, every 6th and every 12th, and
/// reuse the last one otherwise; two runs give identical images.
#[test]
fn distant_bodies_are_posed_less_often() {
    let gpu = lavapipe();
    let set = assets();
    let steps = [1, 3, 6, 12];
    let run = || {
        let mut renderer = Renderer::new(&gpu, config(), &set).expect("renderer");
        let first = crowd(0);
        let info = renderer.render(&gpu, &first, &first, 1.0);
        assert_eq!((info.posed, info.palettes_reused), (4, 0), "first frame");
        let palettes = |r: &Renderer| -> Vec<Vec<_>> {
            CROWD
                .iter()
                .map(|&(key, _, _)| r.sampled_pose(key).expect("posed").2.to_vec())
                .collect()
        };
        let mut last = palettes(&renderer);
        let mut images = Vec::new();
        for tick in 1..=24 {
            let (prev, curr) = (crowd(tick - 1), crowd(tick));
            let info = renderer.render(&gpu, &prev, &curr, 1.0);
            let now = palettes(&renderer);
            let mut want_reused = 0;
            for (i, (&(key, _, _), step)) in CROWD.iter().zip(steps).enumerate() {
                let (band, at, _) = renderer.sampled_pose(key).expect("posed");
                assert_eq!(band, i, "{key:?} band at tick {tick}");
                // Integer snapping: floor(tick / step) * step.
                let want_at = tick / step * step;
                assert_eq!(at, want_at as f64, "{key:?} sample tick at tick {tick}");
                let fresh = tick % step == 0;
                assert_eq!(
                    now[i] != last[i],
                    fresh,
                    "{key:?} (every {step}) palette changes at tick {tick}"
                );
                want_reused += u32::from(!fresh);
            }
            assert_eq!(info.posed, 4, "tick {tick}");
            assert_eq!(info.palettes_reused, want_reused, "reused at tick {tick}");
            if tick % 4 == 0 {
                images.push(renderer.capture(&gpu).expect("capture"));
            }
            last = now;
        }
        images
    };
    let (a, b) = (run(), run());
    assert!(a == b, "two runs give identical images");
}

/// Between frames, a stepped body snaps the earlier snapshot's whole tick:
/// at alpha 0.5 from tick 12 to 13, the 20 Hz woman shows tick 12, and the
/// 60 Hz one tick 12.5.
#[test]
fn stepped_bands_snap_between_snapshots() {
    let gpu = lavapipe();
    let set = assets();
    let mut renderer = Renderer::new(&gpu, config(), &set).expect("renderer");
    for (prev, curr, alpha, want) in [
        (12, 13, 0.5, [12.5, 12.0, 12.0, 12.0]),
        (13, 14, 0.5, [13.5, 12.0, 12.0, 12.0]),
        (14, 15, 1.0, [15.0, 15.0, 12.0, 12.0]),
    ] {
        renderer.render(&gpu, &crowd(prev), &crowd(curr), alpha);
        for (&(key, _, _), want) in CROWD.iter().zip(want) {
            let (_, at, _) = renderer.sampled_pose(key).expect("posed");
            assert_eq!(at, want, "{key:?} from {prev} to {curr} at {alpha}");
        }
    }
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
