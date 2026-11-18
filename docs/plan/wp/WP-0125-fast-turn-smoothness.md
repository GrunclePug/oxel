---
id: WP-0125
title: Keep fast chained turns smooth after the pair boundary
milestone: M4
lane: bodies
status: done
depends_on: [WP-0124]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
At fast turn settings (10 and 15 ticks per quarter), a chained stepping turn's heading speed changes smoothly over the first ticks after a pair boundary, not just on the boundary tick.

## Context
- From WP-0124's review (R1-F1, R1-F2, 2026-11-18, `crates/oxel-physics/src/walker.rs` around 229-236). Read WP-0124's Review and Handoff first.
- **R1-F1 (fix):** WP-0124 fixed the default 60-tick hitch, so the largest speed change on a 130-degree turn fell from 1.34 to 0.21 degrees per tick. At fast rates, though, the linear tail starts at the second sample, so the motion deferred from the first tick all lands on the second. The surge moves one tick later and grows. Largest tick-to-tick speed change, before WP-0124 → now:
  - 10 ticks per quarter, 130 degrees: 7.5 → 10.98 degrees per tick (the first pair peaks at 4.32);
  - 15 ticks per quarter, 130 degrees: 3.50 → 5.03;
  - 15 ticks per quarter, 170 degrees: 2.40 → 3.04;
  - 10 ticks per quarter, 170 degrees: 4.61 → 5.05.

  Fast turns are what a game using the engine plans to use, so this matters. The fix: spread the deferred motion over the pair, for example with a blend weight that fades across the pair instead of a linear tail starting at tick 1. Keep the blended heading monotone.
- **R1-F2 (test or document):** when the incoming speed is over about three times the remainder pair's average speed, the tangent caps at 3 and the boundary speed still drops. For example, a default 92-degree turn goes from 1.5 to about 1.16 degrees per tick. That drop is unavoidable; add a capped test case with a looser stated bound, and note the limit in SPEC or docs.
- **Unchanged:** the default 60-tick behaviour WP-0124 fixed, the pinned demo turn dumps, and WP-0120 to WP-0124's guarantees, unless a change is named and explained.

## Deliverables
- Smooth fast chained turns, a multi-tick speed-change test, a capped-case test, and docs.

## Steps
- [x] Extend the boundary test to bound the largest speed change over the first several ticks of the chained pair at 10, 15 and 60 ticks per quarter, for 130 and 170 degrees. Confirm it fails on today's code at 10 and 15.
- [x] Spread the deferred motion so the bound holds while staying monotone; add the capped case with its looser bound.
- [x] Check the pinned dumps, update SPEC and docs, and run format, lint and workspace tests.

## Acceptance criteria
1. At 10 and 15 ticks per quarter, 130- and 170-degree turns keep the largest tick-to-tick heading-speed change in the chained pair no larger than the largest change inside the first pair, or a stated, justified bound (test), and the turn ends exactly at the aim.
2. The default 60-tick boundary stays at least as smooth as WP-0124 left it, and the capped case is tested and documented.
3. Pinned demo turn dumps are unchanged, or any change is named and explained. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Turning while walking; new animations.

