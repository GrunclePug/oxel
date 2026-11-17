//! WP-0106: side-by-side physical and release-cost measurements. No rendering.
use oxel_anim::{Rig, apply_ground, compose, sample_state};
use oxel_core::anim_state::{GroundingRequest, LegReach, SoleTrack, sample_soles};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Tick};
use oxel_demo::{assets, sole_markers};
use oxel_physics::{Capsule, Character, Gaits, HitFilter, Physics, Stride, Walker};

#[expect(
    dead_code,
    reason = "unaltered archived planner includes unused walking APIs"
)]
#[path = "../../../crates/oxel-physics/tests/support/grounding_exact_reference.rs"]
mod preserved;

// The integer-phase bank supersedes the archived generic composed-reach bank.
// Both describe the same sampled idle/walk/fade geometry; verify it below.
fn composed_reach(_: &[SoleTrack], state: &AnimState, tick: Tick) -> Option<[LegReach; 2]> {
    sole_markers::STAIRS.sample(state, tick)
}

#[derive(Clone, Copy, Debug)]
enum Method {
    Conventional,
    Preserved(u32),
    Stair,
}

#[derive(Clone, Copy, Debug)]
struct Case {
    stairs: bool,
    height: u32,
    release: u32,
    length: u32,
}

#[derive(Debug, Default)]
struct Report {
    // Sole, absolute bone motion, authored-relative correction motion.
    maxima: [f64; 3],
    at: [(u32, usize); 3],
    first_violation: Option<(u32, &'static str)>,
    rejected: u32,
    forecast_rejected: u32,
    work_max: u32,
    work_over_limit: u32,
    times: Vec<(f64, u32)>,
    missing_support: u32,
}

impl Report {
    fn record(&mut self, criterion: usize, value: f64, tick: u32, bone: usize) {
        assert!(value.is_finite());
        if value > self.maxima[criterion] {
            self.maxima[criterion] = value;
            self.at[criterion] = (tick, bone);
        }
        if value > [0.03, 0.15, 0.03][criterion] && self.first_violation.is_none() {
            self.first_violation = Some((tick, ["sole", "absolute", "correction"][criterion]));
        }
    }

    fn print(&mut self, method: Method, case: Case, bones: &[oxel_asset::BoneData]) {
        self.times.sort_by(|a, b| a.0.total_cmp(&b.0));
        let percentile = |p: usize| self.times[(self.times.len() * p).div_ceil(100) - 1].0;
        let worst = self.times.last().unwrap();
        let at = self
            .at
            .each_ref()
            .map(|(tick, bone)| (*tick, bones[*bone].name.as_str()));
        println!(
            "comparison {method:?} {case:?}: sole_mm {:.9} absolute_mm {:.9} correction_mm {:.9} at {at:?} first {:?} rejected {} forecast_rejected {} work_max {} work_over_limit {} missing_support {} p95_ms {:.9} p99_ms {:.9} max_ms {:.9} max_tick {} samples {}",
            self.maxima[0] * 1000.0,
            self.maxima[1] * 1000.0,
            self.maxima[2] * 1000.0,
            self.first_violation,
            self.rejected,
            self.forecast_rejected,
            self.work_max,
            self.work_over_limit,
            self.missing_support,
            percentile(95),
            percentile(99),
            worst.0,
            worst.1,
            self.times.len(),
        );
    }

