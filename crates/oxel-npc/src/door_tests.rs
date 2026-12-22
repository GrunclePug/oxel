use std::sync::LazyLock;

use oxel_core::glam::DVec3;
use oxel_nav::{Filter, NavMesh, OffMeshLink};
use oxel_world::{Door, DoorState};

use crate::testyard::{INSIDE, OUTSIDE, mesh, yard};

// Each scenario changes the door and its link on the same yard geometry.
static YARD: LazyLock<(NavMesh, Door)> = LazyLock::new(|| {
    let (geometry, door) = yard(true);
    (mesh(&geometry), door)
});

#[test]
fn interrupted_door_sequences() {
    use crate::{Activity, Npc, Schedule, Slot};
    use oxel_asset::AnimId;
    use oxel_character::Walker;
    use oxel_core::{AnimState, Clip, EntityKey, Rng, Tick};
    use oxel_physics::{Capsule, Physics};
    for (start, goal) in [(OUTSIDE, INSIDE), (INSIDE, OUTSIDE)] {
        for fallback in [
            crate::movement::Fallback::Wait,
            crate::movement::Fallback::TurnBack,
        ] {
            // Close before entry and in the doorway, hold opening and closing,
            // project an off-mesh approach, and auto-close during traversal.
            for scenario in 0..6 {
                let (mut nav, mut door) = YARD.clone();
                if scenario == 5 {
                    door.auto_close = Some(20);
                }
                let link = nav.add_link(OffMeshLink::through_door(&door, 5));
                let key = EntityKey(77);
                let capsule = Capsule {
                    radius: 0.3,
                    height: 1.8,
                };
                let mut physics = Physics::new();
                physics.add_box(
                    DVec3::new(10.0, -0.1, 10.0),
                    oxel_core::glam::DQuat::IDENTITY,
                    DVec3::new(10.0, 0.1, 10.0),
                );
                let mut npc = Npc::default();
                npc.door_keys.insert(key);
                npc.close_doors = true;
                let mut walker = Walker::new(capsule, start, 0.0, 0.0, 100.0);
                let mut anim = AnimState::new(Clip::new(AnimId(0), Tick(0)));
                let mut rng = Rng::new(17);
                let schedule = Schedule {
                    slots: vec![Slot {
                        hour: 0.0,
                        activity: Activity::TravelTo(goal),
                    }],
                };
                let tuning = crate::movement::Tuning {
                    face_player: false,
                    fallback,
                    wait_ticks: 180,
                    ..Default::default()
                };
                let mut interrupted = (2..5).contains(&scenario);
                let mut closing_timed_out = false;
                for tick in 0..1800 {
                    if scenario == 4 && tick == 2 {
                        let progress = npc.door_progress.as_mut().expect("door discovered");
                        progress.approach =
                            DVec3::new(10.0, 0.0, if start == OUTSIDE { 22.0 } else { 6.2 });
                        if start == INSIDE {
                            // Inside the north wall's eroded margin: the saved
                            // target must move inward, rather than use a fallback
                            // stand-off near the south doorway.
                            let (_, projected) = nav
                                .nearest(progress.approach, DVec3::splat(2.0), &Filter::walking())
                                .unwrap();
                            // Horizontal distance only: the mesh surface sits
                            // about 0.1 m above the requested point, so a 3D
                            // distance would pass even for a point on the mesh.
                            let offset = projected - progress.approach;
                            assert!(offset.x * offset.x + offset.z * offset.z > 0.05 * 0.05);
                        }
                        npc.path.clear();
                    }
                    if scenario < 2
                        && !interrupted
                        && npc.door_progress.as_ref().is_some_and(|p| p.crossing)
                        && (scenario == 0 || (walker.body.feet.z - 14.0).abs() < 0.15)
                    {
                        door.toggle();
                        interrupted = true;
                    }
                    nav.sync_door(link, &door);
                    physics.set_door(key, &door);
                    let past_exit = if goal == INSIDE {
                        walker.body.feet.z < 12.5
                    } else {
                        walker.body.feet.z > 15.5
                    };
                    let blockers = if scenario == 3 && past_exit {
                        vec![crate::movement::Blocker {
                            feet: DVec3::new(10.5, 0.0, 13.5),
                            capsule,
                        }]
                    } else {
                        vec![]
                    };
                    let context = crate::movement::Context {
                        tick: Tick(tick),
                        hour: 12.0,
                        player: DVec3::splat(100.0),
                        blockers: &blockers,
                        doors: &[door],
                    };
                    let keyed = [crate::movement::KeyedDoor { key, link, door }];
                    let saved =
                        ron::to_string(&(npc.clone(), walker, anim, rng.clone(), door)).unwrap();
                    let closing_wait = scenario == 3
                        && npc.door_progress.as_ref().is_some_and(|p| p.crossing)
                        && npc.blocked_ticks.saturating_add(1) >= tuning.wait_ticks;
                    let (mut n, mut w, mut a, mut r, saved_door): (
                        Npc,
                        Walker,
                        AnimState,
                        Rng,
                        Door,
                    ) = ron::from_str(&saved).unwrap();
                    let mut loaded_physics = Physics::new();
                    loaded_physics.add_box(
                        DVec3::new(10.0, -0.1, 10.0),
                        oxel_core::glam::DQuat::IDENTITY,
                        DVec3::new(10.0, 0.1, 10.0),
                    );
                    loaded_physics.set_door(key, &saved_door);
                    let expected = crate::movement::step_with_doors(
                        &mut n,
                        &mut w,
                        &mut a,
                        &schedule,
                        &mut r,
                        &mut loaded_physics,
                        &nav,
                        &context,
                        &tuning,
                        &keyed,
                        |_| Some(goal),
                        |_| AnimId(0),
                    );
                    let actual = crate::movement::step_with_doors(
                        &mut npc,
                        &mut walker,
                        &mut anim,
                        &schedule,
                        &mut rng,
                        &mut physics,
                        &nav,
                        &context,
                        &tuning,
                        &keyed,
                        |_| Some(goal),
                        |_| AnimId(0),
                    );
                    assert_eq!(
                        ron::to_string(&(&npc, walker, anim, &rng, actual)).unwrap(),
                        ron::to_string(&(&n, w, a, &r, expected)).unwrap()
                    );
                    if scenario == 4 && tick == 2 {
                        let approach = npc.door_progress.as_ref().unwrap().approach;
                        assert!((0.0..20.0).contains(&approach.z));
                        if start == INSIDE {
                            assert!((6.1..13.9).contains(&approach.x));
                            assert!(approach.z > 6.2 && approach.z < 7.0, "{approach:?}");
                        }
                    }
                    if actual.1.is_some() {
                        door.toggle();
                    }
                    if closing_wait && npc.door_progress.is_none() {
                        assert_eq!(door.state, DoorState::Open);
                        assert!(actual.1.is_none());
                        closing_timed_out = true;
                    }
                    if scenario == 2 {
                        assert!((walker.body.feet - door.hinge.pos).length() >= 1.78);
                    }
                    let mut characters = vec![walker.envelope()];
                    if scenario == 2 {
                        characters.push((capsule.into(), DVec3::new(10.5, 0.0, 13.5)));
                    }
                    characters.extend(blockers.iter().map(|b| (b.capsule.into(), b.feet)));
                    // Exclude the resident's close-behind toggle above.
                    let state_before_step = door.state;
                    physics.step_door_envelopes(key, &mut door, &characters);
                    if scenario == 5
                        && state_before_step == DoorState::Open
                        && door.state == DoorState::Closing
                        && npc.door_progress.as_ref().is_some_and(|p| p.crossing)
                    {
                        interrupted = true;
                    }
                }
                assert!(interrupted, "scenario {scenario}");
                if scenario == 3 {
                    assert!(closing_timed_out, "close-behind timeout, {fallback:?}");
                    assert_eq!(door.state, DoorState::Open);
                }
                if scenario == 2 {
                    if fallback == crate::movement::Fallback::Wait {
                        assert!(npc.blocked_ticks >= tuning.wait_ticks);
                        assert!(npc.door_progress.is_some());
                    } else {
                        assert_eq!(npc.destination, Some(npc.wander_origin));
                    }
                } else {
                    assert!(
                        (walker.body.feet - goal).length() < 0.2,
                        "scenario {scenario}, {fallback:?}, start {start:?}: {:?}",
                        walker.body.feet
                    );
                    assert!(npc.door_progress.is_none());
                }
            }
        }
    }
}

