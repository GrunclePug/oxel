---
id: WP-0122
title: Keep chained turns going on a boundary re-aim and scale short re-aims to their arc
milestone: M4
lane: bodies
status: done
depends_on: [WP-0121]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A stepping turn re-aimed on any tick ends at the newest aim, whatever tick the aim changed on. A short re-aim takes time in proportion to the arc it covers, not a full step pair.

## Context
- Non-blocking findings from WP-0121's review (2026-11-18), all in `crates/oxel-physics/src/walker.rs`. Read WP-0121's Review and Handoff and SPEC "Turning in place" first.
- **R1-F1 (fix):** between chained pairs, after `finish` sets `tick == duration` with the target not yet reached, a new aim less than 45 degrees from the current heading sets `turn.target = self.facing` and drops the continuation.
  - Example: a 0→130-degree turn whose aim moves to 131 degrees on exactly the tick pair 1 ends at 90 degrees stops at 90 degrees, 41 degrees short. The same request one tick earlier or later reaches 131 degrees.
  - The demo's Turn key (`games/demo/src/lib.rs` around 1454) can trigger it.
  - The fix: when a continuation is pending at the boundary, treat an aim ahead in the chain's direction like the mid-pair rules. An aim behind the current heading at the boundary continues the chain like a mid-pair reversal; only an aim inside the small-angle deadband (R1-F3) clears it.
- **R1-F4 (fix):** a retarget inside the remaining arc always takes the full `turn.duration`. At 60 ticks, 45→60 degrees takes 60 more ticks, and the default pair's heading velocity drops from about 1.5 degrees per tick to zero at the retarget.
  - Scale the retarget pair's ticks by the arc it covers (relative to a quarter turn), with a sensible floor, and keep heading and feet continuous.
  - Short, responsive turns are what a game using the engine asked for.
- **R1-F3 (fix):** mid-pair, an aim within 1e-10 rad of the current heading clears the turn, but one 0.01 degrees away starts a full two-step pair with full swing lift. Treat aims below a small angle (state it) as the current heading. Alternatively, let a tiny retarget finish only the swing foot's half.
- **R1-F2 (settle):** two `request_turn` calls in the same tick give order-dependent results. A small reversal followed by another aim can freeze the walker, while that aim alone would turn it. For a pending retarget that replaced an in-progress pair, evaluate the latest aim with the mid-pair rules and clear only when it matches the current heading, so the result depends only on the latest aim. Update SPEC, and the test that currently pins the order-dependent behaviour.
- **Unchanged:** the demo's default turns and pinned turn dumps (`games/demo/tests/headless.rs`, `grounding_turns_repeat_in_fresh_processes`), unless a change is named and explained. WP-0120's and WP-0121's guarantees stay: planted feet, easing, `turn_ticks` scaling and `Walker::is_turning()`.

**Re-evaluation note (2026-11-18).** Both reviews found that the boundary handled a reversal differently from the adjacent ticks. Round 2 fixed the final heading, but `apply_turn_aim` still sends a boundary reversal to `finish` as an ordinary continuation. The reviewer measured 4, 60 and 4 ticks for a re-aim to 89 degrees around the first boundary of a 130-degree turn at 60 ticks per quarter. The Goal and Context support R2-F1. The boundary regression needs to measure elapsed ticks as well as final heading.

- Resolve the latest aim against the last simulated pair before constructing its replacement or continuation. Apply the same reversal rule during a pair and at a boundary with a continuation pending. At either phase, a shortest arc under 0.1 degrees cancels. For an accepted aim, a shortest arc with the opposite sign to the pair's signed angle is a reversal. Once the final aim has been reached, starting another turn requires at least 45 degrees.
- Route both reversal cases through the same retarget path. The next pair covers at most 90 degrees. Let its arc fraction be `min(abs(shortest_arc_degrees), 90) / 90`. Its duration is `max(4, round(captured_quarter_turn_ticks * arc_fraction))`, and its added swing lift scales by the same fraction within the existing terrain limits. Start the reversal with zero heading tangent and seed it from the last published world contacts. Continue with the current swing foot, which at the boundary is the foot that just finished the second half of the pair. Keep the other foot planted through the first half of the retarget.
- An accepted aim in the same direction at a pending boundary queues an ordinary pair at the captured duration. During a pair, a same-direction aim inside the remaining arc still retargets with arc scaling and the existing heading-speed carry. Aims beyond the endpoint queue an ordinary pair. Repeating the current target preserves the existing trajectory.
- Exercise both turn directions at 10, 15 and 60 ticks per quarter. From a 130-degree turn, re-aim to 50 degrees one tick before, at and one tick after the first pair ends. Assert both the final aim and the number of ticks until `is_turning()` clears. The expected counts in that order are `(4, 4, 5)`, `(6, 7, 7)` and `(26, 27, 27)` because the arc is measured from the heading on the request tick. A re-aim to 89 degrees takes four ticks at all three offsets. Retain the 131-degree continuation and 0.01-degree cancellation checks.

