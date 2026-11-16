use glam::{DMat4, DQuat, DVec3};
use oxel_asset::format::{Interp, Transform};
use oxel_asset::{AnimData, AnimId, AssetSet, BoneData, Key, SkeletonData, SkeletonId, TrackData};
use oxel_core::{AnimState, Clip, Tick};

use super::*;

const SKEL: SkeletonId = SkeletonId(0);

fn at(pos: [f32; 3], rot: [f32; 3], scale: f32) -> Transform {
    Transform {
        pos,
        rot,
        scale: [scale; 3],
    }
}

/// A skeleton from `(name, parent, rest)`.
fn skeleton(bones: &[(&str, Option<usize>, Transform)]) -> SkeletonData {
    SkeletonData {
        name: "test".into(),
        bones: bones
            .iter()
            .map(|&(name, parent, rest)| BoneData {
                name: name.into(),
                parent,
                rest,
            })
            .collect(),
    }
}

fn keys(list: &[(u32, [f32; 3])]) -> Vec<Key> {
    list.iter()
        .map(|&(tick, value)| Key { tick, value })
        .collect()
}

fn track(bone: usize, rot: &[(u32, [f32; 3])], pos: &[(u32, [f32; 3])]) -> TrackData {
    TrackData {
        bone,
        rot: keys(rot),
        pos: keys(pos),
    }
}

fn anim(length: u32, looped: bool, interp: Interp, tracks: Vec<TrackData>) -> AnimData {
    AnimData {
        name: "test".into(),
        skeleton: SKEL,
        length,
        looped,
        interp,
        tracks,
    }
}

fn deg(d: f64) -> f64 {
    d.to_radians()
}

fn assert_rot(what: &str, got: DQuat, want: DQuat) {
    let angle = got.angle_between(want);
    assert!(
        angle < 1e-7,
        "{what}: got {got:?}, want {want:?} ({angle} rad apart)"
    );
}

fn assert_vec(what: &str, got: DVec3, want: DVec3) {
    assert!(
        // Keys are f32, so a value such as 0.3 is only that close.
        got.distance(want) < 1e-6,
        "{what}: got {got:?}, want {want:?}"
    );
}

fn body_rot(m: DMat4) -> DQuat {
    m.to_scale_rotation_translation().1
}

/// Criterion 1: a key turns or moves a bone about the body's axes, whatever
/// its rest rotation or its parents'.
#[test]
fn keys_act_in_body_axes_whatever_the_rest_rotation() {
    let rig_data = skeleton(&[
        ("root", None, Transform::default()),
        ("plain", Some(0), at([0.0, 1.0, 0.0], [0.0; 3], 1.0)),
        (
            "turned",
            Some(0),
            at([0.0, 1.0, 0.0], [90.0, 0.0, 0.0], 1.0),
        ),
        ("under", Some(2), at([0.0, 0.5, 0.0], [0.0; 3], 1.0)),
        ("big", Some(0), at([0.3, 0.0, 0.0], [0.0, 0.0, 90.0], 2.0)),
        ("small", Some(4), at([0.0, 0.5, 0.0], [0.0, 90.0, 0.0], 1.0)),
    ]);
    let rig = Rig::new(SKEL, &rig_data);
    let rest = compose(&rig, &rig.rest()).expect("rest");
    let pitch = DQuat::from_rotation_x(deg(30.0));
    assert_rot(
        "a pitch key is a turn about +X",
        key_rotation([0.0, 30.0, 0.0]),
        pitch,
    );
    // W for each bone, from the rest rotations by hand (roll is negated in 9.4).
    let yaw90 = DQuat::from_rotation_y(deg(90.0));
    let roll90 = DQuat::from_rotation_z(deg(-90.0));
    let cases: &[(&str, usize, DQuat)] = &[
        ("unrotated", 1, DQuat::IDENTITY),
        ("rotated 90", 2, yaw90),
        ("under a rotated parent", 3, yaw90),
        (
            "rotated under a scaled, rolled parent",
            5,
            roll90 * DQuat::from_rotation_x(deg(90.0)),
        ),
    ];
    for &(what, bone, w) in cases {
        let turn = anim(
            10,
            false,
            Interp::Linear,
            vec![track(bone, &[(0, [0.0, 30.0, 0.0])], &[])],
        );
        let pose = sample_clip(&rig, &turn, 0.0).expect("sample");
        let local_rest = rig_data.bones[bone].rest.rotation();
        assert_rot(
            &format!("{what}: SPEC 9.6 formula"),
            pose[bone].rot,
            local_rest * (w.inverse() * pitch * w),
        );
        let posed = compose(&rig, &pose).expect("compose");
        assert_rot(
            &format!("{what}: body-space change"),
            body_rot(posed[bone]) * body_rot(rest[bone]).inverse(),
            pitch,
        );
        assert_vec(
            &format!("{what}: turns about its pivot"),
            posed[bone].w_axis.truncate(),
            rest[bone].w_axis.truncate(),
        );

        let offset = DVec3::new(0.1, -0.05, 0.2);
        let shift = anim(
            10,
            false,
            Interp::Linear,
            vec![track(bone, &[], &[(0, [0.1, -0.05, 0.2])])],
        );
        let posed =
            compose(&rig, &sample_clip(&rig, &shift, 0.0).expect("sample")).expect("compose");
        assert_vec(
            &format!("{what}: moves in body metres"),
            posed[bone].w_axis.truncate(),
            rest[bone].w_axis.truncate() + offset,
        );
        assert_rot(
            &format!("{what}: a position key doesn't turn"),
            body_rot(posed[bone]),
            body_rot(rest[bone]),
        );
    }
}

