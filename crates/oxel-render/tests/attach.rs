//! Held world bodies and bone-attached instances (SPEC 5.15, 7.7): a body
//! holding a lamp keeps its gait from the shoulder up, and a model attached
//! to a bone follows that bone as the body is posed, on lavapipe.

use std::path::Path;

use oxel_asset::{AnimId, AssetSet, BodyId, MeshData, ModelId};
use oxel_core::glam::{DMat4, DQuat, DVec3};
use oxel_core::{
    AnimState, Attached, CameraState, Clip, EntityKey, Environment, Instance, InstanceFlags,
    PointLight, Skinned, Snapshot, Tick,
};
use oxel_render::{AdapterChoice, Gpu, HeldPoser, RenderConfig, Renderer};

/// Asset IDs, in name order.
const WALK: AnimId = AnimId(1);
const WOMAN: BodyId = BodyId(0);
const LANTERN: ModelId = ModelId(0);
const FLOOR: ModelId = ModelId(1);

const PLAYER: EntityKey = EntityKey(10);
const LAMP: EntityKey = EntityKey(11);

/// The demo's woman, her idle and walk clips, the lantern, and a floor.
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
        vec![MeshData::cuboid([8.0, 0.2, 8.0], [0.30, 0.28, 0.25])],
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

fn fixed() -> RenderConfig {
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    config
}

/// The woman at `pos`, turned `facing` radians, playing `anim` from tick 0.
fn woman(pos: DVec3, facing: f64, anim: AnimId, flags: InstanceFlags) -> Instance {
    Instance {
        key: PLAYER,
        model: ModelId(0),
        pos,
        rot: DQuat::from_rotation_y(facing),
        scale: 1.0,
        flags,
        fade: 0,
        skinned: Some(Skinned {
            ground: None,
            body: WOMAN,
            anim: AnimState::new(Clip::new(anim, Tick(0))),
            garments: None,
        }),
    }
}

/// The lantern hung `offset` from `bone` of `parent`.
fn lantern(parent: EntityKey, bone: &str, offset: DVec3) -> Attached {
    Attached {
        instance: Instance {
            key: LAMP,
            model: LANTERN,
            pos: offset,
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::default(),
            fade: 0,
            skinned: None,
        },
        parent,
        bone: bone.into(),
    }
}

