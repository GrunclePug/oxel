---
id: WP-0120
title: Let games set how long a stepping turn takes, retarget it cleanly and know when it ends
milestone: M4
lane: bodies
status: done
depends_on: [WP-0113]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/tests/**, crates/oxel-anim/**, crates/oxel-core/src/anim_state.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game chooses how long a stepping turn in place takes. A turn re-aimed mid-way past its start heading does the right thing, and the game can tell exactly when a turn has finished or been cancelled. The demo's current behaviour is unchanged by default.

## Context
- **Requested 2026-11-16 by a game using the engine.** Its character turns on the spot before walking off a large heading change. At today's fixed duration a 180-degree turn takes 2 s, which reads as unresponsive. It wants about 0.3–0.5 s for 180 degrees, roughly 10–15 ticks per quarter turn.
- **Today's code** (`crates/oxel-physics/src/walker.rs`):
  - `request_turn` (around 249) starts a `TurnState` when the heading change is at least 45 degrees. It clamps `angle` to plus or minus 90 degrees from `from`.
  - `finish` (around 927-930) ends a turn at a fixed `t.tick >= 60`, so every quarter turn takes 1 s. A 180-degree turn is two quarters.
  - A `request_turn` during a turn only overwrites `turn.target`. The clamped `angle` stays, so reversing direction still completes toward the old heading.
  - `walker.turning` is `Option<TurnState>`.
- **1. Configurable duration:** add a per-walker turn duration in ticks per quarter turn, on `Gaits` or a walker tuning field (choose and justify). It defaults to 60, so the demo, its dumps and its goldens are unchanged.
  - The foot-plant phases, sole targets, stance lowering and the turn's clip timing scale with it, using the turn grounding from WP-0057, WP-0082 and WP-0105 and keeping its reserves.
  - The turn must still ease and plant correctly at short durations: test 10, 15, 30 and 60 ticks.
  - Saves keep the duration in effect. A save with no stored duration loads as 60.
- **2. Retargeting across the start:** define and implement what happens when `request_turn` is called mid-turn with a target on the other side of the start heading, so the player reverses. The choice is either retargeting the turn smoothly (recomputing `angle` from the current eased heading, with feet staying planted) or cancelling it cleanly and starting a new one. Pick one, document it in SPEC, and test it: no pop in feet or heading, and the final facing equals the newest target.
- **3. End signal:** confirm `walker.turning.is_some()` as the supported way for a game to know a turn is in progress, or add a small explicit query or step result if that is cleaner. Document it in SPEC. Test that it clears exactly on the tick the turn finishes or is cancelled.
- The demo keeps 60 ticks, and dumps and goldens stay byte-identical. Determinism rules apply.

## Deliverables
- Configurable turn duration, defined retarget behaviour, a documented end signal, tests, and SPEC text for the walker turn.

## Steps
- [x] Add the turn duration setting with a default of 60, and scale the turn's phases, sole targets and timing by it. Keep saves compatible.
- [x] Implement and test the retarget-across-the-start behaviour.
- [x] Confirm or add the end-of-turn signal, and test it.
- [x] Test 10/15/30/60-tick turns for easing, planted feet and exact final facing. Confirm the demo's dumps and goldens are byte-identical. Update SPEC and docs, and run format, lint and workspace tests.

## Acceptance criteria
1. A walker's turn duration is configurable, with a default of 60 ticks per quarter turn. Turns of 10, 15, 30 and 60 ticks per quarter ease without a pop, keep the planted feet within the existing turn grounding bounds and end exactly at the target heading (tests).
2. Retargeting past the start heading follows the documented rule, with no heading or foot pop, and ends at the newest target (test).
3. The game-facing signal for "turn in progress" is documented and clears exactly on the finish or cancel tick (test).
4. The demo's dumps and goldens are byte-identical, and older saves load. `make lint` and `make test` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Turning while walking (this WP covers turns in place); new turn animations.

## Progress log
- 2026-11-18 02:15 [runner] round 1 started for builder code-hard
- 2026-11-18 02:20 [builder gpt-sol-high] Captured unchanged demo replay and implemented saved pair timing, reversal and completion query. Now measuring posed contact and heading bounds.
- 2026-11-18 02:26 [builder gpt-sol-high] Implemented per-walker timing and verified exact continuation from a pre-change mid-turn save.
- 2026-11-18 02:26 [builder gpt-sol-high] Verified eased reversal with posed contacts in both foot phases on flat ground and slopes.
- 2026-11-18 02:26 [builder gpt-sol-high] Documented the completion query and added finishing and cancellation assertions.
- 2026-11-18 02:28 [builder gpt-sol-high] WPO verify passed formatting, lint and release build and moved the WP to review. The scoped runner did not report make test, so the full workspace suite is running directly.
- 2026-11-18 02:38 [builder gpt-sol-high] The focused cancellation test caught a one-tick delay when camera blend reached first person. Fixed cancellation on the actual mode transition and stopped the superseded workspace test run.
- 2026-11-18 02:38 [builder gpt-sol-high] All 11 focused physics tests passed after the camera cancellation fix. The full posed duration matrix passed again with the recorded maxima. Restarted make test against the final sources.
- 2026-11-18 02:55 [builder gpt-sol-high] Final-code workspace run passed all 19 enabled grounding integration tests and all 12 headless tests, including the recorded turn dumps and default goldens. Later suites are still running.
- 2026-11-18 03:14 [builder gpt-sol-high] Final make test exited zero for all workspace targets and doctests. Recorded measured contact and replay evidence in the handoff and started final WPO verification.
- 2026-11-18 03:16 [runner] builder session ran on gpt-sol-high
- 2026-11-18 03:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 03:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 03:21 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 03:21 [runner] review 1 requested changes: R1-F1
- 2026-11-18 03:21 [runner] round 2 started for builder code-hard
- 2026-11-18 03:23 [builder gpt-sol-high] Reproduced the long arc and pending request defects with focused regressions. Patched retargeting to use the shortest signed arc and documented reversal and pending replacement.
- 2026-11-18 03:26 [builder gpt-sol-high] All 13 focused turn tests passed, along with the posed matrix and pinned default headless replay. Recorded the fix for R1-F1 and updated Try it and Handoff. Starting WPO verification.
- 2026-11-18 03:27 [runner] builder session ran on gpt-sol-high
- 2026-11-18 03:27 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 03:27 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 03:31 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 03:31 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-18 03:21)
WP-0120 review 1 needs changes. One blocking defect: a mid-turn reversal to a far heading on the other side turns the walker the long way round. Everything else checked out, apart from three minor non-blocking findings.

**What I ran:**
- `cargo test -p oxel-physics --lib turn`: 11 passed.
- Both Try-it commands exist and pass. `posed_turns_keep_planted_feet_in_place` printed the drift and motion numbers the handoff gives (5.841 mm, 117.751 mm/tick). `grounding_turns_repeat_in_fresh_processes` passed in 39.6 s.
- A small throwaway program in the scratchpad that calls `request_turn` and `step` through the crate's public API. It reproduces the blocking defect. No repository file was changed.

**No findings in:**
- The default 60-tick path matches the old heading formula and foot phases.
- Saves: the new fields are skipped at their defaults, and old saves load at 60.
- `is_turning()` clears on the finish tick and on the movement, support-loss and first-person cancel ticks, and the tests assert this.
- Determinism: only `libm` maths, no hash maps, no `as` casts.
- The README line only describes this WP's feature, and `Cargo.lock` is unchanged.
- The reference files under `crates/oxel-physics/tests/support/` that build `TurnState` declare their own copy, so the new private fields don't affect them.

FINDING R1-F1 BLOCKING crates/oxel-physics/src/walker.rs:350
  Basis: a defect reproduced on the real code path. Command: a scratch binary calling the public `Walker::request_turn` and `Walker::step` on a flat floor, run with `cargo run --manifest-path <scratchpad>/probe/Cargo.toml --target-dir <scratchpad>/probe/target`. It starts a 0→90° turn, then makes a second request mid-pair. Output:
  - 60 ticks, second request −150° at 67.5° facing: total rotation 285°, final −150, finished tick 225. The short way from 67.5° is +142.5°.
  - 60 ticks, second request −180° at 67.5°: 315° travelled, finished tick 225. The same heading requested as +180° gives 180° travelled, finished tick 120.
  - 15 ticks, second request −143° at 74.21°: 291.4° travelled, finished tick 56.
  The old code (finish the pair, then chain the short way) would have turned 210° for the −150 case.
  Problem: the reversal computes `delta = from_start - (self.facing - turn.from)` without wrapping. Once the target is more than 180° from the current facing in the reversed direction, the walker turns the long way round. Opposite-sign spellings of the same heading (−180 and +180) also behave differently. The demo passes any camera yaw to `request_turn`, so a player who turns to face behind on the other side mid-turn hits this. This misses the WP Goal's "does the right thing". The tests only reverse to −10°, so they never reach this case.
  Fix: wrap with `turn_delta(self.facing, target)`. Restart the pair only when that wrapped delta points against `turn.angle`; otherwise keep turning and queue the target. Update the SPEC sentence to match, and add a reversal test with a far target (e.g. −150° at the 45-tick point) that asserts the turn takes the short way.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:345
  Basis: inconsistent behaviour. If a game calls `request_turn` twice before a step, the second call goes through the reversal branch because `tick == 0`. That starts a pair even below the 45° threshold. Example: `request_turn(90°)` then `request_turn(-10°)` gives a 10° stepping pair, while a lone `request_turn(-10°)` doesn't turn at all. At the default duration it also swaps the first swing foot and switches to the eased heading path.
  Problem: two requests in one tick don't act like the latest request alone.
  Fix: when `turn.tick == 0`, drop the pending turn and handle the new request like a fresh `request_turn`.

FINDING R1-F3 NON-BLOCKING SPEC.md:467
  Basis: accuracy of the documentation. SPEC says "Custom durations ease body heading over the pair ... The default retains its original heading and contact timing." After a reversal, `swing_right_first` is set, so `anchored()` is true even at 60 ticks. That pair and every pair chained after it use the eased heading and the captured contacts.
  Problem: the default-duration behaviour after a reversal isn't what the SPEC describes.
  Fix: say that reversed pairs, and the pairs chained after them, use the eased, captured-contact path at any duration.

FINDING R1-F4 NON-BLOCKING SPEC.md:468
  Basis: the WP Context names "reversing direction still completes toward the old heading" as the problem. A same-side target behind the current facing still does that. Example: 0→90° at 67.5°, request 10° → the walker continues to 90°, then turns back 80° (170° travelled, finishes at tick 120). This is documented ("Other targets queue"), so it doesn't block, but the player sees the walker overshoot.
  Problem: half of the "player reverses" case still overshoots.
  Fix: R1-F1's fix (decide reversal from the wrapped delta to the current facing) also covers this.

ORCHESTRATOR: `grounding_turns_repeat_in_fresh_processes` now pins FNV hashes of the turning script's dumps at base `7a90cac`. Any later WP that legitimately changes those dumps must update the hashes. Consider making that explicit in the dump-update procedure.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-18 03:31)
WP-0120 review 2 passes. R1-F1 is fixed, nothing is blocking, and I'm raising two minor non-blocking findings.

**What I ran:**
- `cargo test -p oxel-physics --lib turn`: 13 passed, including the new `turn_retargets_follow_the_short_arc_from_the_current_heading` and `turn_requests_before_the_first_step_use_only_the_latest_heading`.
- `cargo test -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture`: passed. Planted drift was at most 5.841 mm, motion at most 117.751 mm/tick and sole error 0.000 mm. These match the handoff.
- `cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes`: passed in 41.9 s, so the pinned pre-change dump hashes still match.
- A throwaway program in the scratchpad that calls the public `Walker::request_turn`, `step` and `is_turning` on a flat floor. No repository file was changed. Results:
  - **Reversal during a chained second pair** (0→180°, request 20° at 135°): ends at 20°, travels 250° (the short arc), finishes at tick 210.
  - **Reverse, then re-aim forward** (request −10° at 45°, then 60° at 40.9°): ends at 60°, travels 68.1°.
  - **Reversal on the second-to-last tick** of a pair (request −90° at 88.5°): ends at −90°, travels 267°.
  - **10-tick reversal in the second pair** (request −30° at 109.44°): ends at −30°, travels 248.9°.
  - **No heading jumps:** across all cases the heading never moved more than 1.5× the pair's peak eased rate in one tick.

**No findings in:**
- The default 60-tick path: chained pairs keep `swing_right_first: None` and the linear heading, and the dumps are byte-identical by hash.
- Saves: old saves load at 60.
- The end of a turn: `is_turning()` clears on the tick a turn finishes and on the tick it is cancelled.
- Determinism: only `libm` maths, no hash maps or `as` casts.
- `README.md` and `Cargo.lock`: the README line describes only this feature, and `Cargo.lock` is unchanged.
- Try it: all three commands exist and show the work.
- R1-F2, R1-F3 and R1-F4: all three are addressed. A second request before the first step now drops the pending turn. SPEC now says reversed and chained pairs use the eased path. A target behind the current heading on the same side now reverses (the re-aim case above: 68.1°).

RULING R1-F1 RESOLVED: `request_turn` now picks a reversal from `turn_delta(self.facing, target)` (`crates/oxel-physics/src/walker.rs:343,352`). I re-ran the review-1 cases through the probe and the new test. The −150° request at 67.5° now travels 142.5° to the target, and −180° and +180° behave the same. Reversals during chained pairs and at the end of a pair also take the short way.

FINDING R2-F1 NON-BLOCKING crates/oxel-physics/src/walker.rs:357
  Basis: the probe on the public API shows a re-aim to a heading still ahead of the walker overshoots and comes back. During a 0→90° pair at 45°:
  - Request 60°: the walker goes on to 90°, then turns back to 60°. That is 120° travelled, finishing at tick 120, where the short way is 15°.
  - Request 45° (the current heading): 135° travelled.
  At 15 ticks per quarter, a request of 60° at 40.5° also travels 120°. This is documented ("Other targets queue") and outside the WP's "past its start heading" case, but a player sees the walker overshoot.
  Problem: a target between the current heading and the pair's end queues, so the walker overshoots it and turns back.
  Fix: when the target lies within the pair's remaining arc, shorten the pair to it, or restart from the current heading as a reversal does, instead of queueing.

FINDING R2-F2 NON-BLOCKING SPEC.md:468
  Basis: the SPEC doesn't match the code. SPEC says "Requests before the first step apply the same 45-degree threshold to the latest heading." A pending reversal (`tick == 0` with `swing_right_first` set) skips that threshold. In the probe, a request of −10° at 45° followed by 45° (the current heading) before the next step starts a 0° pair. The walker then steps in place for 60 ticks, and `is_turning()` stays true until tick 90. The rustdoc's narrower wording ("of a new turn") is accurate.
  Problem: the SPEC overstates the rule, and a reversal re-aimed back to the current heading costs a full pair of stepping in place.
  Fix: either drop a pending reversal whose new delta is about 0 and settle the heading, or limit the SPEC sentence to new turns.

ORCHESTRATOR: the review-1 note still applies. The FNV hashes in `grounding_turns_repeat_in_fresh_processes` pin the turning script's dumps at `7a90cac`, so any later WP that legitimately changes those dumps must update them.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-physics --lib turn
cargo test -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture
cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes
```

The physics tests check retargeting, latest-request replacement and the exact completion tick. The posed-rig test prints planted-foot drift, sole error and per-tick bone motion for flat ground and a 20-degree slope, including reversals during either swing phase. The headless test checks the recorded default-timing dumps and repeats the same screenshots in fresh processes.

## Handoff

`Walker::turn_ticks` stores a positive per-walker duration because a turn request and grounding probes both run independently of the gait tuning passed to `step`. The active turn saves its own duration so changing the walker setting takes effect on the next request. The game-facing `is_turning()` query clears on the final step while grounding can still publish that tick's terminal sample.

Captured the demo's turning replay on lavapipe at base commit `7a90cac`. Afterward all 15 sampled RON dumps and 11 rendered PNGs matched byte for byte. A save written by the unchanged binary at tick 75 loaded in the new binary and reproduced all nine checked continuation dumps byte for byte.

The posed-rig test at 10, 15, 30 and 60 ticks, including reversals, measured at most 5.842 mm of planted drift and 117.752 mm of bone motion per tick. Sole error on the tested slope was below 0.001 mm. Tested final headings and completion ticks are exact.

The round-one `make test` exited 0 for all workspace targets and doctests, including all 19 enabled grounding integration tests and all 12 headless tests.

Round two selects a reversal from the shortest signed arc from the current facing. For the −150° request at 67.5°, the regression checks another 142.5° of forward travel to the exact target, or 210° from the beginning of the turn. Round one travelled 285° in total. The regression also checks both spellings of 180°, a 15-tick pair, and targets between the pair start and the current facing. A new turn uses only the latest request before its first step, including the original 45-degree threshold. Retargeting a pending reversal keeps its swing foot and duration. Both new tests reproduced the review findings on the round-one code. The round-two posed-rig test still measured at most 5.842 mm of planted drift and 117.752 mm of bone motion per tick.