## Deliverables
- Boundary re-aims that keep chaining, arc-scaled re-aim duration, tiny-aim suppression, order-independent same-tick requests, tests and SPEC text.

## Steps
- [x] Implement R1-F1, R1-F4, R1-F3 and R1-F2 as described in Context.
- [x] Test each case at 10, 15 and 60 ticks per quarter turn: re-aim on the boundary tick, short re-aim timing and heading velocity continuity, a 0.01-degree aim, and two same-tick request orders.
- [x] Update SPEC "Turning in place"; confirm the pinned turn dumps; run format, lint and workspace tests.
- [x] Extend the boundary regression to check the exact tick counts in the re-evaluation note and reproduce R2-F1 on the round 2 code.
- [x] Share reversal routing across the boundary, then check the focused turn tests and the existing posed grounding bounds with a boundary reversal.
- [x] Update SPEC "Turning in place" for the boundary rule, confirm the pinned default replay, and rerun formatting, lint and workspace tests.

## Acceptance criteria
1. The R1-F1 example ends at 131 degrees whichever tick the aim changes on (test).
2. A 45→60-degree re-aim at 60 ticks per quarter takes about a sixth of a pair, not a full pair, with no heading-velocity jump beyond the stated bound (test).
3. A 0.01-degree aim starts no step pair; two same-tick requests give the same result as the last one alone (tests).
4. The pinned default turn dumps are unchanged, or any change is named and explained. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Turning while walking; new animations.