/// Criterion 2: one bone's track sampled at chosen times, against values
/// worked out by hand.
#[test]
fn samples_tracks_at_hand_computed_values() {
    let rig = Rig::new(
        SKEL,
        &skeleton(&[
            ("root", None, Transform::default()),
            ("b", Some(0), Transform::default()),
        ]),
    );
    let ramp_rot = [(0, [0.0; 3]), (20, [80.0, 0.0, 0.0])];
    let ramp_pos = [(0, [0.0; 3]), (20, [0.0, 1.0, 0.0])];
    let ramp = |looped, interp| anim(20, looped, interp, vec![track(1, &ramp_rot, &ramp_pos)]);
    // (what, anim, time, yaw in degrees, height)
    let cases: Vec<(&str, AnimData, f64, f64, f64)> = vec![
        (
            "single key, before",
            anim(
                10,
                false,
                Interp::Linear,
                vec![track(1, &[(5, [40.0, 0.0, 0.0])], &[(5, [0.0, 0.3, 0.0])])],
            ),
            0.0,
            40.0,
            0.3,
        ),
        (
            "single key, on",
            anim(
                10,
                false,
                Interp::Linear,
                vec![track(1, &[(5, [40.0, 0.0, 0.0])], &[(5, [0.0, 0.3, 0.0])])],
            ),
            5.0,
            40.0,
            0.3,
        ),
        (
            "single key, after",
            anim(
                10,
                false,
                Interp::Linear,
                vec![track(1, &[(5, [40.0, 0.0, 0.0])], &[(5, [0.0, 0.3, 0.0])])],
            ),
            9.0,
            40.0,
            0.3,
        ),
        ("halfway", ramp(false, Interp::Linear), 10.0, 40.0, 0.5),
        (
            "fractional tick",
            ramp(false, Interp::Linear),
            2.5,
            10.0,
            0.125,
        ),
        (
            "on the last key",
            ramp(false, Interp::Linear),
            20.0,
            80.0,
            1.0,
        ),
        ("step holds", ramp(false, Interp::Step), 10.0, 0.0, 0.0),
        (
            "step just before the next key",
            ramp(false, Interp::Step),
            19.9,
            0.0,
            0.0,
        ),
        (
            "step on the next key",
            ramp(false, Interp::Step),
            20.0,
            80.0,
            1.0,
        ),
        (
            "before the first key",
            anim(
                30,
                false,
                Interp::Linear,
                vec![track(
                    1,
                    &[(10, [20.0, 0.0, 0.0]), (20, [60.0, 0.0, 0.0])],
                    &[(10, [0.0, 0.2, 0.0]), (20, [0.0, 0.6, 0.0])],
                )],
            ),
            4.0,
            20.0,
            0.2,
        ),
        (
            "past the last key, inside the clip",
            anim(
                30,
                false,
                Interp::Linear,
                vec![track(
                    1,
                    &[(10, [20.0, 0.0, 0.0]), (20, [60.0, 0.0, 0.0])],
                    &[(10, [0.0, 0.2, 0.0]), (20, [0.0, 0.6, 0.0])],
                )],
            ),
            25.0,
            60.0,
            0.6,
        ),
        (
            "looped past its end",
            ramp(true, Interp::Linear),
            25.0,
            20.0,
            0.25,
        ),
        (
            "looped two cycles on",
            ramp(true, Interp::Linear),
            50.0,
            40.0,
            0.5,
        ),
        (
            "looped before time 0",
            ramp(true, Interp::Linear),
            -5.0,
            60.0,
            0.75,
        ),
        (
            "unlooped past its end",
            ramp(false, Interp::Linear),
            25.0,
            80.0,
            1.0,
        ),
        (
            "unlooped far past its end",
            ramp(false, Interp::Linear),
            1000.0,
            80.0,
            1.0,
        ),
    ];
    for (what, a, time, yaw, height) in cases {
        let pose = sample_clip(&rig, &a, time).expect(what);
        assert_rot(what, pose[1].rot, DQuat::from_rotation_y(deg(yaw)));
        assert_vec(what, pose[1].pos, DVec3::new(0.0, height, 0.0));
        assert_rot(
            &format!("{what}: untracked root"),
            pose[0].rot,
            DQuat::IDENTITY,
        );
    }
}

