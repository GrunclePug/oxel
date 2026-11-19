---
id: WP-0126
title: Start anchored turns from fresh soles when the last ground pose is stale
milestone: M4
lane: bodies
status: done
depends_on: [WP-0125]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
An anchored stepping turn never starts its feet from a stale ground pose: after a teleport, a load or a long gap in grounding, it starts from soles near the body.

## Context
- Reported 2026-11-18 by a game using the engine (from its review of fast departure turns with `turn_ticks` below the default).
- **The problem:** the anchored turn path (custom durations, retargets and chained pairs; `TurnState::anchored`, `crates/oxel-physics/src/walker.rs` around 345, 405 and 747-752) seeds the feet from the last published ground contacts ("the last published contacts"). It doesn't check that those soles are anywhere near `body.feet`. If the walker was teleported, loaded or not grounded for a while, the previous pose's soles can be far from the body, and the turn starts from stale foot positions.
- **The hardening:** when the previous pose's soles are further than a small, stated distance from where the body's authored soles would be, ignore them and fall back to the authored soles, as a walker with no previous pose does. Pick and justify the distance, for example a fraction of leg length or about 0.25 m at default scale. Scale it with body size.
- **Unchanged:** normal turns, where the previous pose is fresh, are unaffected. The demo's dumps and the pinned turn hashes (`games/demo/tests/headless.rs`) stay byte-identical. WP-0120 to WP-0125's guarantees stay.

## Deliverables
- A staleness check with a stated threshold, tests, and a SPEC note.

## Steps
- [x] Add the staleness check and fall back to authored soles beyond the threshold.
- [x] Test a teleport followed by an immediate fast turn, a load followed by a turn, and a turn after a long airborne or ungrounded gap. Feet must start near the body with no pop; a normal turn must be unchanged.
- [x] Update SPEC "Turning in place"; confirm the pinned dumps; run format, lint and workspace tests.

## Acceptance criteria
1. After a teleport, a load or a long grounding gap, an anchored turn's first foot positions are within the stated distance of the body's authored soles (tests).
2. Turns with a fresh previous pose behave exactly as before, and the pinned turn dumps and demo dumps are unchanged.
3. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Other grounding paths beyond the anchored turn seed.