#[test]
fn resident_opens_crosses_and_closes_with_saved_progress() {
    resident_door_case(true, false, OUTSIDE, INSIDE, 90.0);
    resident_door_case(false, false, OUTSIDE, INSIDE, 90.0);
    resident_door_case(true, true, OUTSIDE, INSIDE, 90.0);
    for start in [
        OUTSIDE,
        DVec3::new(3.0, 0.0, 10.0),
        DVec3::new(10.0, 0.0, 2.0),
    ] {
        for swing in [-90.0, 90.0] {
            resident_door_case(true, false, start, INSIDE, swing);
        }
    }
}

#[test]
fn resident_recovers_near_door() {
    for swing in [-90.0, 90.0] {
        for (start, goal) in [
            (DVec3::new(10.0, 0.0, 12.8), OUTSIDE),
            (DVec3::new(10.0, 0.0, 15.2), INSIDE),
            (DVec3::new(10.0, 0.0, 11.5), OUTSIDE),
        ] {
            resident_door_case(true, false, start, goal, swing);
        }
    }
}

#[test]
fn resident_wall_offset_matrix() {
    for swing in [-90.0, 90.0] {
        for x in [7.0, 7.1, 7.5, 7.7, 8.0, 8.5, 9.0] {
            for z in [14.4, 14.5, 14.6, 14.65, 13.35, 13.4, 13.5, 13.6] {
                let goal = if z > 14.0 { INSIDE } else { OUTSIDE };
                resident_door_case(true, false, DVec3::new(x, 0.0, z), goal, swing);
            }
        }
    }
}