/// Criterion 2: halfway between two keys is the slerp, not a blend of the
/// angles: half the turn about the same axis.
#[test]
fn interpolates_rotations_by_slerp() {
    let rig = Rig::new(SKEL, &skeleton(&[("root", None, Transform::default())]));
    let a = anim(
        10,
        false,
        Interp::Linear,
        vec![track(0, &[(0, [0.0; 3]), (10, [90.0, 90.0, 0.0])], &[])],
    );
    let pose = sample_clip(&rig, &a, 5.0).expect("sample");
    // yaw 90 then pitch 90 is 120 degrees about (1, 1, -1) / sqrt 3.
    let axis = DVec3::new(1.0, 1.0, -1.0).normalize();
    assert_rot(
        "the full key",
        key_rotation([90.0, 90.0, 0.0]),
        DQuat::from_axis_angle(axis, deg(120.0)),
    );
    assert_rot(
        "halfway",
        pose[0].rot,
        DQuat::from_axis_angle(axis, deg(60.0)),
    );
    // Blending the angles would give yaw 45, pitch 45 instead.
    assert!(pose[0].rot.angle_between(key_rotation([45.0, 45.0, 0.0])) > 0.05);
}

/// Criterion 2: a child is carried by its parent's rotation and position.
#[test]
fn composes_a_two_bone_chain() {
    let rig = Rig::new(
        SKEL,
        &skeleton(&[
            ("root", None, Transform::default()),
            ("upper", Some(0), at([0.0, 1.0, 0.0], [0.0; 3], 1.0)),
            ("lower", Some(1), at([0.0, 0.0, -1.0], [0.0; 3], 1.0)),
        ]),
    );
    let a = anim(
        10,
        false,
        Interp::Linear,
        vec![
            track(1, &[(0, [90.0, 0.0, 0.0])], &[(0, [0.0, 0.5, 0.0])]),
            track(2, &[(0, [0.0, 90.0, 0.0])], &[]),
        ],
    );
    let m = compose(&rig, &sample_clip(&rig, &a, 0.0).expect("sample")).expect("compose");
    // Yaw 90 turns the lower bone's offset (0, 0, -1) to (-1, 0, 0), lifted 0.5.
    assert_vec(
        "lower position",
        m[2].w_axis.truncate(),
        DVec3::new(-1.0, 1.5, 0.0),
    );
    assert_vec(
        "upper position",
        m[1].w_axis.truncate(),
        DVec3::new(0.0, 1.5, 0.0),
    );
    // Pitch 90 then the parent's yaw 90: -Z points up, +Y points +X.
    assert_vec(
        "lower forward",
        m[2].transform_vector3(DVec3::NEG_Z),
        DVec3::Y,
    );
    assert_vec("lower up", m[2].transform_vector3(DVec3::Y), DVec3::X);
    assert_vec(
        "upper forward",
        m[1].transform_vector3(DVec3::NEG_Z),
        DVec3::NEG_X,
    );
}

