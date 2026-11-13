---
id: WP-0067
title: Move NPCs along their routes in the engine, and step around the player
milestone: M4
lane: life
status: done
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/npc.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, crates/oxel-nav/**, crates/oxel-physics/src/**, crates/oxel-physics/tests/**, games/demo/src/npc.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game gets working NPCs from the engine: given a schedule and anchors, its residents walk their routes with the right gait, pass through open doors, and step around a player or another resident standing in their way, then carry on to where they were going. All of it is deterministic and saves exactly. Today a game has to copy the demo's controller to get any of this.

## Context
- WP-0048 (merged, 0.62.0) added `Schedule` and `Npc` (`crates/oxel-core/src/npc.rs`: schedule lookup, validation, saved routine state), navigation queries and door links. The code that actually moves a resident (follows waypoints, chooses a gait and clip, reacts to the player, plays footsteps) is in the demo game, `games/demo/src/npc.rs`. A game found (2026-11-12) that it can't reuse it, and that the reaction only stops and faces the player: nothing steps around her.
- **Move the controller into the engine.** A reusable NPC step (in `oxel-core` with `oxel-physics` and `oxel-nav`, or wherever the crate graph allows; say where and why) that takes the NPC's walker, schedule state, the navmesh and the game's tuning (gait speeds, arrival radius, reaction radius and what to do on noticing the player) and advances it a tick: plan or re-plan a path to the current destination, follow it, pick gait and clip, and report footstep events. The demo switches to it and keeps its behaviour and goldens (or names each changed golden with why).
- **Avoidance.** When the next stretch of path is blocked by a character capsule (the player or another NPC), steer around it within the walkable area: a deterministic local avoidance (for example sampling a few lateral offsets against the navmesh and capsules, or re-planning with the blocker as a temporary obstacle), never through walls or closed doors, and resume the route. If there is no way round (a doorway she stands in), wait, and after a timeout take a game-set fallback (wait longer, or turn back). Facing the player on noticing her stays as an option.
- **Saves.** Avoidance state is part of the saved NPC state; a save mid-avoidance continues identically.
- This is the path follower WP-0060 (hostile behaviour) should reuse; WP-0060 now depends on it.

## Deliverables
- The engine NPC step with path following, gaits, footsteps, reactions and avoidance; the demo on it.
- Tests, SPEC (the NPC section next to 5.22), README if usage changes.

## Steps
- [x] Move the controller into the engine with a game-facing tuning struct; switch the demo; keep its goldens.
- [x] Add avoidance with wall, door and doorway handling.
- [x] Saves, tests, SPEC.

## Acceptance criteria
1. The demo's residents behave as before on the engine step: the existing WP-0048 tests and goldens pass, or each changed golden is named with why and was inspected.
2. A resident walking down a 4 m wide street passes a stationary player standing in her path, keeps a stated minimum distance from the player's capsule, and reaches her destination (a test checks distance at every tick and arrival).
3. Avoidance never takes a resident through a wall or a closed door; in a doorway the player blocks, she waits and then takes the fallback (tests show both).
4. Two residents walking toward each other in the street pass without overlapping capsules.
5. A save taken mid-avoidance continues identically for 1200 ticks. Runs are identical across two runs and a fresh process.
6. `make lint` and `make test` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Crowds beyond a handful, combat behaviour (WP-0060), dialogue (WP-0049), any game's residents.

## Progress log
- 2026-11-12 21:34 [runner] round 1 started for builder code-hard
- 2026-11-12 21:38 [builder gpt-sol-high] Moved schedule following, gait selection, clip transitions and footstep reporting into oxel-nav with game tuning; recorded pre-extraction positions for regression checks. Added persistent detours and wait state; testing street clearance, opposing walkers and saves next.
- 2026-11-12 21:40 [builder gpt-sol-high] Avoidance street, opposing residents, narrow passage fallbacks, closed door and exact saved-detour tests pass; updated SPEC and README and inspected unchanged NPC golden. Starting required WPO verification.
- 2026-11-12 21:40 [builder gpt-sol-high] Saved avoidance state and 1200-tick replay including fresh-process evidence are implemented; Try it and handoff recorded.
- 2026-11-12 21:42 [builder gpt-sol-high] First verification passed lint and release build but caught an import formatting change made after its fixer ran; rerunning verification to apply the fixer and complete all gates.
- 2026-11-12 21:45 [builder gpt-sol-high] WPO verification passed and set status to review: make lint, make build, formatting and clippy passed. Running make test separately because verification output did not report it; demo NPC regression and golden checks passed.
- 2026-11-12 22:06 [builder gpt-sol-high] Full make test passed with exit 0: all workspace targets and documentation tests completed without failures, including all unchanged demo goldens and the new avoidance tests. WPO verification already passed; package is ready for review.
- 2026-11-12 22:07 [runner] builder session ran on gpt-sol-high
- 2026-11-12 22:07 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 22:07 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 22:12 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 22:12 [runner] review 1 requested changes: R1-F1
- 2026-11-12 22:12 [runner] round 2 started for builder code-hard
- 2026-11-12 22:14 [builder gpt-sol-high] Fixed reproduced overlapping-capsule freeze and added separating-versus-approaching regressions; all 9 navigation and 10 demo NPC tests pass including unchanged golden. Strengthened closed-door detour test and added approved navigation dependency graph entry. Running foreground verification; integration gate owns full make test.
- 2026-11-12 22:16 [runner] builder session ran on gpt-sol-high
- 2026-11-12 22:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 22:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 22:20 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 22:20 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-12 22:12)
The review asks for changes: one blocking defect, which I reproduced. I didn't edit anything in the repository; the only new file is a throwaway test crate in my scratchpad.

**What I ran**
- `cargo test -p oxel-nav npc::tests`: all 6 pass.
- `cargo test -p oxel-demo --lib npc::tests`: all 10 pass, including `scheduled_residents_match_golden` and `recorded_resident_positions`.
- A scratch test (`/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-003ffbaf-d8e05d2f04d8b6a1/d11af6ef-b42f-4a06-bee4-907613ea3231/scratchpad/repro/tests/behind.rs`) that calls the real `oxel_nav::npc::step` with the demo's `Tuning::default()`, a 0.3 × 1.8 capsule and a 4 m floor.

**Where I found nothing**
- **Try it:** both commands exist and pass. `make run` with G (Visit, `games/demo/src/lib.rs:61`) is correct.
- **README:** the change is limited to the feature line.
- **Cargo.lock:** the change follows from the new `oxel-physics` dependency and the `ron` dev-dependency.
- **Determinism:** no `HashMap`, no wall-clock time; the transcendental functions go through `libm`. `sphere_cast` is world-only, so character hit capsules don't interfere.
- **Saves:** `Npc.avoidance` and `blocked_ticks` are `#[serde(default)]`, so older saves still load.
- **Criteria 2, 4 and 5:** the tests do check clearance at every tick, arrival, opposing residents passing, the 1200-tick save continuation, and repeat runs including a fresh process.
- **Criterion 1:** the existing WP-0048 demo tests are unchanged and pass, and the golden is unchanged.
- **Docs:** `Walker::step` has no horizontal momentum, so the "freeze" re-step with an empty stride really does not move her. The SPEC claims I checked match the code.

FINDING R1-F1 BLOCKING crates/oxel-nav/src/npc.rs:334 (with the guard at :233)
  Basis: a defect reproduced on the real code path. I wrote `scratchpad/repro/tests/behind.rs`, which calls `oxel_nav::npc::step` with the demo's `Tuning::default()`. The resident starts at (8, 0.02, 16) and walks to (8, 0.02, 4) along a clear route. The player stands 0.5 m behind her at z = 16.5, outside her facing cone. I ran `cargo test --manifest-path <scratch>/Cargo.toml --test behind -- --nocapture`. The output was `feet after 300 ticks: DVec3(8.000000000000005, 0.019999999979989573, 16.0) state Idle blocked_ticks 300 path 2`: she never moves. In the demo the player walks through resident capsules (walkers don't collide with characters), and `games/demo/src/npc.rs` passes the player as a blocker. So following a resident closely now freezes her for as long as the player stays there. That is a change in demo behaviour that criterion 1 forbids: "The demo's residents behave as before on the engine step". It also goes against the Goal: residents should "step around a player … standing in their way, then carry on".
  Problem: `clear_capsules(feet, ahead, …)` clamps the closest point of the segment to `feet`. Any blocker already within the clearance radius, even one behind her, therefore marks the route ahead as blocked. Every detour also starts at `feet`, so each one fails, and she waits. The swept guard at :233 rejects any movement, even movement straight away from the blocker, for the same reason. Two residents that once end up inside each other's clearance can never separate.
  Fix: count a blocker as blocking only when the movement brings her closer to it below the minimum. For example, reject a segment only if the separation at its closest point is below the minimum and lower than the separation at `feet`. Add a test with a blocker behind her and one overlapping her.

FINDING R1-F2 NON-BLOCKING crates/oxel-nav/src/npc.rs:702
  Basis: criterion 3 says "Avoidance never takes a resident through a wall or a closed door". The door test doesn't actually exercise a detour near the door.
  Problem: the blocker is at z = 12, so the detour points (z = 12.8 and 11.2) never come near the door plane at z = 10. She stops at the door only because of the existing path-level `blocked_door` check. Despite the test's name, nothing invalidates the route and no detour is rejected because of the door. Likewise, the 4 m street detours sit 0.8 m from the centre and never test the walls. Only the 1.4 m passage does that.
  Fix: put the blocker about 0.5 m before the closed door, so the detour's second point lies past it. Assert that the detour is rejected and that she waits. Rename the test to match what it checks.

FINDING R1-F3 NON-BLOCKING crates/oxel-nav/src/npc.rs:368
  Basis: liveness. A detour point she can't quite reach (closer than 0.03 m) is never dropped.
  Problem: `blocked_ticks` is reset to 0 on every tick she follows a detour. If collision or a slope keeps her more than 0.03 m from the detour point while `local_clear` still passes, she can creep on that detour forever, and neither the timeout nor the fallback ever fires.
  Fix: cap how many ticks a detour may run, or count stalled ticks toward `blocked_ticks`.

ORCHESTRATOR: SPEC's "Dependency graph" diagram (SPEC.md:80–93) still leaves out `oxel-nav`. The new edge `oxel-nav -> oxel-physics` is only stated in 5.14. Adding `oxel-nav` to the diagram would keep the crate graph in one place.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-12 22:20)
Review 2 of WP-0067 passes: R1-F1 is fixed, and I found no new blocking problems. I didn't edit any repository file; my scratch test is under `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-003ffbaf-d8e05d2f04d8b6a1/7757aea0-b282-4827-9822-472b72f2412a/scratchpad/repro/`.

**What I ran**
- `cargo test -p oxel-nav npc::tests`: all 9 pass, including the new `overlapping_capsules_reject_approach_but_allow_separation`, `resident_can_separate_from_player_behind_or_overlapping` and `detour_crossing_closed_door_is_rejected`.
- `cargo test -p oxel-demo --lib npc::tests`: all 10 pass, including `scheduled_residents_match_golden` and `recorded_resident_positions`.
- A scratch test calling the real `oxel_nav::npc::step` with the demo's `Tuning::default()` on the 4 m floor from review 1. Its output:
  - Player 0.5 m behind, standing still (the review 1 repro): after 300 ticks she is at `(8.0, 0.02, 8.0)`, state Navigating, blocked 0. She is walking her route. In review 1 she stayed frozen at z = 16.
  - Player following 0.5 m or 0.3 m behind her every tick: she walks on the same way, blocked 0.
  - Player 0.4 m beside her, or standing exactly where she stands: she reaches the goal (z = 4.08), blocked 0.
  - Player 0.4 m away, 70 degrees to one side of ahead: she steps around the player, then turns and faces them (Alarmed). That is the demo's default reaction.
  - Player standing still 3 m ahead: she plans a detour, then stops and faces the player once inside 2.5 m (Alarmed). That is the demo's default reaction.

**Where I found nothing**
- **The fix itself:** the new rule in `clear_capsules` lets a move through only when the closest point of the move is where she starts. So she can step away from a blocker or sideways past it, but never closer. Against a blocker that isn't overlapping her, it changes nothing.
- **Criterion 1:** the demo tests and the golden are unchanged and pass. The demo writes each resident back to the world before the next one's blockers are read (`games/demo/src/npc.rs:283-284`).
- **R1-F2, now covered:** with the blocker at z = 10.5, the second leg of the detour (8.8, 11.3) → (8.8, 9.7) crosses the door at z = 10. The test has no door collider, so only the door check in `local_clear` can reject that leg, which is what it tests.
- **SPEC dependency graph:** the new line `oxel-nav -> oxel-core, oxel-asset, oxel-physics` matches `crates/oxel-nav/Cargo.toml`. `oxel-terrain` is only a dev-dependency there.
- **Determinism and saves:** no change since review 1. The new code adds no `HashMap` and reads no clock.

RULING R1-F1 RESOLVED: `clear_capsules` (`crates/oxel-nav/src/npc.rs:301-310`) now lets through any move whose closest point to the blocker is her starting position. The review 1 repro, run on the current tree, has her walking at z = 8.0 after 300 ticks instead of frozen at z = 16. She also gets away from players following 0.5 m and 0.3 m behind, standing beside her, and standing exactly where she is. The guard test shows a move towards or through an overlapping blocker is still rejected.

FINDING R2-F1 NON-BLOCKING SPEC.md:533
  Basis: changed docs must match the code. SPEC still says detour segments "clear all supplied character capsules" and that each movement "checks the swept horizontal capsule separation", with no exception.
  Problem: since round 2, `clear_capsules` (`crates/oxel-nav/src/npc.rs:306-309`) also lets through a move that is already closer than the minimum to a blocker, as long as the move doesn't bring her closer. A game author reading SPEC would think the minimum separation always holds. It doesn't once the player has walked into a resident.
  Fix: add one sentence: "A resident already inside a blocker's clearance may move only in ways that do not reduce the separation."

FINDING R2-F2 NON-BLOCKING crates/oxel-nav/src/npc.rs:350
  Basis: behaviour quality. A player overlapping her from the side, 70 degrees off her heading, made her step backwards from z 16.0 to 16.62 before she turned to face them.
  Problem: the first detour point is set back from the blocker's centre by the full avoidance radius (0.8 m with the defaults). When the blocker is already next to her, that point lies behind her, so she backs up before going round. Nothing breaks and every criterion still holds, but it looks odd in the demo when the player brushes past her.
  Fix: if her own position is already past `centre - forward * radius`, drop the first detour point or move it forward.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-nav npc::tests
cargo test -p oxel-demo --lib npc::tests
make run
```

The tests check 5 cm minimum capsule separation on a 4 m street, arrival,
opposing residents, blocked narrow passages with both fallback choices, closed
doors, and 1200-tick saved detours including fresh-process repeatability.
In the demo, press G to visit the village: residents follow their routines and
retain the existing stop-and-face reaction. Move away to let them resume.

## Implementation evidence

The controller lives in `oxel-nav::npc`; navigation can depend on physics without
introducing a dependency cycle through core. Games supply their own anchors,
gait clips, movement tuning, blocker capsules and door states; the returned
footstep flag lets each game choose its sound. The demo now calls that step.

Before extraction, `recorded_resident_positions` captured the two residents at
90 ticks: `[2090.7673801107394, 0.004199999755473277, 34.302137892675916]`
and `[2100.5792177354892, 0.00400008873549605, 35.83110863452125]`.
The test now pins those values. The existing `npc-work.png` is unchanged and
was visually inspected. No golden was regenerated.

Avoidance uses deterministic right-then-left local detours checked against the
navmesh, static sweeps, closed door planes and other capsules, followed by a
per-tick swept separation guard. Detour waypoints and blocked tick count are
saved in `Npc`. The tests serialize all persistent movement state mid-detour,
compare every subsequent tick for 1200 ticks, and compare traces from independent
runs and fresh test processes. The narrow passage fixture has physical side
walls and a navmesh eroded for the resident radius.

## Handoff

Round 2: R1-F1 was reproduced by the new default-tuning regression: after
300 ticks the resident remained at z = 16 with a player 0.5 m behind her.
The shared segment guard now permits movement that does not reduce the starting
horizontal separation, allowing an already overlapping resident to escape.
The regression checks behind, overlapping and coincident player positions,
nondecreasing clearance until separation, and arrival. A separate guard test
rejects movement toward or through an overlapping capsule. All nine navigation
NPC tests and all ten demo NPC tests pass; the existing golden is unchanged.
R1-F2 now has a direct steering test with the blocker 0.5 m before the door,
so the detour crosses its plane: closed rejects it and waits, open accepts it.
The coordinator-approved dependency graph entry is added. R1-F3 remains a
non-blocking limitation: detour ticks with no progress have no separate timeout.
Full workspace tests are reserved for the integration gate as instructed.

No version change, commit or review was started; WPO owns those steps.
The engine defaults preserve demo gait speeds, phases, arrival and facing
reaction. Set `Tuning::face_player` to false to pass a player rather than greet
her. Avoidance is deliberately local for a handful of characters; games supply
blockers in stable order and update their positions between resident steps.