## Progress log
- 2026-11-18 06:08 [runner] round 1 started for builder code-hard
- 2026-11-18 06:11 [builder gpt-sol-high] Added boundary, retarget timing and velocity, and same-tick request regressions. Running them against the unchanged walker before implementing the fixes.
- 2026-11-18 06:12 [builder gpt-sol-high] Implemented boundary continuation, latest-aim resolution, a 0.1-degree deadband and arc-scaled retargets seeded with the previous heading speed. All three new targeted regressions failed against the unchanged walker.
- 2026-11-18 06:16 [builder gpt-sol-high] Focused physics tests passed. The four-tick re-aim exceeded the posed bone-motion limit at 165.248 mm, so the retarget now also scales added foot lift by its arc. Rechecking the posed limits and pinned hashes.
- 2026-11-18 06:17 [builder gpt-sol-high] All 18 focused physics tests and all 40 posed cases passed. The 60-tick setup retargets in 10 ticks and changes heading speed from 1.500 to 1.635 degrees per tick. Checking the default replay and a headless re-aim capture next.
- 2026-11-18 06:18 [builder gpt-sol-high] Updated the spec and README, inspected the software-rendered boundary and short re-aim frames, and passed the fresh-process replay with its existing pin values. Running WPO verification for formatting, lint, and workspace tests.
- 2026-11-18 06:58 [builder gpt-sol-high] WPO verify passed formatting and lint and set the package to review. The separate make test run exited 0 for all workspace targets and doctests, including all 19 enabled grounding tests and all 12 headless tests.
- 2026-11-18 06:59 [runner] builder session ran on gpt-sol-high
- 2026-11-18 06:59 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 06:59 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 07:05 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 07:05 [runner] review 1 requested changes: R1-F1
- 2026-11-18 07:05 [runner] round 2 started for builder code-hard
- 2026-11-18 07:07 [builder gpt-sol-high] Extended the boundary regression with short and long reversals and a 0.01-degree cancellation. Checking that round 1 code fails the reversal before applying the fix.
- 2026-11-18 07:07 [builder gpt-sol-high] Round 1 reproduced the boundary reversal failure at tick 10. The pending chain now takes either direction above the deadband, and SPEC and the work package Context reflect the coordinator ruling. Running focused turn tests.
- 2026-11-18 07:08 [builder gpt-sol-high] The expanded regression passes after the fix. The focused run caught an old test expecting a 10-degree boundary reversal to cancel, so that case now uses a 0.01-degree reversal. Rerunning the focused tests and the pinned replay.
- 2026-11-18 07:09 [builder gpt-sol-high] All 18 focused turn tests pass. Recorded the R1-F1 fix. The pinned lavapipe replay is running and the round verification is next.
- 2026-11-18 07:10 [builder gpt-sol-high] The pinned headless replay passed with the original hashes. WPO verify passed lint, formatting and scoped clippy and set the package to review. Running workspace tests and the release build separately.
- 2026-11-18 07:15 [builder gpt-sol-high] The workspace run passed the demo unit tests and the posed-turn, saved-turn and turn-golden tests. The remaining grounding tests and later workspace targets are still running.
- 2026-11-18 07:21 [builder gpt-sol-high] The workspace grounding suites passed, including the slope turn and cancellation checks. The 12 headless integration tests are now running.
- 2026-11-18 07:26 [builder gpt-sol-high] All 12 workspace headless integration tests passed in 270.88 seconds, including both turn replay checks. The workspace test run has moved on to the later demo targets.
- 2026-11-18 07:35 [builder gpt-sol-high] The stair integration suite finished with 14 passed and 8 ignored. Workspace tests have reached the demo terrain suite.
- 2026-11-18 07:45 [builder gpt-sol-high] Round 2 make test exited 0 for all workspace targets and doctests. make build also exited 0, finishing the release build in 29.41 seconds. WPO verify passed and the package remains in review.
- 2026-11-18 07:45 [runner] builder session ran on gpt-sol-high
- 2026-11-18 07:45 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 07:45 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 07:48 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 07:48 [runner] review 2 requested changes: R2-F1
- 2026-11-18 07:48 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-18 07:51 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-18 07:51 [runner] re-evaluation decided revise
- 2026-11-18 07:51 [runner] round 3 started for builder code-hard
- 2026-11-18 07:53 [builder gpt-sol-high] Added exact reversal timing and final heading assertions at all three offsets. Running the new regression against round 2 before changing the walker.
- 2026-11-18 07:53 [builder gpt-sol-high] Reproduced R2-F1 on round 2. The negative 130-to-50-degree reversal at tick 10 took 10 ticks, versus the expected four. Implementing the shared reversal path.
- 2026-11-18 07:55 [builder gpt-sol-high] All 18 focused physics tests and 46 posed cases passed. The new boundary cases peaked at 5.841 mm of planted drift and 117.751 mm of bone motion per tick. The spec and README now describe the shared reversal rule. Starting the release build and workspace tests.
- 2026-11-18 07:56 [builder gpt-sol-high] The release build passed in 26.83 seconds. Inspected the lavapipe boundary reversal frames and confirmed the dump reached the new heading on retarget tick 27. Recorded the R2-F1 fix. Workspace tests are running.
- 2026-11-18 08:04 [builder gpt-sol-high] Workspace demo unit, foliage, posed turn, saved turn and turn golden checks have passed. The grounding integration suite is still running.
- 2026-11-18 08:07 [builder gpt-sol-high] Workspace grounding suites passed. The pinned default turn replay matched 11 RON hashes and all five PNGs across fresh processes. The remaining workspace integration tests are running.
- 2026-11-18 08:18 [builder gpt-sol-high] All 12 headless integration tests passed in 271.19 seconds. Island, jump, recording and save-session suites passed. The workspace run is in the stair integration suite.
- 2026-11-18 08:21 [builder gpt-sol-high] The stair suite finished in 350.63 seconds with 14 passed and eight ignored. The workspace run has reached terrain.
- 2026-11-18 08:29 [builder gpt-sol-high] Updated the spec and confirmed the pinned replay. make build and make test exited 0, including workspace doctests. Running the WPO formatting, lint and ownership gate.
- 2026-11-18 08:31 [runner] builder session ran on gpt-sol-high
- 2026-11-18 08:31 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 08:31 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 08:36 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 08:36 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-18 07:51)
Revised WP-0122 after both reviews found inconsistent reversal behavior at the step-pair boundary. Round 2 fixed the final heading, but the reviewer measured 4, 60, and 4 ticks for the same re-aim just before, at, and after the boundary. The revised work package requires a shared arc-scaled reversal path and exact timing regressions at 10, 15, and 60 ticks per quarter turn. [WP-0122](/home/grunclepug/code/.worktrees/oxel/t3-53666f3b-5ab7cf78ab567dc3/docs/plan/wp/WP-0122-turn-reaim-follow-ups.md:32)

