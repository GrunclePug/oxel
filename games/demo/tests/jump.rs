//! Scripted traversal over a one-metre gap and onto a 0.7 m ledge.
use oxel_anim::{Rig, apply_ground, compose, sample_state};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::input::Action;
use oxel_core::{
    AnimState, Clip, EntityKey, InputScript, Instance, InstanceFlags, Skinned, Snapshot, Tick,
};
use oxel_demo::{Act, assets};
use oxel_physics::{Gaits, Physics, Stride, Walker};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};

#[test]
fn scripted_jump_and_climb() {
    let peak = course(None, true);
    assert!(peak <= 0.15, "bone movement {peak}");
}

#[test]
#[ignore = "manual animation reach sweep"]
fn climb_reach_sweep() {
    for reach in [30.0, 45.0, 60.0, 90.0, 120.0] {
        println!(
            "reach {reach}: maximum bone motion {:.6}",
            course(Some(reach), false)
        );
    }
}

fn course(reach: Option<f32>, render: bool) -> f64 {
    let mut set = assets::asset_set();
    if let Some(reach) = reach {
        let clip = &mut set.anims[usize::try_from(assets::anim::Z_LEDGE_CLIMB.0).unwrap()];
        let base = clip
            .tracks
            .iter()
            .flat_map(|t| &t.rot)
            .map(|k| k.value[1].abs())
            .fold(0.0_f32, f32::max);
        for track in &mut clip.tracks {
            let name =
                &set.skeletons[usize::try_from(clip.skeleton.0).unwrap()].bones[track.bone].name;
            if name == "upperarm_l" || name == "upperarm_r" {
                for key in &mut track.rot {
                    key.value[1] *= reach / base;
                }
            }
        }
    }
    let mut physics = Physics::new();
    let mut instances = Vec::new();
    for (index, (center, size)) in [
        (DVec3::new(0.0, -0.1, 2.0), [4.0, 0.2, 6.0]),
        (DVec3::new(0.0, -0.1, -4.5), [4.0, 0.2, 5.0]),
        (DVec3::new(0.0, 0.35, -4.6), [3.0, 0.7, 2.8]),
    ]
    .into_iter()
    .enumerate()
    {
        let model = oxel_asset::ModelId(u32::try_from(set.models.len()).unwrap());
        set.models.extend(
            oxel_asset::AssetSet::from_meshes(
                vec![oxel_asset::MeshData::cuboid(size, [0.35, 0.32, 0.28])],
                Vec::new(),
            )
            .models,
        );
        physics.add_box(
            center,
            DQuat::IDENTITY,
            DVec3::from_array(size.map(f64::from)) * 0.5,
        );
        instances.push(Instance {
            key: EntityKey(u64::try_from(index).unwrap() + 10),
            model,
            pos: center,
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: None,
        });
    }
    let body = &set.bodies[usize::try_from(assets::body::WOMAN.0).unwrap()];
    let rig = Rig::new(
        body.skeleton,
        &set.skeletons[usize::try_from(body.skeleton.0).unwrap()],
    );
    let script = InputScript::<Act>::parse(include_str!("scripts/jump-climb.input.ron")).unwrap();
    let frames = script.compile().unwrap();
    let gpu = render.then(|| Gpu::new(&AdapterChoice::Software).unwrap());
    let mut renderer = gpu
        .as_ref()
        .map(|gpu| Renderer::new(gpu, RenderConfig::default(), &set).unwrap());
    let mut walker = Walker::new(oxel_demo::BODY, DVec3::ZERO, 0.0, 0.0, 100.0);
    let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let mut ground = None;
    let mut previous: Option<Vec<DVec3>> = None;
    let mut peak_motion: f64 = 0.0;
    let mut climbed = false;
    let mut crossed = false;
    for (index, input) in frames.iter().enumerate() {
        let tick = Tick(u64::try_from(index).unwrap() + 1);
        walker.step(
            &mut physics,
            &Stride {
                forward: input.held(Act::Forward),
                jump_pressed: input.pressed(Act::Jump),
                jump_held: input.held(Act::Jump),
                ..Stride::default()
            },
            &Gaits::default(),
            0.1,
        );
        climbed |= walker.is_climbing();
        crossed |= walker.body.feet.z < -2.3 && walker.body.grounded;
        let anim = oxel_demo::walker_anim(&walker);
        if state.current.anim != anim {
            state.play(Clip::new(anim, tick), 8);
        }
        ground = walker.probe_animation_ground(
            &mut physics,
            ground,
            oxel_demo::sole_markers::SOLES,
            &state,
            tick,
            1.0,
        );
        let mut pose = sample_state(&rig, &set.anims, &state, tick.0 as f64).unwrap();
        apply_ground(&rig, &mut pose, ground.as_ref()).unwrap();
        let bones: Vec<_> = compose(&rig, &pose)
            .unwrap()
            .iter()
            .map(|m| DQuat::from_rotation_y(walker.facing) * m.w_axis.truncate() + walker.body.feet)
            .collect();
        if let Some(old) = previous {
            for (i, (a, b)) in old.iter().zip(&bones).enumerate() {
                let d = a.distance(*b);
                if d > peak_motion {
                    peak_motion = d;
                    if d > 0.15 {
                        println!(
                            "tick {} bone {i} clip {:?} motion {d}",
                            tick.0, state.current.anim
                        );
                    }
                }
            }
        }
        previous = Some(bones);
        if let (Some(gpu), Some(renderer)) = (&gpu, &mut renderer)
            && [16, 30, 50, 65, 80, 100].contains(&tick.0)
        {
            let mut snapshot = Snapshot {
                tick,
                camera: oxel_demo::walk::look_at(
                    DVec3::new(4.5, 3.0, 0.5),
                    DVec3::new(0.0, 0.8, -2.4),
                ),
                instances: instances.clone(),
                lights: vec![oxel_core::PointLight {
                    key: EntityKey(100),
                    pos: DVec3::new(2.0, 5.0, -1.0),
                    color: [3.0, 2.7, 2.4],
                    radius: 15.0,
                    shadows: true,
                }],
                ..Default::default()
            };
            snapshot.instances.push(Instance {
                key: EntityKey(1),
                model: instances[0].model,
                pos: walker.body.feet,
                rot: DQuat::from_rotation_y(walker.facing),
                scale: 1.0,
                flags: InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: Some(Skinned::new(assets::body::WOMAN, state).with_ground(ground)),
            });
            renderer.render(gpu, &snapshot, &snapshot, 1.0);
            let image = renderer.capture(gpu).unwrap();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/golden/jump-climb-{:03}.png", tick.0));
            check_golden(&path, &image, Tolerance::default()).unwrap();
        }
    }
    println!("jump and climb maximum bone movement {peak_motion:.6} m/tick");
    assert!(
        crossed && climbed && walker.body.grounded && walker.body.feet.y > 0.69,
        "course incomplete: {:?}",
        walker.body
    );
    assert_eq!(Act::Jump.index(), 23);
    peak_motion
}