## Progress log
- 2026-11-19 01:26 [runner] round 1 started for builder code-hard
- 2026-11-19 01:28 [builder gpt-sol-high] Traced anchored seed and first-probe elevation history. Started recording unchanged trajectories across the posed turn matrix and documented the proposed 25 cm body-scaled limit.
- 2026-11-19 01:30 [builder gpt-sol-high] Recorded fresh turn trajectory hash 0xf764d3a4745b8675 across 64 posed cases. The new regression failed before the fix with a 3.55 m sole displacement after teleport. Added the distance guard to both grounding entry points.
- 2026-11-19 01:31 [builder gpt-sol-high] Regressions passed through both probe APIs. Maximum first-sample displacement was 5.45 cm after teleport, a long drop and one stale sole, and 3.54 cm after loading at scale 0.65. The 64-case trajectory hash and pinned gallery dump matched. The headless replay is running.
- 2026-11-19 01:32 [builder gpt-sol-high] Updated SPEC, README and the work-package handoff. The software headless replay matched all 11 pinned turn dumps and five fresh-process frames. Starting WPO verification.
- 2026-11-19 01:33 [builder gpt-sol-high] WPO verification passed workspace lint, scoped lint, rustfmt and ownership checks. The gate deferred the workspace tests, so running them separately before handoff.
- 2026-11-19 01:38 [builder gpt-sol-high] The workspace run reached the demo grounding suite. The stale-pose regression, pinned trajectory matrix and gallery dump passed again.
- 2026-11-19 01:45 [builder gpt-sol-high] The workspace run completed the demo grounding and stair tests and moved on to the software-rendered headless suite.
- 2026-11-19 01:51 [builder gpt-sol-high] The full headless suite passed, including the pinned turning replay. The workspace run has continued to the island golden.
- 2026-11-19 02:00 [builder gpt-sol-high] Workspace verification passed the island golden and the longer stair replays. It is now running the terrain golden tests.
- 2026-11-19 02:07 [builder gpt-sol-high] The standalone make test passed all enabled workspace targets and doctests. Starting the locked release build.
- 2026-11-19 02:08 [builder gpt-sol-high] The locked release build passed in 47.73 seconds. Verification evidence and exact reproduction commands are in the handoff. Ready for review.
- 2026-11-19 02:08 [runner] builder session ran on gpt-sol-high
- 2026-11-19 02:08 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-19 02:08 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-19 02:14 [runner] reviewer session ran on claude-opus-high
- 2026-11-19 02:14 [runner] review 1 requested changes: R1-F1
- 2026-11-19 02:14 [runner] round 2 started for builder code-hard
- 2026-11-19 02:16 [builder gpt-sol-high] Added a first-idle-tick slope replay over walk, run and sprint. Recording the pre-fix first-turn samples before revising the freshness rule.
- 2026-11-19 02:18 [builder gpt-sol-high] Pinned the first-turn samples from the unchanged walker. Round 1 changed the sprint sample hash and raised maximum sole movement from 0.157393 m to 0.306834 m. Switched the guard to the saved body origin and started focused regression checks.
- 2026-11-19 02:20 [builder gpt-sol-high] All four focused tests passed. Both probe APIs recovered after teleport, load and a long drop. The three gait hashes, 64-case turn trajectory and gallery dump matched. Updated the spec, reproduction commands and finding. Running workspace tests and the locked release build.
- 2026-11-19 02:24 [builder gpt-sol-high] The workspace suite passed the new first-idle-tick gait regression.
- 2026-11-19 02:30 [builder gpt-sol-high] The workspace suite entered the software-rendered headless tests.
- 2026-11-19 02:32 [builder gpt-sol-high] The software headless turn replay passed its pinned dumps and fresh-process frame comparisons.
- 2026-11-19 02:39 [builder gpt-sol-high] The workspace suite reached the saved stair replays.
- 2026-11-19 02:45 [builder gpt-sol-high] The workspace suite reached the terrain tests.
- 2026-11-19 02:54 [builder gpt-sol-high] The workspace test targets and doctests passed. The locked release build started.
- 2026-11-19 02:54 [builder gpt-sol-high] The locked release build passed in 27.24 seconds. Recorded workspace test and headless replay results in the handoff. Running the final WPO verification.
- 2026-11-19 02:55 [runner] builder session ran on gpt-sol-high
- 2026-11-19 02:55 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-19 02:55 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-19 02:59 [runner] reviewer session ran on claude-opus-high
- 2026-11-19 02:59 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-19 02:14)
No ledger findings were open, so there are no rulings.

FINDING R1-F1 BLOCKING crates/oxel-physics/src/walker.rs:233 (with the check at crates/oxel-physics/src/walker.rs:876-893)
  Basis: Acceptance criterion 2, "Turns with a fresh previous pose behave exactly as before, and the pinned turn dumps and demo dumps are unchanged." I reproduced the defect on the real code path with the real data. I ran a scratch copy of the tree, outside the repository, with a test `games/demo/tests/zz_probe.rs`. It uses the demo's `oxel_demo::BODY`, its `sole_markers::SOLES` and `walker_anim`. It sprints on a 20° slope from tick 40, releases movement at tick `stop`, calls `request_turn(facing ± 60°)` on that same tick, and calls `probe_animation_ground` every tick with the previous tick's pose. The command was `cargo test --manifest-path <copy>/Cargo.toml -p oxel-demo --test zz_probe -- --nocapture`. The previous pose comes from the tick before, so it is fresh, but its published sprint-stance soles are 0.294 m from the authored soles. The guard discards it. I measured the largest first-tick world sole jump against the last published pose on the WP tree and then on 37343a3's `walker.rs`:
  - With this change, `turn_ticks` 10, ±60°: 0.3068 m (stop 133 / 116), and 0.2543 m at the other stop.
  - Before the change, same cases: 0.1574 m and 0.1237 m.
  - Every anchored combination in the run changed (60° or −60° at 10 or 60 ticks, and 90° at 10 ticks).
  - 90° at 60 ticks is not anchored. It stayed identical, at 0.1220 / 0.1197 m.

  At walk speed the worst seed distance was 0.202 m, so the guard did not fire there. The limit is only 5 cm above a walk stride and below a sprint or run stride.
  Problem: 0.25 m covers the idle quarter-turn stance but not the stance of a moving gait. A turn that starts on the first idle tick after a run or sprint gets the authored-sole fallback on a fresh pose. The planted foot then pops about 0.3 m instead of staying anchored, which is the exact pop the WP's Goal is meant to remove. SPEC's new sentence, "leaves room for the ordinary quarter-turn stance and terrain correction", is true only for idle starts. The 64-case hash and the pinned dumps all start turns from settled idle feet, so they don't cover this.
  Fix: Detect staleness from the pose's own history, not from the distance to the idle stance. For example, check whether `pose.origin` or `pose.elevation` differs from `body.feet` by more than one tick's maximum body motion. Or use a body-relative reach bound, such as horizontal distance from `body.feet` beyond leg length, that a moving gait can't exceed. Add a fresh-pose regression for a turn on the first idle tick after walk, run and sprint on the slope.