#[test]
fn resident_departure_offsets() {
    for swing in [-90.0, 90.0] {
        for (start, goal) in [
            (DVec3::new(7.1, 0.0, 14.5), INSIDE),
            (DVec3::new(7.5, 0.0, 14.5), INSIDE),
            (DVec3::new(7.1, 0.0, 13.5), OUTSIDE),
        ] {
            resident_door_case(true, false, start, goal, swing);
        }
    }
}

#[test]
fn resident_recovers_beside_hinge() {
    for swing in [-90.0, 90.0] {
        for (start, goal) in [
            (DVec3::new(8.0, 0.0, 14.5), INSIDE),
            (DVec3::new(7.7, 0.0, 14.5), INSIDE),
            (DVec3::new(7.7, 0.0, 13.5), OUTSIDE),
        ] {
            resident_door_case(true, false, start, goal, swing);
        }
    }
}

fn resident_door_case(permission: bool, held: bool, start: DVec3, goal: DVec3, swing: f64) {
    resident_door_run(permission, held, start, goal, swing, None, None);
}

#[test]
fn resident_stalled_approach_fallbacks() {
    for fallback in [
        crate::movement::Fallback::Wait,
        crate::movement::Fallback::TurnBack,
    ] {
        resident_door_run(true, false, OUTSIDE, INSIDE, 90.0, Some(fallback), None);
    }
}

#[test]
fn resident_blocked_recovery_fallbacks() {
    for fallback in [
        crate::movement::Fallback::Wait,
        crate::movement::Fallback::TurnBack,
    ] {
        resident_door_run(
            true,
            false,
            DVec3::new(10.0, 0.0, 12.8),
            OUTSIDE,
            90.0,
            Some(fallback),
            None,
        );
    }
}