Verified that the edit only adds the Context note and follow-up steps. `git diff --check` reports two pre-existing trailing-whitespace lines in the review transcript.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-18 07:05)
The ledger has no open findings, so there are no rulings.

**Commands I ran, with results:**
- `cargo test -p oxel-physics --lib turn`: 18 passed.
- `cargo test --release -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture`: passed. Peak planted drift was 5.841 mm and the per-tick motion figures stayed under the limit, matching the Handoff. I added `--release`; otherwise this is the Try it command.
- `cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes`: passed. The pinned hashes are unchanged.
- A scratch binary outside the repo, depending on `oxel-physics` by path, drove the public `Walker` API (it is the reproduction below).

**Checked with no problem found:**
- **Same-tick requests (R1-F2):** `pending_aim` resolves the latest aim against the last simulated step. Repeating the existing aim keeps the trajectory, and a save taken while an aim is pending replays exactly.
- **Retarget curve:** the eased curve with the carried-over heading speed stays monotone for any tangent in [0, 3] and ends with zero speed, so it can't overshoot.
- **Retarget duration (R1-F4):** the arc-scaled duration and the four-tick floor match SPEC.
- **0.1-degree deadband (R1-F3):** it also keeps the tangent division away from zero.
- **Saves:** older saves load, because the new fields default to `None`.
- **Determinism:** no `HashMap`, wall-clock time or std transcendental functions were added.
- **Grounding test bound:** the pop limit for a restarted turn went from 0.5 to 1.5. That follows from carrying the heading speed forward instead of restarting from zero.
- **Acceptance criteria:**
  - Criterion 1: the ±130→131 case is tested at duration−1, duration and duration+1.
  - Criterion 2: at 60 ticks the re-aim takes 10 ticks, with speed going from 1.500 to 1.635 degrees per tick against the 0.2 bound.
  - Criterion 3: met.
  - Criterion 4: the pinned dumps are unchanged.
- **Try it:** all three commands exist and pass.
- **README:** the change only covers the stepping-turn feature.

FINDING R1-F1 BLOCKING crates/oxel-physics/src/walker.rs:342
  Basis: I reproduced the defect on the real code path. The scratch binary calls `Walker::request_turn` and `step` on a flat floor, at 10 and 60 ticks per quarter turn. It starts a turn to 130 degrees, re-aims to 0 degrees after N steps, then steps until `is_turning()` is false:
  - 60 ticks per quarter, N=59 (facing 88.50): final 0.00 deg.
  - N=60 (facing 90.00): final 90.00 deg.
  - N=61 (facing 90.67): final 0.00 deg.
  - 10 ticks per quarter gives the same pattern: 0.00, then 90.00, then 0.00.
  - A re-aim to 60 degrees gives 60.00, then 90.00, then 60.00.

  The demo can produce this input. Its Turn key calls `request_turn(rig.yaw() + look)`, which can point in any direction. The WP Goal says: "A stepping turn re-aimed on any tick ends at the newest aim, whatever tick the aim changed on."
  Problem:
  - When a continuation is pending at the boundary, `accepts_aim` only accepts aims in the chain's direction. `apply_turn_aim` then sets `target = facing`, so any reversal is dropped and the walker stops 90 degrees from the aim.
  - The 0-degree case is a regression from WP-0121. The old code was `turn.target = if starts_pair { target } else { self.facing }`, which honoured any aim of 45 degrees or more there.
  - This is R1-F1's boundary inconsistency again, in the opposite direction. `turn_reaims_continue_on_either_side_of_a_pair_boundary` only tests aims ahead of the chain, so it doesn't catch it.
  Fix: in the boundary branch, accept any aim at least `TURN_AIM_DEADBAND` away in either direction, so the chain builds its next pair from the current heading toward the aim. Add a boundary reversal case, such as 130 to 0 and 130 to 60, at 10, 15 and 60 ticks to the boundary test. Change SPEC's "A new aim behind the current heading or inside that deadband ends it" to match.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:301
  Basis: `~/code/rust/CLAUDE.md` says to "Avoid `as` casts that can truncate or wrap: use `From`, `TryFrom`, or a checked method." The f64-to-u32 cast here saturates and is bounded by the quarter-turn ticks, so it is safe in practice.
  Problem: the cast uses `as` where the project's rule asks for a checked conversion.
  Fix: compute the count with a checked conversion, for example `u32::try_from` on the rounded value. Alternatively, keep integer arithmetic on the arc's ratio to a quarter turn.