## Progress log
- 2026-11-18 13:20 [runner] round 1 started for builder code-hard
- 2026-11-18 13:23 [builder gpt-sol-high] The new full-pair regression failed in both directions at all four fast settings on unchanged code. Measured default maxima were 0.209722324 and 0.112077673 degrees per tick. Next is distributing the heading correction.
- 2026-11-18 13:26 [builder gpt-sol-high] The heading ramp passes all 13 focused physics turn tests, including the existing re-aim speed limit. Both default maxima are unchanged. The capped 92-degree case drops 0.34375 degrees per tick at the boundary and peaks at 0.5625 through the remainder.
- 2026-11-18 13:28 [builder gpt-sol-high] SPEC, README and grounding notes document the ramp and the capped case. All 64 posed cases passed. The fresh-process replay matched all 11 pinned dumps and all five rendered frames. Starting the WPO workspace verification.
- 2026-11-18 14:10 [builder gpt-sol-high] The standalone workspace test run passed all enabled tests and doctests. The locked release build passed in 51.89 seconds. The handoff records the final results.
- 2026-11-18 14:10 [runner] builder session ran on gpt-sol-high
- 2026-11-18 14:10 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 14:10 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 14:15 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 14:15 [runner] review 1 requested changes: R1-F1
- 2026-11-18 14:15 [runner] round 2 started for builder code-hard
- 2026-11-18 14:17 [builder gpt-sol-high] The stop-inclusive Walker regression failed at all four fast settings and caught the 180-degree rounding issue at 10 and 30 ticks. The default and capped cases passed unchanged. Next is fitting a ramp that rises from the incoming speed and falls to zero.
- 2026-11-18 14:19 [builder gpt-sol-high] The stop-inclusive targets passed. The existing re-aim speed test then caught excess speed after a queued aim crossed two full quarters. The ramp now retains the nominal eased peak for those re-aims when the remaining arc permits it.
- 2026-11-18 14:21 [builder gpt-sol-high] All 13 focused physics tests, 64 posed cases, and the pinned replay passed. All 11 dump hashes and five fresh-process frame comparisons match. Both default maxima and the 92-degree capped case are unchanged. Starting WPO verification.
- 2026-11-18 14:22 [builder gpt-sol-high] Workspace and scoped lint flagged the regression loop for indexing its saved samples. Changed it to iterate directly over the sample slice and restarted verification.
- 2026-11-18 14:22 [builder gpt-sol-high] WPO verify passed and set review status after workspace lint, scoped lint and format checks. Inspected software-rendered fast-turn frames across the pair boundary and stop. Running the full workspace test separately because this WPO invocation only ran lint and format.
- 2026-11-18 14:23 [builder gpt-sol-high] The locked release build passed in 27.82 seconds. The standalone workspace tests are compiling.
- 2026-11-18 14:56 [builder gpt-sol-high] The standalone make test run passed all enabled workspace tests and doctests. The final handoff records the verification and the fast-turn visual inspection.
- 2026-11-18 14:57 [runner] builder session ran on gpt-sol-high
- 2026-11-18 14:57 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 14:57 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 15:04 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 15:04 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-18 14:15)
I reviewed WP-0125 and the verdict is **CHANGES_REQUESTED**, with one blocking finding.

The change fixes the boundary surge it targeted. The cost is that fast chained turns now end at nearly full speed and stop dead on the next tick. I confirmed this on the real code, not just on paper: I built two small throwaway crates in the scratchpad, one against this checkout and one against the base commit `61b787b`, and ran the same turns through `Walker::step`. Nothing in the repository was changed.

FINDING R1-F1 BLOCKING crates/oxel-physics/src/walker.rs:254-283
  Basis: acceptance criterion 1, "At 10 and 15 ticks per quarter, 130- and 170-degree turns keep the largest tick-to-tick heading-speed change in the chained pair no larger than the largest change inside the first pair, or a stated, justified bound (test), and the turn ends exactly at the aim." Also a defect reproduced on the real code path. Each turn was started from rest, and the walker's heading change per tick was recorded until `is_turning()` went false. The last column is the drop from the final turning tick to the stop:

  | Ticks per quarter, aim | Before (`61b787b`): last speeds → stop | Now: last speeds → stop |
  | --- | --- | --- |
  | 10, 130° | 13.50 10.48 → 0 (10.48) | 14.49 14.49 → 0 (14.49) |
  | 10, 170° | 7.57 3.33 → 0 (3.33) | 12.40 10.43 → 0 (10.43) |
  | 15, 130° | 6.17 4.36 → 0 (4.36) | 8.67 6.79 → 0 (6.79) |
  | 15, 170° | 4.18 2.14 → 0 (2.14) | 7.66 6.57 → 0 (6.57) |
  | 10, 180° | 6.84 2.52 → 0 (2.52) | 12.05 10.14 → 0 (10.14) |
  | 30, 180° | 0.85 0.29 → 0 (0.29) | 2.92 2.66 → 0 (2.66) |

  The largest change inside the first pair is 4.32 at 10 ticks and 2.08 at 15 ticks. Every tested fast case now stops with a larger change than that.
  Problem:
  - **No ease-out.** The ramp's per-tick weights rise, hold, and drop by only one per tick in the last quarter of the ticks. The chained pair therefore ends at 75–100% of its peak speed and halts in one tick.
  - **Worse than before at every fast setting.** The jerk has moved from the pair boundary to the end of the turn.
  - **The test cannot see it.** It measures from the boundary through the last tick but never compares the last speed with the stop.
  - **The docs leave it out.** SPEC and `docs/grounding-trajectory.md` describe the ramp as rising and leveling off, with no mention of the hard stop.
  Fix: let the ramp ease out (weights fall back toward the eased end speed over the second half of the pair), and add the final transition to zero to the test's `chained_jump`.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:234-236
  Basis: a plain two-quarter turn changes shape because of floating-point rounding. The WP's Context says to keep WP-0120 to WP-0124's guarantees "unless a change is named and explained", and this change isn't named.
  Problem: When two consecutive pairs have the same duration, the incoming speed equals the eased first sample up to rounding, because smoothstep is symmetric. So `first < eased` is decided by the last bit. At 10 and 30 ticks per quarter, a 180° turn now takes the ramp branch. Its second pair is no longer the mirror of the first and ends at 10.14 or 2.66 degrees per tick instead of 2.52 or 0.29. At 15 ticks per quarter the same turn keeps the old curve. Neither SPEC nor the docs mention a change to full-quarter continuations. The posed test still passes on these cases.
  Fix: compare with a relative tolerance, for example `first < eased * (1.0 - 1e-9)`, so equal-length pairs keep their curve. Or name the change once R1-F1 is fixed.