fn two_bones() -> Rig {
    Rig::new(
        SKEL,
        &skeleton(&[
            ("root", None, Transform::default()),
            ("b", Some(0), Transform::default()),
        ]),
    )
}

/// Animations for the state tests: 0 holds yaw 0 at rest height, 1 turns
/// from yaw 0 to 90 and rises 1 m over 20 ticks, 2 holds yaw 90 at 1 m.
fn state_anims() -> Vec<AnimData> {
    vec![
        anim(
            20,
            false,
            Interp::Linear,
            vec![track(1, &[(0, [0.0; 3])], &[(0, [0.0; 3])])],
        ),
        anim(
            20,
            false,
            Interp::Linear,
            vec![track(
                1,
                &[(0, [0.0; 3]), (20, [90.0, 0.0, 0.0])],
                &[(0, [0.0; 3]), (20, [0.0, 1.0, 0.0])],
            )],
        ),
        anim(
            20,
            false,
            Interp::Linear,
            vec![track(1, &[(0, [90.0, 0.0, 0.0])], &[(0, [0.0, 1.0, 0.0])])],
        ),
    ]
}

/// Criterion 2: crossfades at 0, half and full weight, directly and through
/// an [`AnimState`].
#[test]
fn crossfades_by_weight_and_by_state() {
    let rig = two_bones();
    let anims = state_anims();
    let from = sample_clip(&rig, &anims[0], 0.0).expect("from");
    let to = sample_clip(&rig, &anims[2], 0.0).expect("to");
    let state = AnimState {
        current: Clip::new(AnimId(2), Tick(100)),
        previous: Some(Clip::new(AnimId(0), Tick(0))),
        fade: 10,
        fade_start: Tick(100),
    };
    // (what, weight, sample tick, yaw, height)
    let cases: &[(&str, f64, f64, f64, f64)] = &[
        ("weight 0", 0.0, 100.0, 0.0, 0.0),
        ("weight 0.5", 0.5, 105.0, 45.0, 0.5),
        ("weight 0.25", 0.25, 102.5, 22.5, 0.25),
        ("weight 1", 1.0, 110.0, 90.0, 1.0),
        ("before the fade starts", -1.0, 95.0, 0.0, 0.0),
        ("after it ends", 2.0, 200.0, 90.0, 1.0),
    ];
    for &(what, weight, tick, yaw, height) in cases {
        let want_rot = DQuat::from_rotation_y(deg(yaw));
        let want_pos = DVec3::new(0.0, height, 0.0);
        let direct = crossfade(&from, &to, weight).expect(what);
        assert_rot(what, direct[1].rot, want_rot);
        assert_vec(what, direct[1].pos, want_pos);
        let sampled = sample_state(&rig, &anims, &state, tick).expect(what);
        assert_rot(&format!("{what}, sampled"), sampled[1].rot, want_rot);
        assert_vec(&format!("{what}, sampled"), sampled[1].pos, want_pos);
    }
    let no_fade = AnimState { fade: 0, ..state };
    let pose = sample_state(&rig, &anims, &no_fade, 100.0).expect("no fade");
    assert_rot(
        "fade 0 switches at once",
        pose[1].rot,
        DQuat::from_rotation_y(deg(90.0)),
    );
}

/// A blip (run, idle for one tick, run again) keeps the pose continuous:
/// each tick moves at most one step of the fade, and run keeps its phase.
#[test]
fn blip_back_to_previous_has_no_snap() {
    let rig = two_bones();
    let anims = state_anims();
    // Anim 2 is run (height 1), anim 0 idle (height 0): height is run's weight.
    let mut state = AnimState::new(Clip::new(AnimId(2), Tick(0)));
    let t = 100_u64;
    let mut heights = Vec::new();
    for tick in t - 1..=t + 9 {
        if tick == t {
            state.play(Clip::new(AnimId(0), Tick(tick)), 8);
        }
        if tick == t + 1 {
            state.play(Clip::new(AnimId(2), Tick(tick)), 8);
        }
        let pose = sample_state(&rig, &anims, &state, tick as f64).expect("sample");
        heights.push(pose[1].pos.y);
    }
    for (i, pair) in heights.windows(2).enumerate() {
        assert!(
            (pair[1] - pair[0]).abs() <= 1.0 / 8.0 + 1e-9,
            "step {i}: {heights:?}"
        );
    }
    assert_eq!(state.current.start, Tick(0), "run keeps its start");
    assert!((heights[2] - 7.0 / 8.0).abs() < 1e-9, "{heights:?}");
    assert!((heights[10] - 1.0).abs() < 1e-9, "{heights:?}");
}