/// Third person at `tick`: the floor, `body`, and `attached`, seen from 3 m
/// in front, lit by a fixed light.
fn scene(tick: u64, body: Instance, attached: Vec<Attached>) -> Snapshot {
    Snapshot {
        tick: Tick(tick),
        camera: CameraState {
            pos: DVec3::new(0.0, 1.3, 3.0),
            ..Default::default()
        },
        instances: vec![
            Instance {
                key: EntityKey(1),
                model: FLOOR,
                pos: DVec3::new(0.0, -0.1, 0.0),
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::STATIC,
                fade: 0,
                skinned: None,
            },
            body,
        ],
        attached,
        lights: vec![PointLight {
            key: EntityKey(2),
            pos: DVec3::new(1.0, 2.5, 2.0),
            color: [1.0, 0.9, 0.8],
            radius: 8.0,
            shadows: false,
        }],
        environment: Environment {
            ambient: [0.2, 0.2, 0.22],
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The skeleton's bone named `name`.
fn bone(set: &AssetSet, name: &str) -> usize {
    set.skeletons[0]
        .bones
        .iter()
        .position(|b| b.name == name)
        .unwrap_or_else(|| panic!("the woman has {name}"))
}

/// Every bone's posed transform in the body's space, from the palette the
/// renderer drew `PLAYER` with: each joint times its bone's bind transform.
fn posed_bones(renderer: &Renderer, set: &AssetSet) -> Vec<DMat4> {
    let (_, _, joints) = renderer.sampled_pose(PLAYER).expect("the woman was posed");
    joints
        .iter()
        .zip(&set.bodies[0].inverse_bind)
        .map(|(j, ib)| {
            let j = DMat4::from_cols_array_2d(&j.map(|c| c.map(f64::from)));
            let ib = DMat4::from_cols_array_2d(&ib.map(|c| c.map(f64::from)));
            j * ib.inverse()
        })
        .collect()
}

/// Renders `s` in `renderer` at alpha 1 and returns the posed bones.
fn draw(gpu: &Gpu, renderer: &mut Renderer, set: &AssetSet, s: &Snapshot) -> Vec<DMat4> {
    renderer.render(gpu, s, s, 1.0);
    posed_bones(renderer, set)
}

fn moved(a: &DMat4, b: &DMat4) -> f64 {
    let (_, ra, ta) = a.to_scale_rotation_translation();
    let (_, rb, tb) = b.to_scale_rotation_translation();
    (ta - tb).length().max(ra.angle_between(rb))
}

/// A held world body walks with its pelvis and spine (they move across the
/// walk cycle), while from the shoulder down the right arm keeps the hold:
/// `hand_r` relative to `clavicle_r`, `upperarm_r`'s parent, is the same at
/// every tick and the same as in the steady (viewmodel) hold. With `STEADY`
/// the pelvis rests instead.
#[test]
fn a_held_world_body_keeps_its_gait_above_the_arm() {
    let gpu = lavapipe();
    let set = assets();
    let mut renderer = Renderer::new(&gpu, fixed(), &set).expect("renderer");
    let (pelvis, spine, clavicle, hand) = (
        bone(&set, "pelvis"),
        bone(&set, "spine_03"),
        bone(&set, "clavicle_r"),
        bone(&set, "hand_r"),
    );
    let held = |tick, flags| scene(tick, woman(DVec3::ZERO, 0.0, WALK, flags), Vec::new());
    let in_shoulder = |b: &[DMat4]| b[clavicle].inverse() * b[hand];
    let steady = draw(
        &gpu,
        &mut renderer,
        &set,
        &held(0, InstanceFlags::HOLD | InstanceFlags::STEADY),
    );
    let want = in_shoulder(&steady);
    let ticks = [0, 6, 12, 18, 24, 30];
    let poses: Vec<Vec<DMat4>> = ticks
        .iter()
        .map(|&t| draw(&gpu, &mut renderer, &set, &held(t, InstanceFlags::HOLD)))
        .collect();
    let mut sway = (0.0f64, 0.0f64);
    for (t, b) in ticks.iter().zip(&poses) {
        sway.0 = sway.0.max(moved(&b[pelvis], &poses[0][pelvis]));
        sway.1 = sway.1.max(moved(&b[spine], &poses[0][spine]));
        let got = in_shoulder(b);
        assert!(
            moved(&got, &want) < 1e-3,
            "tick {t}: the held hand moved {:.6} relative to its shoulder",
            moved(&got, &want)
        );
    }
    assert!(
        sway.0 > 0.01,
        "the pelvis moves {:.4} across the walk",
        sway.0
    );
    assert!(
        sway.1 > 0.01,
        "the spine moves {:.4} across the walk",
        sway.1
    );
    // Unheld, the walk swings that arm; steady, the pelvis rests.
    let free = draw(
        &gpu,
        &mut renderer,
        &set,
        &held(12, InstanceFlags::default()),
    );
    assert!(
        moved(&in_shoulder(&free), &want) > 0.05,
        "the hold changes the arm"
    );
    let still = draw(
        &gpu,
        &mut renderer,
        &set,
        &held(12, InstanceFlags::HOLD | InstanceFlags::STEADY),
    );
    assert!(
        moved(&still[pelvis], &steady[pelvis]) < 1e-6,
        "steady rests the pelvis: {:?} vs {:?}",
        still[pelvis],
        steady[pelvis]
    );
}

/// A lantern attached to her right hand follows the hand as the walk swings
/// it and as she moves: it is drawn at the bone's posed transform times its
/// offset, so moving the bone moves it by the same amount.
#[test]
fn an_attached_instance_follows_its_bone() {
    let gpu = lavapipe();
    let set = assets();
    let mut renderer = Renderer::new(&gpu, fixed(), &set).expect("renderer");
    let hand = bone(&set, "hand_r");
    let offset = DVec3::new(0.0, -0.1, 0.05);
    let (feet, facing) = (DVec3::new(0.2, 0.0, -0.3), 0.7);
    let at = |s: &Snapshot, renderer: &mut Renderer| {
        let bones = draw(&gpu, renderer, &set, s);
        let body = s.instances[1];
        let want = body.pos + body.rot * bones[hand].transform_point3(offset);
        let (pos, lamp_rot) = renderer
            .attached_placement(LAMP)
            .expect("the lantern was placed");
        let (_, bone_rot, _) = bones[hand].to_scale_rotation_translation();
        (pos, want, lamp_rot, body.rot * bone_rot)
    };
    let walking = |tick, feet| {
        scene(
            tick,
            woman(feet, facing, WALK, InstanceFlags::default()),
            vec![lantern(PLAYER, "hand_r", offset)],
        )
    };
    let mut placed = Vec::new();
    for tick in [0, 10, 20] {
        let (pos, want, lamp_rot, want_rot) = at(&walking(tick, feet), &mut renderer);
        assert!(
            (pos - want).length() < 1e-4,
            "tick {tick}: {pos:.4?}, the hand's point {want:.4?}"
        );
        assert!(
            lamp_rot.angle_between(want_rot) < 1e-3,
            "tick {tick}: turned {lamp_rot:?}, the hand {want_rot:?}"
        );
        placed.push((pos, want));
    }
    // The walk swings the hand, and the lantern by the same amount.
    let (a, b) = (placed[0], placed[1]);
    assert!(
        (b.1 - a.1).length() > 0.05,
        "the hand swings {:.3}",
        (b.1 - a.1).length()
    );
    assert!(((b.0 - a.0) - (b.1 - a.1)).length() < 1e-4);
    // Moving the body moves it with her.
    let step = DVec3::new(1.0, 0.0, -0.5);
    let (moved, ..) = at(&walking(0, feet + step), &mut renderer);
    assert!(
        ((moved - placed[0].0) - step).length() < 1e-4,
        "{moved:.4?}"
    );
    // It is drawn: one more instance than without it.
    let without = scene(
        0,
        woman(feet, facing, WALK, InstanceFlags::default()),
        Vec::new(),
    );
    let n = renderer.render(&gpu, &without, &without, 1.0).drawn;
    let s = walking(0, feet);
    assert_eq!(renderer.render(&gpu, &s, &s, 1.0).drawn, n + 1);
    // An unknown parent or bone places nothing.
    for a in [
        lantern(EntityKey(99), "hand_r", offset),
        lantern(PLAYER, "tail", offset),
    ] {
        let mut s = walking(0, feet);
        s.attached = vec![a];
        assert_eq!(renderer.render(&gpu, &s, &s, 1.0).drawn, n);
        assert_eq!(renderer.attached_placement(LAMP), None);
    }
}

/// `HeldPoser`, which a game measures its carried light's tables with,
/// places an attached lamp where the renderer draws it on a held body.
#[test]
fn the_held_poser_measures_the_drawn_lamp() {
    let gpu = lavapipe();
    let set = assets();
    let mut renderer = Renderer::new(&gpu, fixed(), &set).expect("renderer");
    let poser = HeldPoser::new(&set, WOMAN).expect("the woman");
    let (offset, turn) = (DVec3::new(-0.09, 0.02, -0.04), DQuat::from_rotation_x(0.4));
    let (feet, facing) = (DVec3::new(0.2, 0.0, -0.3), 0.7);
    for tick in [0, 7, 19, 31] {
        let mut lamp = lantern(PLAYER, "hand_r", offset);
        lamp.instance.rot = turn;
        let s = scene(
            tick,
            woman(feet, facing, WALK, InstanceFlags::HOLD),
            vec![lamp],
        );
        renderer.render(&gpu, &s, &s, 1.0);
        let (drawn, drawn_rot) = renderer
            .attached_placement(LAMP)
            .expect("the lantern was placed");
        let state = AnimState::new(Clip::new(WALK, Tick(0)));
        let (pos, rot) = poser
            .place(
                &state,
                tick as f64,
                InstanceFlags::HOLD,
                "hand_r",
                offset,
                turn,
            )
            .expect("the woman has hand_r");
        let body = DQuat::from_rotation_y(facing);
        let want = feet + body * pos;
        assert!(
            (drawn - want).length() < 1e-4,
            "tick {tick}: drawn {drawn:.4?}, measured {want:.4?}"
        );
        assert!(
            (body * rot).angle_between(drawn_rot) < 1e-3,
            "tick {tick}: turned"
        );
    }
}