Where I found nothing wrong:
- **Monotone heading and exact aim.** The ramp weights are never negative. The amount added stays non-negative because smoothstep(t) ≤ t for t ≤ 0.5. Every tested turn ended exactly at the requested heading.
- **Determinism.** The new code uses only plain f64 arithmetic: no transcendental functions and no hash maps.
- **Saves.** The new `heading_ramp_start` field uses serde defaults. The physics test round-trips the walker through RON at the boundary.
- **The 60-tick path.** It is unchanged: chained-pair maxima stay 0.209722324 and 0.112077673. The capped 92° case is tested (0.34375 at the boundary, 0.5625 through the remainder) and documented in SPEC and docs, so criterion 2 holds.
- **Doc numbers.** Every table value and the four speeds 2.52, 8.504, 14.488, 14.488 match what I measured.
- **Try it.** All three commands exist. The physics test printed 5.984, 1.977, 1.881 and 1.085, as stated, and a 0.34375 drop at the 92° boundary.
- **Scope.** The README and SPEC edits stay within what the WP changes. `Cargo.lock` is untouched.
- **Posed test.** The save-point change in `games/demo/tests/grounding.rs` is correct.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-18 15:04)
Review 2 of WP-0125 found no blocking problem, so the verdict is PASS. R1-F1 is fixed, and I raise two new non-blocking findings. I ran the WP's regression test and a small throwaway program in the scratchpad that calls `Walker::step` on this checkout. I changed no repository files.

RULING R1-F1 RESOLVED: Fast continuations now speed up from the incoming speed and slow down toward rest, and the test includes the drop to zero on the first idle tick (`walker.rs:545-548`). I ran `cargo test -p oxel-physics --lib turn_chain_carries_heading_speed_across_the_pair_boundary -- --nocapture` and it passed. Both turn directions gave the same values:

| Ticks per quarter, aim | Largest change in chained pair, through stop (deg/tick) | Limit |
| --- | --- | --- |
| 10, 130° | 8.74 | 8.741, stated and justified |
| 10, 170° | 3.37 | 4.32, the first pair's largest change |
| 15, 130° | 2.951111 | 2.952, stated and justified |
| 15, 170° | 1.713651 | 2.08, the first pair's largest change |
| 10, 180° | 4.32, stop 2.52 | 4.32 |
| 30, 180° | 0.56, stop 0.293 | 0.56 |

- **The six cases from R1-F1.** Every one now stops with a drop no larger than the first pair's largest change, or within the stated short-arc bound. The 180° cases match their first pair exactly, which also settles R1-F2.
- **Why the 40° bounds hold.** I checked that 8.74 and 2.951 are the smallest possible: they are the least per-tick change that covers 40° in four or seven ticks when the speed starts at the incoming value and must reach zero after the last tick.
- **The ramp solver.** In a Python copy of `TurnHeadingRamp::new` and `progress`, I swept 14,400 inputs the code can actually receive (incoming speed below the eased first sample). Every case:
  - ended exactly on the arc;
  - stayed monotone;
  - started at the incoming speed;
  - never changed speed by more than its computed step;
  - never went above its peak.
- **The default 60-tick path.** It is unchanged: 0.209722324 and 0.112077673. The 92° capped case drops 0.34375 at the boundary and peaks at 0.5625 through the remainder.