Where I found nothing:
- **Determinism:** the check uses glam rotations and `distance_squared`, with no std transcendental functions and no hashing.
- **Retargets and chained pairs:** the check runs only while `anchors.is_none()`. Every new `TurnState` from a retarget or continuation clears `anchors`, so the check runs at each new pair's first probe. The 64-case trajectory hash covers retargets and continuations, and the hash test passes.
- **Stale-pose handling:** when `probe_animation_ground_lod` discards a stale pose, its `clear_grounding()` call leaves the same state as passing `None`. The equality assertion in the stale-pose test checks this.
- **Scaling and docs:** the limit scales with `scale`. The README and SPEC text match the code, apart from the claim covered by R1-F1.
- **Try it:** both commands exist. The first passed: 3 tests, 0 failed. `grounding_turns_repeat_in_fresh_processes` exists at `games/demo/tests/headless.rs:204`; I did not run it.
- **Lint:** `make lint` passed.
- **Repository:** `git status` shows only the WP's own five files. I made no changes in the repository.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-19 02:59)
RULING R1-F1 RESOLVED: The guard now compares the saved `pose.origin` with `body.feet` (`crates/oxel-physics/src/walker.rs:868-890`). It no longer measures sole distance from the idle stance. I copied 37343a3 into the scratchpad, outside the repository, and replaced only `games/demo/tests/grounding.rs` with the WP's version. Then I ran `cargo test --manifest-path <copy>/Cargo.toml -p oxel-demo --test grounding -- anchored_turns_keep_fresh_gait_contacts anchored_turns_discard_stale_ground_poses posed_turns_keep_planted_feet_in_place --nocapture`. On the unchanged walker:
- Walk printed `0xec62d10e73511e7b`, Run `0xbbe4dfc6b5e78383` and Sprint `0xb00276d922a6b605` (max movement 0.157393 m). These are the pinned values.
- `posed_turns_keep_planted_feet_in_place` passed, so the 64-case hash `0xf764d3a4745b8675` is the base trajectory.
- `anchored_turns_discard_stale_ground_poses` failed with "teleport: sole moved 3.5515946378238534 m".

On the WP tree the same tests and `gallery_simulation_keeps_the_pinned_dump` pass (4 passed, 0 failed). So fresh sprint, run and walk stops are now byte-identical to before the change, and the regression R1-F1 asked for is in place. The test fails without the fix and passes with it.

FINDING R2-F1 NON-BLOCKING crates/oxel-physics/src/walker.rs:880
  Basis: The allowance scales with body size, but per-tick travel does not. `Gaits` speeds are absolute m/s (walk 1.6, run 3.5, sprint 6.0, `walker.rs:97-105`), and `scale` only enters through the grounding request. At unit scale the margin is 0.25 m against 0.10 m of sprint travel per tick. A body at scale 0.4 or below on the default sprint has an allowance of 0.10 m or less. A game gait faster than 15 m/s at unit scale exceeds 0.25 m per tick. In either case a turn on the first idle tick after the gait would treat a fresh pose as stale, and the planted foot would pop by the full stride, which is R1-F1's defect again. I didn't reproduce this, because no current caller combines those scales and speeds, so it isn't blocking.
  Problem: The staleness limit is tied to body scale only, not to how far the body can legitimately move in the one tick between the previous publish and the turn's first probe.
  Fix: Widen the limit by the body's last-tick displacement (for example `limit = 0.25 * scale + horizontal speed * TICK_DT`), or state the scale and speed range the limit is valid for in SPEC.