/// Criterion 2: speed scales the time since the clip's start.
#[test]
fn speed_scales_clip_time() {
    let rig = two_bones();
    let anims = state_anims();
    // (what, speed, sample tick, yaw, height)
    let cases: &[(&str, f32, f64, f64, f64)] = &[
        ("speed 1", 1.0, 110.0, 45.0, 0.5),
        ("speed 2", 2.0, 105.0, 45.0, 0.5),
        ("speed 2, fractional tick", 2.0, 101.5, 13.5, 0.15),
        ("speed 2, past the end", 2.0, 120.0, 90.0, 1.0),
        ("speed 0.5", 0.5, 120.0, 45.0, 0.5),
        ("speed 0.5, early", 0.5, 110.0, 22.5, 0.25),
        ("before the clip starts", 2.0, 90.0, 0.0, 0.0),
    ];
    for &(what, speed, tick, yaw, height) in cases {
        let state = AnimState::new(Clip {
            anim: AnimId(1),
            start: Tick(100),
            speed,
        });
        let pose = sample_state(&rig, &anims, &state, tick).expect(what);
        assert_rot(what, pose[1].rot, DQuat::from_rotation_y(deg(yaw)));
        assert_vec(what, pose[1].pos, DVec3::new(0.0, height, 0.0));
    }
}

#[test]
fn reports_mismatched_inputs() {
    let rig = two_bones();
    let anims = state_anims();
    let state = AnimState::new(Clip::new(AnimId(7), Tick(0)));
    assert_eq!(
        sample_state(&rig, &anims, &state, 0.0),
        Err(AnimError::UnknownAnim(AnimId(7)))
    );
    let other = AnimData {
        skeleton: SkeletonId(3),
        ..anims[0].clone()
    };
    assert!(matches!(
        sample_clip(&rig, &other, 0.0),
        Err(AnimError::WrongSkeleton { .. })
    ));
    let short = vec![rig.rest()[0]];
    assert!(matches!(
        compose(&rig, &short),
        Err(AnimError::BoneCount { .. })
    ));
    assert!(matches!(
        crossfade(&rig.rest(), &short, 0.5),
        Err(AnimError::BoneCount { .. })
    ));
    let m = compose(&rig, &rig.rest()).expect("compose");
    assert!(matches!(palette(&m, &[]), Err(AnimError::BoneCount { .. })));
}

/// The demo's assets the `woman` body needs.
fn demo_set() -> AssetSet {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, binaries) =
        oxel_asset::build::read_body(&root, "woman").expect("the demo body reads");
    let text: Vec<(&str, &str)> = sources
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    AssetSet::build_with(&text, &bins).expect("the demo body builds")
}

#[test]
fn sole_bake_preserves_demo_output() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, binaries) = oxel_asset::build::read_assets(&root).unwrap();
    let text: Vec<_> = sources
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    let bins: Vec<_> = binaries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let set = AssetSet::build_with(&text, &bins).unwrap();
    let (_, body) = woman(&set);
    let output = bake_sole_tracks(&set, body).unwrap();
    // Recorded from the original demo build script before extraction (WP-0088).
    assert_eq!(output.len(), 2_631_231);
    let hash = output.bytes().fold(14_695_981_039_346_656_037u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(1_099_511_628_211)
    });
    assert_eq!(hash, 7_379_498_428_610_215_856);
}