FINDING R2-F1 NON-BLOCKING crates/oxel-physics/src/walker.rs:304-308, 564
  Basis (why it matters): reproduced on the real code. A small extra aim during a fast turn changes the curve and brings back the old stop jump. At 10 ticks per quarter I requested 130°, then at tick 5 requested 129.5°. Those 0.5° of nudge make the chained speeds 2.52, 13.0, 13.5, 10.48 → 0, a largest change of 10.48 deg/tick. The plain 130° turn gives 8.74, and base `61b787b` gave 10.48. At 15 ticks per quarter, aiming 130.5° gives 3.177, above the 2.952 bound.
  Problem: any aim beyond the endpoint, however small, sets `queued_reaim`. That caps the ramp's peak at 1.5 times the nominal quarter-turn speed, and the cap forces a larger step for short arcs. Plain turns have no cap: a 130° turn peaks at 17.48 deg/tick, 1.94 times nominal. So nearly identical aims give different curves, and neither the test nor the docs state a bound for the re-aimed case. Criterion 1 covers plain 130° and 170° turns, which pass. Keeping WP-0122's re-aim speed limit is a defensible choice under the WP's "Unchanged" clause.
  Fix: add a queued-re-aim case (for example 130° nudged to 129.5° at 10 and 15 ticks) to the boundary test with a stated bound, and note in `docs/grounding-trajectory.md` that the re-aim peak cap trades a larger speed change for a lower peak. Alternatively, apply the cap only when it does not raise the speed change above the uncapped one.

FINDING R2-F2 NON-BLOCKING games/demo/tests/grounding.rs:621-632
  Basis (why it matters): test coverage. The posed test used to save and resume two ticks into the existing `(15, -180)` and `(30, 180)` turns. Those turns now save only two ticks into the continuation.
  Problem: the save-and-resume check two ticks into a first pair is no longer run for any turn over 90°. The 10/90 and 60/90 cases still cover it for one-pair turns.
  Fix: keep the old early save point for one existing case, or save at both points.

Where I found nothing wrong:
- **Determinism.** The new code uses only plain f64 arithmetic: no transcendental functions, hash maps or wall-clock time. The solver's double loop only runs below 60 ticks per quarter, so it is cheap.
- **Saves.** `heading_ramp` and `queued_reaim` use serde defaults and are skipped when empty. Older saves keep the tail blend for a pair already in progress, as the docs say. The test round-trips the walker through RON at the boundary.
- **The demo.** It uses the default 60 ticks per quarter, so its pinned dumps cannot reach the fast ramp path. This agrees with the builder's measured dump matches.
- **Docs and SPEC.** The table, the speeds 2.52, 11.26, 17.48 and 8.74, the 1.15625 cap figure and the 0.35 and 0.57 bounds all match what I measured. The SPEC paragraph matches `carry_chain_speed`: the ramp applies only below 60 ticks per quarter, peaks are capped after a re-aim, equal samples keep the ordinary curve, and the tangent cap still applies. The README line only describes this feature.
- **Try it.** All three commands exist (`walker.rs`, `grounding.rs:499`, `headless.rs:204`). The physics test prints exactly the values the WP states. `Cargo.lock` is untouched.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-physics --lib turn_chain_carries_heading_speed_across_the_pair_boundary -- --nocapture
cargo test -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture
cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes
```

The physics test prints the speed change at the boundary, the drop at the stop and the largest change through the first idle tick. At 10 and 15 ticks per quarter, the 130° turns peak at 8.74 and 2.951111 degrees per tick of change. The 170° turns peak at 3.37 and 1.713651. The 180° cases check that the speed samples match across two full quarters. The 92° case drops about 0.34 degrees per tick at the boundary. The posed test checks foot drift, bone motion and save resumption on flat ground and a 20° slope. The replay checks the 11 pinned demo state dumps and compares rendered frames from fresh processes.

## Handoff

A fast continuation that would ease in too quickly matches the incoming speed, rises, then falls toward rest. It selects the smallest per-tick speed change that covers the arc on schedule. After a re-aim it also limits the peak to the ordinary eased quarter turn's peak when the remaining arc permits. Equal-length quarters keep their ordinary curve. The 60-tick path and existing serialized curves are preserved. The [grounding trajectory notes](../../grounding-trajectory.md#fast-chained-turns-2026-11-18) record the failing baseline, measured changes in both directions, the two short-arc bounds and the default capped case.

All 13 focused physics turn tests and all 64 posed turn cases passed. Across the eight new posed cases, maximum planted drift was 0.000022 m, maximum bone motion was 0.117751 m per tick, and measured sole error rounded to 0.000000 m. The posed test round-trips the walker and its contacts two ticks into the continuation and compares later samples with the uninterrupted run. All 11 pinned demo dumps matched, and the five rendered frames matched byte for byte between fresh processes.

WPO verification passed workspace and scoped lint, format and ownership checks. The standalone `make test` run passed all enabled workspace tests and doctests. The locked release build passed in 27.82 seconds. A lavapipe capture of a roughly 130° turn at 10 ticks per quarter showed the pose through the pair boundary, deceleration and stop. Its dumps confirm matching boundary steps and the same heading on the final turning and first idle ticks.
