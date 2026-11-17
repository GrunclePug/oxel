//! Stair playback uses the runtime controller and snapshot renderer.
use oxel_core::{InputScript, SimRunner, Tick};
use oxel_demo::{Act, assets, stairs::Stairs};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};
use std::path::Path;

fn script(height: u32) -> InputScript<Act> {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/scripts/stairs-{height}.input.ron")),
    )
    .unwrap();
    InputScript::parse(&text).unwrap()
}

#[test]
fn pre_retirement_saves_continue_against_958b76c() {
    let frames = script(18).compile().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy-grounding");
    for mode in 0..3 {
        let saved = std::fs::read_to_string(root.join(format!("mode-{mode}.ron"))).unwrap();
        let compact: String = saved.chars().filter(|c| !c.is_whitespace()).collect();
        for field in [
            "ground_plan:Some(",
            "ground_lod:Some(",
            "motion:Some(",
            "elapsed:4",
            &format!("ground_mode:Some({mode})"),
        ] {
            assert!(compact.contains(field), "fixture missing {field}");
        }
        let mut runner = SimRunner::<Stairs<18>>::load(&saved).unwrap();
        let mut reloaded = SimRunner::<Stairs<18>>::load(&runner.save().unwrap()).unwrap();
        for (index, frame) in frames.iter().enumerate().take(250).skip(239) {
            runner.step(frame).unwrap();
            reloaded.step(frame).unwrap();
            assert_eq!(runner.curr(), reloaded.curr());
            assert_eq!(runner.save().unwrap(), reloaded.save().unwrap());
            let mut expected =
                std::fs::read_to_string(root.join(format!("mode-{mode}-{}.dump", index + 1)))
                    .unwrap();
            // The baseline dump includes the two deliberately retired fields.
            // Remove only those balanced RON values; all live state stays exact.
            for field in [", ground_plan: Some(", ", ground_lod: Some("] {
                while let Some(start) = expected.find(field) {
                    let mut depth = 1;
                    let value = start + field.len();
                    let end = expected[value..]
                        .char_indices()
                        .find_map(|(offset, c)| {
                            if c == '(' {
                                depth += 1;
                            }
                            if c == ')' {
                                depth -= 1;
                            }
                            (depth == 0).then_some(value + offset + 1)
                        })
                        .unwrap();
                    expected.replace_range(start..end, "");
                }
            }
            assert_eq!(runner.dump().unwrap(), expected);
            assert_eq!(
                format!("{:?}\n", runner.curr()),
                std::fs::read_to_string(root.join(format!("mode-{mode}-{}.snapshot", index + 1)))
                    .unwrap()
            );
            if index == 243 {
                reloaded = SimRunner::load(&reloaded.save().unwrap()).unwrap();
            }
        }
    }
}

#[test]
fn active_stair_certificate_continues_through_repeated_reload() {
    let input = script(18);
    let frames = input.compile().unwrap();
    let mut baseline = SimRunner::<Stairs<18>>::new(input.seed).unwrap();
    let mut resumed = SimRunner::<Stairs<18>>::new(input.seed).unwrap();
    let mut certified_reloads = 0;
    for (index, frame) in frames.iter().take(330).enumerate() {
        baseline.step(frame).unwrap();
        resumed.step(frame).unwrap();
        assert_eq!(baseline.curr(), resumed.curr(), "contacts at {index}");
        assert_eq!(baseline.dump().unwrap(), resumed.dump().unwrap());
        let saved = baseline.save().unwrap();
        assert_eq!(saved, resumed.save().unwrap(), "history at {index}");
        if [238, 246, 298, 304].contains(&index) {
            // Raw game-state RON is embedded directly in the save file.
            let compact: String = saved.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(
                compact.contains("motion:Some("),
                "missing certificate at {index}"
            );
            resumed = SimRunner::load(&saved).unwrap();
            assert_eq!(saved, resumed.save().unwrap());
            certified_reloads += 1;
        }
    }
    assert_eq!(certified_reloads, 4);
}