#[test]
fn sole_bake_fits_each_skeleton() {
    let mut set = demo_set();
    let (_, body) = woman(&set);
    let mut small = body.clone();
    let mut tall = body.clone();
    let original = set.skeletons[usize::try_from(body.skeleton.0).unwrap()].clone();
    set.anims.clear();
    for (body, height) in [(&mut small, 1.4f32), (&mut tall, 2.1f32)] {
        let mut skeleton = original.clone();
        let scale = height / body.height;
        for bone in &mut skeleton.bones {
            bone.rest.pos = bone.rest.pos.map(|v| v * scale);
        }
        body.skeleton = SkeletonId(u32::try_from(set.skeletons.len()).unwrap());
        set.skeletons.push(skeleton);
        set.anims.push(AnimData {
            skeleton: body.skeleton,
            ..anim(1, true, Interp::Linear, vec![])
        });
    }
    let short = bake_sole_tracks(&set, &small).unwrap();
    let long = bake_sole_tracks(&set, &tall).unwrap();
    let lengths = |text: &str| -> Vec<f64> {
        text.split("length: ")
            .skip(1)
            .map(|s| s.split(',').next().unwrap().parse().unwrap())
            .collect()
    };
    let short = lengths(&short);
    let long = lengths(&long);
    assert_eq!(short.len(), 4);
    assert_eq!(long.len(), 4);
    for (a, b) in short.into_iter().zip(long) {
        assert!((b / a - 1.5).abs() < 1e-6);
    }
}

fn woman(set: &AssetSet) -> (Rig, &oxel_asset::BodyData) {
    let body = set
        .bodies
        .iter()
        .find(|b| b.name == "woman")
        .expect("the demo has a woman body");
    let skeleton = &set.skeletons[usize::try_from(body.skeleton.0).expect("small id")];
    (Rig::new(body.skeleton, skeleton), body)
}

#[test]
fn grounded_woman_reaches_contacts_and_none_keeps_bits() {
    use oxel_core::anim_state::{FootContact, GroundPose};
    let set = demo_set();
    let (rig, _) = woman(&set);
    let rest = rig.rest();
    let matrices = compose(&rig, &rest).unwrap();
    let index = |name: &str| rig.bones.iter().position(|b| b.name == name).unwrap();
    let balls = [index("ball_l"), index("ball_r")];
    let soles = balls.map(|b| matrices[b].transform_point3(DVec3::ZERO));
    for heights in [[-0.1, 0.05], [0.08, -0.15], [0.0, 0.15]] {
        let mut pose = rest.clone();
        let contacts = std::array::from_fn(|i| FootContact {
            yaw: 0.0,
            authored_height: soles[i].y,
            height_offset: heights[i],
            sole: (soles[i] + DVec3::Y * heights[i]).to_array(),
            normal: DVec3::Y.to_array(),
            weight: 1.0,
        });
        apply_ground(
            &rig,
            &mut pose,
            Some(&GroundPose {
                shape: None,
                flat_ticks: 0,
                origin: [0.0; 3],
                facing: 0.0,
                elevation: 0.0,
                feet: contacts,
                lowering: GroundPose::required_lowering(heights),
            }),
        )
        .unwrap();
        let posed = compose(&rig, &pose).unwrap();
        let hand = index("hand_r");
        let hand_shift = matrices[hand].w_axis.truncate() - posed[hand].w_axis.truncate();
        assert!(
            (hand_shift - DVec3::Y * GroundPose::required_lowering(heights)).length() < 1e-12,
            "hand shift {hand_shift:?} for {heights:?}"
        );
        for i in 0..2 {
            let actual = posed[balls[i]].transform_point3(DVec3::ZERO);
            let target = DVec3::from_array(contacts[i].sole);
            assert!(
                actual.distance(target) < 0.001,
                "heights {heights:?}, foot {i}: {actual:?} vs {target:?}"
            );
        }
    }
    let mut pose = rest.clone();
    apply_ground(&rig, &mut pose, None).unwrap();
    assert_eq!(pose, rest);
    assert_eq!(compose(&rig, &pose).unwrap(), matrices);
}

