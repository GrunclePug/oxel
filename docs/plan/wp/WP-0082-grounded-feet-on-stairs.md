---
id: WP-0082
title: Plant characters' feet on stairs without a pop
milestone: M4
lane: bodies
status: done
depends_on: [WP-0057]
builder: frontier
reviewer: review
owns: [crates/oxel-anim/**, crates/oxel-core/src/anim_state.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, crates/oxel-tool/src/**, games/demo/**, SPEC.md, README.md, docs/**, Cargo.toml]
delegate: none
mode: single
skills: []
---

## Goal
A character standing on, walking up and pausing on stairs within the controller's step height keeps each planted foot on the tread under it, and the leg correction never snaps as a foot lifts over a step edge or lands, at every body size.

## Context
- Split from WP-0057 (leg IK, slopes, turning in place) on 2026-11-13 with the owner's approval. Read WP-0057's merged code, Handoff, Review and Re-evaluation notes, and `docs/grounding-trajectory.md` first: WP-0057 ran the stair work for several rounds and its findings are recorded there.
- **What is known.** WP-0057's runtime path failed review finding R1-F1 on stairs: the correction (grounded pose minus clip pose) of `calf_r` jumped 0.1628 m in one tick at 2.1 m (tick 345, a foot landing), against a 3 cm bound. A CPU-only spike then found admissible offline trajectories for all three sizes (normal stairs: 0.0296 m sole error, 0.0298 m correction; tall: 0.0295 m and 0.0295 m, with right stances on a higher tread), using discrete tread choice per stance and a constrained solve. Several causal planners built from it (one-tick endpoint and reach control, landing-policy grids, baked compression, predictive rollouts) failed the real posed-bone checks; the spike's document lists each with its first violated constraint. Don't repeat those.
- **What's missing** is a causal runtime planner: simulation-owned contact state from baked geometry and physics probes, no access to future input, no bone evaluation in the simulation, and the renderer still a function of the snapshot alone (SPEC 5.15). Start from the tread choice per stance and the landing deadlines the offline trajectories needed.
- Keep WP-0057's bounds unchanged: 3 cm planted sole, 3 cm per-tick correction motion, 15 cm absolute motion per tick, at 1.4, 1.8 and 2.1 m. If no causal planner meets them, report the conflicting constraints with measurements and stop; don't loosen a bound without the owner's approval.

**Re-evaluation note (2026-11-15).** Revise the remaining work around interrupted gait transitions and contact recovery. Both rejected rounds expose the same missing invariant: ordinary pauses can invalidate a continued-current-input preparation. Round 1 aborted on a rejected forecast; round 2 suppressed the abort by retaining correction angles while the clip and body advanced. The reviews agree. R1-F1 remains resolved; R2-F1 is supported by criteria 1 and 2 and remains blocking. The review measured 348.7 mm sole error / 37.1 mm correction motion for h21, and 221.7 / 66.2 mm for j21. Passing the original pause and two selected tap timings does not establish the Goal's pausing/restarting behavior.

- **Publication contract.** On supported hall geometry, every applied correction, including a retained or fallback correction, must satisfy the existing 30 mm planted-sole, 30 mm correction-change and 150 mm absolute-motion bounds against the current body, current sampled clip and actual tread beneath the posed foot. Motion is measured from the last correction actually published, never from a rejected candidate. A forecast rejection alone must not end gameplay or invalidate an independently valid current pose. A current rejection must enter deterministic contact re-preparation or a measured recovery transition; replaying stale angles, refreshing their origin, or clearing contacts is not a recovery unless the resulting rendered pose passes the same bounds. Speculative state and the state describing the last applied correction must remain distinct, and save/load must preserve recovery and re-entry exactly. Occupied supports remain fixed until actual lift; invalid unoccupied preparation may be discarded. Falling beyond the deck remains outside the supported-contact checks; a predicted future fall does not exempt the current supported tick.
- **Diagnose before another fallback patch.** Start with a CPU/runtime feasibility and model audit of the first failing transition. h21 already has 82.5 mm sole error at tick 162 with a newly published pose, before the long hold, so removing the hold alone is insufficient. Compare exact baked geometry, planted predicates, chosen tread interiors and nonlinear residuals with `sample_state` + `apply_ground` and real hall probes, including both directions of an interrupted fade. `AnimState::play` reverses an in-progress fade while preserving the returning clip's phase; the current geometry audit exercises fresh fades only. Verify that contract across all walk phases and reversal offsets before changing the planner. Trace which committed support or previous-response constraint makes the current prefix infeasible. Establish a causal recovery trajectory from that published state, without future input or simulation bone evaluation. If the bounds conflict, report the specific state and conflicting constraints with measurements as already required above.
- **Regression contract.** Preserve the original scripts and both round-2 timings. Add h21 (Forward held on zero-based input frames 59..160 and 162..598) and j21 (59..210 and 220..598), and their corresponding timings at all three heights, extending runs through the supported deck. Exercise a deterministic matrix of release starts `{149, 161, 199, 211}` and release lengths `{1, 3, 5, 9}` at every height, plus a one-tick walk pulse during a pause to exercise reversal in the other direction. Use the real runtime and posed-bone measurements for every case, reporting maxima and the first failing tick/bone; successful exit and solver flags alone are insufficient. This matrix is minimum regression coverage, not permission to specialize behavior to a recording. Check saved continuation during interruption, rejection/recovery and re-entry, and fresh-process replay. Do not regenerate images until the physical gate passes. General execution budgets remain WP-0106; these contact-correctness failures belong here.

**Merge gate exceeded its time limit (2026-11-16 03:20, coordinator).** After merging master (`ddc6d04`), the gate's `make test` was killed by WPO's 120-minute verification limit. The `stairs` test binary alone took 5085 s in an earlier gate (debug build). The release `short_stair_releases` filter takes about 47 minutes per body size. Every later WP whose gate covers the whole workspace would pay the same cost, so the fix belongs here, not in a higher limit.
- **Time budget:** `make test` must stay practical. The `stairs` test binary should finish in about 10 minutes or less on this machine, under the gate's caps (`CARGO_BUILD_JOBS=8 RUST_TEST_THREADS=4 LP_NUM_THREADS=2`).
- **What stays in `make test`:** keep a representative, fast subset with the same assertions:
  - one or two release/restart cases per body size;
  - the fresh-process replay of one short script;
  - the headless dump determinism check on one case;
  - goldens and saved preparations;
  - the crossfade geometry, clock and height-rejection tests.
- **The full matrices:** the complete release matrices, the full fresh-process replay and the full headless determinism sweep become `#[ignore]` tests with a reason, run by a new `make -C games/demo stairs-full` target. Run that target once here and record its result in the Handoff, together with the evidence already gathered.
- **Debug speed:** if the demo's stair simulation is simply slow in debug, a `[profile.dev.package.oxel-demo]` opt-level (as for oxel-render and oxel-physics) is acceptable instead of, or as well as, the split. Measure and say which you chose.
- **Unchanged:** no assertion, bound, tolerance or fixture changes; only scheduling. The merge with master is already done; don't redo it.

## Deliverables
- The causal stair planner and its contact data; the hall stairs walk with a pause and restart as a demo script with goldens; SPEC 5.15 if the contact data changes.

## Steps
- [x] Reproduce WP-0057's stair failure on the merged runtime path.
- [x] Causal planner from the offline trajectories' tread choices and landing deadlines.
- [x] Reproduce R2-F1's h21 and j21 timings on the current runtime at all three sizes; retain the original script and round-2 cases as controls. Record the first invalid published pose and subsequent rejected-current interval separately.
- [x] Audit exact geometry, support choice and previous published response through interrupted/reversed fades, then prove a causal recovery trajectory against the unchanged physical bounds before another runtime fallback patch.
- [x] Implement the verified contact recovery and publication contract, including saved transitions and re-entry. Pass every bound over the deterministic timing matrix at all three sizes on the real runtime path.
- [x] Verify saved continuations and fresh-process replay, preserve WP-0057 regressions, then inspect affected captures and update only justified goldens and documentation. Run the unchanged Verify commands and `make build`; record exact outcomes.

## Acceptance criteria
1. On the hall's stairs, standing, walking, pausing and restarting, each planted foot's sole stays within 3 cm of the tread under it at 1.4, 1.8 and 2.1 m (headless test on the runtime path).
2. Over that script no bone's correction changes by more than 3 cm between consecutive ticks and no posed bone moves more than 15 cm, including at step edges and landings.
3. WP-0057's slope and turning tests, flat goldens and pinned dumps are unchanged; any changed golden is named in the Handoff with why, and was inspected.
4. Run and replay are deterministic (dumps identical across two runs and a fresh process). `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Jumping and climbing (WP-0058), ladders, slopes (WP-0057).

## Progress log
- 2026-11-14 23:05 [runner] round 1 started for builder frontier
- 2026-11-14 23:09 [builder gpt-sol-xhigh] Read WP-0057 review and handoff plus all trajectory evidence. Merged conventional runtime fails small stairs: sole 0.025000 m, correction 0.131471 m at restart tick 305, absolute motion 0.159613 m. Collecting all-size baseline and testing complete-stance tread deadlines rather than prior short forecast grids.
- 2026-11-14 23:12 [builder gpt-sol-xhigh] Step 1 reproduced merged runtime on all sizes. Small/normal/tall correction maxima 0.131471/0.208753/0.164764 m; absolute maxima 0.159613/0.184235/0.211857 m; soles 0.025000 m. Existing ignored stair regression now actually asserts the unchanged 30 mm correction limit and reports every size before failing. Complete-stance CPU planner experiment implemented with offline composed crossfade geometry, current-input capsule rollout, landing-keyed tread persistence and full next-stance deadlines.
- 2026-11-14 23:14 [builder gpt-sol-xhigh] Complete-stance experiment advances small stairs to restart tick 300 and normal stairs to 305 before correction failures: 35.568 and 30.345 mm, with sole below 29.5 mm. The first small rejected forecast occurs exactly at unexpected restart, with 42.108 mm residual. Investigating restart viability during idle, rather than extending a fixed walking horizon again.
- 2026-11-14 23:18 [builder gpt-sol-xhigh] First complete-stance run rejected: small/normal fail restart at 300/305, tall fails correction at 178 with first forecast rejection at 106. Added independent composed-crossfade bake audit. Found old surrogate requests support at contact weight 0.7 rather than the exact planted-sole predicate; testing actual planting deadlines separately from the idle restart-viability branch, with constraint and model-error diagnostics.
- 2026-11-14 23:20 [builder gpt-sol-xhigh] Offline composed-crossfade geometry audit passes: maximum position/flex/axis error below 1e-10 across both fade directions and all source phases. Actual-planted deadlines with restart viability first expose an infeasible pause forecast at small tick 243, followed by a 45.446 mm pelvis correction at 247. Adding rejected-constraint and model-error tracing before choosing the next structural change.
- 2026-11-14 23:21 [builder gpt-sol-xhigh] Stopped only owned test PID 2538573: an early geometry-audit version reloaded the asset set inside every case. The corrected audit already passed in 2.48 s; no acceptance result is claimed for the terminated version. Complete-stance model diagnostics remain CPU-only while actual planted-deadline test runs.
- 2026-11-14 23:26 [builder gpt-sol-xhigh] Pause diagnosis isolates a genuine invalid published prefix, not geometry error: at small tick 247 root motion exceeds its guard by 15.946 mm and right sole by 36.215 mm, while endpoint reconstruction differs from the actual rig by less than 9 nm. Added a current-prefix gate and joint enumeration of unlanded treads; occupied treads stay fixed. Testing that structural contact choice change before runtime integration.
- 2026-11-14 23:30 [builder gpt-sol-xhigh] Actual-planted-deadline CPU candidate completes the full 1.8 m script within all three bounds: sole 29.500 mm, correction 29.609 mm, absolute motion 113.266 mm. Small body still fails; tall remains under test. Tread audit confirms exact horizontal normals, ruling out a normal-precision cause. Replaced a centroid-miss fallback that lost tread interiors with a supported start-point query; top tread correctly joins the deck.
- 2026-11-14 23:37 [builder gpt-sol-xhigh] Long-horizon controller audit found 0.224965 mm drift from using quaternion-facing travel rather than the exact normalized rig-yaw movement expression. Corrected that model and replaced the obsolete joint/guarded runs by stopping only owned PIDs 2588175 and 2601485. Prior joint candidate is rejected at small tick 324: sole 176.696 mm and correction 55.412 mm, with invalid current support, pelvis and motion constraints; no all-size pass is claimed.
- 2026-11-14 23:39 [builder gpt-sol-xhigh] The corrected 96-tick current-input capsule audit now passes below 1e-8 m across all sizes and windows. Testing exact-deadline current-prefix guards with and without the possible-restart branch to distinguish an overconstrained idle forecast from a bad committed landing. No production code or contact schema has changed.
- 2026-11-14 23:43 [builder gpt-sol-xhigh] Found and fixed an experiment construction bug: its first-next-stance break left later planted forecast samples on changing unbounded planes. Every planted interval now has a fixed tread, including partial intervals at the solve endpoint, with full release geometry probed for those choices and a coverage assertion. Added an active flat-forecast regression that would fail with the old break. Stopped only obsolete owned PIDs 2630049 and 2647449 before the corrected rerun.
- 2026-11-14 23:46 [builder gpt-sol-xhigh] Scoped Clippy passed and the standard grounding suite passed 16 tests with 30 ignored, including unchanged slope/turn goldens and the gallery dump pin. The new partial-stance coverage regression passes. Corrected observed-input and restart-viability candidates are now running with every forecast plant assigned a tread; guarded raw evidence is captured under .orchestration/tasks/wp0082-guarded.log.
- 2026-11-14 23:49 [builder gpt-sol-xhigh] All planted forecast intervals now retain a tread. Added an exact optimization: alternative solves cannot strictly improve a zero nonnegative residual, so they are skipped with identical selected controls and contacts. Replaced obsolete owned PIDs 2662247 and 2668150 with a serial two-policy all-size run, recording raw output and exit status under .orchestration/tasks/wp0082-final.*.
- 2026-11-14 23:52 [builder gpt-sol-xhigh] Corrected complete-interval observed-input planner completes 1.4 m stairs with sole/correction/absolute maxima 29.499/29.499/86.284 mm and no rejected forecast. The restart-hypothesis policy repeats its small-body failure at 324, sole 187.171 mm and correction 92.331 mm, so its run is stopped at that demonstrated failure; no all-size result is claimed for it. Running the promising current-input policy alone across all sizes, with raw log and status capture.
- 2026-11-14 23:58 [builder gpt-sol-xhigh] The exact-zero skip preserves the earlier trajectory, but near-zero feasible forecasts still spend time searching numerical score ties. Added a separate stable policy that keeps an already feasible prepared tread using the solver existing 1e-7 acceptance tolerance, while the original policy remains unchanged for comparison. Its independent all-size physical checks and log are running in wp0082-stable-final.*.
- 2026-11-15 00:03 [builder gpt-sol-xhigh] Stable feasible-first selection passes the full 1.8 m script (sole/correction/absolute 29.499/29.502/105.454 mm) but fails small restart at 302 (35.983 mm foot correction); tall first rejects restart forecast at 300. Testing an explicit higher-feasible-tread preference before planting, motivated by the offline higher right stances, rather than relying on near-zero numerical score ties to choose the landing. Occupied treads remain fixed and all bounds unchanged.
- 2026-11-15 00:08 [builder gpt-sol-xhigh] Causal CPU all-size gate passed with higher-tread preparation: small sole/correction/absolute 29.496/29.498/90.359 mm, normal 29.499/29.503/113.070 mm, tall 29.497/29.499/125.843 mm. Every full original script completes and every forecast is feasible. Exact log and exit 0 status are in wp0082-higher-final.*. Starting runtime extraction, snapshot-only renderer validation and cost measurement; no images regenerated before this gate.
- 2026-11-15 00:11 [builder gpt-sol-xhigh] Higher-tread CPU accuracy passes every size and full forecast. Added separate test-only stage timings for rollout/probes, main solve, alternatives and current-prefix validation, with timing excluded from decisions. Stopped only already-rejected stable-policy PID 2697817 before serial cost measurement of the passing candidate; retaining its partial results rather than claiming a completed all-size run.
- 2026-11-15 00:21 [builder gpt-sol-xhigh] Passing higher-tread CPU candidate is far over the SPEC tick budget: p95 4.825/343.114/1128.085 ms at small/normal/tall, worst 4.959 s. Mean normal/tall solve/search cost is 40.729/25.317 and 83.649/46.321 ms. Holding a previously feasible prepared choice and caching bounded tread regions within each forecast removes repeated known-choice work without trusting geometry across ticks. Testing accuracy and stage cost of that structural cache before integration.
- 2026-11-15 00:32 [builder gpt-sol-xhigh] Prepared-choice cache still passes all accuracy bounds. Its p95 drops to 4.659/4.254/6.326 ms, but rare QP/search tails remain up to 11.050 s; rollout/probes average 1.789 to 2.806 ms. Added exact controller-suffix reuse keyed by current body, requested movement, consecutive tick and explicit collision epoch, plus an independent new-wall/input-change invalidation regression. Testing this deterministic cache before changing the constrained solver.
- 2026-11-15 00:42 [builder gpt-sol-xhigh] Exact controller-suffix reuse passes its world/input invalidation regression and all three physical scripts, with identical measured maxima to the prepared reference. Cache hits/misses are 656/4, 536/4 and 476/4. Planner p95 is now 0.667/0.653/0.545 ms, but rare solve/search stalls remain 0.334/4.915/5.519 s. Added a norm-preserving conic subproblem using the existing differential field, rather than scalar tangent planes whose gradient vanishes at zero motion; original nonlinear and full-rig bounds still judge it.
- 2026-11-15 01:11 [builder gpt-sol-xhigh] Norm-preserving conic solve passes the zero-gradient motion-ball and inconsistent-support regressions plus all three complete stair scripts. Sole/correction/absolute maxima remain within every bound. P95 is 0.480/0.514/0.516 ms and p99 32.287/44.440/81.616 ms; worst tall tick is 1079.757 ms. Capturing tall slow tick phases and solve-window widths to identify cold horizon extensions before changing the schedule.
- 2026-11-15 01:15 [builder gpt-sol-xhigh] Tall conic slow ticks are exactly walk phases 0/24 (84,108,132,...), with the large window rebuilt at each landing, plus restart at 300. Worst is tick 108 at 1036.008 ms. Testing one continuous two-cycle window, with all overlapping stance treads still measured through release, so only one new control tick enters per update; it keeps current-input causality and every original physical assertion.
- 2026-11-15 01:34 [builder gpt-sol-xhigh] Runtime causal stair contacts pass the unchanged full hall script at all sizes: sole maxima 29.496/29.498/29.499 mm; correction 29.472/29.498/29.494 mm; absolute 94.959/114.276/127.689 mm. Exact gait and fade bakes, fixed stance supports and norm-preserving solve are implemented; next save/replay and inspected demo goldens.
- 2026-11-15 01:42 [builder gpt-sol-xhigh] Inspected all nine new stair captures: 14/18/21 dm at ticks 215, 285 and 328. Runtime bounds pass; four saved contact preparations continue identically at every height, and two fresh processes produced identical dumps. Existing slope/turn images and the pinned gallery dump pass unchanged. Full workspace checks are running.
- 2026-11-15 01:44 [builder gpt-sol-xhigh] make build passed. The first full make test was invalidated by overlapping make build: sweep removed the pending foliage executable, causing OS error 2 after earlier suites passed. Re-running make test serially; no implementation test failure was suppressed.
- 2026-11-15 02:12 [builder gpt-sol-xhigh] Full serial make test passed with exit 0, including all workspace targets and doc tests, all seven stair tests, 14 grounding tests, 11 headless tests and unchanged goldens. make build and compiled lavapipe CLI passed. Try it, exact measurements, inspected golden names and timing limitations are recorded; running final WPO verification.
- 2026-11-15 02:14 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-15 02:14 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 02:14 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 02:21 [runner] reviewer session ran on claude-opus-high
- 2026-11-15 02:21 [runner] review 1 requested changes: R1-F1
- 2026-11-15 02:21 [runner] round 2 started for builder frontier
- 2026-11-15 02:24 [builder gpt-sol-xhigh] Read the round-2 brief and prior stair evidence. Added a runtime regression for the exact 149..151 and 199..203 release timings through the deck; running it against the unchanged abort before choosing fallback behavior. Corrected the stale historical test-status sentence in grounding-trajectory.md.
- 2026-11-15 02:26 [builder gpt-sol-xhigh] Reproduced R1-F1 exactly before changing the runtime: release 149..151 aborts at tick 516 with residual 0.02663297584013033, test exit 101. Replaced the fatal current-and-forecast gate with validated-current publication and retention of the last published pose on current rejection. Both short release timings now complete past the deck at all three heights, 1 regression passed in 10.85 s. Adding physical and save-continuation coverage before final verification.
- 2026-11-15 02:29 [builder gpt-sol-xhigh] All six short-release runtime runs pass the unchanged physical bounds through the supported deck and continue off the edge with finite poses; maximum correction 29.499211 mm, absolute motion 131.978689 mm. Tick-516 save/load continuations match later snapshots and final dumps at every height. Added the committed three-frame tap script and fresh-process CLI dump comparisons for both reported timings; these final focused tests are running.
- 2026-11-15 02:31 [builder gpt-sol-xhigh] Final focused release checks passed: both new stair regressions, 2 passed in 56.26 s. All six physical/save cases retain their measured maxima; four fresh headless CLI processes complete and dump pairs match at 515, 516, 539 and 599 for both timings. Building serially and capturing the formerly fatal boundary before WPO verification.
- 2026-11-15 02:32 [builder gpt-sol-xhigh] R1-F1 answered fixed. Both final focused regressions pass, make build and the exact tap-script Try it pass, and all three new local captures at 515/516/539 were inspected. Handoff and Try it include reproduction, measured limits, retained-contact policy and known deferred notes. Running final WPO verification now.
- 2026-11-15 02:33 [builder gpt-sol-xhigh] WPO verify passed and set status to review. Its reported checks are make lint, cargo fmt check and scoped dependent Clippy; it did not report make test. Running the required full make test serially before handback; no source changes are planned.
- 2026-11-15 02:42 [builder gpt-sol-xhigh] Full serial make test has passed the 14-test grounding suite, unchanged slope and turn goldens, pinned gallery dump, and all 11 headless tests. Island replay already passes; the island golden walk is now running. No failures have appeared.
- 2026-11-15 02:57 [builder gpt-sol-xhigh] Full serial make test passed with exit 0: workspace all-targets and doc tests, all nine stair tests, 14 grounding tests, 11 headless tests, unchanged island/rendering/tool goldens and pixel-stability crawls. Captured output and status are under target/wp0082-round2-make-test*. Handoff records final verification and test evidence. WPO verify already passed and status is review; no source changed afterward, no commit or version bump.
- 2026-11-15 02:57 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-15 02:57 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 02:57 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 03:16 [runner] reviewer session ran on claude-opus-high
- 2026-11-15 03:16 [runner] review 2 requested changes: R2-F1
- 2026-11-15 03:16 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-15 03:21 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-15 03:21 [runner] re-evaluation decided revise
- 2026-11-15 03:21 [runner] round 3 started for builder frontier
- 2026-11-15 03:24 [builder gpt-sol-xhigh] Read the complete round-3 request and prior feasibility and recovery evidence. Added h21 and j21 runtime measurements at all sizes, preserving the two round-2 controls. Interrupted-fade position audit passes over all phases and reversal offsets; extending it to flex and source axes before changing the planner.
- 2026-11-15 03:29 [builder gpt-sol-xhigh] First-prefix audit isolates the h21 failure at tick 162, the pause itself: contacts are actually retained from tick 161 despite an equal stationary origin. Exact geometry including both fade reversals, flex, lengths and source axes agrees below 1e-10. The occupied right tread starts at stored z=0.000709689; its additional 2 mm inset requires over 30 mm correction travel when motion stops. Testing recovery from the original published tick-161 state against the already conservative measured tread interior before editing runtime.
- 2026-11-15 03:33 [builder gpt-sol-xhigh] Step 3 reproduced R2-F1 on all sizes with unchanged runtime. h21 first fails tick 162 ball_r at 82.529 mm, maxima sole/absolute/correction 348.716/127.721/37.141 mm; j21 first fails tick 227 ball_l at 153.182 mm, maxima 221.661/128.283/66.209 mm. Both timings pass 14/18 and both old controls pass all sizes. Full test exits 101 after 417.66 s. Pinned original tick-161 published state. CPU recovery using the measured occupied tread without the extra inset now passes from that original state through the deck: 29.499/127.432/29.500 mm, including its first transition.
- 2026-11-15 03:39 [builder gpt-sol-xhigh] The extra-inset recovery passes h21 from the original published prefix. It does not recover j21 from tick 226: the left planted sole needs more than 30 mm fore/aft response merely to stay on its existing tread at tick 227. Repeated current projections already reject the complete restart forecast before this state. Auditing all 48 possible fresh walk phases from the original tick-220 idle state, preserving occupied treads and the eight-tick fade, to test causal re-entry before publishing the doomed prefix.
- 2026-11-15 03:42 [builder gpt-sol-xhigh] Step 4 complete. All 48 fresh restart phases were audited from the original j21 tick-220 state; phase 0 rejects at 2.085 mm residual, phases 1..17 have feasible forecasts. The first feasible phase passes every posed-bone and real-support check through the deck: sole/absolute/correction 29.494/127.591/29.500 mm. h21 also passes from original tick 161 with the measured support interior. Integrating causal occupied-edge recovery and fresh restart phase selection; returning clips in interrupted fades retain their phase.
- 2026-11-15 03:45 [builder gpt-sol-xhigh] Runtime recovery now passes both pinned original prefixes through the supported deck, with saved continuations checked during interruption and re-entry. Added a saved publication tick distinct from speculative controls and per-stance recovery state, released at actual lift. Fresh walks try viable phases from identical prior published history only when their original forecast fails; reversed fades preserve the returning phase. The full 4-by-4 timing matrix and a one-tick walk pulse are now running at all three heights with real posed-bone maxima and first-failure reporting.
- 2026-11-15 03:52 [builder gpt-sol-xhigh] All 34 small/normal matrix cases and both tall controls passed. Replacing this partial run after tightening the publication-model assertion and limiting duplicated saved continuations to the supported deck; the primary runtime still completes the full recording and fall. This removes repeated out-of-scope falling solves without shortening supported physical coverage. No image has been regenerated.
- 2026-11-15 04:01 [builder gpt-sol-xhigh] The stricter full matrix rejects the candidate at tall release 161..164, tick 163: retained contact no longer matches the sampled pose. h21 and j21 pass, but the next stopped sample retracts about 49 mm with no body travel; after the first recovered tick only about 1 mm of tread clearance remains. Thus reactive repair cannot handle a continued pause from that prefix. Deriving a causal stop-viability guard during walking, from exact eight-tick fade geometry and bounded response travel, before another candidate run. No physical bound or golden changed.
- 2026-11-15 04:05 [builder gpt-sol-xhigh] The structural stop-viability candidate passes the previously failing tall three-frame pause through the deck and full recording: sole/absolute/correction 29.496/131.719/29.482 mm, exit 0 in 5.05 s. Each walking forecast now bounds the current endpoint against every planted sample of a possible next-tick stop fade using its exact geometry, zero-input capsule rollout and unchanged 29.5 mm response travel. These hypothetical-stop guards are excluded from current physical publication checks. Running the full matrix, original scripts and pinned-prefix continuations before accepting this candidate.
- 2026-11-15 04:13 [builder gpt-sol-xhigh] Stop-guard original scripts now pass all sizes through the shared engine preparation API: sole/absolute/correction maxima 29.499/95.038/29.474 mm at 1.4 m, 29.498/112.662/29.493 at 1.8 m, and 29.486/127.325/29.497 at 2.1 m. Pinned old-prefix recoveries and saved continuations pass, exit 0 in 133.68 s. The full matrix has passed both smaller heights and tall controls plus h21; fresh-process comparisons are running against this candidate. The first original-fixture run rejected its duplicated fixed-phase restart at 300; it now uses the same engine phase preparation as the demo, with physical assertions unchanged.
- 2026-11-15 04:18 [builder gpt-sol-xhigh] The stop-guard matrix passes all smaller-body cases and the tall 149/161 timing families, but rejects tick 204 after the tall one-frame release at 199. This identifies the other interrupted-fade direction: the idle preparation lacks bounds for a possible immediate return to the preserved walk phase. Auditing the tick-203 published support/response and the first rejected current pose before extending the component viability guard to that alternate input. Original-script physical checks and pinned old-prefix continuations pass; the complete matrix has not passed.
- 2026-11-15 04:33 [builder gpt-sol-xhigh] The tick-204 audit enumerated seven real hall treads, verified their conservative patch corners, and posed the original tick-203 state. No current landing is feasible. Independent actual-sole box distances require at least 38.873828 mm travel for the nearest 0.75 m tread; all other treads require at least 137.913 mm. Thus current-only tread re-selection cannot recover that published prefix. Extending preparation to the first unoccupied landing of both possible next-input fades, using real probes and exact branch geometry. Fresh-process replay of the prior candidate passed all 30 processes in 558.73 s, but its physical matrix still fails and is not accepted.
- 2026-11-15 04:46 [builder gpt-sol-xhigh] The next-input landing guard fixes tall release 199..200 and passes five of seven focused remaining cases. Release 199..202 now fails later at tick 324 with 93.368 mm sole error; the pulse case fails at tick 221 with 57.926 mm sole error. Diagnosing their exact published prefixes. The new reach envelopes currently bound correction components separately, so the next audit compares their full Euclidean distance to real tread regions before any further refinement. No complete physical gate or image refresh is claimed.
- 2026-11-15 04:53 [builder gpt-sol-xhigh] Independent norm audit: pulse prefix 220 needs 29.635544 mm Euclidean sole travel although each component is at most 28.640244 mm; the component envelope is too weak for the 29.5 mm guarded norm. Prefix 323 needs at least 63.432631 mm vertical sole correction to the real top deck, so it requires earlier preparation. Correcting the guard to Euclidean reachable distances and separating nominal full-trajectory feasibility from speculative alternate-input residuals; an impossible hypothetical suffix must not destroy an independently valid nominal preparation.
- 2026-11-15 05:02 [builder gpt-sol-xhigh] PAUSED by orchestrator request; status left in_progress and R2-F1 unresolved. Complete paused Handoff is in the WP file. Done: all-size baseline h/j reproduction, exact all-phase reversed-fade audit, pinned published states and real-tread impossibility measurements (38.873828 mm at prefix 203, 63.432631 mm at 323; pulse prefix 220 needs a 29.635544 mm norm although components are 28.640244 mm). Current experimental code adds occupied-edge recovery, shared prepare_stair_ground phase selection, next-input landing preparation, Euclidean guards and separate nominal/hypothetical residuals. Half done: the latest norm/nominal candidate compiles and passes five conic tests, but its seven-case focused run was explicitly SIGTERMed at pause after only tall 199..200 passed (29.493/125.110/29.506 mm); six cases remain unmeasured. No complete matrix or full checks pass is claimed. Next: rerun stopped_fade_feasibility ignored, then all 51 short_stair_releases cases; if physical gates pass, rerun original/pinned/fresh-process checks, reconcile draft docs/SPEC, inspect captures, run serial full make test and make build, answer R2-F1 and run WPO verify. Latest partial log is target/wp0082-norm-nominal-gate.log; detailed earlier results and paths are in Handoff. No images regenerated, no version change or commit, no workers or test processes remain. git diff --check passes.
- 2026-11-15 05:03 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-15 05:03 [runner] paused at the orchestrator's request after its gpt-sol-xhigh session; round not counted; status in_progress
- 2026-11-15 06:25 [runner] round 3 started for builder frontier
- 2026-11-15 06:25 [runner] recovery report: the runner stopped while it was writing; 20 files written, 0 deleted since 03:21; 1 of 3 Verify commands fail
- 2026-11-15 06:27 [builder gpt-sol-xhigh] Read the entire recovery request and paused source. Resumed the final Euclidean and nominal-separation candidate in the seven-case stopped_fade_feasibility physical gate; auditing publication and speculative state while it runs.
- 2026-11-15 06:32 [builder gpt-sol-xhigh] Exact composed geometry recheck passes at all walk phases, both fade directions and reversal offsets: maximum discrepancy prints 0.000000000000 m, 1 test passed in 1.48 s. First focused tall 199..200 case passes, sole/absolute/correction 29.493071/125.109680/29.505631 mm; remaining focused cases are still running.
- 2026-11-15 06:35 [builder gpt-sol-xhigh] The first two focused tall cases pass, including the formerly invalid top-deck prefix after release 199..202. Added exact-rig lower-bound failure diagnostics and shared measured-prefix reuse to the timing matrix; cargo check for the test passes. Starting the required all-height matrix while the remaining focused cases finish; no image refresh or full-check pass is claimed.
- 2026-11-15 06:38 [builder gpt-sol-xhigh] Three focused tall cases pass (199..200, 199..202 and 199..208). Added a supported-current publication assertion after recovery, preserving nonfatal forecast rejection. Stopped only owned test PIDs 383449 and 487389 to replace the partial pre-assertion runs with the final-source matrix; the focused cases are all included in that matrix. No complete matrix pass is claimed.
- 2026-11-15 06:42 [builder gpt-sol-xhigh] Pinned original tall prefixes pass through the supported deck with saved continuations: sole/absolute/correction 29.499492/129.970558/29.508146 mm from 161 and 29.491085/127.200588/29.489033 mm from 220, 1 passed in 72.72 s. The final-source matrix exposed a new small-body j timing sole failure at tick 677 (38.999152 mm); independent failure diagnostics are captured. Diagnosing that supported deck-edge prefix before any further planner change.
- 2026-11-15 06:46 [builder gpt-sol-xhigh] Deck-edge model audit reproduced the small-body failure independently: raw ball_l z=8.083581 has no hit, while the corrected sole z=7.933419 hits the 2 m deck; the runtime incorrectly zeroed that foot weight. Added measured body-patch preparation when an authored probe misses and retained occupied supports until actual clip lift. Stopped only obsolete owned matrix/original test PIDs 507323 and 522690. Running the exact edge audit before replacing the full matrix.
- 2026-11-15 06:49 [builder gpt-sol-xhigh] The exact deck-edge recording now passes through the supported deck and full fall: sole/absolute/correction 29.498677/89.966327/29.502655 mm, 1 passed in 63.34 s. The prior audit failed at 38.999152 mm sole on tick 677. Started the complete 51-case matrix on this support-model fix, output target/wp0082-edge-fixed-matrix.log. No physical bound changed.
- 2026-11-15 06:54 [builder gpt-sol-xhigh] The support-fixed matrix passes its first six small-body cases, including the former tick-677 defect. Original fixture stopped at tick 516 on its newly added combined current-and-forecast assertion (43.390650 mm forecast residual). Updated only that solver prerequisite to require feasible current publication per the WP contract; all physical sole/correction/absolute assertions and original inputs remain unchanged. Rechecking current feasibility and physical metrics on the original fixture.
- 2026-11-15 06:59 [builder gpt-sol-xhigh] Final support-model original fixture passes all three heights with physical assertions unchanged: small sole/absolute/correction 29.498/94.094/29.493 mm, normal 29.499/106.307/29.498 mm, tall 29.497/126.765/29.510 mm; 1 passed in 183.09 s. Pinned original recoveries also pass on this source in 68.65 s, with saved continuations identical. All sixteen small-body timing-grid cases pass so far; the pulse is running, then normal and tall follow.
- 2026-11-15 07:01 [builder gpt-sol-xhigh] The complete 17-case small-body matrix passes, including the one-tick pulse; the first two normal-body cases also pass. Added a save checkpoint inside the pulse reversal (replacing a duplicate pause checkpoint) for the final full test run. Runtime source is unchanged since the measured deck-edge fix. No captures regenerated yet.
- 2026-11-15 07:03 [builder gpt-sol-xhigh] Scoped final-source Clippy passes with -D warnings for oxel-physics and oxel-demo all targets, exit 0 in 12.13 s. All 17 small-body cases and the first three normal-body cases pass; original and pinned-prefix physical gates are complete. The remaining matrix is still executing; images remain untouched.
- 2026-11-15 07:12 [builder gpt-sol-xhigh] The test-only progress trace isolates the slow normal nine-frame pause to fresh walk re-entry at tick 221, before primary publication. A diagnostic executable now traces phase trials; temporary runtime print statements were removed from source immediately after it compiled. Added documented make targets for the nine goldens and the two interruption captures, but neither has run before the physical gate.
- 2026-11-15 07:20 [builder gpt-sol-xhigh] Normal re-entry diagnosis completed without a planner change: tick 221 phases 0/1/2 have valid nominal forecasts but speculative residuals 132.336501/116.165318/100.284004 mm; phase 3 satisfies both at below 1e-7 m. All three restored copies choose the identical phase. Stopped only duplicate trace PID 598443 after it advanced to tick 243; original full matrix remains running. Temporary runtime prints are absent from source. Starting the seven focused tall cases on final runtime source in parallel.
- 2026-11-15 07:22 [builder gpt-sol-xhigh] Changed only verification work: saved checkpoints now assert complete serialized-state equality on load and every tick of one full eight-tick fade, while the primary recording still checks all physical bounds through the complete supported deck and fall. This avoids repeated long identical suffixes and preserves full-length pinned-prefix and original-script continuation tests. Stopped obsolete owned test PIDs 547079 and 612962; replacing the partial matrix with this stronger state comparison. Runtime source and all physical assertions are unchanged.
- 2026-11-15 07:32 [builder gpt-sol-xhigh] The replacement matrix with complete serialized-state comparison passes all 17 small-body cases and the first three normal-body cases, with identical physical maxima to the earlier long-suffix run. The normal nine-frame pause is executing its known viable phase preparation. No runtime change, image regeneration or full-matrix pass is claimed.
- 2026-11-15 07:46 [builder gpt-sol-xhigh] Seven focused tall cases pass all real-rig bounds, 1 passed in 278.40 s, including the pulse. Audit found supported tread constraints continued after predicted body support ended; forecast construction now ends at the first future support miss, while dt=0 is always constructed and checked. Hypothetical rollouts use the same support domain. No physical guard, phase policy or work budget changed. Stopped obsolete matrix PID 640607 to validate this supported-prefix model on the exact edge case first.
- 2026-11-15 07:48 [builder gpt-sol-xhigh] Supported-prefix edge gate passes the real runtime recording through the deck and fall: sole/absolute/correction 29.498677/89.966327/29.502655 mm, 1 passed in 15.99 s, exit 0. Current bounds and phase policy are unchanged. Starting full matrix, original physical fixtures and pinned recoveries on this final geometry model; logs are now kept under .orchestration/tasks so make sweep cannot delete evidence.
- 2026-11-15 07:53 [builder gpt-sol-xhigh] Supported-prefix original physical fixture passes all heights in 173.85 s; both pinned recoveries with full-length saved continuations pass in 71.35 s, both exit 0. The current full matrix passes all sixteen small-body timing-grid entries with complete state comparisons; the small pulse is next. Runtime inputs and numerical guards remain unchanged. Capture regeneration still waits for the complete matrix.
- 2026-11-15 07:55 [builder gpt-sol-xhigh] Started the required fresh-process interruption replay while the physical matrix continues. This command requests dumps only: CLI screenshot defaults were checked and no captures are requested, preserving the image gate. It compares controls, h/j and pulse recordings at all three heights across 30 independent CLI processes, including interruption, re-entry and final dumps.
- 2026-11-15 08:10 [builder gpt-sol-xhigh] The normal nine-frame pause remains computationally expensive with no physical failure reported. Started an independent ignored matrix partition for the other normal timings and all tall timings, using the identical case builder and measurement function. This changes verification scheduling only; runtime policy and physical assertions are unchanged. Original full matrix and dump-only replay remain active.
- 2026-11-15 08:58 [builder gpt-sol-xhigh] Reproduced a conic linearization defect: a known feasible neighbouring-tread landing (4 mm lowering witness) was rejected at 1.750000 mm residual, exit 101. Future reach-to-box constraints now remain vector norm cones, with one deterministic tread branch per subproblem and unchanged nonlinear-minimum validation; six conic tests pass, exit 0. Bounds and phase policy remain unchanged. Stopped only obsolete owned test PIDs 704051/772774/817037/720622 and CLI child 878644. The old solver did complete normal j within all bounds before replacement (29.499793/112.859944/29.502149 mm), but no old full-matrix pass is claimed.
- 2026-11-15 09:04 [builder gpt-sol-xhigh] Final future-cone solver retains the existing 0.1 active-set margin and validates every original nonlinear guard. All six conic regressions pass again. The prior cone diagnostic reached tick 264 with real bone bounds passing and independent controller predictions matching; it was stopped only to use the final active set (owned PID 908825). Restarted the normal recording on final solver source; no numerical acceptance bound or phase policy changed.
- 2026-11-15 09:10 [builder gpt-sol-xhigh] Final future-cone runtime passes the first thirteen small-body matrix cases with complete saved-state comparisons. The isolated normal replay has reached tick 263 with all actual bone bounds passing, no necessary 30 mm reach contradiction and exact independent controller prediction. Started original and pinned-prefix physical rechecks on this solver. No capture, full matrix, full workspace or Verify pass is claimed.
- 2026-11-15 09:18 [builder gpt-sol-xhigh] Final cone solver passes all 17 small-body matrix cases and the first two normal controls. Both original pinned recoveries pass with full-length saved continuations, exit 0 in 59.91 s. Original small and normal physical fixtures pass; tall is still running. The separate normal pause audit has passed tick 271 with actual rig bounds and exact controller predictions. No full matrix, image or full-workspace pass is claimed.
- 2026-11-15 09:58 [builder gpt-sol-xhigh] The final future-reach vector-cone solver passes the original three-height physical fixture: 1 passed in 849.63 s, maximum sole 29.496 mm, correction 29.500 mm/tick, absolute 126.113 mm/tick. Pinned tall h/j recoveries pass with full saved continuations, 1 passed in 59.91 s. Full 51-case matrix and fresh CLI comparisons are still running. An ignored next-foot diagnostic failed beyond z=8 after the supported deck; its support scope is being corrected, not counted as a physical acceptance failure.
- 2026-11-15 10:03 [builder gpt-sol-xhigh] Current scoped Clippy passes with warnings denied, and all 80 physics library tests pass, including all six conic regressions. Current test cargo check and make fmt pass. Removed temporary per-tick saves and diagnostic integration tests; retained the full physical matrix, original scripts and pinned full saved continuations. Split height cohorts and fresh CLI height groups for independent scheduling. Normal nine-frame pause also passes the main matrix at 29.496/115.917/29.499 mm sole/absolute/correction, first invalid none. Full matrix remains running.
- 2026-11-15 10:08 [builder gpt-sol-xhigh] make lint passes for the full workspace (exit 0, 6.64 s), with no sweep cleanup. Core and animation tests plus their integration and doc tests pass. Physical matrix and fresh CLI comparisons continue on the unchanged runtime. No final full-matrix, image or full make test pass is claimed.
- 2026-11-15 10:09 [builder gpt-sol-xhigh] make build passes (exit 0, release locked build 37.31 s), and make fmt-check plus git diff --check pass. The complete physical gate is still pending: 17 small and 4 normal cases have reported passing actual-bone measurements. Several searches take minutes; no real-time execution guarantee is claimed, and scheduling budgets remain deferred. Goldens are untouched pending all physical cases.
- 2026-11-15 10:13 [builder gpt-sol-xhigh] Replaced serial physical-test scheduling only: each of three height tests now runs four independent case groups, preserving every timing, exact input and actual-bone assertion. Explicitly stopped the obsolete owned serial matrix PID 932258 after 21 passing rows and tall PID 1075676 before its first completed row, after validating both exact argv and this checkout cwd. Partial logs remain under wp0082-cone-matrix.log and wp0082-cone-tall.log and are not claimed as full passes. No runtime code changed. Starting the final 51-case gate with the parallel test harness.
- 2026-11-15 10:13 [builder gpt-sol-xhigh] Correction to the preceding cancellation entry: the first attempt stopped nothing because its cwd assertion expected the workspace root, while Cargo sets the child cwd to games/demo. After correcting that exact path check, both owned PIDs 932258 and 1075676 were actually stopped successfully. The new matrix is running. Final test-scheduling scoped Clippy passes; no runtime changed.
- 2026-11-15 10:18 [builder gpt-sol-xhigh] The final parallel physical matrix has 28 passing rows: the complete small cohort test is ok, plus nine normal and two tall cases. All measured rows report first invalid none and retain every physical bound. Updated Handoff paths and current original-fixture measurements; earlier serial runs remain explicitly partial. No image regeneration or full matrix pass is claimed yet.
- 2026-11-15 10:21 [builder gpt-sol-xhigh] Balanced the test-only groups round-robin so the four known control cases do not share one serial worker in the later full make test. Current physical gate is allowed to finish without restarting: runtime, per-case inputs and physical assertions are identical. Clippy for the final test file passes (7.03 s). No additional physical result is claimed while the remaining searches run.
- 2026-11-15 10:33 [builder gpt-sol-xhigh] The vector-future-cone candidate is rejected by the physical matrix: tall 199..200 first publishes invalid contacts at tick 204 (40.013930 mm publication discrepancy), sole maximum 58.953778 mm. Independent actual-tread audit proves prefix 203 needs at least 32.610895 mm right-foot correction next tick, above the unchanged 30 mm bound. The short body-centre ray also misclassified this stepped capsule as unsupported and permitted stale publication. Stopped only owned rejected-candidate PIDs 1087379, 956412 and 1150506 after exact path/argv validation; the initial CLI cwd assertion stopped nothing and was corrected to games/demo before successful termination. Logs remain partial failed evidence, not passes. No goldens changed. Investigating a fixed-branch scalar linearization that retains full nonlinear Euclidean validation and the known feasible lowering witness.
- 2026-11-15 10:35 [builder gpt-sol-xhigh] Fixed-branch scalar future-distance linearization passes all six conic regressions, including the known feasible 4 mm lowering witness (exit 0). Full nonlinear Euclidean reach checks and true vector physical-motion balls remain unchanged. The demo support query now matches the planning two-metre ray, closing the misclassification that bypassed supported publication rejection. Running the seven tall interruption cases, original three-height fixture and pinned continuations before another complete gate.
- 2026-11-15 10:38 [builder gpt-sol-xhigh] The fixed-branch scalar candidate passes both pinned tall prefixes and their full saved continuations: 1 passed in 76.94 s. Tick-161 continuation sole/absolute/correction is 29.499492/129.970558/29.508146 mm; tick-220 is 29.491085/128.288003/29.489033 mm, first invalid none in both. The original small fixture also passes its physical bounds; normal/tall and the seven-case focused gate remain running. Earlier vector-cone full-build and lint results are historical after this runtime change.
- 2026-11-15 10:40 [builder gpt-sol-xhigh] The fixed-branch scalar candidate passes the formerly failing tall 199..200 recording through the full deck and fall: sole/absolute/correction 29.498378/124.875900/29.505631 mm, first invalid none. The focused seven-case gate continues. Starting the full 51-case matrix in .orchestration/tasks/wp0082-branch-matrix.log with balanced independent test groups. Scoped Clippy passes (exit 0, 7.29 s). Fresh-process comparisons will run as part of the mandatory final full make test rather than duplicate another standalone long run.
- 2026-11-15 10:43 [builder gpt-sol-xhigh] The fixed-branch scalar seven-case tall gate passes: 1 passed in 323.05 s, including 199..200/202/208, 211..212/214/216 and the walking pulse at 215 during 211..220. All actual-bone bounds and saved transition checks pass, first invalid none. Original three-height fixture passes in 229.14 s; both pinned full saved continuations pass in 76.94 s. Full 51-case gate continues on this unchanged runtime. No images regenerated and R2-F1 remains unanswered pending complete validation.
- 2026-11-15 10:52 [builder gpt-sol-xhigh] Added and passed the real saved-prefix publication regression rejected_current_pose_cannot_bypass_a_step_edge: 1 passed in 21.07 s. It proves the short centre ray misses actual step support, the planning ray sees it, the irreparable current pose returns an error, and ground/applied tick/response/motion remain the last published values. This closes the publication-classification test gap without relaxing any physical bound. The unchanged-runtime full matrix has 36 passing cases so far; no complete pass is claimed.
- 2026-11-15 11:15 [builder gpt-sol-xhigh] The final fixed-branch matrix now has 44 passing cases. Both small and tall cohort tests are ok, each completing all 17 release/length/pulse cases; all report first invalid none. Seven normal-height cases remain running. This includes h21, j21, both round-2 tall controls and all tall release lengths under the unchanged actual-bone bounds. Complete matrix reporting and images still wait for the remaining cases.
- 2026-11-15 11:36 [builder gpt-sol-xhigh] Captured the actual normal j-prefix at tick 220 under target/stairs-18-211-220-branch-prefix.ron. The self-contained ignored normal_reentry_preparation diagnostic builds it from the committed timing and checks fixed phase 3: current and nominal feasible, viability residual 6.359601310784502e-17, 1 passed in 13.85 s. This is preparation evidence only, not a physical case pass; the full matrix continues unchanged with its normal search order. No runtime phase override was added. Latest complete measurement count is 47; four normal cases remain.
- 2026-11-15 11:42 [builder gpt-sol-xhigh] Complete real-runtime physical gate passes: 51 cases, all three cohort tests ok in 3268.39 s, exit 0, first invalid none throughout. Sorted docs/grounding-stairs-matrix.json verifies the exact expected case set and every unchanged 30/150/30 mm bound, recording maxima with tick and bone. Per-height sole/absolute/correction maxima in mm: 14 dm 29.499407/97.856550/29.503902; 18 dm 29.499995/116.879881/29.502149; 21 dm 29.499464/134.992983/29.507733. Started regeneration of only the nine new stair goldens after this gate. Full make test, final build/lint, captures, finding response and Verify still remain.
- 2026-11-15 12:01 [builder gpt-sol-xhigh] The stairs-captures Try it target passes (exit 0), including its locked release demo build and both headless h21/j21 scripts through tick 599. Inspected all seven captures at h 162/180/215/240 and j 227/245/266, plus all nine regenerated original-script goldens; poses and tread contacts are coherent. Only the nine new WP goldens changed. Preserved the interrupted captures and dumps under .orchestration/tasks/wp0082-stairs-21-{blip,restart}/ before any sweep. Current full make lint passes (6.98 s). Full serial make test is running via the task driver, which records its real exit code and elapsed time outside target/; fresh CLI comparisons are included there. No source changes are planned while it runs.
- 2026-11-15 12:22 [builder gpt-sol-xhigh] The first full make test was interrupted externally before completion: its task runner returned signal status 143, and no make exit result was obtained. The last log update was 12:09:46 while the original stair correction test was running; no assertion failure was reported. A /proc cwd audit confirms no test children from this checkout remain. Preserved the partial log and explicit interrupted-run metadata with make_exit_code null. Restarting the unchanged full make test directly, without the extra Python parent, into a separate retry log. Existing slope/turn goldens and pinned gallery dump passed before the interruption; no complete suite pass is claimed.
- 2026-11-15 13:04 [builder gpt-sol-xhigh] The direct full make test retry passes the original stair correction fixture in the test profile, along with all active grounding regressions, unchanged slope/turn goldens and the pinned gallery dump. It has advanced into the headless rendering/save/fresh-process suite. The retry remains active; no complete workspace pass is claimed yet. Runtime code remains frozen.
- 2026-11-15 13:20 [builder gpt-sol-xhigh] Approval WP-0082-A1 was granted and used exactly once to apply the reviewed root Cargo.toml development profile. Physics now uses opt-level 2 with debug assertions and overflow checks explicitly enabled; release settings, solver limits, fixtures and all bounds are unchanged. Superseded the old unoptimized full run after its 14 grounding tests and 11 headless tests passed. Stopped only validated owned test PIDs, including orphaned children identified by the old test session group, and removed their known temporary outputs. The partial retry log remains preserved and is not a complete suite pass. Starting fresh standard validation with the approved default profile.
- 2026-11-15 13:25 [builder gpt-sol-xhigh] With approved WP-0082-A1 applied, fresh standard make lint passes (exit 0, 12.25 s). Started the unchanged standard make test command in .orchestration/tasks/wp0082-profile-make-test.log, now using the approved default physics optimization with assertions and overflow checks enabled. The old partial logs and approval evidence remain preserved; no full suite pass is claimed yet.
- 2026-11-15 13:37 [builder gpt-sol-xhigh] Approved-profile standard make test passes all 14 active grounding regressions in 440.13 s, including original three-height stairs, unchanged slope and turn goldens, and the gallery dump pin. It has advanced into the 11-test headless suite; no complete workspace pass is claimed yet.
- 2026-11-15 13:37 [builder gpt-sol-xhigh] Timing correction to the preceding entry: the grounding suite reports 388.98 s, not 440.13 s. Its actual result is 14 passed, 0 failed, 22 ignored. The raw approved-profile log is authoritative; headless tests continue.
- 2026-11-15 13:41 [builder gpt-sol-xhigh] Approved-profile full make test passes all 11 headless tests in 280.39 s, including fresh-process grounding, existing goldens, save/load, and hostile encounter. The recorded hostile-position pin also passes. Island tests are now running; full workspace validation remains in progress.
- 2026-11-15 16:22 [builder gpt-sol-xhigh] The deliberate turn interruption ended the approved-profile test terminal before completion. No owned test processes remain. Partial results include 14 grounding tests in 388.98 s, 11 headless tests in 280.39 s, and both island tests in 150.76 s; no assertion failure or full make result is reported. Preserved partial status with make_exit_code null. Restarted unchanged make test using a detached owned runner with persistent PID, output and exact completion status under wp0082-profile-durable-make-test.*.
- 2026-11-15 16:34 [builder gpt-sol-xhigh] Durable unchanged make test retry passes all 14 active grounding tests in 403.12 s, with 0 failed and 22 ignored. Existing slope and turn goldens and gallery pin pass again. It has advanced into the full headless suite; completion status remains running.
- 2026-11-15 16:38 [builder gpt-sol-xhigh] Durable make test retry passes all 11 headless tests in 274.74 s, with 0 failed, and the hostile-position pin. Island replay passes; island goldens are running. The retry remains active with persistent exact completion status.
- 2026-11-15 16:42 [builder gpt-sol-xhigh] Durable standard make test has reached the 12-test stairs integration target after passing island, outfit, recording and deterministic replay suites. Exact all-phase/reversed-fade geometry, body-height rejection and unsupported clocks already pass. The complete physical matrix, saved continuations and fresh-process CLI comparisons are active. make fmt-check and git diff --check pass on the unchanged runtime tree.
- 2026-11-15 16:44 [builder gpt-sol-xhigh] The approved-profile standard stairs suite passes the complete 17-case small-height physical cohort. Normal/tall cohorts, saved continuations, goldens and fresh-process CLI checks remain active; no full workspace pass is claimed.
- 2026-11-15 16:52 [builder gpt-sol-xhigh] The first independent fresh-process stair worker passes in 621.56 s and the replay test starts its second process for exact comparison. The full small-height physical cohort already passes; normal/tall, golden/save, and CLI dump comparisons remain active. No assertion failures are reported.
- 2026-11-15 16:58 [builder gpt-sol-xhigh] Approved-profile original-script stair goldens and full saved preparations pass. Temporary CLI script progression confirms completed exact two-process comparisons for 149/3, 199/5 and 161/1 at 1.4 and 1.8 m, plus 211/9 at 1.4 m. Tall CLI comparisons, remaining physical cohorts and independent original replay remain active; no full target pass is claimed.
- 2026-11-15 17:01 [builder gpt-sol-xhigh] Standard stair_replay_in_a_fresh_process passes: independent original-script workers pass in 621.56 s and 542.31 s, then their dumps compare identically. Original-script goldens and full saves also pass. Remaining stair work is the normal/tall physical matrix and short-release CLI comparisons; full workspace command is still active.
- 2026-11-15 17:25 [builder gpt-sol-xhigh] Standard approved-profile stairs tests pass the complete tall-height physical cohort: all 17 cases, including h21, j21, both controls and the walking pulse. Together with small height this is 34 physical cases passing. Normal-height matrix and short-release CLI comparisons remain active; original goldens/saves and independent replay already pass.
- 2026-11-15 17:54 [builder gpt-sol-xhigh] Approved-profile standard make test now passes all three physical matrix cohorts: all 51 cases at every height, including controls, h/j interruptions and the walking pulse, under unchanged actual-bone bounds. Original stair goldens/full saved continuations and two-process original replay also pass. Only short-release CLI comparisons remain within the stairs target; remaining workspace targets and docs follow afterward.
- 2026-11-15 18:06 [builder gpt-sol-xhigh] The first normal-height 211/9 headless CLI run finishes successfully through tick 599 with every requested dump; its second independent process is active. Tall 199/5 also runs its second independent process. All 51 standard-profile physical cases, original goldens/full saves and original fresh-process replay already pass. Remaining work is CLI comparisons, remaining workspace targets/doc tests, build, finding response and Verify.
- 2026-11-15 18:20 [builder gpt-sol-xhigh] Both review control timings, 149/3 and 199/5, now pass exact two-process CLI dump comparisons at all three heights: all six control pairs complete. Tall CLI progression has advanced to 161/1. The normal 211/9 second run and remaining interruption/pulse comparisons continue; all 51 physical cases already pass in the standard profile.
- 2026-11-15 18:25 [builder gpt-sol-xhigh] Exact two-process CLI comparisons now pass release 161/1 at all three heights, including the reported h21 interruption. Tall progression has reached 211/9. Both review controls already compare exactly at every height; all 51 physical cases pass. Normal 211/9 second process and remaining pulse/j comparisons continue.
- 2026-11-15 18:41 [builder gpt-sol-xhigh] Reported j21 timing now passes exact two-process CLI dump comparisons, including interruption, re-entry, late deck and final dumps. Tall CLI progression has reached the final walking-pulse case. h21 and both review controls already compare exactly at every height; normal 211/9 second run remains active. All 51 physical cases pass.
- 2026-11-15 19:14 [builder gpt-sol-xhigh] Release 211/9 now passes exact two-process CLI dump comparisons at every height, including the costly normal re-entry case. Both reported h21/j21 timings and both review controls compare identically across fresh processes. The final normal-height walking-pulse pair is active; all 51 physical cases, original goldens/saves and original fresh replay already pass.
- 2026-11-15 19:16 [builder gpt-sol-xhigh] Complete standard stairs integration target passes: 11 passed, 0 failed, 1 diagnostic ignored, 9175.93 s. This includes all 51 actual-bone timing cases, original goldens and full saved continuations, independent original replay, and all 30 CLI runs with exact paired dump comparisons across both controls, h/j and pulse at every height. Terrain suite also passes 5 tests in 83.77 s. Full workspace execution continues into UI and remaining crates/doc tests.
- 2026-11-15 19:19 [builder gpt-sol-xhigh] The full standard run continues without failures past the remaining demo, physics and rendering targets, including terrain, shadow, water and weather regressions. Tool CLI diff/report checks pass; pixel-stability crawl tests are active. Workspace doc tests and final make exit still remain.
- 2026-11-15 19:24 [builder gpt-sol-xhigh] Full unchanged standard make test passes with exact make exit 0 in 10876.902555594 s, recorded by the durable runner. All workspace targets and doc tests finish, including all 51 physical cases, all 30 paired CLI runs, saved continuations, original goldens/pins and pixel-stability crawls. Starting final serial make build; no runtime source has changed during validation.
- 2026-11-15 19:27 [builder gpt-sol-xhigh] Final standard make test passes with exit 0 in 10876.902555594 s, including every workspace target/doc test, all 51 physical cases and all 30 fresh CLI runs. Stair target: 11 passed, 1 diagnostic ignored, 9175.93 s. Locked make build passes, Cargo 28.69 s. Approved-profile make lint, make fmt-check and git diff --check pass. All affected captures are inspected, existing references unchanged, evidence and interrupted-run history are recorded, and R2-F1 is answered fixed. Running WPO Verify without changing the Verify commands.
- 2026-11-15 19:29 [builder gpt-sol-xhigh] Final WPO Verify passes with exit 0 in 20.47781023299831 s and automatically sets status to review. It reports whole-workspace make lint, Cargo format check and workspace Clippy passing. Separate standard make test already completed all workspace targets and doc tests with exit 0, as did locked make build. Every step is complete and every open finding is answered. Final Handoff records all evidence, inspected captures, preserved interruption history and uncapped search-cost limitation; no runtime changed after validation.
- 2026-11-15 19:30 [runner] settled a builder session that outlived its runner (gpt-sol-xhigh): ok
- 2026-11-15 19:30 [runner] the previous runner stopped mid-build; that round is not counted (2 rounds so far)
- 2026-11-15 19:30 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-15 19:30 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 19:30 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 19:43 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error (Antigravity provider session (claude-opus-5-5, thinking_level high) could not read the WPO prompt file: its pre-tool hook denies paths outside the session's allowed workspaces (the worktree, T3 attachments, provider tmp). No review was performed.))
- 2026-11-15 19:43 [runner] verified and review passed; done

- 2026-11-16 03:20 [orchestrator] merge gate killed at WPO's 120 min limit; make the stairs suite fit make test (Context); status changes_requested
- 2026-11-16 03:20 [runner] round 3 started for builder frontier
- 2026-11-16 03:20 [runner] recovery report: the runner stopped while it was writing; 34 files written, 0 deleted since 03:21; 0 of 3 Verify commands fail
- 2026-11-16 03:22 [builder gpt-sol-xhigh] Read the full recovery request and scheduling directive. The current checkout has the completed reviewed runtime; only the WP is dirty. Full sweeps still run by default. Splitting scheduling only, retaining all physical assertions, original goldens, saved preparations and fixtures; next measure the fast stairs target under gate caps.
- 2026-11-16 03:34 [builder gpt-sol-xhigh] Initial scheduling split passes: 10 tests, 0 failed, 8 ignored, stairs binary 608.72 s under CARGO_BUILD_JOBS=8 RUST_TEST_THREADS=4 LP_NUM_THREADS=2; wall including compilation 622.129 s. The stop attempt found no live driver because the run had already completed, so nothing was terminated. Keeping one h timing at tall height and two cases at smaller heights; measuring the permitted demo opt-level 2 with assertions and overflow checks preserved before the complete release target.
- 2026-11-16 03:43 [builder gpt-sol-xhigh] Revised default selection and demo opt-level 2 pass: 10 tests, 0 failed, 8 ignored; stairs binary 517.96 s under gate caps, 541.265 s including compilation. Physical maxima match the baseline. This measured binary still had sequential golden/save heights; final source splits them into three harness-scheduled tests without changing playback assertions. Starting make -C games/demo stairs-full once on final scheduling source; next full workspace test, build and Verify.
- 2026-11-16 03:48 [builder gpt-sol-xhigh] The new stairs-full target passes all 17 small-body physical cases. Tall h21, j21 and the previously infeasible 199..200 transition also pass with first invalid None. Complete normal/tall cohorts, original fresh-process replay and the 30-run CLI sweep remain active. Source and physical assertions remain unchanged.
- 2026-11-16 03:55 [builder gpt-sol-xhigh] Full original-script fresh-process replay passes: independent workers 271.87 s and 259.70 s, all 15 paired dumps identical. Full small cohort is complete; tall h/j and walking pulse pass unchanged posed-bone bounds. Remaining normal/tall timing cases and headless CLI sweep continue on frozen source; no complete stairs-full pass claimed yet.
- 2026-11-16 04:10 [builder gpt-sol-xhigh] stairs-full now passes complete small and tall physical cohorts: 34 cases, first invalid None throughout, all original 30/150/30 mm bounds retained. Full original fresh-process replay also passes. Remaining normal timing cases and full CLI dump comparisons continue; no source change, fixture regeneration or full target pass is claimed.
- 2026-11-16 04:31 [builder gpt-sol-xhigh] The new stairs-full target passes every physical matrix case: 51 at all three heights, all cohort tests ok, first invalid None throughout. Full original-script fresh-process replay passes too. Only full headless CLI dump comparisons remain in this target; final exact matrix/report comparison and workspace validation follow target completion.
- 2026-11-16 04:44 [builder gpt-sol-xhigh] Full CLI sweep continues after the physical gate. Owned-process audit shows tall progression from 199/5 control to 211/9 and normal 211/9 now has completed 221/228 re-entry dumps; normal CPU consumption increased from 89.95 to 495.92 s. This is measured ongoing replay work, not a complete sweep pass. Source remains frozen and no physical limits changed.
- 2026-11-16 05:18 [builder gpt-sol-xhigh] Final diff audit confirms six focused files only: Cargo profile, stair test scheduling/Makefile, README and grounding/WP docs. No runtime, assets, goldens, saved fixtures, lockfile or version changed; git diff --check passes. Raw full-target log has no panic, FAILED marker or demo error. Full CLI replay remains active; workspace test/build/Verify still follow it serially.
- 2026-11-16 05:22 [builder gpt-sol-xhigh] make -C games/demo stairs-full passes once on final source: 5 tests, 0 failed, 15 filtered; binary 5859.74 s, exact make exit 0 and wall 5911.237893 s including compilation under gate caps. All 51 cases exactly match every recorded maximum/tick/bone; full original fresh replay and all 30 paired CLI runs pass. Evidence is wp0082-scheduling-full.log/.json and full-summary.json. Starting standard make test serially to measure the final default stairs binary and validate every workspace/doc target.
- 2026-11-16 05:34 [builder gpt-sol-xhigh] Standard capped make test passes the grounding suite: 17 passed, 0 failed, 22 ignored in 372.29 s, including original stairs, slope/turn goldens and existing pinned regression checks. Demo library passes 48 tests with 4 ignored in 95.80 s. Headless/rendering suites and the final default stairs binary remain ahead; no whole-workspace pass claimed yet.
- 2026-11-16 05:41 [builder gpt-sol-xhigh] Standard make test passes all 11 headless tests in 441.26 s with 0 failed, including unchanged goldens, fresh-process replay and save/load. Grounding already passed 17 tests in 372.29 s. Remaining demo/render/tool targets, final default stairs timing and doc tests continue; exact make completion is still pending.
- 2026-11-16 05:54 [builder gpt-sol-xhigh] Final default stairs binary meets the gate budget: 12 passed, 0 failed, 8 intended ignores in 421.83 s (7 min 1.83 s) under CARGO_BUILD_JOBS=8 RUST_TEST_THREADS=4 LP_NUM_THREADS=2. All original goldens and full saved preparations, 5 representative physical cases, short subprocess/CLI replay, geometry, clock and height checks pass. Complete full sweeps already passed separately. Remaining workspace/render/tool/doc targets still run; build and Verify follow serially.
- 2026-11-16 06:05 [builder gpt-sol-xhigh] Standard make test passes completely with exact exit 0: all workspace/all-targets and doc tests, default stairs 12 passed/8 ignored in 421.83 s, grounding 17 passed, headless 11 passed, unchanged goldens/pins and pixel-stability crawls. Complete full sweeps already passed separately. Exact status and raw output are in wp0082-scheduling-test.json/.log. Starting make build serially; then finish Handoff and WPO Verify.
- 2026-11-16 06:06 [builder gpt-sol-xhigh] All required scheduling evidence is complete: default stairs 12 passed in 421.83 s, full target 5 passed/all 51 exact physical rows plus complete replays, standard make test exit 0 in 2570.599798 s and locked make build exit 0 in 41.057683 s. Try it, README and Handoff document the target and exact logs. No physical bound, fixture, image, runtime code, lockfile or version changed; no commit or reviewer started. Running final WPO Verify now.
- 2026-11-16 06:07 [builder gpt-sol-xhigh] Final WPO Verify passes, exit 0 in 20.422296 s, and automatically sets status to review. It reports whole-workspace make lint, format check and Clippy passing; separate standard make test and locked make build already pass. Final default stairs meets budget at 421.83 s; full target passed once with all 51 physical rows exact and complete replays. Handoff contains exact evidence and the benign already-completed stop attempt. No source changed after validation; no version bump or commit made.
- 2026-11-16 06:08 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-16 06:08 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 06:08 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 06:11 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error (Antigravity provider session (claude-opus-5-5, thinking_level high) could not read the WPO prompt file: its pre-tool hook denies paths outside the session's allowed workspaces (the worktree, T3 attachments, provider dirs). No review was performed.))
- 2026-11-16 06:11 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-15 03:21)
Revised [WP-0082](/home/grunclepug/code/.worktrees/oxel/t3-b65fd118-e029f37d008b2ea6/docs/plan/wp/WP-0082-grounded-feet-on-stairs.md:25) with an explicit contact-recovery contract, an interrupted-fade audit, and a timing regression matrix.

Both rounds expose the same recovery failure. R2-F1 remains blocking; R1-F1 stays resolved. Goal, acceptance criteria, Progress log and Review are unchanged. `git diff --check` passed; runtime tests were not rerun for this document-only revision.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 02:21)
Review 1 of WP-0082 is done. The verdict is CHANGES_REQUESTED, because of one blocking finding: the new `--stairs` demo exits with an error for ordinary input.

**Checks I ran**
- **Stair test:** `cargo test --release -p oxel-demo --test grounding stair_correction_does_not_pop -- --nocapture` passed (exit 0). Its maxima match the Handoff and `docs/grounding-stairs.md` exactly:
  - 1.4 m: 29.496 / 94.959 / 29.472 mm
  - 1.8 m: 29.498 / 114.276 / 29.498 mm
  - 2.1 m: 29.499 / 127.689 / 29.494 mm
- **Try it:** the `replay --stairs` subcommand exists (I checked its `--help`). The `headless --stairs 18 --adapter software --script games/demo/tests/scripts/stairs-18.input.ron` command runs the committed script with exit 0, ending on the deck at z = 6.655.
- **Goldens:** I looked at `stairs-14-215`, `stairs-18-285` and `stairs-21-328`. The feet sit on the treads and nothing looks wrong. No existing golden or pinned `.ron` changed.
- **Variants:** I wrote my own input scripts in the scratchpad and ran them with `target/release/oxel-demo headless --stairs H --adapter software`:

| Run | Height | Input change from the committed walk | Result |
|---|---|---|---|
| s1 | 18 | pause 199–228 | exit 0 |
| s3 | 18 | no pause | exit 0 |
| s4 | 18 | pause 119–178 | exit 0 |
| s8 | 18 | pause 100–111 | exit 0 |
| s5 | 14 | 3-tick release at 149–151 | exit 0 |
| s6 | 21 | 3-tick release at 149–151 | exit 0 |
| e14/e18/e21 | all | committed walk, extended past its end | exit 0 (she walks off the deck and falls) |
| s2 | 18 | 3-tick release at 149–151 | **exit 1** |
| s7 | 18 | 5-tick release at 199–203 | **exit 1** |

FINDING R1-F1 BLOCKING games/demo/src/stairs.rs:99
  Basis: a defect reproduced on the real code path and the real data. Command: `target/release/oxel-demo headless --stairs 18 --adapter software --script <s2> --dumps 400,450,500,515 --out <dir>`. Script s2 (scene "stairs-18", ticks 539) is the committed walk except that Forward is held for frames 59..148 and 152..538, a 3-tick release. Output: `oxel-demo: tick 515: stair contacts rejected at tick 516: 0.02663297584013033`, exit 1. It failed the same way on two separate runs. Script s7 (Forward held 59..198 and 204..538) gives `stair contacts rejected at tick 516: 0.0006723748210240854`, exit 1. The tick-515 dump puts her on the upper deck at feet (0, 2.02, 7.562), standing on flat support.
  Problem: `Stairs::step` ends the simulation with `ensure!(result.feasible && result.forecast_feasible)`. Whether the planner's forecast stays feasible near the deck's far edge depends on gait phase, so ordinary play in the new `--stairs` mode can end the game on the deck. README says "Hold W to walk in this mode", so `play`/`replay` users will release W briefly. The tests cover only one pause timing, and the committed script stops at z = 6.655, before the region where the failures appear.
  Fix: don't end the simulation when a solve is rejected. At least, don't fail on `forecast_feasible` alone. Instead hold or blend out the last valid contacts. Add a stairs.rs or grounding test that plays a second pause/tap timing (for example the s2 script) through the deck.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:1564
  Basis: the SPEC 5.15 claim "Physics supplies conservative tread interiors" holds only for flat treads.
  Problem: `cached_region` probes the edges of flat cells only. For a sloped hit it keeps ±1.2 m bounds around the probe point, which are not conservative. That doesn't affect the hall's flat treads, but the SPEC line overstates the API's guarantee.
  Fix: probe sloped regions' extents too, or qualify the SPEC sentence ("flat tread interiors").

FINDING R1-F3 NON-BLOCKING games/demo/tests/stairs.rs:76
  Basis: test gap. Every stair test uses the same pause at 240 and restart at 300, and ends before the deck edge.
  Problem: R1-F1 shows that feasibility depends on pause timing, which nothing in the suite exercises. Criterion 1 names "pausing and restarting" in general.
  Fix: add at least one more input timing (a short tap mid-walk) at each height, asserting feasibility and the posed-bone bounds.

FINDING R1-F4 NON-BLOCKING docs/grounding-trajectory.md:386
  Basis: a doc claim the change made false.
  Problem: the doc still says "`walking_up_the_hall_stairs` and `stair_correction_does_not_pop` retain their original stair fixture and bounds as ignored WP-0082 tests". This WP deleted the first and made the second active and asserting. The new pointer note above it doesn't correct that sentence.
  Fix: update or annotate that sentence.

FINDING R1-F5 NON-BLOCKING crates/oxel-physics/src/walker.rs:1158
  Basis: performance in a per-tick simulation call. No acceptance criterion or SPEC budget covers it, and the Handoff discloses it.
  Problem: the planner is an 80-iteration outer loop around a 2048-iteration splitting solve, plus a lazy combinatorial search over tread choices. The builder measured worst ticks of 93.978 ms (normal) and 530.597 ms (tall) against a 16.7 ms tick, so interactive `--stairs` play will hitch at landings and restart. I did not re-measure this.
  Fix: covered by WP-0106 as the Handoff says. Bound the work or the iteration count there.

ORCHESTRATOR: the demo's stair mode publishes a solver forecast as a hard gameplay precondition. WP-0106 should state what a game does when `probe_stair_ground` reports a rejected solve, so other games don't copy the abort.

**Where I found nothing**
- **Determinism:** the changes use no `HashMap`, wall-clock reads or std transcendental calls. They use `libm`, a `BTreeMap` and exact comparisons for cache reuse.
- **Old data and snapshots:** `GroundShape`'s new fields use serde defaults, so old saves and dumps still load. Snapshots carry no forecast.
- **Spec and README:** the SPEC 5.15 rewrite, the `StairTracks::sample` fade/reversal handling, and the build-time bake match the code. README changes are limited to the new flag and mode.
- **Bake accuracy:** the exact-geometry and neutral-plane tests are present.
- **Other acceptance criteria:** I found no problems with criteria 3 and 4. The runner's Verify pass covers `make lint`/`make test`.
- **Not verified:** I did not check the 9.963 mm knee-plane figure.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-15 03:16)
RULING R1-F1 RESOLVED: The abort is gone. `Stairs::step` no longer calls `ensure!`, so the simulation keeps running (`games/demo/src/stairs.rs:99-105`). The release binary was rebuilt after every source change. I ran the reported 149..151 timing (with `--dump-every 1`) and 29 more variants: ten release timings at 1.4, 1.8 and 2.1 m, all ending past the deck. Every run exited 0. I re-measured the 2.1 m 149..151 case with my own harness and got 29.487 / 129.803 / 29.499 mm, the same as `docs/grounding-stairs.md`. The policy used to fix it causes a different defect, raised below as R2-F1.

FINDING R2-F1 BLOCKING games/demo/src/stairs.rs:102
  Basis: acceptance criterion 1, "On the hall's stairs, standing, walking, pausing and restarting, each planted foot's sole stays within 3 cm of the tread under it at 1.4, 1.8 and 2.1 m (headless test on the runtime path)", and criterion 2, "Over that script no bone's correction changes by more than 3 cm between consecutive ticks". This is a defect I reproduced on the real code path with the real data.
  - **Inputs:** two stair-21 scripts that differ from the tap script only in their timings.
    - h21: Forward held for frames 59..160 and 162..598, a one-frame release.
    - j21: Forward held for frames 59..210 and 220..598, a nine-frame pause in the middle of the flight.
  - **Holds:** `target/release/oxel-demo headless --stairs 21 --adapter software --script <h21> --dump-every 1` exits 0. However, `ground.origin` stops matching `walker.body.feet` and stays frozen at (0, 0.020, -0.327) from tick 163 to tick 256. Over those ticks the body climbs from y = 0.020 to y = 1.194, so the renderer applies a correction solved at the foot of the stairs for 94 ticks of climbing. j21 holds a stale pose from tick 227 to 265, from z = 1.093 to z = 2.044.
  - **Measurement:** a scratchpad crate (`/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-b65fd118-e029f37d008b2ea6/7b33510f-939f-48df-a0dd-9b74979cb181/scratchpad/meas/src/main.rs`) copies the measurement loop of `short_releases` exactly and takes any script. Its results:

    | Run | Sole maximum | Absolute motion | Correction motion |
    |---|---|---|---|
    | h21 | **348.7 mm** (tick 180) | 127.7 mm | **37.1 mm** (tick 202) |
    | j21 | **221.7 mm** (tick 245) | 128.3 mm | **66.2 mm** (tick 266) |
    | a21 (control, 149..151) | 29.487 mm | 129.803 mm | 29.499 mm |

    The h21 sole error is already 82.5 mm at tick 162, the restart tick, which still had a fresh pose. In the shots, the h21 frames at 215 and 240 show visibly stiff legs compared with i21 at the same tick.
  - **Other variants:** d21 (one held tick, at 175) and f14 (at 254) also hold a pose on the stairs. Only 2.1 m produced long holds.
  Problem: when the current solve is rejected, round 2 keeps the last `GroundPose`. On the canonical path that pose is a set of joint-angle and pelvis offsets applied on top of the advancing clip (`crates/oxel-anim/src/grounding.rs:130-175`). Holding it while she walks therefore lifts her feet off the treads or pushes them through. After a short release at 2.1 m, the current solve keeps being rejected for up to about 1.5 s. Round 1 would have aborted on these same inputs. The two timings the tests cover (149..151 and 199..203) are among the few where a hold happens only after she leaves the deck at z > 8.
  Fix: find out why the current prefix stays infeasible after a one-frame release or a short mid-flight pause at 2.1 m. The interrupted walk→idle→walk fade at tick 161/162 is the first suspect, since tick 162's freshly published pose is already 82.5 mm off. Re-prepare contacts, or blend out to conventional grounding, instead of holding stale angles. Add the h21 and j21 timings (or a sweep of release lengths and starts) to `short_releases` at all three heights.

ORCHESTRATOR: `short_releases` only bounds the timings it was written for. A small sweep of release frames and lengths at each height, measuring bounds rather than just exit status, would have caught both R1-F1 and R2-F1. WP-0106, or this WP's criterion 1 wording, could require one.

**Where I found nothing new**
- **R1-F4:** the doc change in `docs/grounding-trajectory.md:386` is now accurate.
- **README:** the new section and the Configuration table are limited to the new flag and mode.
- **Round-2 docs:** the claims in `docs/grounding-stairs.md` match what I measured for the two committed timings.
- **Determinism:** all 30 CLI runs ran without error, and round 2 adds no non-deterministic constructs.
- **Not re-run:** I did not re-run `make test` or `make lint`; the runner's Verify pass covers them.

VERDICT: CHANGES_REQUESTED
### Review 3, round 2 (claude-opus-high for review, 2026-11-15 19:43)
RULING R2-F1 RESOLVED: I tested the fix with my own harness on timings outside the builder's matrix. The harness copies the measurement loop of `measure_release_cases` exactly: `sample_state` + `apply_ground` on the posed rig, real hall ray casts under each planted ball, and every bone's absolute and correction motion. It also counts ticks where the published `ground.origin` differs from the body's feet, which is how review 2 spotted the held stale pose. Its source is `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-b65fd118-e029f37d008b2ea6/4355565d-ea2a-4c90-9b71-949551e3da21/scratchpad/meas/src/main.rs`, run in release.
- **Control:** reported h21 (Forward 59..160, 162..598) gives 29.478 / 129.755 / 29.493 mm sole / absolute / correction. Before the fix it gave 348.7 / 127.7 / 37.1 mm. These numbers equal the 21 dm 161..162 entry in `docs/grounding-stairs-matrix.json` to every digit. No stale-origin ticks.
- **New timings, none in the 51-case matrix:** every run reports first invalid `None` and 0 stale-origin ticks. Every run exits 0, with no stair-contact error.
  - Releases at 2.1 m (start..restart): 120..124, 139..142, 174..176, 186..189, 229..232, 249..256, 269..271, 279..295, 310..313, 349..351 and 400..410.
  - Double interruption at 2.1 m: 160..162 and 198..204.
  - Original 240–299 pause followed by a 3-frame blip on restart (299..300, then 304 on): 1.4, 1.8 and 2.1 m.
  - One-tick walk pulse at 260 during the long pause: 1.4, 1.8 and 2.1 m.
  - The 174..176, 249..256 and double-interruption timings at 1.4 and 1.8 m. The 1.4 m runs were repeated at 719 ticks so they reach the end of the deck.
  - Worst values over all 30 runs: sole 29.4999 mm, correction 29.5066 mm/tick, absolute 142.48 mm/tick.
- **Why it holds:** the published pose is now always a certified current solve. When the current solve is rejected, `probe` retries from the last applied response (`crates/oxel-physics/src/walker.rs:1992-2030`). The stale-angle hold is gone; the demo publishes only feasible results (`games/demo/src/stairs.rs:115-117`).
- **Fresh-process replay:** I did not re-run the 30 CLI dump pairs or the full `make test` (the runner's Verify and the Handoff cover them). My harness reproducing the matrix numbers exactly in a separate process and build is independent evidence of determinism.

FINDING R3-F1 NON-BLOCKING games/demo/src/stairs.rs:210
  Basis: this is a build regression in a configuration the crate declares. `games/demo/Cargo.toml` says of the `client` feature: "Without it, only the simulation library builds."
  Problem: `cargo check -p oxel-demo --no-default-features --lib` now fails with `could not find walk in the crate root`. `stairs` is an unconditional public module, but `Stairs::extract` calls `crate::walk::look_at`, and `walk` only builds with `client`. Nothing in the repository builds that configuration today, so it doesn't block.
  Fix: build the camera with a local look-at, or make `walk::look_at` available without `client`.

FINDING R3-F2 NON-BLOCKING games/demo/src/stairs.rs:92
  Basis: the interactive `play --stairs` mode becomes unusable in places. The Handoff discloses this and defers it to WP-0106; no acceptance criterion covers it.
  Problem: these are single simulation ticks measured in release:
  - 37.7 s at tick 300 (2.1 m, walk pulse at 260 during the pause);
  - 20.1 s at tick 305 (2.1 m, blip on restart);
  - 18.1 s at tick 296 (2.1 m, 279..295);
  - 26.3 s at tick 228 (1.4 m, double interruption).

  Most 2.1 m runs spend about 7.2 s on tick 156. A player who taps W at those moments sees the game freeze for tens of seconds. The README's "some pauses and restarts trigger long contact searches" understates this.
  Fix: in WP-0106, bound the phase-trial loop in `prepare` and the recovery re-plan. Meanwhile, consider quoting the measured worst case in the README.

FINDING R3-F3 NON-BLOCKING games/demo/src/stairs.rs:110
  Basis: a hypothetical; I did not reproduce it in any of the 30 runs above.
  Problem: if recovery fails while the body is supported, `ensure!` still ends playback with "stair contact recovery failed". That is the same user-visible failure as R1-F1. The WP's publication contract only forbids ending gameplay on a forecast rejection alone, so this is consistent with it. But any timing the planner can't recover still ends the demo instead of degrading gracefully.
  Fix: leave as is unless a reproduction appears. WP-0106 could define a measured blend-out fallback for this case.

ORCHESTRATOR: WP-0106's execution budget should cover the 20–38 s single-tick searches measured above (`Walker::prepare_stair_ground` phase trials plus the recovery re-plan in `probe`), not just p95 cost.

**Where I found nothing**
- **Acceptance criterion 3:** git status shows no modified existing goldens or pinned dumps; only the nine new stair goldens were added. I looked at `stairs-21-285.png` (paused on the stairs): she stands on the treads and nothing looks wrong.
- **Determinism:** `StairHistory` uses a `BTreeMap`. Phase trials are tried in a fixed order from the same cloned history, and the forecast cache is keyed by exact equality. Timing never selects behaviour.
- **Snapshots and saves:** the new `GroundShape` fields and the `StairHistory` round-3 fields use serde defaults.
- **SPEC 5.15 and docs:** the new "Interrupted stair gaits" text matches `prepare` and `probe` (phase trials only for a fresh idle-to-walk, recovery re-plan, applied tick advanced only when a pose is published). `docs/grounding-stairs-matrix.json` has 51 results, and the entry I compared matches my run exactly.
- **Try it:** `--stairs` exists, `headless --stairs 21 … stairs-21-blip.input.ron --ticks 1` exits 0, and the `stairs-goldens` and `stairs-captures` make targets exist with the paths the Handoff names.
- **Cargo.toml:** the profile addition was approved as WP-0082-A1 and only touches the dev profile. Cargo.lock is unchanged.
- **Not re-run:** `make lint`, `make test` and `make build` (the runner's Verify and the Handoff's logs cover them).

VERDICT: PASS
### Review 4, round 3 (claude-opus-high for review, 2026-11-16 06:11)
RULING: the ledger has no open findings.

No new BLOCKING or NON-BLOCKING findings.

ORCHESTRATOR: `make test` now covers the 51-case matrix, the original-script fresh-process replay and the 30-run CLI sweep only through `make -C games/demo stairs-full`, and nothing runs that target automatically. Consider running it in CI or at milestone end, so a regression outside the five default timings can't go unnoticed until the next stair WP.

**Scope.** Review 3 passed the runtime planner. This round changes only test scheduling, in six uncommitted files: `Cargo.toml`, `README.md`, `docs/grounding-stairs.md`, the WP file, `games/demo/Makefile` and `games/demo/tests/stairs.rs`. I checked each one against the Context section "Merge gate exceeded its time limit".

**Checks I ran**
- **Default subset.** The Context asks to keep one or two release/restart cases per body size. `make test` keeps (149..152, 161..162) at 1.4 m and 1.8 m and (161..162) at 2.1 m (`games/demo/tests/stairs.rs:101-119`), all through the unchanged `measure_release_cases`. It also keeps:
  - one short-script fresh-process replay: `fresh_process_short_stair_worker`, 5 dumps at 161/162/163/170/final, none of them colliding with the 599-tick end;
  - one headless CLI dump comparison: 1.4 m, 161..162;
  - the goldens and saved preparations, now one test per height;
  - the crossfade, clock and height-rejection tests.
  
  These five cases match the docs' "five representative physical cases".
- **Full target.** I ran `cargo test --locked -p oxel-demo --test stairs full_ -- --ignored --list`. It lists exactly the five intended tests: three matrix cohorts, `full_short_release_headless_dumps_are_deterministic` and `full_stair_replay_in_a_fresh_process`. The workers don't match `full_`, and their parents select them with `--exact <worker> --ignored`. Each new `#[ignore]` gives a reason. Before the split, `release_cases()` and the CLI case list held the same cases.
- **Assertions, fixtures and bounds.** None changed. `measure_release_cases`, `release_cases`, `playback` and the fixtures are untouched; `replay_short_releases` only takes its case list as a parameter now. `stairs-goldens` still matches all three height tests through its substring filter. `Cargo.lock` is unchanged since base.
- **Evidence logs**, all written after the last source edits (`stairs.rs` 03:39, `Cargo.toml` 03:33, `Makefile` 03:23):
  - `wp0082-scheduling-test.log`: the stairs binary reports "12 passed; 0 failed; 8 ignored … finished in 421.83s", inside the 10-minute budget.
  - `wp0082-scheduling-test.json`: exit 0 in 2570.60 s with the caps the Context names.
  - `wp0082-scheduling-full.log`: "5 passed; 0 failed; … finished in 5859.74s".
  - `wp0082-scheduling-full.json`: exit 0. Its summary records 51 cases with `exact_reference_match: true`.
  
  These match the Handoff and `docs/grounding-stairs.md` exactly.
- **Debug profile.** `[profile.dev.package.oxel-demo]` with opt-level 2 keeps debug assertions and overflow checks. The Context explicitly allows it, and the Handoff says which option was chosen and gives its measurements.
- **README.** The only change is the new `stairs-full` make target line, which this WP adds. That is allowed.
- **Try it.** `stairs-full` exists with the documented filter. The other commands were confirmed in review 3 and haven't changed.

**Where I found nothing**
- **Determinism:** the only scheduling changes are thread scope and argument passing, and no case order or input is affected.
- **Stale references:** the old test names appear only in historical Handoff or round-2 text.

**Not re-run:** `make test`, `make lint`, `make build` and `stairs-full`. The runner's Verify and the logs above cover them, and nothing in them looked wrong.

VERDICT: PASS

## Try it

From the main checkout after merging:

```sh
make build
target/release/oxel-demo replay --stairs 18 games/demo/tests/scripts/stairs-18.input.ron
target/release/oxel-demo headless --stairs 18 --adapter software --script games/demo/tests/scripts/stairs-18.input.ron --shots 215,285,328 --dumps 305,539 --out target/stairs-18
target/release/oxel-demo headless --stairs 18 --adapter software --script games/demo/tests/scripts/stairs-18-tap.input.ron --shots 515,516,539 --dumps 515,516,539,599 --out target/stairs-18-tap
make -C games/demo stairs-captures
make -C games/demo stairs-full
```

Watch the feet while walking, standing during the pause, and restarting. The
cutaway hides the hall walls and roof visually; collision uses the complete
unchanged hall. For other body sizes, use `--stairs 14` with
`stairs-14.input.ron`, or `--stairs 21` with `stairs-21.input.ron`.
The tap script briefly releases W mid-climb, crosses the deck, then walks
off its far edge. It must finish without a contact-planner error; compare
the 515/516 captures around the previously fatal forecast rejection.
The tall interruption captures are in `target/stairs-21-blip` and
`target/stairs-21-restart`; inspect the feet at 162/180 and 227/245 as well
as the resumed strides at 215/240 and 266.
The full stair target runs the complete physical timing matrix and replay
sweeps; ordinary `make test` keeps representative timings and the original
golden/save tests.

## Handoff

### Merge-gate scheduling, 2026-11-16

The scheduling split keeps h 161..162 at every height and 149..152 at 1.4 and
1.8 m in `make test`, one short-script fresh test-process
replay, one headless CLI dump comparison, all original stair goldens and
saved preparations, and the geometry, clock and height-rejection checks.
Every measured physical case uses the unchanged runtime, posed-bone and saved
transition assertions. The complete release matrices, original-script fresh
replay and headless dump sweep are ignored with explicit reasons and run by
`make -C games/demo stairs-full` in release mode. Its `full_` filter selects
exactly the five complete-sweep tests; replay parents select their ignored
subprocess workers explicitly. No runtime, fixture, golden, bound, tolerance
or version changed in this scheduling round. The earlier round evidence
remains recorded below.

The first split, with two physical cases at every height and the existing
demo development profile, passed: 10 tests, 0 failed, 8 ignored, 608.72 s in
the stair binary and 622.13 s including compilation. It used gate caps
`CARGO_BUILD_JOBS=8 RUST_TEST_THREADS=4 LP_NUM_THREADS=2`; exact evidence is
`.orchestration/tasks/wp0082-scheduling-stairs.{log,json}`. An attempted stop
found no live runner because the command had already finished; its assertion
failed harmlessly and nothing was terminated. The final selection moves the
extra tall control to the full sweep, and applies the explicitly permitted
`oxel-demo` development optimization level 2 with debug assertions and overflow
checks enabled. Release compilation settings remain unchanged.
The final scheduling also makes each height of the original golden/save
check a separate test, retaining all assertions and letting the harness
schedule the heights within `RUST_TEST_THREADS`.
Before that final height split, the revised selection and optimized demo
passed 10 tests, 0 failed, 8 ignored, in 517.96 s (541.26 s including
compilation) under the same gate caps. Exact evidence is
`.orchestration/tasks/wp0082-scheduling-stairs-optimized.{log,json}`.

`make -C games/demo stairs-full` passes once on the final scheduling source:
5 tests, 0 failed, 0 ignored, 15 filtered, test binary 5859.74 s. Exact make
exit is 0 in 5911.237893 s including compilation under the same gate caps.
Every maximum, tick and bone in all 51 physical cases exactly matches the
existing matrix report, with first invalid `None` throughout. Full
original-script replay also passes: independent workers finish in 271.87 s
and 259.70 s and all 15 paired dumps match. All 30 CLI runs pass their paired
dump comparisons for controls, h/j and pulse at every height. Exact evidence
is `.orchestration/tasks/wp0082-scheduling-full.{log,json}` and
`wp0082-scheduling-full-summary.json`. No fixture, bound or image changed.
The final standard `make test` passes all workspace targets and doc tests
with exact exit 0 in 2570.599798 s (42 min 50.60 s), under the same gate caps.
This includes 17 grounding tests in 372.29 s, 11 headless tests in 441.26 s,
island, rendering, tool and pixel-stability regressions, unchanged reference
images/pins and all doc tests. Exact evidence is
`.orchestration/tasks/wp0082-scheduling-test.{log,json}`. The locked release
`make build` also passes, exit 0 in 41.057683 s (Cargo compilation 40.26 s),
after its normal 6 GiB workspace sweep. Build evidence is
`.orchestration/tasks/wp0082-scheduling-build.{log,json}`. Final WPO Verify
passes, exit 0 in 20.422296 s, and automatically sets status to `review`.
It reports whole-workspace `make lint`, `cargo fmt --all --check` and
`cargo clippy --workspace --all-targets --locked -- -D warnings` passing;
the separate full `make test` supplies workspace/doc-test evidence.
Verification evidence is `.orchestration/tasks/wp0082-scheduling-verify.{log,json}`.
No source changed during the final full sweeps, workspace test, build or
verification; no version bump, commit or reviewer was started here.

The final default stair binary passes within the requested budget:
12 passed, 0 failed, 8 intended ignores, 421.83 s (7 min 1.83 s), under
`CARGO_BUILD_JOBS=8 RUST_TEST_THREADS=4 LP_NUM_THREADS=2`. It retains all
original goldens and full saved preparations, five physical cases, short
subprocess/CLI replay, and all geometry/clock/height checks. Full sweeps,
subprocess-only workers and the existing diagnostic account for the ignores.
The exact output is in `.orchestration/tasks/wp0082-scheduling-test.log`.

### Round 3 resumed, 2026-11-15

The final fixed-branch scalar implementation passes the complete real-runtime
physical gate: all 51 cases, all three cohort tests, exit 0 in 3268.39 s.
Every case has no invalid publication and satisfies the unchanged 30 mm sole,
150 mm absolute-motion and 30 mm correction-change limits. All affected
captures have been inspected. The final standard workspace tests, doc tests,
format check, lint and locked release build pass. R2-F1 is answered fixed.
WPO Verify passes with exit 0 and sets status to review.

| Height m | Sole maximum mm | Absolute maximum mm/tick | Correction maximum mm/tick |
| --- | ---: | ---: | ---: |
| 1.4 | 29.499407 | 97.856550 | 29.503902 |
| 1.8 | 29.499995 | 116.879881 | 29.502149 |
| 2.1 | 29.499464 | 134.992983 | 29.507733 |

`docs/grounding-stairs-matrix.json` records every expected release/length/pulse
case, each maximum with its tick and bone, and null first-invalid results.
The raw physical gate is `.orchestration/tasks/wp0082-branch-matrix.log`.

The causal planner repairs preparation before publication, keeps occupied
support until actual lift, and separates speculative controls from the last
applied response, differential motion and publication tick. Forecast rejection
alone remains nonfatal. Fresh walking can select a viable phase before its
fade has weight; reversed fades preserve the returning phase. Saved history
retains recovery, occupied support and re-entry exactly.

The final solver fixes cancellation between alternative landing treads by
holding one branch fixed while differentiating its scalar Euclidean distance.
The original nonlinear union validates every trial, and physical motion limits
remain vector norm balls. The six conic regressions pass, including the 4 mm
lowering witness. Authored-marker misses retain actual occupied support, and
future support loss ends forecasts without exempting the current sample.
The demo uses the planner's two-metre support query, closing the short-ray
publication bypass. The saved irreparable-prefix test rejects its invalid
current pose without advancing ground, applied tick, response or motion.
The final solver change preserves physical bounds and the phase-search order.
The original hall fixture, scripts and existing reference images are unchanged.

Current-source focused evidence:

* Original three-height fixture: 1 passed in 229.14 s. Sole/absolute/correction
  maxima in mm: 29.498/94.094/29.493, 29.499/106.307/29.498 and
  29.497/126.765/29.510. Log: `wp0082-branch-original.log`.
* Both pinned tall-prefix full saved continuations: 1 passed in 76.94 s.
  Tick 161 gives 29.499492/129.970558/29.508146 mm; tick 220 gives
  29.491085/128.288003/29.489033 mm, first invalid none.
  Log: `wp0082-branch-pinned.log`.
* Seven focused tall interruptions, including the walking pulse: 1 passed in
  323.05 s. Log: `wp0082-branch-focused.log`.
* All 48 phases, both fade directions and every reversal offset match the
  sampled/composed rig below 1e-10 m; 1 passed in 1.48 s, displayed discrepancy
  0.000000000000 m. The same active audit passes in the standard test run.
* Saved step-edge publication regression: 1 passed in 21.07 s.
  Log: `wp0082-publication-step-edge.log`; it also passes in the standard run.
* Ignored self-contained `normal_reentry_preparation`: actual tick-220 save,
  fixed phase 3 current/nominal feasible, viability 6.359601310784502e-17;
  1 passed in 13.85 s. This is diagnostic preparation evidence only. The full
  physical gate used the normal sequential phase search, with no override.

These logs are under `.orchestration/tasks/`. The actual normal prefix is
preserved at `.orchestration/tasks/wp0082-normal-prefix.ron`.

After the complete physical gate passed, the new stair golden/save test passed
in 261.23 s. All nine new images under `games/demo/tests/golden/` were inspected:

* `stairs-14-215.png`, `stairs-14-285.png`, `stairs-14-328.png`
* `stairs-18-215.png`, `stairs-18-285.png`, `stairs-18-328.png`
* `stairs-21-215.png`, `stairs-21-285.png`, `stairs-21-328.png`

They depict walking, paused and restarted poses from the original scripts;
their contacts reflect the revised causal preparation. Existing flat, slope
and turning goldens and pinned dumps are unchanged. `make -C games/demo
stairs-captures` passes, including the locked release demo build and both
headless h21/j21 recordings through tick 599. All seven additional images
were inspected: h at 162/180/215/240 and j at 227/245/266. The poses and tread
contacts are coherent through the formerly invalid intervals. Captures and
dumps survive sweep under `.orchestration/tasks/wp0082-stairs-21-blip/` and
`.orchestration/tasks/wp0082-stairs-21-restart/`.

WP-0082-A1 approved the exact root Cargo.toml profile patch and ownership.
It was applied exactly once via `run-approved`: development `oxel-physics`
uses optimization level 2, with debug assertions and overflow checks explicitly
enabled. Release settings, solver limits, fixtures and bounds are unchanged.
`make lint` passes in 12.25 s; `make fmt-check` and `git diff --check` pass.

The final unchanged standard `make test` completed under a detached owned runner.
Its output is `.orchestration/tasks/wp0082-profile-durable-make-test.log`;
the adjacent JSON records make exit 0 and 10876.902555594 seconds. It passes all
14 grounding tests in 403.12 s, all 11 headless tests in 274.74 s, island and
recording regressions, all 51 physical matrix cases at every height, original-script stair
goldens/full saves, and two fresh original-script processes with identical
dumps (workers 621.56 s and 542.31 s). The complete stair target passes:
11 passed, 0 failed, 1 diagnostic ignored, 9175.93 s. All 30 CLI runs complete
and every paired dump compares identically for both controls, h/j and the
walking pulse at every height. All remaining workspace targets and doc tests
pass, including existing rendering references and pixel-stability crawls.
`make build` passes with exit 0; its locked release compilation reports 28.69 s
in `.orchestration/tasks/wp0082-profile-make-build.log`, with exact exit status
preserved alongside it. `make fmt-check`, `make lint` and `git diff --check`
pass. The earlier interrupted logs are not used as complete suite evidence.

Earlier partial full-test logs remain preserved. The first Python runner
returned 143 without a make result; `wp0082-branch-make-test-status.json`
explicitly records a null make exit. The unoptimized direct retry passed
grounding, headless and island suites before being deliberately superseded
after approval A1; only validated owned processes were stopped. The first
approved-profile terminal was lost on the deliberate turn interruption after
passing grounding (388.98 s), headless (280.39 s) and island (150.76 s).
`wp0082-profile-make-test-status.json` also records no completed make result;
a process audit confirmed no owned children remained before the durable retry.
No assertion failure is reported for these interrupted runs, and none is
counted as a complete pass.

R2-F1 is answered fixed with implementation locations and the complete physical,
save/replay and workspace evidence. WPO Verify passes with exit 0 in 20.48 s
and sets status to review. Its reported checks are `make lint`, Cargo format
check and workspace Clippy; the separate full `make test` above supplies the
complete workspace/doc-test evidence. Verification output and exact status are
`.orchestration/tasks/wp0082-final-verify.{log,json}`. There is no version bump
or commit; WPO owns those. The 54-minute release timing gate demonstrates
substantial uncapped search cost. Hard execution budgets remain WP-0106;
this change makes no real-time claim. The following candidate and paused
notes are archived history, not the final validation status.

#### Rejected vector-future-cone candidate

The current runtime repairs contact preparation before publication, retains
occupied support until actual lift and independently validates current
controls against the last actually applied response. Forecast rejection
alone remains nonfatal. Saved history distinguishes applied response from
speculative controls, supports, recovery flags and controller predictions.
The paused handoff below describes the starting candidate.

Two additional model defects were reproduced and fixed:

* An authored sole can leave the deck while its corrected position still
  occupies it. The small nine-frame pause failed at tick 677, with 38.999152
  mm sole error: raw z=8.083581, corrected z=7.933419 on the 2 m deck.
  An independent actual-tread lower bound needed only 4.135256 mm correction.
  Preparation now keeps occupied support and can use the measured patch
  under the grounded body on an authored-probe miss. The fixed full edge
  recording passed at 29.498677/89.966327/29.502655 mm sole/absolute/correction.
* A scalar minimum over prospective neighbouring treads can cancel opposite
  derivatives and reject a feasible lowering direction. The new regression
  has a 4 mm feasible witness, while the old linearization rejects it at
  1.750000 mm residual (exit 101). Future reach guards now remain vector norm
  cones; each subproblem picks a tread, resolving acceptance-tolerance ties
  toward lowering. The original nonlinear minimum validates every result.
  All six conic regressions pass. Bounds and the active-set margin are unchanged.

Nominal and hypothetical preparation end at predicted loss of body support.
The current sample is always constructed and checked, so a predicted fall
cannot exempt current supported contacts. This removes constraints on future
falling poses without changing the supported physical contract.

Final-solver evidence so far:

* Original three-height physical fixture: 1 passed, 849.63 s. Sole/absolute/
  correction maxima in mm: small 29.495/92.176/29.494; normal
  29.496/105.697/29.500; tall 29.485/126.113/29.500.
  `.orchestration/tasks/wp0082-cone-original.log`.
* Pinned original tall h/j prefixes and full saved continuations: 1 passed,
  59.91 s. From tick 161: 29.484092/130.251071/29.498597 mm; from tick 220:
  29.482576/126.607577/29.499223 mm; first invalid pose none in either.
  `.orchestration/tasks/wp0082-cone-pinned.log`.
* Complete 51-case matrix is running in
  `.orchestration/tasks/wp0082-final-physical-matrix.log`, with four independent
  case groups per height. Earlier serial scheduling was explicitly stopped
  after 21 passing rows; its partial logs remain `wp0082-cone-matrix.log` and
  `wp0082-cone-tall.log`. No full matrix pass is claimed yet.
* Fresh CLI comparisons are running in
  `.orchestration/tasks/wp0082-cone-fresh.log`. No pass is claimed yet.
* The exact all-phase/both-direction/reversed-fade geometry audit passes,
  1 passed in 1.48 s, maximum printed discrepancy 0.000000000000 m.
  Current integration-test `cargo check` passes. All 80 physics library tests
  and the core/animation suites pass. Scoped Clippy after the final test
  scheduling change passes. Full `make lint` passes (6.64 s), `make build`
  passes (37.31 s), and `make fmt-check` plus `git diff --check` pass.

The matrix retains every release/length/pulse case and all actual-rig
assertions. It measures the identical initial prefix once per cohort, then
restores its full state, actual corrections and maxima for each case.
Checkpoint restoration compares complete serialized state immediately and
after every tick through a full eight-tick fade. The primary still measures
the complete supported deck and subsequent fall. Original scripts and pinned
prefixes retain their full-length saved continuations. Each height runs four
independent groups with identical initial prefixes measured once per group;
fresh CLI height groups are also independently scheduled by the test harness.

Temporary per-tick saves and exploratory integration tests have been removed.
Their normal-pause trace measured every supported publication successfully;
its extra necessary-reach assertion later failed beyond z=8 during the fall,
outside the supported contact contract. That is not a physical acceptance
failure. The normal nine-frame pause subsequently passed in the main matrix.
The first parallel replay-test edit failed compilation because it moved a
temporary directory into multiple closures; borrowing its scoped path fixes
that, and current `cargo check` passes. No runtime changed for test cleanup.

R2-F1 remains unanswered pending the complete physical gate. No image has
been regenerated, no final full-workspace pass or Verify pass is claimed,
and no commit or version change was made. Earlier partial solver runs are
historical evidence only. Hard execution budgets remain WP-0106; long solver
searches are not a real-time guarantee.

### Round 3 paused, 2026-11-15

Paused at the orchestrator request. Status remains `in_progress`; R2-F1 is
unanswered and unresolved. No version bump, commit, reviewer or image refresh.
There are no delegated workers or remaining test processes. `git diff --check`
passes, and the current source compiles. No complete round-3 physical matrix,
full `make test`, `make build` or WPO Verify pass is claimed.

Completed diagnosis and evidence:

* Reproduced h/j at all heights before changing runtime. h21 first fails at
  tick 162, not 163: a stationary origin hides retention from tick 161.
  Sole/absolute/correction maxima are 348.716/127.721/37.141 mm; supported
  current rejection is 162..256. j21 first fails at 227, maxima
  221.661/128.283/66.209 mm, rejection 227..265. Smaller heights and both
  round-2 controls pass. Baseline exit 101, 417.66 s.
* Exact geometry audit covers all walk phases, both fade directions and
  reversal offsets 1..8, including points, signed flex, lengths and axes;
  error is below 1e-10. Original published prefixes are pinned in fixtures.
* Measured irrecoverable published prefixes using actual posed soles and
  real tread regions. Prefix 203 needs at least 38.873828 mm sole travel on
  the nearest tread; prefix 323 needs 63.432631 mm on the top deck. Prefix
  220 needs 29.635544 mm in 3D despite components at most 28.640244 mm.
  `rejected_prefix_norm_audit` and the pinned before/after fixtures reproduce
  these lower bounds. This diagnoses bad preparation, not a global proof
  that the unchanged acceptance bounds are impossible.

Current experimental implementation:

* `Walker::prepare_stair_ground` selects a viable fresh walk phase before
  fade weight; reversed fades retain their phase. `probe_stair_ground`
  retains fixed clocks. The demo and original physical fixture share this
  API. Occupied-edge recovery releases the extra 2 mm inset, retaining the
  conservative measured patch and one micrometre clearance until lift.
* Forecasts prepare both possible next-input fades, including the first
  unoccupied landing, with exact baked geometry and real probes. The latest
  edit replaces component boxes with Euclidean distance constraints.
* A physical nominal solve is now separate from hypothetical input guards,
  so rejected hypothetical preparation cannot replace an independently
  admissible nominal trajectory. `StairHistory` adds `applied_tick`,
  per-foot `recovery`, `walk_movement` and `viability_residual`; prior applied
  responses remain distinct from speculative controls.
* The 51-case active matrix includes the 4x4 timing grid and pulse at all
  heights, real rig/probe maxima and publication-model checks. Save/load
  comparisons cover interruptions/re-entry through the supported deck.
  Fresh-process CLI comparisons cover controls, h/j and pulse at every height.

Validation is deliberately partial. The component-guard predecessor passed
44 matrix cases before rejecting tall 199..200 at tick 204. Its next-input
landing refinement fixed that case but failed tall 199..202 at tick 324 and
the pulse at tick 221; five of seven focused cases passed (221.45 s).
An earlier original-script run passed all heights (43.46 s), pinned-prefix
continuations passed (133.68 s), and 30 fresh CLI processes agreed (558.73 s).
These runs precede the final Euclidean/nominal separation and must not be
reported as validation of the latest candidate.

The latest candidate passed all five `stairs::conic::tests`, including the
new diagonal-norm and hypothetical/current separation checks. Its focused
seven-case run was stopped explicitly with SIGTERM at pause: only tall
199..200 completed, at 29.493/125.110/29.506 mm. The other six cases are
unmeasured. Output is `target/wp0082-norm-nominal-gate.log`; the termination
is expected, not a physical test result. Earlier decisive logs are
`target/wp0082-next-input-gate.log`, `target/wp0082-prefix-norms.log`,
`target/wp0082-stop-matrix.log`, `target/wp0082-stop-original-prepared.log`,
`target/wp0082-stop-pinned.log` and `target/wp0082-stop-fresh-process.log`.

Resume by finishing the latest focused gate:

```sh
cargo test --release -p oxel-demo --test stairs stopped_fade_feasibility -- --ignored --nocapture
cargo test --release -p oxel-demo --test stairs short_stair_releases -- --nocapture
```

If those pass, recheck original scripts, pinned continuations, reversed-fade
geometry and fresh-process dumps on the final source. Only then inspect
affected captures and justify golden changes. Documentation/SPEC are draft
and need reconciliation with the final algorithm and measurements. The
matrix-report script currently names an earlier failed log; retarget it
only after a complete 51-case pass. Finish required serial `make test`,
`make build`, finding response, Try it/Handoff and WPO Verify. Do not run
`make build` concurrently with tests: sweep can remove their executables.

### Round 2

Round 2 fixes R1-F1. Before the fix, the new short-release regression
reproduced tick 516 and residual `0.02663297584013033` exactly (exit 101).
The demo now publishes independently valid current contacts even when the
forecast fails, and retains its last published contacts if the current
solve is rejected. Neither rejection ends the simulation. The planner still
reports feasibility honestly; held contacts have no new support certificate.
No contact schema or solver changed.

Both reported release timings (input frames 149..151 and 199..203) now run
through the deck at all heights, preserving the 30/150/30 mm supported-contact
bounds. Across all six runs the largest sole error is 29.499 mm, absolute
bone motion 131.979 mm and correction change 29.499 mm. They continue off
the deck with finite poses; falling is outside the supported-contact bounds.
Tick-516 save/load continuations match every later snapshot and final dump.
The committed `stairs-18-tap.input.ron` also exercises the CLI. The added
fresh-process test compares both timings at 515, 516, 539 and 599.
`docs/grounding-stairs.md` records each measurement and the rejection policy.
The historical test-status sentence in `grounding-trajectory.md` is corrected
(R1-F4); alternate timing coverage addresses R1-F3. The non-blocking slope
extent qualification (R1-F2) and deferred scheduling cost (R1-F5) remain
outside this focused runtime fix. No version change or commit was made.

Round 2 focused validation: `cargo test --release -p oxel-demo --test stairs
short_ -- --nocapture` passes both added regressions (2 passed, exit 0,
56.26 s). `make build` and the exact tap-script headless Try it command pass
(exit 0). Inspected its 515, 516 and 539 captures: the deck-edge stride
continues across the former failure, then the character starts walking off
the deck. These captures are local evidence under `target/stairs-18-tap/`;
no golden changed. WPO verification passed and set the status to review,
reporting `make lint`, format checking and scoped dependent Clippy. A separate
full serial `make test` then passed (exit 0), including workspace all-targets
and doc tests, all nine stair tests, the 14-test grounding suite, all eleven
headless tests, and unchanged island, rendering and tool goldens. Captured
output and exit status are in `target/wp0082-round2-make-test.log` and
`target/wp0082-round2-make-test-status.json`. No source changed after verification.

Implemented an opt-in runtime stair API, `Walker::probe_stair_ground`, and the
`--stairs 14|18|21` demo. Current requested movement drives an exact cached
capsule forecast. Complete stance deadlines, fixed occupied treads, higher
feasible unoccupied tread choices, and a norm-preserving constrained solve
prepare contacts without future input or simulation bone evaluation. Exact
build-time idle/walk crossfade tables replace interpolated reach on this path.
Snapshots add optional pelvis Z and an explicit canonical leg-plane flag;
conventional contacts retain their prior interpretation. Saved stair history
contains every contact choice, warm control and previous differential response.

The original full hall fixture and its settling period, capsule scaling,
walking speed, pause/restart ticks and 3/3/15 cm bounds are unchanged. The
previously ignored stair correction test is active and now asserts all three
bounds. Pre-change measurements are recorded in `docs/grounding-stairs.md`.

| Height m | Sole maximum mm | Correction maximum mm/tick | Absolute maximum mm/tick |
| --- | ---: | ---: | ---: |
| 1.4 | 29.496 | 29.472 | 94.959 |
| 1.8 | 29.498 | 29.498 | 114.276 |
| 2.1 | 29.499 | 29.494 | 127.689 |

All nine added goldens were inspected. They show the runtime snapshots while
walking (215), paused (285) and after restarting (328):

* `stairs-14-215.png`, `stairs-14-285.png`, `stairs-14-328.png`
* `stairs-18-215.png`, `stairs-18-285.png`, `stairs-18-328.png`
* `stairs-21-215.png`, `stairs-21-285.png`, `stairs-21-328.png`

They are under `games/demo/tests/golden/`. No existing golden or pinned dump
was changed. Slope and turning goldens and the original gallery dump pass.
Four saved preparations per height (239, 247, 299, 305) continue to identical
snapshots and dumps. Two fresh processes produce identical landing, pause,
restart and final dumps at all heights. Exact composed crossfade geometry and
the canonical neutral-plane residual are checked against the sampled rig.
Inline solver regressions reject conflicting support/motion constraints and
exercise inactive warm controls; a controller-cache test changes travel,
geometry epoch, capsule and current state.

Round 1 validation: the full serial `make test` passes, both workspace all-targets and
doc tests (exit 0; `.orchestration/tasks/wp0082-make-test.log` and its status
JSON). This includes all seven stair tests, the 14-test grounding suite,
11 existing fresh-process headless tests and all unchanged goldens. Targeted
clippy and `make build` pass. The compiled CLI succeeds with
`headless --stairs 18 --ticks 0` on lavapipe. The first `make test` attempt
failed because an overlapping build sweep removed a pending test binary
(OS error 2); the complete serial rerun passed. WPO verification follows.

Limit: this is the explicit idle/walk stair path, with supported exact clip
clocks and eight-tick fades. Gallery/island slopes, turning and their detail
policy retain conventional grounding. Solver cost is not a hard real-time
guarantee: the last serial prototype had normal/tall p95 0.529/0.518 ms but
maxima 93.978/530.597 ms, including the tall restart. No timing selects
simulation behavior. General planner scheduling and budgets remain WP-0106;
no physical acceptance bound was relaxed. No version change or commit was made.