fn short_release_script(height: u32, release: u64, restart: u64) -> InputScript<Act> {
    let mut input = InputScript::parse(include_str!("scripts/stairs-18-tap.input.ron")).unwrap();
    input.scene = Some(format!("stairs-{height}"));
    input.ticks = (script(height).ticks + 60).max(599);
    input.segments[0].to = release - 1;
    input.segments[1].from = restart;
    input.segments[1].to = input.ticks - 1;
    input
}

fn playback<const H: u32>(render: bool, out: Option<&Path>) {
    let script = script(H);
    let frames = script.compile().unwrap();
    let mut runner = SimRunner::<Stairs<H>>::new(script.seed).unwrap();
    let gpu = render.then(|| Gpu::new(&AdapterChoice::Software).unwrap());
    let set = assets::asset_set();
    let mut renderer = gpu
        .as_ref()
        .map(|gpu| Renderer::new(gpu, RenderConfig::default(), &set).unwrap());
    let mut loaded = Vec::new();
    let mut failures = Vec::new();
    for tick in 1..=script.ticks {
        let input = &frames[usize::try_from(tick - 1).unwrap()];
        runner.step(input).unwrap();
        for resumed in &mut loaded {
            let resumed: &mut SimRunner<Stairs<H>> = resumed;
            resumed.step(input).unwrap();
            assert_eq!(
                resumed.curr(),
                runner.curr(),
                "snapshot after save/load at {tick}"
            );
        }
        if [239, 247, 299, 305].contains(&tick) {
            let restored = SimRunner::<Stairs<H>>::load(&runner.save().unwrap()).unwrap();
            assert_eq!(
                restored.dump().unwrap(),
                runner.dump().unwrap(),
                "saved preparation at {tick}"
            );
            loaded.push(restored);
        }
        if [215, 285, 328].contains(&tick)
            && let (Some(renderer), Some(gpu)) = (&mut renderer, &gpu)
        {
            renderer.render(gpu, runner.curr(), runner.curr(), 1.0);
            let image = renderer.capture(gpu).unwrap();
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/golden/stairs-{H}-{tick:03}.png"));
            if let Err(error) = check_golden(&path, &image, Tolerance::default()) {
                failures.push(error);
            }
        }
        if [247, 285, 305, 328, script.ticks].contains(&tick)
            && let Some(out) = out
        {
            std::fs::write(
                out.join(format!("stairs-{H}-{tick}.ron")),
                runner.dump().unwrap(),
            )
            .unwrap();
        }
    }
    for resumed in loaded {
        assert_eq!(runner.dump().unwrap(), resumed.dump().unwrap());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn stair_script_goldens_and_saved_preparations_small() {
    playback::<14>(true, None);
}

#[test]
fn stair_script_goldens_and_saved_preparations_normal() {
    playback::<18>(true, None);
}

#[test]
fn stair_script_goldens_and_saved_preparations_tall() {
    playback::<21>(true, None);
}

#[test]
fn stair_release_restart_small() {
    assert!(measure_release_cases::<14>(&[
        (149, 152, None),
        (161, 162, None),
    ]));
}

#[test]
fn stair_release_restart_normal() {
    assert!(measure_release_cases::<18>(&[
        (149, 152, None),
        (161, 162, None),
    ]));
}

#[test]
fn stair_release_restart_tall() {
    assert!(measure_release_cases::<21>(&[(161, 162, None)]));
}

#[test]
#[ignore = "complete timing matrix; run make -C games/demo stairs-full"]
fn full_short_stair_releases_small() {
    assert!(short_releases::<14>());
}

#[test]
#[ignore = "complete timing matrix; run make -C games/demo stairs-full"]
fn full_short_stair_releases_normal() {
    assert!(short_releases::<18>());
}

#[test]
#[ignore = "complete timing matrix; run make -C games/demo stairs-full"]
fn full_short_stair_releases_tall() {
    assert!(short_releases::<21>());
}

fn short_releases<const H: u32>() -> bool {
    let mut groups: [Vec<_>; 4] = std::array::from_fn(|_| Vec::new());
    for (index, case) in release_cases().into_iter().enumerate() {
        groups[index % 4].push(case);
    }
    std::thread::scope(|scope| {
        let workers: Vec<_> = groups
            .into_iter()
            .map(|cases| scope.spawn(move || measure_release_cases::<H>(&cases)))
            .collect();
        let results: Vec<_> = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        results.into_iter().all(|passed| passed)
    })
}

fn release_cases() -> Vec<(u64, u64, Option<u64>)> {
    let mut cases = vec![
        (149, 152, None),
        (199, 204, None),
        (161, 162, None),
        (211, 220, None),
    ];
    for release in [149, 161, 199, 211] {
        for length in [1, 3, 5, 9] {
            let case = (release, release + length, None);
            if !cases.contains(&case) {
                cases.push(case);
            }
        }
    }
    cases.push((211, 220, Some(215)));
    cases
}

#[test]
#[ignore = "CPU feasibility audit of a continued stop"]
fn stopped_fade_feasibility() {
    assert!(measure_release_cases::<21>(&[
        (199, 200, None),
        (199, 202, None),
        (199, 208, None),
        (211, 212, None),
        (211, 214, None),
        (211, 216, None),
        (211, 220, Some(215))
    ]));
}

fn measure_release_cases<const H: u32>(cases: &[(u64, u64, Option<u64>)]) -> bool {
    use oxel_anim::{Rig, apply_ground, compose, sample_state};
    use oxel_core::glam::DVec3;
    use oxel_physics::HitFilter;

    struct Prefix {
        saved: String,
        previous: (Vec<DVec3>, Vec<DVec3>),
        maxima: [f64; 3],
        maxima_at: [(u32, String); 3],
    }

    let set = assets::asset_set();
    let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let balls = ["ball_l", "ball_r"]
        .map(|name| skeleton.bones.iter().position(|b| b.name == name).unwrap());
    let rest = compose(&rig, &rig.rest()).unwrap();
    let scale = f64::from(H) / 18.0;
    let mut physics = oxel_demo::stairs::physics().unwrap();
    let mut passed = true;
    let common_ticks = cases.iter().map(|case| case.0).min().unwrap_or(0);
    let mut prefix: Option<Prefix> = None;
    for &(release, restart, pulse) in cases {
        let mut script = short_release_script(H, release, restart);
        if let Some(pulse) = pulse {
            let mut segment = script.segments[0].clone();
            segment.from = pulse;
            segment.to = pulse;
            script.segments.insert(1, segment);
        }
        let mut runner = SimRunner::<Stairs<H>>::new(script.seed).unwrap();
        let mut resumed: Vec<(SimRunner<Stairs<H>>, u64)> = Vec::new();
        let mut previous: Option<(Vec<DVec3>, Vec<DVec3>)> = None;
        let mut maxima = [0.0_f64; 3];
        let mut first_invalid = None;
        let mut maxima_at = [(0, String::new()), (0, String::new()), (0, String::new())];
        let start_frame = if let Some(prefix) = &prefix {
            runner = SimRunner::load(&prefix.saved).unwrap();
            previous = Some(prefix.previous.clone());
            maxima = prefix.maxima;
            maxima_at = prefix.maxima_at.clone();
            usize::try_from(common_ticks).unwrap()
        } else {
            0
        };
        for (frame, input) in script
            .compile()
            .unwrap()
            .iter()
            .enumerate()
            .skip(start_frame)
        {
            runner.step(input).unwrap_or_else(|error| {
                panic!("height {H}, release {release}..{restart}, frame {frame}: {error:#}")
            });
            for (resumed, _) in &mut resumed {
                resumed.step(input).unwrap();
                assert_eq!(runner.curr(), resumed.curr(), "resumed frame {frame}");
                assert_eq!(
                    runner.save().unwrap(),
                    resumed.save().unwrap(),
                    "complete saved state at frame {frame}"
                );
            }
            let frame_tick = u64::try_from(frame).unwrap() + 1;
            resumed.retain(|(_, through)| frame_tick < *through);
            let recovery_case = [(161, 162), (211, 220)].contains(&(release, restart));
            let interruption_tick = pulse.map_or(release + 1, |pulse| pulse + 1);
            let supported = runner
                .curr()
                .instances
                .iter()
                .find(|i| i.skinned.is_some())
                .unwrap()
                .pos
                .z
                < 8.0;
            if supported
                && (frame == 515
                    || (recovery_case
                        && [release, interruption_tick, restart + 1, restart + 8]
                            .contains(&frame_tick)))
            {
                let saved = runner.save().unwrap();
                let restored = SimRunner::load(&saved).unwrap();
                assert_eq!(
                    saved,
                    restored.save().unwrap(),
                    "saved state at {frame_tick}"
                );
                // Complete-state equality after a full transition preserves
                // recovery flags, prepared supports and the controller suffix.
                // The primary run still measures every remaining physical tick.
                resumed.push((
                    restored,
                    frame_tick + u64::from(oxel_demo::sole_markers::STAIRS.fade),
                ));
            }
            let instance = runner
                .curr()
                .instances
                .iter()
                .find(|i| i.skinned.is_some())
                .unwrap();
            let skinned = instance.skinned.unwrap();
            let tick = u32::try_from(runner.curr().tick.0).unwrap();
            let mut pose = sample_state(&rig, &set.anims, &skinned.anim, f64::from(tick)).unwrap();
            let clip = compose(&rig, &pose).unwrap();
            apply_ground(&rig, &mut pose, skinned.ground.as_ref()).unwrap();
            let posed = compose(&rig, &pose).unwrap();
            let positions: Vec<_> = posed
                .iter()
                .map(|bone| instance.pos + instance.rot * bone.w_axis.truncate() * scale)
                .collect();
            let correction: Vec<_> = posed
                .iter()
                .zip(&clip)
                .map(|(a, b)| (a.w_axis.truncate() - b.w_axis.truncate()) * scale)
                .collect();
            assert!(positions.iter().chain(&correction).all(|p| p.is_finite()));
            // The last hall slab ends at z=8. The controller may then walk
            // off and fall; support bounds apply through the supported deck.
            if tick > 30 && instance.pos.z < 8.0 {
                let ground = skinned
                    .ground
                    .expect("supported stairs publish certified contacts");
                for (foot, ball) in balls.into_iter().enumerate() {
                    let predicted = instance.pos
                        + instance.rot * DVec3::from_array(ground.feet[foot].sole) * scale;
                    let error = positions[ball].distance(predicted);
                    if error >= 1e-6 && first_invalid.is_none() {
                        first_invalid = Some((
                            tick,
                            skeleton.bones[ball].name.clone(),
                            "publication",
                            error,
                        ));
                    }
                }
                for ball in balls {
                    let authored = clip[ball].w_axis.y;
                    if authored > rest[ball].w_axis.y + 0.005 {
                        continue;
                    }
                    let at = positions[ball];
                    if let Some(hit) =
                        physics.ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                    {
                        let error = (at.y - authored * scale - hit.point.y).abs();
                        if error > maxima[0] {
                            maxima[0] = error;
                            maxima_at[0] = (tick, skeleton.bones[ball].name.clone());
                        }
                        if error > 0.03 && first_invalid.is_none() {
                            first_invalid =
                                Some((tick, skeleton.bones[ball].name.clone(), "sole", error));
                        }
                    }
                }
                if let Some((old_positions, old_correction)) = &previous {
                    for (bone, (at, old)) in positions.iter().zip(old_positions).enumerate() {
                        let error = at.distance(*old);
                        if error > maxima[1] {
                            maxima[1] = error;
                            maxima_at[1] = (tick, skeleton.bones[bone].name.clone());
                        }
                        if error > 0.15 && first_invalid.is_none() {
                            first_invalid =
                                Some((tick, skeleton.bones[bone].name.clone(), "absolute", error));
                        }
                    }
                    for (bone, (at, old)) in correction.iter().zip(old_correction).enumerate() {
                        let error = at.distance(*old);
                        if error > maxima[2] {
                            maxima[2] = error;
                            maxima_at[2] = (tick, skeleton.bones[bone].name.clone());
                        }
                        if error > 0.03 && first_invalid.is_none() {
                            first_invalid = Some((
                                tick,
                                skeleton.bones[bone].name.clone(),
                                "correction",
                                error,
                            ));
                        }
                    }
                }
            }
            if first_invalid.is_some()
                && let Some((_, old_correction)) = &previous
            {
                for ball in balls {
                    let authored = clip[ball].w_axis.truncate();
                    if authored.y > rest[ball].w_axis.y + 0.005 {
                        continue;
                    }
                    let base = instance.pos + instance.rot * authored * scale;
                    let old = instance.rot * old_correction[ball];
                    let raw_support =
                        physics.ray_cast(base + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD);
                    let actual_support = physics.ray_cast(
                        positions[ball] + DVec3::Y,
                        -DVec3::Y,
                        2.0,
                        HitFilter::WORLD,
                    );
                    println!(
                        "support audit {}: authored {base:?}, raw hit {:?}, posed {:?}, actual hit {:?}, ground {:?}",
                        skeleton.bones[ball].name,
                        raw_support.map(|hit| hit.point),
                        positions[ball],
                        actual_support.map(|hit| hit.point),
                        skinned.ground
                    );
                    let mut nearest = (f64::INFINITY, 0.0, DVec3::ZERO);
                    // Enlarge the actual hall treads laterally and use their
                    // exact edges, without the planner's conservative insets.
                    // Distance to this superset is an independent lower bound.
                    for tread in 0..=16 {
                        let height = f64::from(tread) * 0.125;
                        let lo = DVec3::new(
                            f64::NEG_INFINITY,
                            height + authored.y * scale - 0.03,
                            if tread == 0 {
                                f64::NEG_INFINITY
                            } else {
                                2.0 * height - 0.25
                            },
                        ) - base;
                        let hi = DVec3::new(
                            f64::INFINITY,
                            height + authored.y * scale + 0.03,
                            if tread == 16 { 8.0 } else { 2.0 * height },
                        ) - base;
                        let delta = old.clamp(lo, hi) - old;
                        if delta.length() < nearest.0 {
                            nearest = (delta.length(), height, delta);
                        }
                    }
                    println!(
                        "rejected prefix {} {}: next planted sole requires norm/tread/vector {nearest:?}; body {:?}, anim {:?}",
                        tick - 1,
                        skeleton.bones[ball].name,
                        instance.pos,
                        skinned.anim
                    );
                }
            }
            previous = Some((positions, correction));
            if frame_tick == common_ticks && first_invalid.is_none() {
                // Every case has identical input before the earliest release.
                // Measure that prefix once, then preserve its actual published
                // history, bone responses and maxima for each continuation.
                prefix = Some(Prefix {
                    saved: runner.save().unwrap(),
                    previous: previous.clone().unwrap(),
                    maxima,
                    maxima_at: maxima_at.clone(),
                });
            }
            if !supported {
                for (resumed, _) in &resumed {
                    assert_eq!(runner.dump().unwrap(), resumed.dump().unwrap());
                }
                // No remaining checkpoint needs an out-of-scope falling
                // continuation. The primary run still completes the recording.
                resumed.clear();
            }
            if first_invalid.is_some() {
                break;
            }
        }
        for (resumed, _) in resumed {
            assert_eq!(runner.dump().unwrap(), resumed.dump().unwrap());
        }
        let end = runner
            .curr()
            .instances
            .iter()
            .find(|i| i.skinned.is_some())
            .unwrap();
        assert!(
            first_invalid.is_some() || (end.pos.z > 8.0 && end.pos.y < 2.0),
            "must continue off the deck: {:?}",
            end.pos
        );
        println!(
            "short release {release}..{restart}, pulse {pulse:?}, height {H}: sole/absolute/correction {maxima:?} m at {maxima_at:?}; first invalid {first_invalid:?}"
        );
        passed &= first_invalid.is_none();
    }
    passed
}

#[test]
fn short_release_headless_dumps_are_deterministic() {
    let scripts = tempfile::tempdir().unwrap();
    replay_short_releases(14, scripts.path(), &[(161, 162, None)]);
}

#[test]
#[ignore = "complete CLI dump sweep; run make -C games/demo stairs-full"]
fn full_short_release_headless_dumps_are_deterministic() {
    let scripts = tempfile::tempdir().unwrap();
    let scripts = scripts.path();
    std::thread::scope(|scope| {
        for height in [14, 18, 21] {
            scope.spawn(move || {
                replay_short_releases(
                    height,
                    scripts,
                    &[
                        (149, 152, None),
                        (199, 204, None),
                        (161, 162, None),
                        (211, 220, None),
                        (211, 220, Some(215)),
                    ],
                );
            });
        }
    });
}

fn replay_short_releases(height: u32, scripts: &Path, cases: &[(u64, u64, Option<u64>)]) {
    for &(release, restart, pulse) in cases {
        let mut script = short_release_script(height, release, restart);
        if let Some(pulse) = pulse {
            let mut segment = script.segments[0].clone();
            segment.from = pulse;
            segment.to = pulse;
            script.segments.insert(1, segment);
        }
        let mut ticks = vec![
            release,
            release + 1,
            restart + 1,
            restart + 8,
            515,
            516,
            script.ticks,
        ];
        ticks.sort_unstable();
        ticks.dedup();
        let dumps = ticks
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let path = scripts.join(format!("tap-{height}-{release}-{pulse:?}.input.ron"));
        std::fs::write(&path, script.to_ron()).unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for out in [a.path(), b.path()] {
            let status = std::process::Command::new(env!("CARGO_BIN_EXE_oxel-demo"))
                .args([
                    "headless",
                    "--stairs",
                    &height.to_string(),
                    "--adapter",
                    "software",
                    "--dumps",
                    &dumps,
                ])
                .arg("--script")
                .arg(&path)
                .arg("--out")
                .arg(out)
                .status()
                .unwrap();
            assert!(status.success(), "release {release}..{restart}: {status}");
        }
        for tick in ticks {
            let name = format!("state-{tick:06}.ron");
            assert_eq!(
                std::fs::read(a.path().join(&name)).unwrap(),
                std::fs::read(b.path().join(name)).unwrap(),
                "height {height}, release {release}..{restart}, pulse {pulse:?}, tick {tick}"
            );
        }
    }
}

#[test]
fn stair_replay_in_a_fresh_process() {
    compare_fresh_process_dumps("fresh_process_short_stair_worker", 5);
}

#[test]
#[ignore = "complete original-script replay; run make -C games/demo stairs-full"]
fn full_stair_replay_in_a_fresh_process() {
    compare_fresh_process_dumps("fresh_process_stair_worker", 15);
}

fn compare_fresh_process_dumps(worker: &str, count: usize) {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    for out in [a.path(), b.path()] {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", worker, "--ignored", "--nocapture"])
            .env("OXEL_STAIR_DUMPS", out)
            .status()
            .unwrap();
        assert!(status.success(), "fresh stair playback failed: {status}");
    }
    assert_eq!(
        std::fs::read_dir(a.path()).unwrap().count(),
        count,
        "fresh worker must write every requested dump"
    );
    for entry in std::fs::read_dir(a.path()).unwrap() {
        let name = entry.unwrap().file_name();
        assert_eq!(
            std::fs::read(a.path().join(&name)).unwrap(),
            std::fs::read(b.path().join(name)).unwrap(),
            "fresh process dumps differ"
        );
    }
}

#[test]
#[ignore = "subprocess worker for the complete original-script replay"]
fn fresh_process_stair_worker() {
    let Some(out) = std::env::var_os("OXEL_STAIR_DUMPS") else {
        return;
    };
    let out = Path::new(&out);
    playback::<14>(false, Some(out));
    playback::<18>(false, Some(out));
    playback::<21>(false, Some(out));
}

#[test]
#[ignore = "subprocess worker for the short-script replay"]
fn fresh_process_short_stair_worker() {
    let Some(out) = std::env::var_os("OXEL_STAIR_DUMPS") else {
        return;
    };
    let script = short_release_script(14, 161, 162);
    let mut runner = SimRunner::<Stairs<14>>::new(script.seed).unwrap();
    for (frame, input) in script.compile().unwrap().iter().enumerate() {
        runner.step(input).unwrap();
        let tick = u64::try_from(frame).unwrap() + 1;
        if [161, 162, 163, 170, script.ticks].contains(&tick) {
            std::fs::write(
                Path::new(&out).join(format!("stairs-14-{tick}.ron")),
                runner.dump().unwrap(),
            )
            .unwrap();
        }
    }
}

#[test]
fn exact_crossfade_geometry_matches_the_sampled_rig() {
    let set = assets::asset_set();
    let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
    let rig = oxel_anim::Rig::new(assets::skeleton::WOMAN, skeleton);
    let tracks = &oxel_demo::sole_markers::STAIRS;
    let mut worst = 0.0_f64;
    for from in [assets::anim::IDLE, assets::anim::WALK] {
        let to = if from == assets::anim::IDLE {
            assets::anim::WALK
        } else {
            assets::anim::IDLE
        };
        for phase in 0..48 {
            for reversal in 0..=8 {
                for elapsed in 0..=16 {
                    let tick = Tick(100 + elapsed);
                    let mut state =
                        oxel_core::AnimState::new(oxel_core::Clip::new(from, Tick(100 - phase)));
                    state.play(oxel_core::Clip::new(to, Tick(100)), 8);
                    if reversal > 0 && elapsed >= reversal {
                        state.play(oxel_core::Clip::new(from, Tick(100 + reversal)), 8);
                    }
                    let pose = oxel_anim::sample_state(
                        &rig,
                        &set.anims,
                        &state,
                        f64::from(u32::try_from(tick.0).unwrap()),
                    )
                    .unwrap();
                    let bones = oxel_anim::compose(&rig, &pose).unwrap();
                    for (side, leg) in ["l", "r"]
                        .into_iter()
                        .zip(tracks.sample(&state, tick).unwrap())
                    {
                        let [hip, knee, ankle] = ["thigh", "calf", "foot"].map(|name| {
                            let index = skeleton
                                .bones
                                .iter()
                                .position(|b| b.name == format!("{name}_{side}"))
                                .unwrap();
                            bones[index].w_axis.truncate()
                        });
                        worst = worst
                            .max((leg.flex - oxel_anim::signed_leg_flex(hip, knee, ankle)).abs());
                        worst = worst.max((leg.upper - hip.distance(knee)).abs());
                        worst = worst
                            .max((leg.length - hip.distance(knee) - knee.distance(ankle)).abs());
                        worst = worst.max(
                            oxel_core::glam::DVec3::from_array(leg.axis)
                                .distance((knee - hip).normalize()),
                        );
                        for (name, point) in ["thigh", "foot", "ball"]
                            .into_iter()
                            .zip([leg.hip, leg.ankle, leg.sole])
                        {
                            let index = skeleton
                                .bones
                                .iter()
                                .position(|b| b.name == format!("{name}_{side}"))
                                .unwrap();
                            worst = worst.max(
                                oxel_core::glam::DVec3::from_array(point)
                                    .distance(bones[index].w_axis.truncate()),
                            );
                        }
                    }
                }
            }
        }
    }
    println!("exact stair geometry maximum discrepancy {worst:.12} m");
    assert!(worst < 1e-10, "crossfade geometry diverged: {worst}");
}

#[test]
fn unsupported_stair_clocks_are_rejected() {
    let tracks = &oxel_demo::sole_markers::STAIRS;
    let mut state = oxel_core::AnimState::new(oxel_core::Clip::new(assets::anim::WALK, Tick(0)));
    state.current.speed = 2.0;
    assert!(tracks.sample(&state, Tick(1)).is_none());
    state.current = oxel_core::Clip::new(assets::anim::RUN, Tick(0));
    assert!(tracks.sample(&state, Tick(1)).is_none());
    state.current = oxel_core::Clip::new(assets::anim::IDLE, Tick(0));
    state.play(oxel_core::Clip::new(assets::anim::WALK, Tick(10)), 12);
    assert!(tracks.sample(&state, Tick(11)).is_none());
}

#[test]
fn stair_saves_reject_a_different_body_height() {
    let runner = SimRunner::<Stairs<14>>::new(0).unwrap();
    assert!(SimRunner::<Stairs<18>>::load(&runner.save().unwrap()).is_err());
}

#[test]
fn canonical_neutral_leg_matches_the_baked_residual() {
    use oxel_core::anim_state::{FootContact, GroundPose, GroundShape};
    use oxel_core::glam::DVec3;
    let set = assets::asset_set();
    let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
    let rig = oxel_anim::Rig::new(assets::skeleton::WOMAN, skeleton);
    let tracks = &oxel_demo::sole_markers::STAIRS;
    let knees = ["calf_l", "calf_r"]
        .map(|name| skeleton.bones.iter().position(|b| b.name == name).unwrap());
    let mut largest = 0.0_f64;
    for phase in 0..48 {
        let state = oxel_core::AnimState::new(oxel_core::Clip::new(assets::anim::WALK, Tick(0)));
        let tick = Tick(phase);
        let legs = tracks.sample(&state, tick).unwrap();
        let (_, weights) = oxel_core::anim_state::sample_soles(tracks.soles, &state, tick).unwrap();
        let mut pose = oxel_anim::sample_state(
            &rig,
            &set.anims,
            &state,
            f64::from(u32::try_from(phase).unwrap()),
        )
        .unwrap();
        let before = oxel_anim::compose(&rig, &pose).unwrap();
        let ground = GroundPose {
            shape: Some(GroundShape {
                pelvis_z: Some(0.0),
                canonical: true,
                angles: [[0.0; 3]; 2],
                response: [[0.0; 5]; 2],
            }),
            flat_ticks: 0,
            origin: [0.0; 3],
            facing: 0.0,
            elevation: 0.0,
            lowering: 0.0,
            feet: std::array::from_fn(|i| FootContact {
                yaw: 0.0,
                authored_height: legs[i].sole[1],
                height_offset: 0.0,
                sole: legs[i].sole,
                normal: [0.0, 1.0, 0.0],
                weight: weights[i],
            }),
        };
        oxel_anim::apply_ground(&rig, &mut pose, Some(&ground)).unwrap();
        let after = oxel_anim::compose(&rig, &pose).unwrap();
        for i in 0..2 {
            let actual = after[knees[i]].w_axis.truncate() - before[knees[i]].w_axis.truncate();
            let expected = if weights[i] == 0.0 {
                DVec3::ZERO
            } else {
                -legs[i].upper * DVec3::from_array(legs[i].inactive_bias)
            };
            largest = largest.max(expected.length());
            assert!(
                actual.distance(expected) < 1e-7,
                "baked neutral plane differs at phase {phase} leg {i}: {actual:?} vs {expected:?}"
            );
        }
    }
    assert!(
        largest > 0.001,
        "fixture must exercise a distinct neutral IK plane"
    );
}