#[test]
fn resident_player_interactions() {
    for swing in [-90.0, 90.0] {
        for start in [
            DVec3::new(13.0, 0.0, 18.0),
            DVec3::new(7.0, 0.0, 18.0),
            DVec3::new(16.0, 0.0, 15.0),
        ] {
            resident_door_run(true, false, start, INSIDE, swing, None, Some(true));
        }
        resident_door_run(true, false, OUTSIDE, INSIDE, swing, None, Some(false));
    }
}

#[test]
fn resident_natural_blocker_resumption() {
    for fallback in [
        crate::movement::Fallback::Wait,
        crate::movement::Fallback::TurnBack,
    ] {
        for (start, swing, delay, opens) in [
            (DVec3::new(4.0, 0.0, 15.0), -90.0, 0, true),
            (DVec3::new(5.0, 0.0, 16.0), -90.0, 30, true),
            (DVec3::new(4.0, 0.0, 15.0), -90.0, 0, false),
            (DVec3::new(4.0, 0.0, 15.0), 90.0, 0, true),
            (DVec3::new(16.0, 0.0, 15.0), -90.0, 0, true),
        ] {
            resident_door_run_config(
                true,
                false,
                start,
                INSIDE,
                swing,
                None,
                None,
                Some((fallback, delay, opens)),
            );
        }
    }
}

#[test]
fn resident_crossing_stall_fallbacks() {
    for fallback in [
        crate::movement::Fallback::Wait,
        crate::movement::Fallback::TurnBack,
    ] {
        resident_door_run_config(
            true,
            false,
            OUTSIDE,
            INSIDE,
            -90.0,
            None,
            None,
            Some((fallback, u64::MAX, false)),
        );
    }
}