    fn check_pin(&self, method: Method, case: Case) {
        let name = format!("{method:?}");
        let expected = pins()
            .iter()
            .find(|p| {
                p.method == name
                    && p.stairs == case.stairs
                    && p.height == case.height
                    && p.release == case.release
                    && p.length == case.length
            })
            .unwrap();
        for (actual, expected) in self.maxima.iter().zip(expected.maxima_mm) {
            assert!(
                (actual * 1000.0 - expected).abs() < 0.000001,
                "{method:?} {case:?}: {actual} m versus recorded {expected} mm"
            );
        }
        assert_eq!(
            self.first_violation
                .map(|(tick, kind)| (tick, kind.to_owned())),
            expected.first,
            "{method:?} {case:?}"
        );
        assert_eq!(self.work_max, expected.work_max, "{method:?} {case:?}");
        assert_eq!(self.work_over_limit, 0);
        assert_eq!(self.missing_support, expected.missing_support);
        assert_eq!(self.rejected, expected.rejected);
        assert_eq!(self.forecast_rejected, expected.forecast_rejected);
    }
}

#[derive(serde::Deserialize)]
struct Pin {
    method: String,
    stairs: bool,
    height: u32,
    release: u32,
    length: u32,
    maxima_mm: [f64; 3],
    first: Option<(u32, String)>,
    work_max: u32,
    rejected: u32,
    forecast_rejected: u32,
    missing_support: u32,
}

fn pins() -> &'static [Pin] {
    static PINS: std::sync::OnceLock<Vec<Pin>> = std::sync::OnceLock::new();
    PINS.get_or_init(|| ron::from_str(include_str!("fixtures/grounding-comparison.ron")).unwrap())
}

#[expect(
    clippy::disallowed_methods,
    reason = "measurement only; elapsed time never enters simulation"
)]
fn measure(method: Method, case: Case) -> Report {
    let set = asset_set();
    let skeleton = &set.skeletons[usize::try_from(assets::skeleton::WOMAN.0).unwrap()];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let balls = ["ball_l", "ball_r"]
        .map(|name| skeleton.bones.iter().position(|b| b.name == name).unwrap());
    let rest = compose(&rig, &rig.rest()).unwrap();
    let scale = f64::from(case.height) / 18.0;
    let mut physics = if case.stairs {
        oxel_demo::stairs::physics().unwrap()
    } else {
        let mut physics = Physics::new();
        physics.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::from_rotation_x(20f64.to_radians()),
            DVec3::new(20.0, 0.1, 20.0),
        );
        physics
    };
    let capsule = Capsule {
        radius: oxel_demo::BODY.radius * scale,
        height: oxel_demo::BODY.height * scale,
    };
    let spawn = if case.stairs {
        DVec3::new(0.0, 0.03, -3.5)
    } else {
        DVec3::new(0.0, 0.1, 0.0)
    };
    let yaw = if case.stairs {
        std::f64::consts::PI
    } else {
        0.0
    };
    let mut walker = Walker::new(capsule, spawn, yaw, 0.0, 100.0);
    let mut planned = preserved::Walker::new(capsule, spawn, yaw, 0.0, 100.0);
    let gaits = Gaits {
        walk: Gaits::default().walk * scale,
        ..Gaits::default()
    };
    let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
    let mut ground = None;
    let mut history = oxel_core::anim_state::StairHistory::default();
    let mut report = Report::default();
    let mut previous: Option<(Vec<DVec3>, Vec<DVec3>)> = None;
    // Match the complete hall recording, including the far deck and fall.
    let ticks = if case.stairs {
        120 + 7560 / case.height
    } else {
        360
    };
    for tick in 0..ticks {
        let walking = tick >= 60 && !(case.release..case.release + case.length).contains(&tick);
        let start = std::time::Instant::now();
        walker.step(
            &mut physics,
            &Stride {
                forward: walking,
                walk_held: true,
                ..Stride::default()
            },
            &gaits,
            0.1,
        );
        let anim = if walking {
            assets::anim::WALK
        } else {
            assets::anim::IDLE
        };
        let now = Tick(u64::from(tick));
        if state.current.anim != anim {
            state.play(Clip::new(anim, now), 8);
        }
        let request = GroundingRequest {
            state,
            tick: now,
            scale,
            planned: true,
            active: true,
            work_limit: match method {
                Method::Preserved(limit) => limit,
                _ => u32::MAX,
            },
        };
        let movement = if walking {
            DVec3::new(-oxel_core::libm::sin(yaw), 0.0, -oxel_core::libm::cos(yaw))
                * gaits.walk
                * oxel_core::TICK_DT
        } else {
            DVec3::ZERO
        };
        let result = match method {
            Method::Conventional => walker.probe_animation_ground_lod(
                &mut physics,
                ground,
                sole_markers::SOLES,
                request,
            ),
            Method::Preserved(_) => {
                // Controller and input clocks are identical for both paths.
                // Only the grounding implementation and its saved history differ.
                planned.body = walker.body;
                planned.rig = walker.rig;
                planned.facing = walker.facing;
                planned.record_grounding_movement(movement);
                planned.probe_animation_ground_lod(
                    &mut physics,
                    ground,
                    sole_markers::SOLES,
                    request,
                )
            }
            Method::Stair => {
                let (chosen, result) = walker.prepare_stair_ground(
                    &mut physics,
                    &mut history,
                    &sole_markers::STAIRS,
                    request,
                    movement,
                    0,
                );
                state = chosen;
                result
            }
        };
        report
            .times
            .push((start.elapsed().as_secs_f64() * 1000.0, tick));
        report.work_max = report.work_max.max(result.work);
        report.work_over_limit += u32::from(result.work > request.work_limit);
        let supported = !case.stairs || walker.body.feet.z < 8.0;
        report.rejected += u32::from(supported && !result.feasible);
        report.forecast_rejected += u32::from(supported && !result.forecast_feasible);
        // Measure the actually returned pose, even on rejection; never stop
        // at the first solver flag or silently hold an old pose for this audit.
        ground = result.pose;
        let mut pose = sample_state(&rig, &set.anims, &state, f64::from(tick)).unwrap();
        let original = compose(&rig, &pose).unwrap();
        apply_ground(&rig, &mut pose, ground.as_ref()).unwrap();
        let posed = compose(&rig, &pose).unwrap();
        let positions: Vec<_> = posed
            .iter()
            .map(|p| {
                walker.body.feet
                    + DQuat::from_rotation_y(walker.facing) * p.w_axis.truncate() * scale
            })
            .collect();
        let correction: Vec<_> = posed
            .iter()
            .zip(&original)
            .map(|(p, o)| (p.w_axis.truncate() - o.w_axis.truncate()) * scale)
            .collect();
        assert!(positions.iter().chain(&correction).all(|p| p.is_finite()));
        if tick > 30 && supported {
            let (_, weights) = sample_soles(sole_markers::SOLES, &state, now).unwrap();
            for (foot, ball) in balls.into_iter().enumerate() {
                let authored = original[ball].w_axis.y;
                if weights[foot] < 0.7 || authored > rest[ball].w_axis.y + 0.005 {
                    continue;
                }
                let at = positions[ball];
                if let Some(hit) = physics.ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                {
                    report.record(0, (at.y - authored * scale - hit.point.y).abs(), tick, ball);
                } else {
                    report.missing_support += 1;
                    report
                        .first_violation
                        .get_or_insert((tick, "missing-support"));
                }
            }
            if let Some((old_positions, old_correction)) = &previous {
                for (bone, (at, old)) in positions.iter().zip(old_positions).enumerate() {
                    report.record(1, at.distance(*old), tick, bone);
                    report.record(
                        2,
                        correction[bone].distance(old_correction[bone]),
                        tick,
                        bone,
                    );
                }
            }
        }
        previous = Some((positions, correction));
    }
    report.print(method, case, &skeleton.bones);
    report
}

