---
id: WP-0048
title: Add NPCs with daily schedules, navigation and gaits
milestone: M4
lane: life
status: done
depends_on: [WP-0047]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/npc.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Create autonomous non-player characters (NPCs) that follow daily schedules tied to simulation time, navigate along navmesh paths using the physics walker and gait animations, idle at designated activities, and maintain deterministic state across saves.

## Context
- Builds on WP-0009 (gaits and stamina), WP-0012 (`oxel anims` gait cycles), WP-0032 (`oxel-nav`), WP-0035 (skinned bodies), WP-0046 (doors/interiors), and WP-0047 (modular buildings).
- SPEC 13 M4 outline: "NPC AI and navmesh".
- **Schedules**:
  - Daily routine defined in RON: time-of-day slots (hour 0-24, matching `Sky` simulation clock from 5.7).
  - Activities: `TravelTo(destination)`, `Work(activity_anchor)`, `Sleep(bed_entity)`, `Wander(radius)`.
  - At scheduled hours, NPC initiates navigation to the target location.
- **Navigation & Movement**:
  - Requests paths from `oxel-nav` (WP-0032) to target destinations.
  - Follows paths using `Walker` (5.13): steers toward waypoints, switches gait (walk or run if late), avoids walking into walls or closed doors (WP-0046).
  - Animation: `AnimState` crossfades between walk/run cycles and idle/action poses.
- **Reactions & Awareness**:
  - Simple state machine: `Idle`, `Navigating`, `Interacting`, `Alarmed` (stops and looks at player if approached).
  - Simple spatial awareness: sight cone (facing + distance check), reacts to player proximity by facing the player.
- **Determinism & Saves**:
  - Schedule progress, current path index, destination, and reaction state are serialized in saves and dumps.
  - Replaying an input script with active NPCs yields byte-identical state dumps.

## Deliverables
- `Npc` and `Schedule` components in `oxel-core`.
- Steering controller executing `oxel-nav` paths via `Walker`.
- Schedule evaluation system synced with the simulation clock.
- NPC state serialization in `save` registry and dumps.
- Demo town with scheduled NPCs walking between buildings and work spots.
- Headless golden and determinism tests.
- SPEC 5.14 and 13 updates.

## Steps
- [x] Implement `Schedule` data structure and time-based activity evaluation.
- [x] Implement path-following steering controller driving `Walker` along `oxel-nav` paths.
- [x] Hook path following into gait selection and animation crossfading.
- [x] Implement NPC idle behaviors and player awareness facing reactions.
- [x] Register NPC components in save and dump systems.
- [x] Build demo schedule test scene and verify replay determinism.