fn resident_door_run(
    permission: bool,
    held: bool,
    start: DVec3,
    goal: DVec3,
    swing: f64,
    blocked: Option<crate::movement::Fallback>,
    player_opens: Option<bool>,
) {
    resident_door_run_config(
        permission,
        held,
        start,
        goal,
        swing,
        blocked,
        player_opens,
        None,
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "explicit regression fixture inputs"
)]
fn resident_door_run_config(
    permission: bool,
    held: bool,
    start: DVec3,
    goal: DVec3,
    swing: f64,
    blocked: Option<crate::movement::Fallback>,
    player_opens: Option<bool>,
    natural: Option<(crate::movement::Fallback, u64, bool)>,
) {
    use crate::{Activity, Npc, Schedule, Slot};
    use oxel_asset::AnimId;
    use oxel_character::Walker;
    use oxel_core::{AnimState, Clip, EntityKey, Rng, Tick};
    use oxel_physics::{Capsule, Physics};
    let (mut nav, mut door) = YARD.clone();
    door.hinge.swing = swing;
    let link = nav.add_link(OffMeshLink::through_door(&door, 5));
    nav.sync_door(link, &door);
    let key = EntityKey(77);
    let capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };
    let mut physics = Physics::new();
    physics.add_box(
        DVec3::new(10.0, -0.1, 10.0),
        oxel_core::glam::DQuat::IDENTITY,
        DVec3::new(10.0, 0.1, 10.0),
    );
    physics.set_door(key, &door);
    let mut npc = Npc::default();
    if permission {
        npc.door_keys.insert(key);
    }
    npc.close_doors = true;
    let mut walker = Walker::new(capsule, start, 0.0, 0.0, 100.0);
    let mut anim = AnimState::new(Clip::new(AnimId(0), Tick(0)));
    let mut rng = Rng::new(17);
    let schedule = Schedule {
        slots: vec![Slot {
            hour: 0.0,
            activity: Activity::TravelTo(goal),
        }],
    };
    let mut tuning = crate::movement::Tuning {
        face_player: player_opens.is_some(),
        fallback: blocked.unwrap_or(if held || player_opens == Some(false) {
            crate::movement::Fallback::TurnBack
        } else {
            crate::movement::Fallback::Wait
        }),
        ..Default::default()
    };
    if blocked.is_some() && start == OUTSIDE {
        tuning.gaits.walk = 0.0;
        tuning.gaits.run = 0.0;
    }
    let mut saw_approach = false;
    if let Some((fallback, _, _)) = natural {
        tuning.fallback = fallback;
    }
    let mut approach_tick = None;
    let mut blocker = None;
    let mut invalidated = false;
    let crossing_stall = natural.is_some_and(|(_, delay, _)| delay == u64::MAX);
    let mut barrier = false;
    let mut crossing_waits = 0;
    let mut saw_swing = false;
    let mut saw_close = false;
    let mut rejected_route = false;
    for tick in 0..3000 {
        let previous = walker.body.feet;
        let blocked_before = npc.blocked_ticks;
        let progress_before = npc.door_progress.clone();
        if crossing_stall && !barrier && progress_before.as_ref().is_some_and(|p| p.crossing) {
            physics.add_box(
                previous - DVec3::Z * 0.6,
                oxel_core::glam::DQuat::IDENTITY,
                DVec3::new(3.0, 1.0, 0.1),
            );
            barrier = true;
        }
        if let Some((_, delay, opens)) = natural {
            if approach_tick.is_none() && npc.door_progress.is_some() {
                approach_tick = Some(tick);
                // Capsule 0.7 m along the next executable route segment;
                // refreshed each tick for 120 ticks, then removed.
                let next = npc
                    .path
                    .iter()
                    .skip(npc.waypoint)
                    .find(|p| (**p - previous).length() > tuning.arrival_radius)
                    .copied()
                    .expect("approach has a waypoint beyond the arrival radius");
                blocker = Some(crate::movement::Blocker {
                    feet: previous + (next - previous).normalize() * 0.7,
                    capsule,
                });
            }
            if opens && approach_tick.is_some_and(|t| tick == t + delay) {
                door.toggle();
            }
        }
        // Force a stale unsafe segment after discovery. The runtime guard
        // must invalidate it and discovery must continue from actual feet.
        if blocked.is_some()
            && !rejected_route
            && npc
                .door_progress
                .as_ref()
                .is_some_and(|p| !p.recovering && !p.crossing && !p.opened)
        {
            npc.path = vec![door.hinge.pos];
            npc.waypoint = 0;
            rejected_route = true;
            let text = ron::to_string(&npc).expect("serialize NPC");
            npc = ron::from_str(&text).expect("restore NPC");
        }
        // Pause longer than the timeout for TurnBack. In the other case
        // the player opens the door, then invalidate the saved approach
        // once it is fully open to test replanning independently of facing.
        if player_opens == Some(true) && tick == 2 {
            door.toggle();
        }
        if player_opens == Some(true) && tick == 150 {
            assert_eq!(door.state, DoorState::Open);
            npc.path.clear();
            npc.avoidance.clear();
            let text = ron::to_string(&npc).expect("serialize NPC");
            npc = ron::from_str(&text).expect("restore NPC");
        }
        // A solid barrier across the recovery direction prevents outward
        // progress without involving door movement or character detours.
        if blocked.is_some() && tick == 0 {
            physics.add_box(
                DVec3::new(10.0, 1.0, 12.35),
                oxel_core::glam::DQuat::IDENTITY,
                DVec3::new(3.0, 1.0, 0.1),
            );
            // Also block sideways retreats now that recovery can choose
            // a clear outward direction independently of the nav route.
            for x in [9.55, 10.45] {
                physics.add_box(
                    DVec3::new(x, 1.0, 12.8),
                    oxel_core::glam::DQuat::IDENTITY,
                    DVec3::new(0.1, 1.0, 0.4),
                );
            }
        }
        nav.sync_door(link, &door);
        let player = if player_opens.is_some() && (2..302).contains(&tick) {
            previous
                + DVec3::new(
                    -oxel_core::libm::sin(walker.facing),
                    0.0,
                    -oxel_core::libm::cos(walker.facing),
                )
        } else {
            DVec3::new(100.0, 0.0, 100.0)
        };
        if natural.is_some() && approach_tick.is_some_and(|t| tick < t + 120) {
            let direction = npc
                .path
                .iter()
                .skip(npc.waypoint)
                .find(|p| (**p - previous).length() > tuning.arrival_radius)
                .map(|p| (*p - previous).normalize())
                .unwrap_or(DVec3::new(1.0, 0.0, 0.0));
            blocker = Some(crate::movement::Blocker {
                feet: previous + direction * 0.7,
                capsule,
            });
        }
        let blockers: Vec<_> = blocker
            .filter(|_| !crossing_stall && approach_tick.is_some_and(|t| tick < t + 120))
            .into_iter()
            .collect();
        let continuation = natural.map(|_| {
            let saved = ron::to_string(&(npc.clone(), walker, anim, rng.clone()))
                .expect("serialize the crossing");
            let (mut n, mut w, mut a, mut r): (Npc, Walker, AnimState, Rng) =
                ron::from_str(&saved).expect("restore the crossing");
            let result = crate::movement::step_with_doors(
                &mut n,
                &mut w,
                &mut a,
                &schedule,
                &mut r,
                &mut physics,
                &nav,
                &crate::movement::Context {
                    tick: Tick(tick),
                    hour: 12.0,
                    player,
                    blockers: &blockers,
                    doors: &[door],
                },
                &tuning,
                &[crate::movement::KeyedDoor { key, link, door }],
                |_| Some(goal),
                |_| AnimId(0),
            );
            (n, w, a, r, result)
        });
        let result = crate::movement::step_with_doors(
            &mut npc,
            &mut walker,
            &mut anim,
            &schedule,
            &mut rng,
            &mut physics,
            &nav,
            &crate::movement::Context {
                tick: Tick(tick),
                hour: 12.0,
                player,
                blockers: &blockers,
                doors: &[door],
            },
            &tuning,
            &[crate::movement::KeyedDoor { key, link, door }],
            |_| Some(goal),
            |_| AnimId(0),
        );
        if let Some((n, w, a, r, expected)) = continuation {
            assert_eq!(
                (&npc, walker, anim, &rng, result),
                (&n, w, a, &r, expected),
                "continuation tick {tick}"
            );
        }
        let (_, action) = result;
        if let Some(k) = action {
            assert_eq!(k, key);
            door.toggle();
        }
        assert!(npc.blocked_ticks <= blocked_before + 1);
        if crossing_stall
            && progress_before.as_ref().is_some_and(|p| p.crossing)
            && (walker.body.feet - previous).length() < 0.002
        {
            assert_eq!(
                npc.blocked_ticks,
                blocked_before + 1,
                "crossing tick {tick}"
            );
            crossing_waits += 1;
        }
        if natural.is_some()
            && let (Some(before), Some(after)) = (&progress_before, &npc.door_progress)
        {
            if !before.crossing && after.crossing {
                let offset = previous - before.approach;
                assert!(
                    DVec3::new(offset.x, 0.0, offset.z).length() <= tuning.arrival_radius + 1e-6,
                    "off-axis crossing at tick {tick}: {previous:?}, {before:?}"
                );
            }
            if !after.crossing && npc.path.is_empty() && npc.blocked_ticks > 0 {
                invalidated = true;
            }
        }
        if player_opens.is_some() && (3..150).contains(&tick) {
            assert_eq!(npc.state, crate::NpcState::Alarmed);
            assert_eq!(npc.blocked_ticks, blocked_before);
            assert_eq!(npc.destination, Some(goal));
        }
        if let Some(p) = &npc.door_progress {
            saw_approach |= !p.crossing && !p.opened;
            if p.recovering {
                assert_eq!(door.state, DoorState::Closed);
                let a = DVec3::new(
                    previous.x - door.hinge.pos.x,
                    0.0,
                    previous.z - door.hinge.pos.z,
                );
                let delta = walker.body.feet - previous;
                assert!(a.dot(delta) >= -1e-12);
                assert!(action.is_none());
            } else if !p.crossing || door.swinging() {
                let a = DVec3::new(
                    previous.x - door.hinge.pos.x,
                    0.0,
                    previous.z - door.hinge.pos.z,
                );
                let delta = DVec3::new(
                    walker.body.feet.x - previous.x,
                    0.0,
                    walker.body.feet.z - previous.z,
                );
                let t = if delta.length_squared() > 0.0 {
                    (-a.dot(delta) / delta.length_squared()).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                assert!(
                    (a + delta * t).length()
                        >= door.leaf.x + door.leaf.z / 2.0 + capsule.radius + tuning.clearance
                            - 1e-9,
                    "tick {tick}, start {start:?}, swing {swing}, feet {:?}, door {door:?}",
                    walker.body.feet
                );
                saw_swing |= door.swinging();
            }
            // Roundtrip at every phase, including closing. Exact equality
            // catches loss of any persistent progress field.
            let text = ron::to_string(&npc).expect("serialize NPC");
            let loaded: Npc = ron::from_str(&text).expect("restore NPC");
            assert_eq!(loaded, npc);
            npc = loaded;
        }
        saw_close |= door.state == DoorState::Closing;
        let mut characters = vec![walker.envelope()];
        if held {
            characters.push((capsule.into(), DVec3::new(10.5, 0.0, 13.5)));
        }
        physics.step_door_envelopes(key, &mut door, &characters);
    }
    if let Some(fallback) = blocked {
        assert_eq!(door.state, DoorState::Closed);
        assert!(npc.blocked_ticks >= tuning.wait_ticks, "{npc:?}");
        if fallback == crate::movement::Fallback::TurnBack {
            assert_eq!(npc.destination, Some(npc.wander_origin));
            assert!(npc.door_progress.is_none());
        } else {
            assert_eq!(npc.destination, Some(goal));
            assert_eq!(
                npc.door_progress
                    .as_ref()
                    .expect("recovery retains door progress")
                    .recovering,
                start != OUTSIDE
            );
        }
        return;
    }
    if !permission {
        assert_eq!(door.state, DoorState::Closed);
        assert!(npc.path.is_empty());
        assert!(walker.body.feet.z > 17.9);
        return;
    }
    if held {
        assert_eq!(npc.destination, Some(npc.wander_origin));
        assert!(walker.body.feet.z > 17.8);
        assert!(door.open < 1.0);
        return;
    }
    if crossing_stall {
        assert!(barrier && crossing_waits >= tuning.wait_ticks);
        if tuning.fallback == crate::movement::Fallback::TurnBack {
            assert!(npc.door_progress.is_none());
            assert_eq!(npc.destination, Some(npc.wander_origin));
        } else {
            assert!(
                npc.door_progress
                    .as_ref()
                    .expect("waiting to cross retains door progress")
                    .crossing
            );
            assert_eq!(npc.destination, Some(goal));
        }
        return;
    }
    if natural.is_some() && start.x < 6.0 && swing < 0.0 {
        assert!(
            invalidated,
            "natural stall did not invalidate: {start:?} {natural:?}"
        );
    }
    assert!(saw_approach, "{npc:?}, {door:?}");
    let externally_opened =
        player_opens == Some(true) || natural.is_some_and(|(_, _, opens)| opens);
    if !externally_opened {
        assert!(saw_swing && saw_close, "{npc:?}, {door:?}");
    }
    assert!(walker.body.feet.distance(goal) < 0.2, "{walker:?}");
    assert_eq!(
        door.state,
        if externally_opened {
            DoorState::Open
        } else {
            DoorState::Closed
        }
    );
    assert!(npc.door_progress.is_none());
}