fn asset_set() -> &'static oxel_asset::AssetSet {
    static SET: std::sync::OnceLock<oxel_asset::AssetSet> = std::sync::OnceLock::new();
    SET.get_or_init(assets::asset_set)
}

#[test]
#[ignore = "WP-0106 serial release sweep; numeric failures are evidence for a no-go"]
fn release_length_sweep() {
    for method in [
        Method::Conventional,
        Method::Preserved(128),
        Method::Preserved(u32::MAX),
    ] {
        for stairs in [false, true] {
            for height in [14, 18, 21] {
                for release in [149, 161, 199, 211] {
                    for length in [1, 3, 5, 9] {
                        let case = Case {
                            stairs,
                            height,
                            release,
                            length,
                        };
                        measure(method, case).check_pin(method, case);
                    }
                }
            }
        }
    }
}

#[test]
fn comparison_pins_cover_the_complete_release_length_grid() {
    assert_eq!(pins().len(), 288);
    for method in ["Conventional", "Preserved(128)", "Preserved(4294967295)"] {
        for stairs in [false, true] {
            for height in [14, 18, 21] {
                for release in [149, 161, 199, 211] {
                    for length in [1, 3, 5, 9] {
                        assert_eq!(
                            pins()
                                .iter()
                                .filter(|p| p.method == method
                                    && p.stairs == stairs
                                    && p.height == height
                                    && p.release == release
                                    && p.length == length)
                                .count(),
                            1
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn conventional_grounding_keeps_the_pre_comparison_measurements() {
    for stairs in [false, true] {
        for height in [14, 18, 21] {
            let case = Case {
                stairs,
                height,
                release: 161,
                length: 1,
            };
            measure(Method::Conventional, case).check_pin(Method::Conventional, case);
        }
    }
    let case = Case {
        stairs: false,
        height: 21,
        release: 211,
        length: 1,
    };
    measure(Method::Conventional, case).check_pin(Method::Conventional, case);
}

#[test]
fn bounded_planner_rejection_is_visible_on_the_real_rig() {
    let case = Case {
        stairs: false,
        height: 21,
        release: 149,
        length: 9,
    };
    let report = measure(Method::Preserved(128), case);
    report.check_pin(Method::Preserved(128), case);
    assert_eq!(report.first_violation, Some((192, "sole")));
    assert!(report.maxima[0] > 0.03);
}

#[test]
#[ignore = "WP-0106 serial current stair search tail measurement"]
fn current_stair_search_tail() {
    for height in [14, 18, 21] {
        let report = measure(
            Method::Stair,
            Case {
                stairs: true,
                height,
                release: 161,
                length: 1,
            },
        );
        assert!(report.first_violation.is_none(), "{report:?}");
    }
}

#[test]
fn exact_reference_uses_the_current_composed_bake() {
    let set = asset_set();
    let skeleton = &set.skeletons[usize::try_from(assets::skeleton::WOMAN.0).unwrap()];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let indices = ["l", "r"].map(|side| {
        ["thigh", "calf", "foot", "ball"].map(|name| {
            skeleton
                .bones
                .iter()
                .position(|b| b.name == format!("{name}_{side}"))
                .unwrap()
        })
    });
    for phase in 0..sole_markers::STAIRS.frames.len() {
        for (from, to) in [
            (assets::anim::IDLE, assets::anim::WALK),
            (assets::anim::WALK, assets::anim::IDLE),
        ] {
            let mut state = AnimState::new(Clip::new(from, Tick(0)));
            state.play(Clip::new(to, Tick(100)), 8);
            if from == assets::anim::WALK {
                state.previous.as_mut().unwrap().start = Tick(100 - u64::try_from(phase).unwrap());
            } else {
                state.current.start = Tick(100 - u64::try_from(phase).unwrap());
            }
            for tick in 100_u32..=108 {
                let pose = sample_state(&rig, &set.anims, &state, f64::from(tick)).unwrap();
                let composed = compose(&rig, &pose).unwrap();
                let bank =
                    composed_reach(sole_markers::SOLES, &state, Tick(u64::from(tick))).unwrap();
                for (leg, bones) in bank.into_iter().zip(indices) {
                    let [hip, knee, ankle, ball] = bones.map(|i| composed[i].w_axis.truncate());
                    let upper = hip.distance(knee);
                    let lower = knee.distance(ankle);
                    let flex = oxel_anim::signed_leg_flex(hip, knee, ankle);
                    let (neutral, _) = oxel_anim::solve_two_bone(
                        hip,
                        ankle,
                        if flex < 0.0 { DVec3::Z } else { -DVec3::Z },
                        upper,
                        lower,
                    )
                    .unwrap();
                    for (baked, actual) in [
                        (leg.hip, hip),
                        (leg.ankle, ankle),
                        (leg.sole, ball),
                        (leg.axis, (knee - hip) / upper),
                        (leg.inactive_bias, (knee - neutral) / upper),
                    ] {
                        assert!(DVec3::from_array(baked).distance(actual) < 1e-10);
                    }
                    assert!((leg.upper - upper).abs() < 1e-10);
                    assert!((leg.length - upper - lower).abs() < 1e-10);
                    assert!((leg.flex - flex).abs() < 1e-10);
                }
            }
        }
    }
}