ORCHESTRATOR: The WP Context says of boundary re-aims to "Clear only for an aim at, or behind, the current heading," but the Goal requires the newest aim on any tick. A builder could veto R1-F1 as `contradicts-wp` by citing that Context line. Please make the Context agree with the Goal: aims behind the current heading at the boundary should continue the chain like mid-pair reversals, and only aims inside the deadband should clear it.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-18 07:48)
Review 2 of WP-0122 requests changes. The R1-F1 fix works, but the same boundary-tick inconsistency now shows up in how long a reversal takes.

**Commands I ran, with results:**
- `cargo test -p oxel-physics --lib turn`: 18 passed.
- I built a scratch crate in the scratchpad that depends on `oxel-physics` by path and uses only the public `Walker` API on a flat floor. It turns to 130 degrees, re-aims after N steps, then steps until `is_turning()` is false. It ran at 10, 15 and 60 ticks per quarter turn, with N = duration−1, duration and duration+1, and re-aims to 0, 50, 85, 89, 91 and 131 degrees. Every run ended exactly at the new aim.

**Checked with no problem found:**
- **Boundary deadband:** `accepts_aim` (walker.rs:254) uses the 0.1-degree deadband for a pending chain in either direction. Once the target is reached it still needs 45 degrees.
- **Cancel at the boundary:** `apply_turn_aim` sets `target = facing` for an aim inside the deadband, and `finish` then ends the turn cleanly.
- **New tests:** the boundary test covers ±131, 60 and 0 degrees, plus the 0.01-degree cancel, at all three durations. The cancel test's switch from a 10-degree to a −0.01-degree boundary case follows from the new rule.
- **SPEC and Handoff:** both match the code for where a boundary re-aim ends.
- **WP Context:** it now matches the Goal.
- **R1-F2 (the `as` cast):** non-blocking, and still at walker.rs:382. It is not re-raised.

RULING R1-F1 RESOLVED: walker.rs:254 accepts boundary aims in either direction outside the deadband. My scratch run of the original example, 130 degrees re-aimed to 0 or 60 degrees at N = duration−1, duration and duration+1, now ends at 0.000 or 60.000 degrees on every tick at 10, 15 and 60 ticks per quarter turn. The ±131 case ends at 131.000 degrees. The new test at walker.rs:3231 covers these cases and passes.