FINDING R2-F2 NON-BLOCKING games/demo/tests/grounding.rs:653
  Basis: Test strength for acceptance criterion 1 ("a load").
  Problem: The "load" case moves the body only 0.20 m vertically at scale 0.65 (limit 0.1625 m). That is barely past the limit, and only on one axis. It shows the save round trip keeps the check working. It doesn't cover a load placing the body somewhere unrelated to the saved contacts, the way the teleport case does.
  Fix: Optionally add a horizontal offset to the load case, or a second load case with a large offset.

Where I found nothing:
- **Determinism:** The check is a `distance_squared` on DVec3 against a constant. It adds no transcendental functions, hashing or wall-clock reads.
- **Scale validation:** The LOD path validates `request.scale` before calling `anchored_turn_history` (`walker.rs:627-650`). `probe_ground` still checks scale before the guard. `probe_ground_with_history` is private and is reached only after one of these checks.
- **History after a discard:** The ground transition (`from: previous`) and the lowering seed (`previous.map_or(0.0, …)`) both see the filtered pose, so a discard behaves like passing `None`. The test asserts the two give equal output.
- **Callers:** The demo player (`games/demo/src/lib.rs:1470`) and the islander (`island.rs:225, 361`) probe every tick. A LOD-skipped history can't make a fresh pose look stale.
- **Docs:** The SPEC and README text match the code: body-origin comparison, 0.25 m at unit scale, scaled with the body. The claim "exceeds two ticks of the default sprint's travel" holds (6 m/s ÷ 60 = 0.10 m per tick). The README change is limited to this feature.
- **Try it:** Both commands exist. The first passed (4 tests). `grounding_turns_repeat_in_fresh_processes` is at `games/demo/tests/headless.rs:204`; I didn't run it.
- **Lint:** `make lint` passed.
- **Repository:** `git status` shows only the WP's five files. I removed my scratch copy and made no changes in the repository.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-demo --test grounding -- anchored_turns_keep_fresh_gait_contacts anchored_turns_discard_stale_ground_poses posed_turns_keep_planted_feet_in_place gallery_simulation_keeps_the_pinned_dump --nocapture
cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes
```

The stale-pose test prints the maximum first-tick sole distance from the authored stance after teleport, load and a long ungrounded gap. The gait test prints the first-turn hashes and maximum sole movement after walk, run and sprint. The remaining tests check the 64-case turn trajectory hash, the pinned gallery dump and the 11 pinned turn dumps. The headless replay also compares five rendered frames between fresh processes.

## Handoff

At the first probe of an anchored pair, a previous pose is stale when its saved body origin is more than 25 cm per unit of body scale from the current position. The allowance exceeds two ticks of default sprint travel at unit scale and leaves room for ground support correction. Both grounding entry points discard stale contact history and start the pair from the authored soles.

The three fresh-gait hashes came from `37343a3` before the change. Eighteen turns began on the first idle tick after walk, run or sprint on the 20-degree slope. Round one changed the sprint hash from `0xb00276d922a6b605` to `0x4de6e3c094276fe8` and increased the largest first-tick sole movement from 0.157393 m to 0.306834 m. The origin check matches all three baseline hashes. The 64-case turn trajectory hash `0xf764d3a4745b8675` and the pinned gallery dump also match.

Before the fix, the teleport case displaced one sole by 3.551595 m. The largest first-tick distance from the authored stance across both probe APIs was 0.054494 m after teleport or a long drop and 0.035421 m after loading at scale 0.65. Each animation-grounding result matched the first sample with no previous pose. Staleness is based on the pose origin, so the earlier synthetic case with only one edited sole was removed.

`make test` passed all enabled workspace targets and doctests. The software Vulkan replay matched all 11 pinned turn dumps and reproduced five frames byte for byte across fresh processes. `make build` passed the locked release build in 27.24 seconds.