#[test]
fn ground_offsets_survive_marker_crossfade_error_for_body_sizes() {
    use oxel_core::anim_state::{FootContact, GroundPose};
    let set = demo_set();
    let (base, _) = woman(&set);
    for height in [1.4, 1.8, 2.1] {
        let mut rig = base.clone();
        for bone in &mut rig.bones {
            bone.rest.pos *= height / 1.8;
        }
        let mut pose = rig.rest();
        let before = compose(&rig, &pose).unwrap();
        let balls =
            ["ball_l", "ball_r"].map(|name| rig.bones.iter().position(|b| b.name == name).unwrap());
        let targets = balls.map(|i| before[i].w_axis.truncate());
        // Marker interpolation can be above the actual ball during a clip
        // crossfade. Only the terrain offset should affect the posed height.
        let feet = std::array::from_fn(|i| FootContact {
            yaw: 0.0,
            authored_height: targets[i].y + 0.025,
            height_offset: -0.08,
            sole: (targets[i] + DVec3::Y * (0.025 - 0.08)).to_array(),
            normal: DVec3::Y.to_array(),
            weight: 1.0,
        });
        apply_ground(
            &rig,
            &mut pose,
            Some(&GroundPose {
                shape: None,
                flat_ticks: 0,
                origin: [0.0; 3],
                facing: 0.0,
                elevation: 0.0,
                feet,
                lowering: 0.08,
            }),
        )
        .unwrap();
        let after = compose(&rig, &pose).unwrap();
        for i in 0..2 {
            let want = targets[i] - DVec3::Y * 0.08;
            assert!(
                after[balls[i]].w_axis.truncate().distance(want) < 0.001,
                "body height {height}"
            );
        }
    }
}

#[test]
fn relative_leg_flex_preserves_neutral_pose_and_carried_hand_for_body_sizes() {
    use oxel_core::anim_state::{FootContact, GroundPose, GroundShape};
    let set = demo_set();
    let (base, _) = woman(&set);
    for height in [1.4, 1.8, 2.1] {
        let mut rig = base.clone();
        for bone in &mut rig.bones {
            bone.rest.pos *= height / 1.8;
        }
        let original = rig.rest();
        let before = compose(&rig, &original).unwrap();
        let index = |name: &str| rig.bones.iter().position(|b| b.name == name).unwrap();
        let feet = [FootContact {
            yaw: 0.0,
            authored_height: 0.0,
            height_offset: 0.0,
            sole: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            weight: 1.0,
        }; 2];
        for flex in [0.0, 0.2] {
            let lowering = if flex == 0.0 {
                0.0
            } else {
                0.07 * height / 1.8
            };
            let ground = GroundPose {
                shape: Some(GroundShape {
                    pelvis_z: None,
                    canonical: false,
                    angles: [[0.0, 0.0, flex]; 2],
                    response: [[0.0; 5]; 2],
                }),
                flat_ticks: 0,
                origin: [0.0; 3],
                facing: 0.0,
                elevation: 0.0,
                feet,
                lowering,
            };
            let mut pose = original.clone();
            apply_ground(&rig, &mut pose, Some(&ground)).unwrap();
            let after = compose(&rig, &pose).unwrap();
            if flex == 0.0 {
                assert_eq!(pose, original);
                assert_eq!(after, before);
            } else {
                let hand = index("hand_r");
                assert!(
                    (before[hand].w_axis.truncate()
                        - after[hand].w_axis.truncate()
                        - DVec3::Y * lowering)
                        .length()
                        < 1e-12
                );
                for side in ["l", "r"] {
                    let joints = [
                        index(&format!("thigh_{side}")),
                        index(&format!("calf_{side}")),
                        index(&format!("foot_{side}")),
                    ];
                    let [a, b, c] = joints.map(|j| before[j].w_axis.truncate());
                    let [d, e, f] = joints.map(|j| after[j].w_axis.truncate());
                    let expected = signed_leg_flex(a, b, c) + flex;
                    assert!((signed_leg_flex(d, e, f) - expected).abs() < 1e-7);
                }
            }
        }
    }
}