FINDING R2-F1 BLOCKING crates/oxel-physics/src/walker.rs:435
  Basis: I reproduced the defect on the real code path with the scratch crate described above (`cargo run --release --manifest-path <scratchpad>/repro/Cargo.toml`). It turns to 130 degrees, re-aims after N steps, and counts steps until `is_turning()` is false:
  - 60 ticks per quarter, re-aim to 89 degrees: N=59 takes 4 ticks, N=60 takes 60 ticks, N=61 takes 4 ticks.
  - 60 ticks per quarter, re-aim to 50 degrees: 26, then 60, then 27 ticks.
  - 10 ticks per quarter, re-aim to 50 degrees: 4, then 10, then 5 ticks.
  - 15 ticks per quarter, re-aim to 50 degrees: 6, then 15, then 7 ticks.

  The WP Goal says: "A stepping turn re-aimed on any tick ends at the newest aim, whatever tick the aim changed on. A short re-aim takes time in proportion to the arc it covers, not a full step pair." The Context's R1-F1 fix says: "An aim behind the current heading at the boundary continues the chain like a mid-pair reversal". A mid-pair reversal is an arc-scaled retarget.
  Problem:
  - On the boundary tick, a reversal only sets `turn.target` (walker.rs:435). `finish` then builds an ordinary chained pair at the full quarter-turn duration (walker.rs:1170).
  - So a 1-degree reversal takes a full 60-tick pair with full 0.08 m swing lift on exactly one tick. The ticks on either side take 4 ticks with arc-scaled lift.
  - It is the same boundary inconsistency R1-F1 fixed for the end heading, now in timing.
  - No test catches it: `turn_reaims_continue_on_either_side_of_a_pair_boundary` checks only the final heading.

  Fix: send a boundary aim that opposes the completed pair's direction through the same retarget path as a mid-pair reversal: arc-scaled ticks, zero tangent and the right swing foot. Aims ahead still queue a full pair, as mid-pair rules do. Extend the boundary test to assert the tick count at N = duration−1, duration and duration+1 for a short reversal, such as 89 or 50 degrees. Update SPEC's "Between chained pairs, an aim outside that deadband starts the next pair…" to match.

VERDICT: CHANGES_REQUESTED
### Review 3, round 3 (claude-opus-high for review, 2026-11-18 08:36)
RULING R2-F1 RESOLVED: in `apply_turn_aim` (walker.rs:434–440), a pending boundary aim whose shortest arc runs against `turn.angle` now goes through `TurnState::retarget`. That gives it arc-scaled ticks, no heading tangent (the tangent is only carried when `delta * self.angle > 0`) and the foot that just finished the second half swinging first (`progress() == 1.0`). I checked it with a scratch crate in my scratchpad that uses only the public `Walker` API. It depends on `oxel-physics` by path, uses the workspace `Cargo.lock`, and runs with `cargo test --release --manifest-path …/repro/Cargo.toml`. Each run is a fresh flat floor: turn to ±130 or 180 degrees, re-aim after N = d−1, d and d+1 steps, then count steps until `is_turning()` clears.
- At d = 60, a re-aim to 89 degrees takes 4/4/4 ticks; it was 4/60/4 before this round.
- 50 degrees takes 26/27/27 at d = 60, 4/4/5 at d = 10 and 6/7/7 at d = 15, in both directions. These are the counts the re-evaluation asked for.
- From 180 degrees, a re-aim to 60 takes 19/20/21 ticks at d = 60.
- Every run ended exactly on the new aim.

**Commands I ran, with results:**
- `cargo test -p oxel-physics --lib turn`: 18 passed.
- `cargo test --release -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture`: passed, 46 cases. In the three new boundary-reversal cases the peak planted drift was 5.841 mm and the peak motion was 117.751 mm per tick. Both match the Handoff.
- `cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes`: passed. The pinned hashes are unchanged.
- `cargo clippy -p oxel-physics -p oxel-demo --all-targets --locked -- -D warnings`: clean.
- The scratch crate described above.

**Checked with no problem found:**
- **Same-direction aims at the boundary:** they still queue an ordinary pair at the full quarter-turn duration (`quarter_turn_ticks.unwrap_or(duration)` in `finish`), as the Context requires.
- **Foot selection:** the grounding test's planted foot (`at * 2 >= duration` gives foot 1 first) matches the swing-foot rule at the boundary. The left foot stays anchored across the boundary.
- **SPEC "Turning in place", the README line and the `request_turn` and `is_turning` docs:** each claim matches the code. This covers deadband cancellation, the reversal route at the boundary, the four-tick floor, arc-scaled lift, the zero reversal tangent, the tangent cap of 3, seeding from published contacts and the 45-degree threshold after the final aim is reached.
- **Determinism and saves:** nothing new that is non-deterministic. The new fields are optional and default to `None`, so older saves still load.
- **Try it:** all three commands exist and pass.
- **Acceptance criteria 1 to 4:** all met.
- **R1-F2 (the `as` cast at walker.rs:200):** already settled as non-blocking, so I have not raised it again.
- **The 358-degree "velocity" in the scratch output for −100-degree aims:** this is the existing 360-degree wrap when `facing` snaps to `step.target` on the final tick. It predates this WP and is not a new problem.