## Acceptance criteria
1. NPCs transition activities at designated simulation hours, walking along navmesh paths to their target destinations.
2. Movement uses the walker capsule and plays footstep-synced walk and run animations.
3. NPCs smoothly navigate through doorways and around building corners without getting stuck.
4. Saving during an NPC's walk and loading continues the walk seamlessly along the same path.
5. Dumps record NPC positions and schedule states identically across runs.
6. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-demo --no-default-features --lib
make test
make build
```

## Out of scope
- Complex squad combat tactics or flocking boids.
- Branching dialogue (handled in WP-0049).

## Progress log
- 2026-11-11 21:57 [runner] round 1 started for builder code-hard
- 2026-11-11 22:00 [builder gpt-sol-high] Added validated repeating schedules and serializable NPC progress; integrated village residents with navmesh queries, walker gaits, crossfades, footsteps, saves and dumps; testing navigation next
- 2026-11-11 22:01 [builder gpt-sol-high] Schedule selection and demo integration compile; correcting focused test failures before adding golden evidence
- 2026-11-11 22:04 [builder gpt-sol-high] Paused at user request. Done: added core Schedule Activity Slot Npc NpcState with hour validation and midnight selection; demo RON routines, activity anchors, two residents, navmesh bake from placed geometry, walker steering and late run selection, awareness pause and resume, crossfades, footsteps, registry saves and dumps, snapshots and door capsule clearance. Focused tests passed before latest edits: residents_reach_work_and_save_mid_walk_replays_exactly and awareness_pauses_path_then_resumes_and_lateness_selects_run, 2 passed in 3.59s, including 1200 ticks of exact mid-walk save continuation and arrival at work. Half done: added closed-door waiting predicate and test, authored-cycle footstep timing, advancing village sky, client guard for golden test; these latest changes need focused reruns. New npc-work golden generation passed on lavapipe, 1 test in 7.81s, image not yet visually inspected. Targeted village golden refresh was already running when pause arrived. Next: inspect generated golden, finish or diagnose village refresh, run focused closed-door and all NPC tests including no-default-features; inspect gait and footstep synchronization and clock alignment; update SPEC 5.14 and 13 plus README; fill Try it and Handoff with evidence, log completed steps accurately, run WPO verify. SPEC README and Handoff remain untouched; no formatter lint workspace tests release build or WPO verify run. No commits version bumps or workers. Status remains in_progress; step 2 was ticked on initial integration compile before the final doorway test, so its latest changes still require validation.
- 2026-11-11 22:04 [builder gpt-sol-high] Pause cleanup: stopped the in-flight targeted village golden refresh by its exact process IDs so it cannot continue changing evidence after handoff. It had not reported a result; treat village goldens as unverified and rerun the targeted refresh. The separate npc-work golden test completed successfully. No delegated workers exist. Repository edits are left in place, with the render test guarded by the client feature; latest source still needs compilation and verification.
- 2026-11-11 22:04 [runner] builder session ran on gpt-sol-high
- 2026-11-11 22:04 [runner] paused at the orchestrator's request after its gpt-sol-high session; round not counted; status in_progress
- 2026-11-12 17:28 [runner] round 1 started for builder code-hard
- 2026-11-12 17:29 [runner] recovery report: the runner stopped while it was writing; 11 files written, 0 deleted since 21:57; 2 of 5 Verify commands fail
- 2026-11-12 17:32 [builder gpt-sol-high] Fixed doorway voxelization and synchronized door links; focused doorway corner and gait phase tests pass; refreshing village evidence next
- 2026-11-12 17:35 [builder gpt-sol-high] Verified awareness pause and resume, corner traversal and clip phase footsteps; save continuation compares exact dumps over 1200 ticks; added tick-driven activity and bounded wander checks
- 2026-11-12 17:35 [builder gpt-sol-high] Registered schedule progress, resident walkers, animation phases and anchors in saves and dumps; exact mid-walk continuation and activity roundtrips pass
- 2026-11-12 17:36 [builder gpt-sol-high] Observer NPC golden rendered and inspected: both residents visible walking beside the halls; Try it and Handoff plus README and SPEC updates are written; waiting for targeted village render comparison to finish
- 2026-11-12 17:36 [builder gpt-sol-high] NPC golden and targeted village replay render comparison pass on lavapipe; inspected affected images; all implementation steps complete, running full gate including workspace tests and release build
- 2026-11-12 17:38 [builder gpt-sol-high] WPO verify passed and set status review: simulation-only demo tests, release build, rustfmt and workspace Clippy pass; gate defers make test as a workspace command so running it explicitly for acceptance evidence
- 2026-11-12 17:58 [builder gpt-sol-high] Completed explicit make test: all workspace unit integration golden determinism crawl and documentation tests pass, exit 0; optional report and benchmark tests remain ignored by the harness. WPO verify passed, release build and workspace Clippy pass, goldens inspected, ready for review
- 2026-11-12 17:58 [runner] builder session ran on gpt-sol-high
- 2026-11-12 17:58 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 17:58 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 18:10 [runner] settled a reviewer session that outlived its runner (claude-opus-high): ok
- 2026-11-12 18:10 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-12 18:10 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 18:10 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 18:27 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 18:27 [runner] review 1 requested changes: R1-F1
- 2026-11-12 18:27 [runner] round 2 started for builder code-hard
- 2026-11-12 18:29 [builder claude-opus-medium] Per-resident anchors and travel points, VillageClock resource from the scene sky started on first visit, lateness reset on return, stride field and nested Makefile removed; npc tests 9 pass; checking village goldens next
- 2026-11-12 18:36 [builder claude-opus-medium] Answered R1-F1; village goldens refreshed from this tree lavapipe render after the VillageClock change (originals differ 233 and 251 px from sun shading); SPEC 5.14 and README describe the VillageClock resource; running verify
- 2026-11-12 18:37 [runner] builder session ran on claude-opus-medium
- 2026-11-12 18:37 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 18:37 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-12 18:41 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-12 18:41 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-12 18:27)
The review of WP-0048 asks for changes. The one blocking problem: both residents share a single work anchor and a single bed anchor, so they end up standing inside each other.

**Checked and correct:**
- **Try it command:** `cargo test -p oxel-demo --lib npc::tests` passes, 7 tests in 8.65s, including the `npc-work` golden on lavapipe.
- **Footsteps:** `walk.ron` is 48 ticks and `run.ron` is 40 ticks, two steps each, so the 24- and 20-tick footstep phases match the clips.
- **Awareness cone:** a dot product of at least 0.5 is a 120° cone, as SPEC 5.14 says.
- **Determinism:** NPCs step in sorted key order, `blocked_door` and `leaf_touches` don't depend on order, wander uses `sim.rng` with libm trig, and the navmesh is rebuilt the same way on load (doors always baked closed).
- **Cargo.lock:** the `ron` line follows from `games/demo/Cargo.toml`.
- **README:** the change only covers the new feature.
- **Goldens:** `village-420.png` looks the same as before apart from the sky shift. `npc-work.png` shows both residents walking by the halls.

I couldn't check whether residents actually reach the bed anchor: a headless run to 21:00 renders every tick and was too slow, so I stopped it. By tick 6000 (17:00) both residents had switched to wandering, as scheduled.

FINDING R1-F1 BLOCKING games/demo/src/npc.rs:33
  Basis: defect reproduced on the real code path and real data. I ran `target/release/oxel-demo headless --script <scratch>/npc.input.ron --adapter software --dumps 1400` with Visit at tick 10, then idle. At tick 1400 both `Npc` entries are `state: Interacting, destination: Some((2092.0, 0.0, 38.0))`, and the `Resident` feet are (2091.972, 0.02, 37.917) and (2092.026, 0.02, 37.927). They stand 5.5 cm apart with a 0.3 m capsule radius each. The test `residents_reach_work_and_save_mid_walk_replays_exactly` asserts the same thing: both residents within 0.25 m of one anchor.
  Problem: `spawn` makes one work `Anchor` and one bed `Anchor`, and both residents get `schedule.clone()`. Walkers don't collide with each other, so through every Work and Sleep slot (8:00–17:00 and 21:00–06:00) the two women are drawn on top of each other.
  Fix: give each resident its own work and bed anchors (spawn an anchor pair per resident, or offset them), and assert in the arrival test that the residents end up at least two capsule radii apart.

FINDING R1-F2 NON-BLOCKING games/demo/src/npc.rs:11
  Basis: SPEC 5.7 says "A game keeps its clock as a resource"; `village.ron` says `hour: 15.5, day_minutes: 24.0`.
  Problem: `npc::hour` hard-codes 15.5 and a 24-minute day, measured from tick 0 of the whole game. `village_environment` calls `Sky::at(npc::hour(..), sky)`, so the scene's `hour` and `day_minutes` are ignored and editing them does nothing. The village clock also runs from game start, not from the first visit like the yard's `Clock`. A player who spends 6 minutes in the gallery before pressing G arrives at about 21:30, with residents heading to bed. That contradicts Try it ("walk toward the halls and idle at work anchors") and the README line "The village clock starts at 15:30".
  Fix: compute the hour from the scene's `SkyData` (hour + elapsed × 24 / (day_minutes × 60)) and keep it as a clock resource started on the first visit, as the yard does.

FINDING R1-F3 NON-BLOCKING games/demo/src/npc.rs:288 (`walk_held` / `npc.started`)
  Basis: the WP says "run if late"; matters for behaviour after returning to the village.
  Problem: "late" means 600 ticks since the slot was first selected, not late relative to the schedule. `started` isn't reset while residents are frozen away from the village. If the player leaves mid-route and comes back during the same slot, a resident still navigating runs at once.
  Fix: measure lateness from when navigation (re)started, or from expected arrival against the next slot's hour.

FINDING R1-F4 NON-BLOCKING games/demo/src/npc.rs:509
  Basis: test gaps against criteria 1 and 3.
  Problem: `clock_drives_all_activities_and_wander_save` only checks which slot is selected. No test shows residents reaching the bed anchor or the `TravelTo` point. Doorway traversal is tested only on a made-up `TravelTo` route through a door the test forces open; no real routine goes through a door.
  Fix: add a sim-only test that sets the tick to 21:00 and to 06:00 and steps until each resident is within 0.25 m of her bed or travel target.

FINDING R1-F5 NON-BLOCKING games/demo/Makefile:1
  Basis: project CLAUDE.md: "Golden images render on lavapipe (`AdapterChoice::Software`), compared with tolerance; CI's renders are the reference (`make golden-ci`)."
  Problem: a new nested Makefile re-blesses goldens locally with `OXEL_BLESS=1`. Neither the root Makefile nor the README mentions it, and `village-420.png` and `village-470.png` were blessed locally rather than from CI's renders.
  Fix: drop the nested Makefile and refresh goldens through the root `make golden` / `make golden-ci` workflow.

FINDING R1-F6 NON-BLOCKING games/demo/src/npc.rs:24
  Basis: dead state in saves and dumps.
  Problem: `Resident.stride` is added to and reset but never read; footsteps follow the clip phase. It still sits in every save and dump.
  Fix: remove the field, or use it.

ORCHESTRATOR: the new SPEC 5.14 text ("The village sky and schedules share the tick-derived solar hour") conflicts with SPEC 5.7's "A game keeps its clock as a resource, so the hour is in the dump". The user should either approve the tick-derived hour as a spec change or have the village use a `Clock` resource (R1-F2).

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (gpt-sol-xhigh for review, 2026-11-12 18:41)
RULING R1-F1 RESOLVED: Each resident now receives separate work and bed anchors and a travel target, 2 m apart. Passing arrival tests assert at least two capsule radii of separation at all three destinations.

No new findings in schedules, navigation, door handling, gait timing, clock persistence, save continuation, determinism, or documentation and dependency scope. Visually inspected all three affected goldens.

Validation:

- `cargo test -p oxel-demo --lib npc::tests`: 9 passed.
- Simulation-only NPC tests: 8 passed.
- Core schedule test: 1 passed.
- `git diff --check aa8ab49fdb57`: passed.

The runner reported full verification passed; I did not repeat the workspace suite or release build. No files edited.

VERDICT: PASS

## Try it

```sh
make run ARGS=play
```

Press G to visit the village. Look east of the cottage: two residents walk toward the halls and idle side by side, each at her own work anchor. Approach one from the front to make her stop and face you; leave her range to let her resume. The village clock starts at 15:30 on your first visit and advances one day per 24 real minutes while you are there; at 17:00 residents wander, at 21:00 they head to their own beds, at 06:00 they travel and at 08:00 they return to work.

```sh
cargo test -p oxel-demo --lib npc::tests
```

This also checks that residents reach their own work spots, beds and travel points apart from each other, that the village clock follows the scene sky and stands still while away, door waiting and traversal, routes around cottage corners, clip-timed footsteps, daily boundaries and exact mid-walk save continuation, and renders the observer view against `games/demo/tests/golden/npc-work.png` on lavapipe.

## Handoff

Recovered the existing schedule/controller integration and fixed the failing doorway case. The 5 cm cottage floor needs 2.5 cm navmesh height cells; closed door geometry and synchronized off-mesh links now gate routes. NPC capsules also participate in door swing clearance. Wander sampling now stays within its declared radius rather than sampling a whole neighboring polygon. Footsteps exclude the initial clip frame and follow alternating foot phases. The observer golden omits the player viewmodel.

Core `Schedule`/`Npc` components and demo `Resident`/activity anchors are registered for saves and dumps. Routines retain slot, destination, route index and reaction; residents retain walker, animation and footstep state. Focused checks cover arrival at work, 1200 ticks of byte-identical continuation from a mid-walk save, awareness pause/resume, late running with eight-tick crossfade, corner traversal, closed/open doorway traversal, both gait footstep phases and all daily activity boundaries including midnight. Headless village integration compares two fresh processes and a mid-door save/load. README and SPEC 5.14/13 describe the implementation.

Round 2 (review 1): R1-F1 each resident now spawns her own work and bed anchors and travel point, 2 m apart (`games/demo/src/npc.rs`, `RESIDENTS`); the arrival test asserts two capsule radii of separation, and a new test drives the clock to 21:00 and 06:00 and checks both reach their own bed and travel point (R1-F4). R1-F2 and the coordinator decision: the hour comes from a `VillageClock` resource started from the scene `SkyData` on the first visit and stepped by `day_minutes` only while at the village; it is saved and dumped, and SPEC 5.14 now says the sky and schedules both read it. R1-F3 lateness restarts on return to the village (`npc::resume`). R1-F5 nested Makefile removed. R1-F6 `Resident.stride` removed.

Scope notes: work and sleep idle at anchors; there are no dedicated action animations. Residents update while the village is active and select the current hour on return. No new dependencies, version bump, commits or review workers. Verification results are recorded by the WPO gate below.