/// Criterion 3: the woman's rest pose and inverse binds agree.
#[test]
fn woman_at_rest_gives_identity_palette() {
    let set = demo_set();
    let (rig, body) = woman(&set);
    assert!(rig.len() > 20, "the rig has {} bones", rig.len());
    let joints = palette(
        &compose(&rig, &rig.rest()).expect("compose"),
        &body.inverse_bind,
    )
    .expect("palette");
    let identity = DMat4::IDENTITY.to_cols_array_2d();
    let mut worst = 0.0f64;
    for joint in &joints {
        for (c, col) in joint.iter().enumerate() {
            for (r, &v) in col.iter().enumerate() {
                worst = worst.max((f64::from(v) - identity[c][r]).abs());
            }
        }
    }
    assert!(worst < 1e-4, "a joint is {worst} from identity");

    // A state with no tracks samples to the same palette.
    let still = AnimData {
        name: "still".into(),
        skeleton: body.skeleton,
        length: 1,
        looped: true,
        interp: Interp::Linear,
        tracks: Vec::new(),
    };
    let state = AnimState::new(Clip::new(AnimId(0), Tick(0)));
    let pose = sample_state(&rig, &[still], &state, 12.5).expect("sample");
    let again =
        palette(&compose(&rig, &pose).expect("compose"), &body.inverse_bind).expect("palette");
    assert_eq!(again, joints);
}

/// A busy fade between two clips keying every bone of the woman, sampled at
/// a fractional tick: the palette's bits.
fn woman_palette_bits() -> Vec<u32> {
    let set = demo_set();
    let (rig, body) = woman(&set);
    let clip = |name: &str, seed: usize| {
        let tracks = (0..rig.len())
            .map(|b| {
                let v = |k: usize| {
                    let n = (b * 7 + k * 13 + seed * 29) % 41;
                    f32::from(u8::try_from(n).expect("below 41")) - 20.0
                };
                track(
                    b,
                    &[
                        (0, [v(0), v(1), v(2)]),
                        (13, [v(3), v(4), v(5)]),
                        (31, [v(6), v(7), v(8)]),
                    ],
                    &[
                        (0, [v(9) * 0.01, 0.0, v(10) * 0.01]),
                        (31, [0.0, v(11) * 0.01, 0.0]),
                    ],
                )
            })
            .collect();
        AnimData {
            name: name.into(),
            skeleton: body.skeleton,
            length: 31,
            looped: true,
            interp: Interp::Linear,
            tracks,
        }
    };
    let anims = [clip("a", 1), clip("b", 2)];
    let state = AnimState {
        current: Clip {
            anim: AnimId(1),
            start: Tick(30),
            speed: 1.3,
        },
        previous: Some(Clip {
            anim: AnimId(0),
            start: Tick(0),
            speed: 0.7,
        }),
        fade: 20,
        fade_start: Tick(30),
    };
    let pose = sample_state(&rig, &anims, &state, 41.37).expect("sample");
    let joints =
        palette(&compose(&rig, &pose).expect("compose"), &body.inverse_bind).expect("palette");
    joints
        .iter()
        .flatten()
        .flatten()
        .map(|v| v.to_bits())
        .collect()
}

/// Criterion 4: equal inputs give equal bits within one process.
#[test]
fn palette_is_bit_identical_twice() {
    let a = woman_palette_bits();
    assert_eq!(a, woman_palette_bits());
    // The fade really poses the body: not every joint is the identity.
    let one = 1.0f32.to_bits();
    assert!(a.iter().any(|&b| b != one && b != 0));
}

const BITS_LINE: &str = "palette-bits ";

/// Prints the palette's bits for [`palette_is_bit_identical_across_processes`].
#[test]
#[ignore = "run by palette_is_bit_identical_across_processes in a child process"]
fn print_palette_bits() {
    let hex: Vec<String> = woman_palette_bits()
        .iter()
        .map(|b| format!("{b:08x}"))
        .collect();
    println!("{BITS_LINE}{}", hex.join(""));
}

/// Criterion 4: a second test process computes the same bits.
#[test]
fn palette_is_bit_identical_across_processes() {
    let exe = std::env::current_exe().expect("the test binary's path");
    let out = std::process::Command::new(exe)
        .args([
            "--exact",
            "tests::print_palette_bits",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .output()
        .expect("run the child test process");
    assert!(out.status.success(), "child failed: {out:?}");
    let stdout = String::from_utf8(out.stdout).expect("utf-8 output");
    let line = stdout
        .lines()
        // libtest may print the test's name on the same line.
        .find_map(|l| l.split_once(BITS_LINE).map(|(_, bits)| bits.trim()))
        .unwrap_or_else(|| panic!("the child printed no bits: {stdout}"));
    let hex: Vec<String> = woman_palette_bits()
        .iter()
        .map(|b| format!("{b:08x}"))
        .collect();
    assert_eq!(line, hex.join(""));
}