FINDING R3-F1 NON-BLOCKING crates/oxel-physics/src/walker.rs:438
  Basis: the WP Goal says "A short re-aim takes time in proportion to the arc it covers, not a full step pair." The Context requires the opposite here ("An accepted aim in the same direction at a pending boundary queues an ordinary pair at the captured duration", "Aims beyond the endpoint queue an ordinary pair"), and so does SPEC's chaining rule ("including a final remainder below the initial threshold"). The code follows the WP, so this does not block. The scratch crate shows timing that still jumps around the boundary for aims just past the pair's endpoint:
  - 130 to 91 degrees at d = 60: 61/60/4 ticks (11/10/4 at d = 10). The 60-tick pair turns at 0.02 degrees per tick with full 0.08 m lift.
  - 130 to 131 degrees at d = 60: 61/60/119 ticks.
  - A reversal from 130 to 0 degrees at d = 60: 59/60/120 ticks. At d+1 the retarget is capped at 90 degrees, so it leaves a 0.67-degree remainder that then takes a full 60-tick pair.
  Problem: a re-aim of a degree or less can take a full quarter-turn pair or double the turn time, depending on which tick it lands on.
  Fix: a follow-up could arc-scale both same-direction boundary pairs and chained remainder pairs after a retarget. This needs the Context and SPEC changed first.

ORCHESTRATOR: The WP Goal ("A short re-aim takes time in proportion to the arc it covers, not a full step pair") conflicts with the Context and SPEC rules that same-direction aims at or past the endpoint, and remainder pairs after a capped retarget, use the full captured duration. R3-F1 measures this. Please decide whether a follow-up WP should arc-scale those pairs, with a matching SPEC change.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-physics --lib turn -- --nocapture
cargo test --release -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture
cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes
```

At 10, 15 and 60 ticks per quarter turn, the physics tests re-aim a 130-degree turn in both directions on the ticks before, at and after the pair boundary. They assert the exact final heading and elapsed ticks for reversals to 50 and 89 degrees. They also check continuations to 131 degrees, reversals to 60 and 0 degrees, same-tick request order and cancellation within 0.01 degrees of the current heading. The timing test prints the heading speed before and after each short re-aim. The posed test prints drift and motion on flat ground and a 20-degree slope, and the headless test checks the original replay hashes.

## Handoff

A queued continuation accepts a new aim in either direction at the boundary. A same-direction aim queues an ordinary pair. A reversal uses the same retarget path as a reversal during a pair. It starts from the last published contacts with zero heading tangent and lets the foot that completed the second half swing first. An aim less than 0.1 degrees from the current heading ends the chain. The last request in a tick is resolved against the previous simulation step. Requests can be saved before that step and replayed exactly.

The timing regression failed on round 2 code at the 10-tick boundary, where a reversal to −50 degrees took 10 ticks. The fixed code reaches 50 degrees in 4/4/5, 6/7/7 and 26/27/27 ticks at quarter-turn settings of 10, 15 and 60, respectively, measuring before, at and after the boundary. A reversal to 89 degrees takes four ticks at every offset. The test checks both turn directions.

Retargets round the arc-proportional duration to the nearest tick with a four-tick minimum. The 45-to-60-degree re-aim at 60 ticks per quarter finishes in 10 ticks, with heading speed changing from 1.500 to 1.635 degrees per tick at the retarget, within the 0.200-degree-per-tick bound. At 10 and 15 ticks per quarter, the four-tick retargets measure 13.320 to 8.672 and 8.827 to 8.011 degrees per tick, respectively. Chained pairs still use the captured quarter-turn duration.

All 18 focused tests and 46 posed cases passed. The six new boundary reversal cases measured up to 117.751 mm of bone motion per tick and 5.841 mm of planted drift, with sole error rounding to 0.000 mm. Across the full posed test the maxima were 137.351 mm per tick for bone motion and 5.841 mm for planted drift.

The default lavapipe replay matched all 11 pinned RON hashes and reproduced all five PNGs in fresh processes. A separate lavapipe capture of the demo Turn input showed the 130-degree turn pivot back from 90 degrees toward the new 49.96-degree aim. The dump reached that aim on the 27th retarget tick.

`make build` and `make test` both exited 0. The workspace run passed all enabled targets and doctests.
