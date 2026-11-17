---
id: WP-0061
title: Retain moving island improvements under the narrow 50 ms exception
milestone: M3
lane: world
status: done
depends_on: [WP-0041, WP-0042, WP-0062, WP-0071, WP-0095]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-terrain/**, games/demo/Makefile, games/demo/tools/**, games/demo/tests/**, SPEC.md, docs/performance.md, docs/stability.md]
delegate: none
mode: single
skills: []
---

## Goal
Retain the demo's measured moving-island rendering improvements under WP-0061's narrow SPEC 2 exception: each complete 1,201-frame (1,200-tick) replay with foliage and water at 384x216 on lavapipe has an unadjusted mean of at most 50.0 ms. Keep the gallery at most 40 ms, foliage overhead at most 15 ms, and every look, distance, stability, golden and exact-dump requirement. The 40 ms island goal remains; WP-0118 owns closing that gap and removing the exception.

## Context
- SPEC 2 (headless budget: 40 ms mean frame on lavapipe), SPEC 7.11 (terrain shadow caster levels), SPEC 8.6 (rotation targets), `docs/performance.md` ("Forest foliage measurement (WP-0041)").
- **Why this WP exists.** The owner's WP-0041 decision (2026-11-11): foliage's own criterion became "adds at most 15 ms over the bare island tour, and the gallery tour holds 40 ms", and a separate WP brings the island tour itself to 40 ms. In WP-0041's exclusive-window run the island tour measured 47.091 ms with foliage and 41.292 ms without it (GPU shadows about 11 ms, world about 32 ms, composite 2 ms), so even the bare island misses the budget. WP-0042 adds water to the same tour; measure with it.
- **Find the cost first.** Profile the tour per pass (shadows, world, composite) and per frame over the route, and name where the time goes (terrain patches, far terrain, foliage near meshes and impostors, water, shadow cascades, culling on the CPU) before changing anything. Record the breakdown in `docs/performance.md`.
- **Allowed levers**, in rough order of preference: culling and batching that change no pixels; cheaper far terrain and impostor work at distances where the canvas can't show the difference; cascade and caster tuning within SPEC 7.11's levels. Anything that changes a golden must be inspected and named in the Handoff. Lowering the canvas resolution, the view distance, the 40 ms budget or the SPEC 8.6 targets changes the spec: stop and ask.
- **Measuring.** Timings are only valid on a quiet machine. The tour guard (`make -C games/demo foliage-tour`) compares against the bare island and the gallery; extend it (or add a target) so it also holds the island tour with foliage to 40 ms. Run timing checks serially, never alongside other render jobs, and report the machine's load average next to every number. If the machine is loaded, say so and stop timing: the coordinator reserves a quiet window.

**Re-evaluation note (2026-11-13).** The first two builder rounds stopped on the
same external contention before baseline profiling; a more capable model
cannot provide a quiet host. Separate untimed preparation from measurement:
the builder may inspect profiling support and prepare per-frame route and
component-isolation instrumentation in the owned renderer, tests or tools
before the window, without optimizing production rendering. The existing
summary `profile.txt` alone does not provide the required per-frame route
breakdown. Reuse the completed release build when its inputs are unchanged.

The coordinator must reserve a quiet window before dispatching timed work,
letting competing build and render jobs finish first. Confirm quietness
with both load averages and a fresh CPU-activity sample; load averages can
lag. If contention remains, keep the timing work blocked and log the
scheduling dependency rather than immediately repeating a builder round.
Do not collect loaded timings or optimize from them. Once the window is
available, continue at `code-hard` with the baseline first. No acceptance
criterion, budget, view distance, canvas size or stability target changes.

Round 3 completed the untimed preparation. The evaluator independently
reran all six Python tests and `git diff --check`; both passed. External
contention remains: at 20:24, load was 11.64 / 23.14 / 27.17 on 32 CPUs,
and a fresh one-second `vmstat` sample showed 42% user, 3% system and 55%
idle. No baseline or component replay has run. This is a coordinator
scheduling dependency, not evidence that `code-hard` needs escalation.

**Dispatch gate:** leave this WP blocked until the coordinator records an
exclusive measurement reservation and a passing non-rendering preflight
from `python games/demo/tools/quiet_profile.py target/island-profile/coordinator-host.txt`
in this checkout, after competing jobs finish. Keep competing build and
render jobs out of the reserved window. Setting `QUIET_WINDOW=reserved`
only acknowledges the reservation; it does not create one. Do not dispatch
another builder just to retry this gate or repeat completed preparation.
If the preflight confirms contention after the applicable cooldown below,
log the scheduling dependency and leave the WP blocked until the coordinator
can provide the window. Once it passes,
resume at `code-hard`, reuse unchanged release artifacts, and start with
the full/bare/gallery and component baseline. Each replay still performs
its own fresh preflight; stop timing if contention returns. Runtime
validation of the harness, optimization and all acceptance checks remain
outstanding.

**WP-0071's correction (2026-11-15, decided with Sol).** WP-0071 lands the terrain G-buffer contract correction with the lavapipe +1 ms limit waived, so this WP must account for its entire measured cost: profile the integrated full-look renderer with SSAO and the correct attachments, and meet the island tour's 40 ms mean with foliage and water, alongside the gallery's 40 ms and foliage's 15 ms overhead limits. The exception gives no timing allowance to deduct, and terrain-walk medians don't establish tour-mean compliance.

**Quiet window reserved (2026-11-17 01:28 to about 03:30, coordinator).**
- **Exclusive measurement:** this WP has the machine to itself. Barrow's lanes are held, and no other oxel lane runs.
- **Preflight passed** at 01:27 and was written to `target/island-profile/coordinator-host.txt`: load 5.23 / 3.86 / 1.93 (falling after the merge build), fresh CPU 1.62% busy, 32 CPUs.
- **The checkout is current:** master 0.126.0 was merged in `d6b4cc5`, including WP-0071's terrain contract correction. The partial harness is committed as `91cb554`. Clippy, the budget guard test, `oxel-render` tests and `make build` pass.
- **Order of work:**
  1. Re-run the preflight immediately before each timing command, and stop on contention.
  2. Profile per pass and over the route before optimizing.
  3. Do all timing inside this window.
  4. Build and run functional tests between timing runs, not during them.
- **When it ends:** if the window runs out, record what was measured and stop. The coordinator reserves another.

**Re-evaluation note (2026-11-17).** Round 5 correctly obeyed the previous
preflight: its saved report confirms load 2.379 / 3.284 / 1.843 and fresh
CPU activity 7.09%, above the helper's hard-coded 5% limit. No baseline
render ran. The coordinator's 01:31 ruling identifies steady background
from the owner's session (T3 at about one core, Syncthing and Steam's web
helper, about two of 32 cores in total); these processes cannot be stopped.
For the current reserved window only, the coordinator authorizes one-minute
load at most 8 and fresh CPU activity at most 10%, conditional on paired,
alternating comparisons. This supersedes the earlier 5% rejection and the
round-5 request for a replacement reservation within this window. Gate
timing on busy at most 10% and load at most 8, with the post-build cooldown
in coordinator ruling 2 below; stop when the reservation ends. Do not
stop the owner's processes or extend this policy to an unreserved window.

The remaining preparation is now concrete harness work, not another request
for a quiet host. Before any render, update the owned preflight and timing
entry points to select this window's policy explicitly, record all three
load averages, fresh busy percentage and the top background processes with
each run's evidence, and reject exceeded limits. Apply the policy before
every diagnostic and acceptance replay, including bare and gallery runs;
the existing `foliage-tour` target only prints load and must gain the same
preflight protection. Test the policy boundaries without rendering. Finish
any builds before sampling the host, and reuse release artifacts whose
inputs have not changed.

Every timing comparison must use alternating baseline/candidate pairs,
as in WP-0071: A, B, A, B, with identical settings and serial execution.
For component attribution, A is the full integrated renderer and B is the
one-component omission; for foliage overhead, A is bare and B has foliage;
for optimization, A is the preserved unoptimized integrated renderer and B
is the candidate, on the same island or gallery route. Collect the unchanged
full/bare/gallery and component baseline before production optimization.
Preserve executable/input identities and separate evidence for each run;
the current fixed output directories must not overwrite earlier pairs.
Declare the pairing and run count before measuring, retain every valid
result including misses, and do not repeat unchanged runs to select a pass.

Pairing supports relative attribution; it does not remove the background
from absolute frame times. The guard must still check unadjusted complete
tour means against 40 ms for island and gallery and 15 ms foliage overhead.
No background deduction, WP-0071 allowance, shorter route or diagnostic
timing substitutes for those checks. Every absolute 40 ms claim must state
that the owner's background processes were present. Record before/after
breakdowns, pair order, loads, busy percentages and background process
evidence in `docs/performance.md`. Keep the full look, SSAO, corrected
attachments, canvas, view distance, dumps and stability targets unchanged.
Resume at `code-hard`; neither escalation nor another scheduling-only
builder round addresses the obsolete 5% gate. All acceptance criteria
remain open and unchanged.

**Re-evaluation note (2026-11-17).** Coordinator ruling 2 supersedes the
immediate load-only rejection and scheduling-only blocked handoff from
round 6. The saved preflight at 01:40 reports load 18.374 / 9.674 / 4.686
with fresh CPU activity of 4.48%; the coordinator identifies that load as
lag from this WP's just-finished builds, not current contention. The
reserved window remains in force until its existing expiry. No replacement
reservation or model escalation is needed merely to let that load decay.

Finish all required builds and functional tests first, reusing unchanged
release artifacts. Before each timing command, including each diagnostic,
component and acceptance replay, wait for one-minute load to reach at most
8: poll every 30 seconds for up to five minutes, sleeping between polls.
Record the load averages, fresh CPU sample and background-process evidence
for the polls as well as the final preflight. The fresh CPU sample, at most
10%, remains the authoritative contention check. As the coordinator ruled:
"Don't count your own idle wait as a block. Stop only if the load stays over
8 for 5 minutes while CPU is busy." A cooldown with fresh CPU at most 10%
must not produce another contention claim or scheduling-only blocked round.
Do not launch a replay until load is at most 8 and its fresh CPU sample is
at most 10%; never render with a failing CPU sample. Reservation expiry
still stops timing. This ruling permits non-rendering cooldown checks, not
repeating valid render results to select a pass.

The next builder's first change is to implement this cooldown in the shared
preflight used by both diagnostic and acceptance entry points, then test
with mocked time and host samples: high load followed by decay, the load-8
and CPU-10 boundaries, persistent high load with busy CPU for five minutes,
quiet CPU during cooldown, and reservation expiry while waiting. Retain
every poll's evidence rather than overwriting it. Reuse the existing paired
driver and executable identities; do not redo completed harness preparation.
Keep the round-6 rejected attempt intact and choose a new PROFILE_RUN.

Independent re-evaluation checks pass: all eleven Python route, policy/driver
and budget tests, and `git diff --check`. No timed replay has run. Resume
at `code-hard` with cooldown implementation and the unchanged full/bare/
gallery and five-component ABAB baseline, validate captures and exact dumps,
then optimize measured costs. Full workspace tests, runtime validation,
baseline attribution, optimization and timing acceptance remain outstanding.
All acceptance criteria and the unadjusted 40/40/15 ms limits are unchanged.

**Re-evaluation note (2026-11-17).** The coordinator, decided with Sol,
accepts the retained improvements under a narrow moving-island exception:
the fixed guard is 50.0 ms for each complete replay's unadjusted mean.
This decision explicitly replaces criterion 1 and supersedes earlier
statements that this WP must close the 40 ms island gap before landing,
including the round-7 request for a coordinator decision. It authorizes
no new optimization. Gallery remains at most 40 ms and foliage overhead
at most 15 ms. Pooling runs to obtain a pass, background deductions and
WP-0071 allowances remain forbidden. Every look, resolution, distance,
stability, golden and exact-dump requirement remains in force.

Reuse the round-7 acceptance evidence in
`target/island-profile/verify-acceptance/`: declared bare/full/bare/full,
then four gallery replays, with passing per-replay preflights and exact
final dumps. The full means are 48.623 and 49.033 ms, individually below
50.0 ms; bare means are 45.192 and 45.663 ms, paired overheads are 3.431
and 3.370 ms, and gallery means are 37.493, 37.601, 37.622 and 37.744 ms.
These are measurements on the recorded 32-CPU host with owner background
activity present and no deduction, not on SPEC 2's four-vCPU CI runner.
Retain the original profiles, preflights, process lists, identities and
failed 40 ms verification log unchanged. No new timing is needed unless
the guard change alters the measured code path. This decision does not
renew the dated reservation or relax preflights for any future replay.

The remaining builder work at `code-hard` is bounded: update SPEC 2,
the fixed guard, its boundary tests and current documentation consistently,
then apply the updated guard to the saved acceptance reports. SPEC 2
must keep 40 ms as the goal and name this moving-island-on-lavapipe-only
exception. Test exactly 50.0 ms passing and values above it failing for
each replay, including a pair whose pooled mean would pass despite one
replay failing. Keep independent 40 ms gallery and 15 ms overhead tests.
WP-0118 owns the foliage-fusion experiment and closing the 40 ms gap;
remove this exception when that goal is demonstrated. No further shader,
renderer or optimization experiments belong to this completion round.

Independent re-evaluation checked the relevant renderer/guard diffs and
session verification log, all eight saved preflights and frame counts,
all three preserved executable hashes and all eight exact final dumps.
All 20 Python tests and `git diff --check` pass. The old guard's 40 ms
failure is expected; acceptance under the exception still requires the
guard, SPEC and documentation updates below. The evaluator edits only
this WP; it does not mark the implementation complete.

## Deliverables
Reuse round-7 measurements and their original reserved-window evidence;
no new optimization or timing is requested. Record the coordinator's
narrow exception consistently in SPEC 2, the fixed per-replay guard and
documentation, while keeping the 40 ms goal and WP-0118 follow-up explicit.

- A per-pass cost breakdown of the island tour in `docs/performance.md`.
- The optimizations, with tests where they change behaviour.
- The fixed tour guard holding each complete moving-island replay on lavapipe to 50.0 ms under the SPEC 2 exception, alongside WP-0041's unchanged 15 ms overhead and 40 ms gallery limits, with a non-rendering check of the saved round-7 evidence.

## Steps
- [x] Prepare the per-pass, per-frame route and component-isolation measurement harness without timed render runs or production optimization; identify terrain, foliage, water, shadow and CPU-culling attribution.
- [x] Coordinator dispatch gate: the 01:28–about 03:30 exclusive reservation and passing coordinator preflight are recorded above; the 01:31 ruling authorizes the bounded background policy for this window. Every replay still needs its own fresh passing preflight.
- [x] Update and test the harness for the 01:31 ruling before rendering: explicit reserved-window limits, fresh load/busy/background-process evidence before every replay, alternating pairs, and distinct outputs per run. Protect acceptance runs as well as diagnostics; keep the existing three budget checks. Update the documented commands to match.
- [x] Implement coordinator ruling 2's post-build cooldown in the shared preflight: sleep between 30-second polls for up to five minutes, preserve each poll's evidence, and distinguish load lag with quiet CPU from persistent contention. Test decay, limits, the five-minute busy case, quiet waiting and window expiry without rendering; protect every diagnostic and acceptance replay.
- [x] Finish all required builds and functional tests before host sampling. Preserve the unoptimized integrated executable and its input identity for later candidate pairs; reuse unchanged release artifacts. Let build-induced load decay under the cooldown above, then start timing only after a fresh preflight passes load at most 8 and CPU at most 10% within the reservation. Idle cooldown is not a blocked round.
- [x] In that window, run unchanged full/bare/gallery replays and five component omissions serially, pairing full/omitted and bare/foliage runs in alternating order as above. Validate the harness on the real route: check exact final dumps and inspect diagnostic captures before interpreting its timings. Fix any harness defect before production optimization.
- [x] Use those same validated runs to record the baseline per-pass, per-frame route and component breakdown with each run's load in `docs/performance.md`, naming the largest measured costs before optimizing. Regenerate runs only if their inputs changed.
- [x] Optimize the largest measured costs with the allowed levers; keep goldens unchanged where possible. Measure each comparison in alternating preserved-baseline/candidate pairs under the current window policy.
- [x] Complete the final round-7 alternating acceptance series and record all eight means, pass breakdowns, loads, busy percentages, background activity and exact dumps. The original 40 ms guard failed; preserve that result as historical evidence and reuse these replays under the coordinator-approved exception.
- [x] Verify terrain and forest rotation targets and exact dumps; inspect and name every changed golden in Handoff; run lint and tests.
- [x] Set the fixed island guard to 50.0 ms for each complete 1,201-frame replay, with no pooling or deductions. Update independent boundary tests for island 50.0/above 50.0, gallery 40/above 40 and overhead 15/above 15; pin both passing round-7 pairs and the existing over-50 ms regression. Add a regression where one island replay fails despite a passing pooled mean.
- [x] Update SPEC 2 and current performance/stability documentation and Handoff consistently: keep the 40 ms goal, record only the narrow moving-island lavapipe exception, report results on the recorded host with owner background present, and identify WP-0118 as the foliage-fusion/40 ms follow-up that removes the exception. Keep historical misses and evidence intact.
- [x] Add a non-rendering `foliage-budget-evidence` Make target that applies the updated guard separately to both original island/bare pairs and every gallery replay in `target/island-profile/verify-acceptance/`. Validate complete frame counts and retain the passing preflight, identity and exact-dump evidence. Never launch a render or overwrite evidence from this target.
- [x] Run the revised Verify checks and WPO verification, using the saved round-7 reports for timing acceptance. Reuse unchanged functional evidence; do not start another optimization or timed replay unless the guard change alters the measured code path, which requires a fresh coordinator-reserved window and all existing preflight/pairing rules.

## Acceptance criteria
1. In a coordinator-reserved quiet window, using valid per-replay preflights and declared alternating pairs, each complete 1,201-frame moving island replay with foliage and water at 384x216 on lavapipe must have an unadjusted mean frame time <= 50.0 ms. The gallery remains <= 40 ms and foliage overhead <= 15 ms. Record owner background activity without deduction. The island limit is the narrow SPEC 2 exception recorded for WP-0061.
2. SPEC 8.6 rotation targets still hold on the terrain and forest reports; dumps are unchanged (rendering never feeds back).
3. Every changed golden is named in the Handoff with why, and was inspected.
4. `docs/performance.md` records the breakdown before and after, with the load average of each run.
5. `make lint` and `make test` pass.

## Verify
```
make -C games/demo foliage-budget-test
make -C games/demo island-profile-test
make lint TARGET_MAX=64
make test TARGET_MAX=64
make -C games/demo foliage-budget-evidence
```

The builder adds `foliage-budget-evidence` as specified in Steps; it reads
the original round-7 reports rather than rendering again. Preserve the old
failed verification log and write the new guard result separately. The
coordinator authorizes reusing those measurements; the dated policy need
not pass at the later time of this non-rendering evidence check.

## Out of scope
- Any exception beyond the coordinator-approved fixed 50.0 ms moving-island lavapipe limit, or lowering the canvas, view distance or stability targets (further spec changes require approval).
- New optimization, including foliage fusion and closing the remaining 40 ms gap (WP-0118).
- Weather (WP-0043) and its cost.

## Progress log
- 2026-11-13 20:06 [runner] round 1 started for builder code-hard
- 2026-11-13 20:07 [builder gpt-sol-high] Extended island guard to 40 ms with three passing unit tests and pinned WP-0062 regression; no renderer changes or timings. Blocked by external load: 37.32 / 19.70 / 18.41 and fresh vmstat 99% CPU busy. Coordinator must reserve a quiet window for mandatory baseline profiling before optimization; verify timing is deferred.
- 2026-11-13 20:08 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:08 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:08 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 20:10 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:10 [runner] re-evaluation decided continue
- 2026-11-13 20:10 [runner] round 2 started for builder code-hard
- 2026-11-13 20:11 [builder gpt-sol-high] Round 2 quietness recheck failed before build: load 69.01 / 42.65 / 27.73 and fresh vmstat 87 percent user, 9 percent system, 4 percent idle. Guard unit tests pass all 3 tests. Release rebuild is in progress; no render jobs or timing measurements started. Baseline profiling and optimizations still require a coordinator-reserved quiet window.
- 2026-11-13 20:12 [builder gpt-sol-high] Round 2 release build passed in 1m 18s; 3 guard tests and git diff --check pass. After build exited, load remained 81.63 / 53.24 / 32.91 and fresh vmstat showed 71 percent user, 5 percent system, 24 percent idle. Updated performance evidence and handoff; status blocked under the WP quiet-machine rule. Coordinator must reserve a quiet window before redispatch for mandatory baseline profiling, measured optimization and acceptance verification. No render jobs, renderer changes or timing claims.
- 2026-11-13 20:12 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:12 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:12 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 20:14 [evaluator gpt-sol-xhigh] Re-evaluation round 2: inspected all four changed paths and the two builder logs. Independently reran foliage-budget-test (3 passed) and git diff --check (passed). External contention persists: load 49.05 / 49.28 / 32.83; fresh vmstat 56 percent user, 4 percent system, 39 percent idle. No timing/render jobs started. Revising WP sequencing to separate untimed profiling preparation from the coordinator-reserved quiet measurement window; acceptance criteria remain unchanged.
- 2026-11-13 20:15 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:15 [runner] re-evaluation decided revise
- 2026-11-13 20:15 [runner] round 3 started for builder code-hard
- 2026-11-13 20:21 [builder gpt-sol-high] Prepared per-frame route CSV replay and serial component-isolation harness; Python route and budget tests pass 6 tests, scoped clippy passes, release diagnostic build is running. No timed render or production optimization. Coordinator quiet-window reservation remains required.
- 2026-11-13 20:23 [builder gpt-sol-high] Round 3 untimed harness preparation complete: release build passed 29.26 seconds, 6 Python tests passed, renderer profiling gate test passed 1 test, scoped renderer/demo clippy and diff check passed. Host preflight rejected load 18.56 / 29.93 / 29.63 with fresh CPU 45.36 percent busy on 32 CPUs. Status blocked: coordinator must reserve quiet window before baseline and component renders; no timed renders or production optimization, all acceptance criteria remain open.
- 2026-11-13 20:23 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:23 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:23 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 20:25 [evaluator gpt-sol-xhigh] Re-evaluation round 3: inspected tracked diffs and all four new harness files plus builder logs. Independently reran foliage-budget-test and island-profile-test: all 6 Python tests pass; git diff --check passes. Fresh host check at 20:24: load 11.64 / 23.14 / 27.17 on 32 CPUs; vmstat fresh sample 42 percent user, 3 percent system, 55 percent idle. No render or timing jobs started. Revised Context and Steps and set status blocked: coordinator must record an exclusive measurement reservation and passing non-rendering preflight before another code-hard builder dispatch; preparation is complete. Resume with runtime validation and unchanged full/bare/gallery/component baseline, reusing unchanged release artifacts. No acceptance criterion weakened; full verification remains outstanding.
- 2026-11-13 20:26 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:26 [runner] re-evaluation decided revise
- 2026-11-13 20:26 [runner] round 4 started for builder code-hard
- 2026-11-13 20:27 [builder gpt-sol-high] Round 4 dispatch gate unmet: no target/island-profile/coordinator-host.txt exists in the assigned checkout and no exclusive measurement reservation or passing coordinator preflight is recorded in the WP. Restored status blocked and recorded handoff. No build, test, render or timing retry performed. Coordinator must reserve the exclusive window after competing jobs finish and record a passing non-rendering preflight before redispatch; preparation is complete and all remaining acceptance work still awaits that scheduling dependency.
- 2026-11-13 20:27 [runner] builder session ran on gpt-sol-high
- 2026-11-13 20:27 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:27 [runner] 3 re-evaluations have not made it converge; handed to the orchestrator
- 2026-11-13 20:40 [orchestrator] held behind WP-0071 (depends_on) until a quiet window can be reserved; the coordinator writes the reservation and preflight before the next builder round
- 2026-11-14 13:35 [orchestrator] no longer held behind WP-0071 (it lands only a small contract correction; merge it before final 40 ms verification if it lands first); still blocked until the coordinator reserves a quiet window
- 2026-11-17 01:27 [runner] round 5 started for builder code-hard
- 2026-11-17 01:28 [builder gpt-sol-high] Round 5 confirmed the exclusive reservation and coordinator preflight, but the required fresh preflight failed: load 2.379 / 3.284 / 1.843 on 32 CPUs, CPU activity 7.09 percent busy above the 5 percent harness limit. Stopped immediately before any render without retrying, as the WP requires on renewed contention. Status blocked; coordinator must restore quietness and reserve remaining measurement work. No build, timing, production change or golden change; baseline and all acceptance criteria remain outstanding.
- 2026-11-17 01:29 [runner] builder session ran on gpt-sol-high
- 2026-11-17 01:29 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-17 01:29 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-17 01:33 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-17 01:33 [runner] re-evaluation decided revise
- 2026-11-17 01:33 [runner] round 6 started for builder code-hard
- 2026-11-17 01:37 [builder gpt-sol-high] Round 6 implemented explicit reserved-window policy, boundary tests, serial ABAB driver with immutable per-run outputs and executable/script identities, and guarded diagnostic plus acceptance entry points. All 10 Python tests pass. Rebuilding changed test harness before host sampling; no production optimization or render yet.
- 2026-11-17 01:40 [builder gpt-sol-high] Harness build passed; 11 Python tests and diff check pass. Declared baseline: bare/full/bare/full then gallery/gallery/gallery/gallery, eight diagnostic replays, followed by five full/omission/full/omission component series. Starting baseline only after per-replay dated policy preflight; all valid results retained.
- 2026-11-17 01:41 [builder gpt-sol-high] Round 6 baseline preflight rejected at 01:40: load 18.374 / 9.674 / 4.686, fresh CPU 4.48 percent on 32 CPUs; authorized load limit is 8. No render started; stopped timing without retry. Harness step complete with 11 Python tests and release harness builds passing. Status blocked on coordinator scheduling dependency; baseline, optimization and all timing acceptance remain open. Evidence preserved in target/island-profile/round6-baseline-routes. Running untimed lint before handoff.
- 2026-11-17 01:42 [builder gpt-sol-high] Round 6 handoff recorded with exact rejected preflight and preserved executable identity. make lint passed workspace-wide in 11.94 seconds; all 11 Python tests and git diff --check pass. No render, capture, dump validation, production optimization or golden changes. Timing remains stopped under the explicit load-8 policy; coordinator scheduling dependency remains. make test and WPO verify outstanding.
- 2026-11-17 01:42 [runner] builder session ran on gpt-sol-high
- 2026-11-17 01:42 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-17 01:42 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-17 01:46 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-17 01:46 [runner] re-evaluation decided revise
- 2026-11-17 01:46 [runner] round 7 started for builder code-hard
- 2026-11-17 01:47 [builder gpt-sol-high] Implemented shared cooldown with retained poll evidence; all 16 Python tests and diff check pass, including load decay, five-minute busy and quiet cases, boundaries and expiry. Completing builds and functional tests before baseline sampling.
- 2026-11-17 01:58 [builder gpt-sol-high] Cooldown implementation and 16 Python tests complete; workspace lint passes and make test has passed the long stair regression and advanced to headless integration tests. No timings collected; release build and host cooldown follow the suite.
- 2026-11-17 02:23 [builder gpt-sol-high] Full make lint and make test including doc tests pass; make build and both release harness builds pass. Declared round7 baseline has 8 route replays bare/full/bare/full then gallery four times, followed by 20 component replays in five full/omitted/full/omitted series. Starting only after shared cooldown and fresh preflight; all results retained.
- 2026-11-17 02:31 [builder gpt-sol-high] All eight baseline route runs passed exact dump assertions. Bare/full diagnostic means 48.697/57.130 and 49.021/57.278 ms; gallery means 37.503,37.497,37.701,37.460 ms. Inspected bare and full captures. Shared cooldown passed after build load decayed 14.64 to 5.65 with quiet CPU. Starting declared five-component ABAB baseline, with unchanged executable and settings.
- 2026-11-17 02:45 [builder gpt-sol-high] Build and functional gate complete: workspace lint/tests/doc tests and release binaries pass. Preserved unoptimized executables and input identities for both series. Real cooldown passed after three polls with quiet CPU and declining load, and eight route baselines completed with exact dumps. Component pairs continue serially under fresh passing preflights.
- 2026-11-17 02:55 [builder gpt-sol-high] All 28 declared baseline route and component runs complete with exact dumps. Documented per-pass and route costs before optimization. Water and terrain dominate GPU world; foliage meshes dominate CPU instance preparation. Testing candidate that skips only zero-weight terrain map and water procedural evaluations, with preserved baseline ABAB comparison support.
- 2026-11-17 02:58 [builder gpt-sol-high] Baseline breakdown recorded before optimization; inspected each component capture. Candidate zero-weight shader paths pass 101 renderer tests and water golden test; all 17 Python tests and release builds pass. Declared candidate comparison is baseline/candidate/baseline/candidate on island and gallery, eight serial diagnostic replays with fresh cooldown preflights and preserved binaries; no acceptance claim.
- 2026-11-17 03:08 [builder gpt-sol-high] Completed all eight zero-weight candidate pairs with exact dumps and byte-identical first-pair captures. Island means baseline/candidate 56.951/56.923 and 57.160/57.176 ms show no useful gain; removed that production candidate. Testing fixed shadow-disk precomputation next, retaining the same 16 taps and filter settings.
- 2026-11-17 03:11 [builder gpt-sol-high] Shadow-offset candidate passes 101 renderer tests and water goldens after intentional shader source-hash pin update; release builds pass. Declared eight baseline/candidate ABAB diagnostic replays on island and gallery, using the original preserved baseline and immutable run outputs. Zero-weight attempt remains recorded and its production changes removed.
- 2026-11-17 03:19 [builder gpt-sol-high] Second optimization rejected and production renderer restored exactly: shadow disk island baseline/candidate 56.788/58.890 and 57.330/57.962 ms; gallery 37.431/38.175 and 37.453/38.415 ms. All exact dumps pass and first-pair island captures are byte-identical. No goldens changed. Rebuilding original binaries for the guarded absolute acceptance series within remaining reservation.
- 2026-11-17 03:21 [builder gpt-sol-high] Restored renderer rebuild and all 17 Python tests pass. Declared absolute acceptance series has eight serial replays: bare/full/bare/full then gallery four times, under per-replay shared cooldown and dated reservation. All misses retained and limits remain unadjusted 40/40/15 ms with owner background present. No production optimization remains.
- 2026-11-17 03:30 [builder gpt-sol-high] Absolute guard completed all eight replays with exact dumps and failed island 40 ms: 57.179/57.178 ms; foliage overhead 8.233/8.173 ms and gallery 37.413/37.609 ms pass. Owner background present. Coordinator extended reservation to 05:30 with unchanged rules. New CPU candidate skips foliage far-cascade records already discarded by batching and unused eye-relative shadow-only matrices; starting functional checks before measuring.
- 2026-11-17 03:33 [builder gpt-sol-high] Early foliage rejection candidate passes scoped Clippy, 102 renderer tests, foliage goldens, 17 Python tests and release builds. Declared eight island/gallery baseline/candidate ABAB replays under extended 05:30 reservation with unchanged load and busy limits; preserved original baseline and separate CPU-candidate output identity.
- 2026-11-17 03:41 [builder gpt-sol-high] CPU candidate completed eight ABAB replays with exact dumps. Island 56.886/52.696 and 57.330/52.706 ms; first six captures byte-identical, instance preparation reduced to 0.655 ms. Keeping this pixel-preserving optimization. Testing terrain world batching next with original attributes, triangle order and per-vertex instance IDs; independent batch equivalence test added.
- 2026-11-17 03:45 [builder gpt-sol-high] Terrain world batch passes scoped Clippy, 103 renderer tests, 5 terrain integration tests and release builds. Declared eight original-baseline/current-candidate ABAB diagnostic replays on island and gallery, unique immutable evidence, fresh extended-window preflights. Candidate retains the measured foliage CPU optimization and preserves original terrain attributes and triangle order.
- 2026-11-17 03:52 [builder gpt-sol-high] Terrain batching completed eight ABAB runs with exact dumps and byte-identical first-pair captures, but regressed CPU-only island to 54.618/54.350 ms and was removed. Keeping CPU optimization. Testing conservative shadow-quadrant culling at unchanged cascade levels/reach; new test validates every rejected vertex against original f32 clip planes.
- 2026-11-17 03:55 [builder gpt-sol-high] Shadow quadrant culling passes scoped Clippy, 103 renderer tests including conservative f32 clip-plane checks, 5 terrain integration tests and release builds. Declared eight original-baseline/current-candidate ABAB replays on island/gallery. Cascade levels 0/1/2/3, reach and all surviving triangles remain unchanged; candidate includes retained CPU optimization.
- 2026-11-17 04:05 [builder gpt-sol-high] Shadow culling completed eight ABAB replays and exact dumps; island candidate 52.665/52.224 ms, first six captures byte-identical. First-frame shadow triangles reduced 167497 to 99913 at unchanged levels and reach. Testing static cascade color/depth caching separately from animated body overlays, with signature invalidation test and original shadow tap shader.
- 2026-11-17 04:09 [builder gpt-sol-high] Static cascade cache passes scoped Clippy, 104 renderer tests, terrain and foliage goldens, and release builds. Declared eight original-baseline/current-candidate ABAB replays under 05:30 reservation. Static color/depth cache is invalidated by existing light/grid/terrain/static-caster signatures; body poses remain in the full signature and render fresh overlays.
- 2026-11-17 04:18 [builder gpt-sol-high] Static cache completed eight ABAB runs with exact dumps and byte-identical first six captures. Island candidate 48.854/49.032 ms, GPU shadows about 7.16 ms; gallery remains below 40 ms. Keeping cache. Testing world-pass candidate with equivalent whole-mip texel loads and skinned coverage prepass, plus GPU sampler equivalence and full headless golden checks before further timing.
- 2026-11-17 04:30 [builder gpt-sol-high] World candidate passes 105 renderer tests including GPU sampler equivalence at every mip for linear/sRGB and wrapping edge cases; all 12 headless, 5 terrain and 1 foliage tests pass. Release builds and 18 Python tests pass. Declared eight original-baseline/current-candidate ABAB replays with whole-mip loads and skinned coverage prepass, retaining CPU/culling/static-cache gains.
- 2026-11-17 04:43 [builder gpt-sol-high] World sampler/coverage attempt completed eight ABAB runs with exact dumps and byte-identical captures but regressed island to 53.491/53.893 ms; removed both changes and the temporary source pin/probe. Testing instance-transform fusion into uploaded joint palettes, preserving local pose caches for attachments, physics and CPU shadow positions; reference matrix-product regression added.
- 2026-11-17 04:49 [builder gpt-sol-high] Palette fusion passes scoped Clippy, 105 renderer tests including original matrix-product reference, dressing/load goldens and tour goldens; all release harness and CLI builds pass. Declared eight original-baseline/current-candidate ABAB island/gallery replays under the extended quiet reservation. Physics, local pose caches, shadow posing and asset detail remain unchanged.
- 2026-11-17 05:01 [builder gpt-sol-high] Palette fusion completed eight ABAB runs without useful gain: island candidate 48.649/49.075 ms, and tick-1200 capture differed slightly. Removed palette changes and reference test; retained CPU/culling/static-cache candidate remains about 49 ms. Preparing a four-run full/no-skinned-body diagnostic to attribute remaining world cost before the reservation ends; rotation and final quality checks follow.
- 2026-11-17 05:04 [builder gpt-sol-high] Restored retained CPU/culling/static-cache renderer and added profiling-only skinned-body omission. All 18 Python tests, renderer tests, scoped Clippy and release builds pass. Declared four serial full/no-bodies/full/no-bodies diagnostics with exact dumps and immutable evidence to identify the remaining world-pass cost.
- 2026-11-17 05:12 [builder gpt-sol-high] Body isolation finished four exact-dump runs: full 48.691/48.790 ms versus no-bodies 41.993/42.172 ms; no-bodies world about 34.26 ms and shadows about 3.36 ms. Testing final candidate: explicit terrain material registers preserve ordering/math, and static-shadow hits restore only the union of previous/current body bounds, with full restores on static changes. Bounds regression added.
- 2026-11-17 05:22 [builder gpt-sol-high] Final material-register/bounded-shadow-color candidate passes scoped Clippy, 105 renderer tests, terrain goldens, 18 Python tests and release builds. Full depth copies retained per wgpu API restriction. Declared four full-route original-baseline/candidate ABAB island replays, preserving 1201 frames and every valid result. Absolute eight-run guard and full rotation reports remain required; timing stops at 05:30.
- 2026-11-17 05:23 [builder gpt-sol-high] Coordinator extended the same exclusive reservation to about 07:30; explicit policy expiry updated for subsequent runs only, with unchanged load-8, CPU-10, cooldown and alternating-pair rules. Current four-run material-register comparison continues under its earlier valid snapshot; verification and handoff follow when all criteria pass.
- 2026-11-17 05:34 [builder gpt-sol-high] Material-register and bounded-color-copy attempt gave no gain and was removed. Completed evidence tables for all subsequent attempts and inspected rejected palette tick-1200 images plus no-body capture. Optional world-substage instrumentation passes pixel-preservation and gating test; release harness build continues before four declared full/no-body diagnostic runs.
- 2026-11-17 05:35 [builder gpt-sol-high] Optional world-substage diagnostic and renderer pixel-equivalence test pass, along with 19 Python tests and release builds. Declared four full/no-bodies/full/no-bodies replays with inside-pass timestamps enabled identically for all runs; extra timing is diagnostic only, disabled for standard comparison and acceptance.
- 2026-11-17 05:41 [builder gpt-sol-high] Four world-substage diagnostics completed with exact dumps. Coverage and water each account for about 12 ms and terrain about 11 ms under extra timestamp barriers. Testing a depth-only foliage coverage pass without five color attachments; color lighting and coverage math remain unchanged. Added cache-versus-fresh regression for body pose, movement/removal and static caster changes.
- 2026-11-17 05:46 [builder gpt-sol-high] Depth-only foliage coverage passes scoped Clippy, 105 renderer tests, cache-history regression, terrain and foliage goldens, release harness and CLI builds. Declared eight preserved-original/candidate ABAB island and gallery replays with standard timestamps only; all 1201/721 frames and owner background retained.
- 2026-11-17 05:54 [builder gpt-sol-high] Depth-only coverage completed eight exact-dump replays but gave no gain: island 50.005/49.969 ms versus retained cache about 49 ms. Removed it. Testing a conservative horizontal-plane-relative shadow minimum hierarchy; it can only certify no blockers and otherwise preserves the full original eight/sixteen-tap PCSS. Added GPU oracle and search-bound tests.
- 2026-11-17 06:07 [builder gpt-sol-high] Conservative PCSS hierarchy passes scoped Clippy, 106 renderer tests, GPU neighbour/empty-map/blocker oracle, cache-history regression, terrain and foliage goldens, 19 Python tests and release builds. Declared eight original-baseline/candidate ABAB island/gallery replays; standard timestamps only. New evidence copies renderer/shader/tool/test inputs as well as hashing them; rejected-preflight snapshot regression passes.
- 2026-11-17 06:17 [builder gpt-sol-high] PCSS minimum hierarchy completed eight valid ABAB replays without gain: island 49.857/49.716 ms, world unchanged near 37 ms and shadow cost increased to about 8 ms. Removed it entirely and restored original shaders. Three recent optimization experiments failed to advance the retained 49 ms result; per stop rule, ending speculative optimization. Further work needs shader/CPU sampling attribution rather than more algebraic rewrites; perf is absent. Final rotations, absolute guard and workspace quality checks remain and will now run.
- 2026-11-17 06:19 [builder gpt-sol-high] Retained CPU rejection, terrain shadow culling and static cascade caching are measured pixel-preserving improvements; original about 57 ms is reduced to about 49 ms. Completed optimization evidence and restored every rejected shader experiment. The absolute 40 ms criterion remains open; final verification will report the miss without relaxing it.
- 2026-11-17 06:20 [builder gpt-sol-high] Final retained renderer and all release harness/CLI builds pass after removing PCSS bounds. No production shader diff remains. Starting the declared full terrain and forest rotation correctness reports with immutable executable/input copies and fresh per-command preflights. These fixture timings are not tour-budget evidence.
- 2026-11-17 06:26 [builder gpt-sol-high] Full terrain and forest rotation reports pass unchanged SPEC targets, near-band pins and zero crawl between re-anchors. Inspected forest, valley and beach-sea captures and recorded host evidence in performance/stability docs. Final retained builds pass. Starting WPO verification to record final workspace checks and the unchanged absolute guard; island 40 ms remains expected to fail.
- 2026-11-17 06:39 [builder gpt-sol-high] Finer-attribution preparation: gprofng is installed and supports process-local clock sampling; perf and Valgrind are absent from PATH. Added optimization-only --cpu-samples wrapper with sampler identity and immutable experiments; acceptance rejects every diagnostic flag before creating output. All 20 Python tests pass. No extra render job starts during workspace tests; sampling can follow the final guard if the reservation remains.
- 2026-11-17 07:12 [builder gpt-sol-high] Workspace lint, every workspace test target and all doc tests pass under WPO verification; final absolute acceptance series is now running serially. Coordinator grants 08:00 with unchanged limits and authorizes exactly four full-route ABAB CPU-sampling replays after verification. Updated expiry for subsequent runs only. No more optimization rounds; report per-pass gap and smallest proposed change, then stop for coordinator decision. Corrected static-caster fixture flag will receive focused validation after the guard.
- 2026-11-17 07:20 [builder gpt-sol-high] WPO verification completed: workspace tests/doc tests, lint, format and scoped dependent checks pass; only island guard fails at 48.623/49.033 ms. Bare is 45.192/45.663 ms, overhead 3.431/3.370 ms and all gallery runs below 40; all exact dumps pass. Owner background present. Validating corrected static-caster fixture, then exactly four full-route original/current ABAB gprofng clock-sampling runs under the 08:00 reservation; no further optimization rounds.
- 2026-11-17 07:21 [builder gpt-sol-high] Corrected caster fixture and 20 Python tests pass. Declared four complete 1201-frame original-baseline/current-retained ABAB CPU-sampling replays at 10 ms clock granularity, identical settings and fresh per-run preflights; sampling overhead is diagnostic only. No render overlaps verification, which has finished.
- 2026-11-17 07:25 [builder gpt-sol-high] Final functional verification is complete: workspace lint, all-target tests, doc tests, fmt and dependent checks pass; full terrain/forest rotations and all exact dumps pass; no goldens changed. Corrected CASTS_SHADOW cache-history fixture passes its focused release rerun. Only the island 40 ms criterion fails. Final acceptance table, per-pass means and 8.623/9.033 ms gap recorded with all loads and background evidence. CPU sampling series continues serially.
- 2026-11-17 07:40 [builder gpt-sol-high] Completed the authorized four full-route ABAB CPU samples after verification: 57.590/49.136/57.825/49.290 ms, every preflight and exact dump passes, both paired sets of six PNGs are identical, executable/input identities audited. gprofng leaves 72.02/72.61 percent of retained CPU samples unresolved; no individual shader is identified. Recorded normal per-pass gap, plot, candidate and uncertainty. SPEC 2 and performance/stability documentation are complete; 40 ms remains unmet and requires coordinator decision, with no further optimization rounds.
- 2026-11-17 07:44 [builder gpt-sol-high] Status blocked at the explicit coordinator decision gate, as requested after the four sampled replays. Island remains 8.623/9.033 ms over 40; world is 36.727/37.018 ms and must reach 28.104/27.985 ms with other work fixed. No tested permitted change closes this. Recommend deciding on one combined foliage coverage/lit-draw experiment; its required saving is unproven. No further optimization round is authorized. All other verification passes, no golden or version changed, and all render/test/profile jobs have finished. This is not a host-contention block.
- 2026-11-17 07:46 [builder gpt-sol-high] Delivered the final measured per-pass gap, four-run CPU-sampling findings, evidence links, chart and unmeasured foliage-pass fusion recommendation to the user-facing oxel coordinator thread. Status remains blocked solely for the explicitly requested coordinator decision. No further optimization work is running.
- 2026-11-17 07:46 [runner] builder session ran on gpt-sol-high
- 2026-11-17 07:46 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-17 07:46 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-17 07:52 [evaluator gpt-sol-xhigh] Re-evaluation: applied the coordinator/Sol narrow exception to the WP title, Goal, Context, Deliverables and criterion 1 verbatim; criteria 2-5 retained. Revised remaining Steps and Verify for fixed 50.0 ms per-replay guard/tests, SPEC/docs consistency and non-rendering reuse of round-7 acceptance evidence; WP-0118 owns foliage fusion and the 40 ms goal. Independently checked all eight saved preflights/frame counts, three preserved executable hashes and eight exact dumps; all 20 Python tests and git diff --check pass. No new timing or optimization. Only the assigned WP was edited; guard, SPEC and docs implementation remain for the builder. Decision: revise.
- 2026-11-17 07:52 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-17 07:52 [runner] re-evaluation decided revise
- 2026-11-17 07:52 [runner] round 8 started for builder code-hard
- 2026-11-17 07:55 [builder gpt-sol-high] Implemented fixed 50 ms per-replay guard with boundaries, pinned round7 pairs and pooled-mean regression; non-rendering saved evidence passes eight replays with hashes preflights frame counts and exact dumps. SPEC and current docs name narrow exception and WP-0118 follow-up. No renderer or timing changes. Final verification next.
- 2026-11-17 07:55 [builder gpt-sol-high] SPEC 2, performance/stability docs and Handoff now consistently record approved exception, unchanged requirements and saved evidence reuse.
- 2026-11-17 07:55 [builder gpt-sol-high] Added read-only foliage-budget-evidence target; validated saved round7 reports without rendering or overwriting evidence; regression tests cover individual budget and evidence failures.
- 2026-11-17 08:03 [builder gpt-sol-high] Revised guard/evidence Python tests and island-profile policy tests pass; workspace Clippy passes. WPO verification is still completing workspace tests; saved 40 ms failure remains in append-only verification log alongside new passing evidence output.
- 2026-11-17 08:44 [builder gpt-sol-high] Round 8 complete: WPO verify passed all five WP commands, formatting, scoped dependent Clippy and ownership checks; status set to review. Saved round7 evidence passes fixed 50/40/15 ms limits with complete frames, identities, passing preflights and exact dumps. Full workspace lint/tests/doc tests pass. Historical 40 ms failure retained; no new optimization or timing, golden or version change. WP-0118 owns 40 ms goal and exception removal.
- 2026-11-17 08:44 [runner] builder session ran on gpt-sol-high
- 2026-11-17 08:44 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-17 08:44 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-17 08:48 [runner] reviewer session ran on claude-opus-high
- 2026-11-17 08:48 [runner] review 1 requested changes: R1-F1
- 2026-11-17 08:48 [runner] round 9 started for builder code-hard
- 2026-11-17 08:51 [builder gpt-sol-high] Round 9 fixed R1-F1 and non-blocking F2 F3 F4; durable dated acceptance record embedded in performance docs after validating original archive. Evidence target needs no target files or current renderer identities; pooled-mean integration regression added. Historical failure unchanged; running WPO verification.
- 2026-11-17 08:51 [runner] builder session ran on gpt-sol-high
- 2026-11-17 08:51 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-17 08:51 [runner] round 9 started for builder code-hard
- 2026-11-17 08:53 [builder gpt-sol-high] Resumed round 9 and checked existing fixes for all four review findings and durable dated evidence. No new renderer changes or timing needed. Running required WPO verification to completion.
- 2026-11-17 09:10 [builder gpt-sol-high] Round 9 verification: all 27 Python checks and workspace Clippy pass; blocking finding R1-F1 recorded fixed with no open findings. Workspace suite completed grounding and is running headless integration tests. No new timing or renderer changes.
- 2026-11-17 09:19 [builder gpt-sol-high] Verification terminal ended with SIGTERM exit 143 after about 30 minutes, before workspace tests completed; no test failure was logged. Restarting WPO verify in a persistent process so terminal lifetime cannot truncate the required suite. No changes to Verify commands or production code.
- 2026-11-17 09:44 [builder gpt-sol-high] Host reboot interrupted persistent verification without a result; uptime is two minutes. All fixes and prior passed Python and Clippy checks remain intact. Restarting the unchanged mandatory WPO verification with a separate attempt output; no new timing or renderer changes.
- 2026-11-17 10:33 [builder gpt-sol-high] Round 9 complete: WPO verify passed all five WP commands, formatting, dependent Clippy and ownership checks; status automatically set to review. All 27 Python checks, workspace all-target tests and doc tests pass. R1-F1 is answered and F2-F4 fixes are complete. Dated evidence survives cleanup without certifying future renderer changes. Earlier attempts were interrupted by SIGTERM exit 143 and a host reboot; the final persistent rerun passed unchanged commands. No new timing, renderer, golden or version changes.
- 2026-11-17 10:33 [runner] settled a builder session that outlived its runner (gpt-sol-high): ok
- 2026-11-17 10:33 [runner] the previous runner stopped mid-build; that round is not counted (8 rounds so far)
- 2026-11-17 10:33 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-17 10:33 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-17 10:33 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-17 10:35 [runner] reviewer session ran on claude-opus-high
- 2026-11-17 10:35 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-13 20:10)
Host contention is confirmed: 95% CPU busy, load 55.07 / 32.16 / 23.16. The guard change is appropriate; profiling and optimization remain outstanding. `git diff --check` passes.

The coordinator should reserve a quiet window before redispatch. Continue at `code-hard`: rebuild, recheck quietness, profile passes and route segments, optimize measured costs, then verify timing, stability, dumps, lint and tests. Keep all acceptance criteria unchanged.

DECISION: continue
### After round 2 (gpt-sol-xhigh, 2026-11-13 20:15)
Revised [WP-0061](/home/grunclepug/code/.worktrees/oxel/t3-3938a50b-2b2e3be20d255268/docs/plan/wp/WP-0061-island-tour-frame-budget.md:26) to separate untimed profiling preparation from measurement and require a coordinator-reserved quiet window before timed work.

Both rounds hit real host contention. Recheck: load 49.05 / 49.28 / 32.83; fresh CPU sample 39% idle. Immediate retries cannot resolve that dependency.

All three guard tests and `git diff --check` pass. Acceptance criteria remain unchanged. Profiling, optimization and full verification remain outstanding.

DECISION: revise
### After round 3 (gpt-sol-xhigh, 2026-11-13 20:26)
Revised [WP-0061](/home/grunclepug/code/.worktrees/oxel/t3-3938a50b-2b2e3be20d255268/docs/plan/wp/WP-0061-island-tour-frame-budget.md:26) and set it blocked until the coordinator records a quiet reservation and passing preflight before another builder dispatch.

Preparation is complete. All six Python tests and `git diff --check` pass. Host contention persists: load 11.64 / 23.14 / 27.17, with 45% CPU busy.

Resume at `code-hard` with baseline profiling once the window exists. Acceptance criteria are unchanged; timing and full verification remain outstanding.

DECISION: revise
### After round 5 (gpt-sol-xhigh, 2026-11-17 01:33)
Revised [WP-0061](/home/grunclepug/code/.worktrees/oxel/t3-3938a50b-2b2e3be20d255268/docs/plan/wp/WP-0061-island-tour-frame-budget.md:79) with the authorized 10% CPU / load 8 window policy, alternating pairs, and per-run background evidence.

Resume at `code-hard`: update the harness, then measure the baseline before optimizing. Acceptance criteria remain unchanged. Diff checks pass; no renders ran.

DECISION: revise
### After round 6 (gpt-sol-xhigh, 2026-11-17 01:46)
Revised [WP-0061](/home/grunclepug/code/.worktrees/oxel/t3-3938a50b-2b2e3be20d255268/docs/plan/wp/WP-0061-island-tour-frame-budget.md:130) for ruling 2: implement the post-build cooldown, then resume baseline measurements at `code-hard`. Idle waiting must not trigger another blocked round.

All 11 Python tests and diff checks pass. Acceptance criteria remain unchanged; timing and optimization remain outstanding.

DECISION: revise
### After round 7 (gpt-sol-xhigh, 2026-11-17 07:52)
Revised [WP-0061](/home/grunclepug/code/.worktrees/oxel/t3-3938a50b-2b2e3be20d255268/docs/plan/wp/WP-0061-island-tour-frame-budget.md:170) with the approved 50.0 ms exception, saved-evidence verification and WP-0118 follow-up.

All 20 Python tests pass; saved identities and exact dumps match. No new timing ran. The builder must finish guard, SPEC and docs changes.

DECISION: revise

## Review
### Review 1, round 8 (claude-opus-high for review, 2026-11-17 08:48)
I found one blocking problem in WP-0061: two lines of `docs/performance.md` still describe the old guard. The renderer changes, the 50 ms guard and the saved evidence all hold up.

**What I checked:**
- **Guard and evidence:** `foliage-budget-test` (13 tests), `island-profile-test` and `foliage-budget-evidence` pass. The evidence check passes all four bare/full/gallery pairings, with full means of 48.623 and 49.033 ms.
- **Saved preflights:** each of the eight was a single passing poll inside the window (load at most 5.77, CPU at most 2.74% busy). The frame counts are 1201 and 721.
- **Measured code matches the tree:** every renderer and test source in the saved acceptance and rotation snapshots is unchanged. Only three tool files differ: the guard, its tests, and the window end moving from 07:30 to 08:00.
- **Rotation numbers:** those in `docs/stability.md` match the saved reports.
- **Renderer changes:**
  - Skipping foliage shadow work in the far cascades matches what the batcher already threw away.
  - The shadow quadrant culling matches the cascade's depth range, and the shadow pipeline doesn't clamp depth.
  - The static shadow cache is invalidated by the same signatures as before.
  - The profiling-only omissions are ignored unless profiling is on.
- **Rules:** I found no determinism or feedback problems and no changed goldens. The README change is limited to the guard targets.

FINDING R1-F1 BLOCKING docs/performance.md:200
  Basis: review rule in this prompt: "check every claim in changed docs against the code or a command you ran". Reproduced: this WP changed line 200 to say `foliage-tour` "holds both the island and the 720-tick gallery to 40 ms". Running `make -C games/demo foliage-budget-evidence` prints "island: 48.623 ms (limit 50.0 ms, SPEC 2 moving-island exception)" and passes, and SPEC.md:46 sets the island limit at 50.0 ms. Lines 204–205 still list `target/foliage-tour/`, `target/foliage-bare-tour/` and `target/foliage-gallery/` as the outputs. `games/demo/Makefile:82` now writes to `target/island-profile/$(PROFILE_RUN)-acceptance`.
  Problem: the main description of `foliage-tour` contradicts SPEC 2, the guard and the Makefile.
  Fix: say the island is held to 50.0 ms per replay under the SPEC 2 exception (40 ms remains the goal), that a reserved window is required, and name the `target/island-profile/<run>-acceptance` output.

FINDING R1-F2 NON-BLOCKING docs/performance.md:561
  Basis: matters because the evidence tables don't render. GitHub Markdown only makes a table when the header and the dashes row have the same number of cells.
  Problem: 12 new tables (lines 561, 581, 603, 627, 642, 657, 672, 683, 725, 767, 829, 864) have 8 header cells and 9 cells in the dashes row. This includes the before/after and acceptance tables that criterion 4 relies on. GitHub shows them as plain text.
  Fix: remove the extra `---:` cell from each dashes row.

FINDING R1-F3 NON-BLOCKING games/demo/tools/test_foliage_budget.py:86
  Basis: test gap in the regression this round's Steps require ("one island replay fails despite a passing pooled mean").
  Problem: `test_passing_pooled_mean_cannot_hide_failed_replay` only calls `check()` on single values, so it can't catch pooling. In the evidence test, the 50.001 ms mutation sits next to a 50 ms fixture, so the pooled mean also fails. No test runs `validate()` or the driver on a pair whose pooled mean would pass.
  Fix: in `EvidenceTests`, set `pair-1-2-full` to 49 and `pair-1-4-full` to 50.001, and assert that `validate()` raises.

FINDING R1-F4 NON-BLOCKING README.md:345
  Basis: matters because the documented command fails as written.
  Problem: plain `make -C games/demo foliage-tour` now exits with `argument --reservation: invalid choice: ''`, because it needs `QUIET_WINDOW=reserved` and a fresh `PROFILE_RUN`. The README line only says "reserved window required". The ignore message at `games/demo/tests/foliage.rs:395` still points to `foliage-baseline`, which now runs the whole paired guard.
  Fix: show `QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=<unique>` in the README example.

ORCHESTRATOR: `foliage-budget-evidence` reads `target/island-profile/verify-acceptance/`, which isn't committed. `make clean` deletes it, and so can `sweep` at the default `TARGET_MAX=6` (`make test` runs sweep first). The check also refuses to pass once any `crates/oxel-render/src` file changes. After merge, it will fail in other checkouts and after the next renderer WP. Either keep it local to WP-0061, or archive a compact signed summary somewhere that survives a clean.

VERDICT: CHANGES_REQUESTED
### Review 2, round 8 (claude-opus-high for review, 2026-11-17 10:35)
**WP-0061 passes review 2.** R1-F1 is fixed and I found no new blocking problems.

RULING R1-F1 RESOLVED: `docs/performance.md:198-209` now says `foliage-tour` holds each complete island replay to 50.0 ms under the SPEC 2 exception, with 40 ms still the goal. It also says a reserved window is required, gives the full command, and names `target/island-profile/<run>-acceptance/` as the output. That matches `SPEC.md:46`, the 50.0 ms limit in `check_foliage_budget.py` and `games/demo/Makefile:82`.

What I checked:
- **Try it and Verify commands:**
  - `make -C games/demo foliage-budget-evidence` passes. It reads only `docs/performance.md`, so it no longer depends on `target/`, which addresses review 1's orchestrator note about `make clean` and `sweep`.
  - `foliage-budget-test` passes 10 tests and `island-profile-test` passes 4 + 13.
  - `git diff --check` is clean.
- **Embedded record against the saved evidence:** the JSON record in `docs/performance.md` matches `target/island-profile/verify-acceptance/` exactly:
  - The identity block is identical.
  - All eight preflight texts match their `preflight.txt` byte for byte.
  - The eight `cpu frame` means match `profile.txt`: full 48.623 and 49.033 ms, bare 45.192 and 45.663 ms, gallery 37.493, 37.601, 37.622 and 37.744 ms.
  - Each dump hash matches its saved dump, and the golden hashes match the current `island-1200.ron` and `tour-720.ron`.
- **Measured code matches the tree:** of the 91 archived input hashes, 87 match current files. The other four don't affect the measured code:
  - `foliage.rs:395`: only an `#[ignore]` message changed.
  - `quiet_profile.py`: only the window end moved from 07:30 to 08:00.
  - `check_foliage_budget.py` and its test: the guard change itself.
  
  So no new timing is needed.
- **Review 1's non-blocking findings:**
  - R1-F2: all table header and dashes rows in `performance.md` now have matching cell counts.
  - R1-F3: `test_durable_pooled_mean_cannot_hide_failed_replay` and the end of `test_complete_evidence_and_rejections` now use 49 and 50.001 ms, a pair whose pooled mean would pass, and both expect "island exceeds".
  - R1-F4: the README line and the ignore message now give the full command with `QUIET_WINDOW`, `PROFILE_POLICY` and `PROFILE_RUN`.
- **README and SPEC:** the README change is limited to this WP's targets. The SPEC 2 paragraph keeps the 40 ms goal, limits the exception to the moving island tour on lavapipe, forbids pooling and deductions, and names WP-0118 as the follow-up.
- **Determinism and goldens:** the renderer is unchanged since review 1, no goldens changed, and the dumps are exact.

FINDING R2-F1 NON-BLOCKING games/demo/tools/check_foliage_evidence.py:41
  Basis: matters because it is untested in practice: it is code no command runs. `validate()` checks a raw evidence directory, but `__main__` and the `foliage-budget-evidence` target now call only `load_record`/`validate_record`. The only caller left is `test_complete_evidence_and_rejections`.
  Problem: the tests cover a validator that no make target runs, so the raw-directory checks can drift away from the record path without anyone noticing.
  Fix: delete `validate()` and its fixture test, or add an optional raw-directory mode to the script, used once to regenerate or re-check the embedded record.

VERDICT: PASS

## Try it

```
make -C games/demo foliage-budget-test
make -C games/demo island-profile-test
make -C games/demo foliage-budget-evidence
```

These commands check the durable dated round-7 record embedded in
`docs/performance.md`, without build output or current renderer sources.
They survive clean and sweep. The guard checks each complete island mean against
50.0 ms, every gallery mean against 40 ms, and each paired foliage overhead
against 15 ms, without pooling or background deductions. No new timed
replay is required. The following profiling commands are reference for
separately authorized future work, not this completion or its Verify block.

After the coordinator reserves a quiet window (serial render work only),
use the normal quiet policy for a future reservation:

```
make -C games/demo island-rotation-checks QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=check
make -C games/demo foliage-tour QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=check
```

Run the tour only in a coordinator-reserved window, with alternating pairs
and no concurrent render jobs: the fixed guard requires each island mean
at most 50.0 ms, gallery at most 40 ms and foliage overhead at most 15 ms.
The retained renderer's saved acceptance means of 48.623 and 49.033 ms
individually pass the narrow exception; they still miss the 40 ms goal.
A temporary `TARGET_MAX=64` override keeps the
preserved executables and measurement evidence through build sweeps.
The dated `reserved-2026-11-17` policy implements the 01:31 ruling and is
authorized only until 08:00 UTC−07 on 2026-11-17. It rejects later runs;
the normal `quiet` policy retains its original stricter CPU limit.
Before every replay, the shared preflight implements coordinator ruling
2's 30-second cooldown polls for up to five minutes after builds finish;
quiet CPU with lagging load is an idle wait, not a scheduling block. Start
rendering only with load at most 8 and fresh CPU activity at most 10%.
Choose a unique PROFILE_RUN for each declared series; existing directories
are rejected. Each diagnostic target declares ABAB pairs before rendering;
acceptance runs use the same host gate for bare, full and gallery replays.
Optional attribution targets are `island-profile`, `island-profile-components`
and `island-profile-bodies`, with the same reservation, policy and unique run
arguments. Adding `PROFILE_PARTS_ARGS=--world-parts` to the body target enables
the extra diagnostic timestamps; they are disabled in acceptance runs.
The diagnostic targets preserve executable/input identities and write
per-frame CSV, route summaries, component captures and exact final dumps
under `target/island-profile/<run>-routes` and `<run>-components`. Compare the
full, bare and component reports before selecting an optimization. The
diagnostic frame timings are separate from the acceptance runner's timings.

## Handoff

Round 9 addresses R1-F1 and the three non-blocking notes: corrected current
tour limits, reservation command and output paths; fixed twelve malformed
table separators; added pooled-mean rejection through the evidence validator;
and corrected the README command and ignored test hint. Per coordinator
guidance, the dated acceptance record is embedded in docs/performance.md,
within existing ownership. Extraction validated the original executable/input
snapshots, passing preflights and exact dumps before preserving all hashes,
per-replay/pass means and original background-process samples. The evidence
target reads only that document and never compares future renderer sources.
It preserves historical acceptance after clean/sweep; future renderer work
needs its own reserved-window measurements. The failed 40 ms log is intact.
No new timing or renderer changes in this round. Final WPO verification
passed all 27 Python checks, workspace lint, all-target tests, doc tests,
saved-evidence validation, formatting, dependent Clippy and ownership checks;
WPO set the status to review. Two earlier verification attempts were
interrupted before completion: the first exited 143 (SIGTERM), and the
second stopped during a host reboot. The final persistent rerun completed
the unchanged Verify commands successfully. The original 40 ms failure
and all acceptance evidence remain intact.

Round 8 implements the approved fixed 50.0 ms per-replay guard and SPEC 2
exception, retaining the independent 40 ms gallery and 15 ms foliage limits.
Boundary and saved-evidence regressions reject incomplete runs, individual
misses, dump/identity/preflight corruption and every gallery overrun.
The non-rendering foliage-budget-evidence target passes both original
island pairs and all four galleries, checking complete frame counts,
archived hashes, host preflights and exact final dumps. The original failed
40 ms verification and all reserved-window evidence remain intact.
Current performance/stability documentation records the exception and the
recorded 32-CPU host with owner background activity present, without any
deduction. No new timing, optimization, golden or version change was made.
All earlier inspected captures and rotation results remain valid because
the measured renderer is unchanged. WP-0118 owns foliage fusion, the
remaining 40 ms goal and removal of the exception. Final WPO verification
records the new guard result separately from the historical failure.

**Historical round-7 handoff, before the narrow exception was approved:**

Round 7 measured the unchanged integrated renderer and all five component
omissions before production optimization. All declared pairs, including
misses, executable/input identities, load/busy/process samples, raw frame
CSVs, route summaries, captures and exact dumps remain under
`target/island-profile/round7-*`. `docs/performance.md` records each valid
run, including rejected optimization attempts. The original diagnostic
island means were 57.130/57.278 ms; its original absolute guard failed
57.179/57.178 ms. The owner's background processes were present throughout;
no deduction or WP-0071 allowance was applied.

Retained pixel-preserving changes skip unused foliage instance work,
conservatively cull terrain shadow quadrants at unchanged levels/reach, and
cache static sun color/depth separately from animated body overlays. They
reduce island diagnostic means to 48.854/49.032 ms. All six captures in that
first island pair are byte-identical to the preserved original; every dump
matches exactly. No committed golden or version changed. These results do
not satisfy the 40 ms acceptance criterion. The later depth-only coverage
and conservative PCSS hierarchy attempts gave no gain and were removed,
including the hierarchy and its temporary oracle. All production shaders
are restored. The three recent optimization misses trigger the dispatch
stop rule; further work needs finer shader/CPU sampling attribution, and
perf is not installed; gprofng is available and the optimization-only CPU
sampling wrapper was validated, with all 20 Python tests passing. This is an
unresolved rendering cost, not host contention or a claim that the target
requires a spec change.

Ruling 2 is implemented in the shared preflight, preserving every cooldown
poll and rejecting expiry. The coordinator extended the same reservation
to 08:00 UTC−07. The default quiet policy is unchanged. All 20 Python tests
pass. Final WPO verification passes workspace lint, all-target tests, doc
tests, formatting and dependent checks, but exits 1 because the absolute
guard exits 2. All eight final replays and exact dumps completed; full
island means are 48.623/49.033 ms, bare 45.192/45.663 ms, foliage overhead
3.431/3.370 ms and gallery 37.493/37.601/37.622/37.744 ms. Owner background
was present and no allowance was deducted. The island misses 40 ms by
8.623/9.033 ms and is not ready for review. The corrected static-caster
fixture also passes its focused release rerun. The four authorized gprofng
ABAB full-route replays completed after verification, without overlap, with
all preflights/dumps passing and both pairs' six captures byte-identical.
Sampled means are 57.590/49.136/57.825/49.290 ms; those include sampling
overhead and do not replace the normal acceptance means. Raw `cpu.er`,
function/call-tree reports and exact input/executable snapshots are under
`target/island-profile/round7-cpu-samples-comparison/`. Identities were audited.
The retained profiles have 72.02/72.61% unresolved exclusive CPU samples
and 2.10/2.06% in the main executable; lavapipe/JIT attribution is an
inference, with no individual hot shader resolved.

Holding other work fixed, world must fall from 36.727/37.018 ms to at most
28.104/27.985 ms. No tested permitted change achieves the required saving.
The smallest next candidate is one combined foliage coverage/lit draw per
batch before terrain, preserving cutout/fade/depth semantics. Its net saving
must be at least 9.033 ms; overdraw and coplanar ties make that unproven.
The proposal is unimplemented. Per the explicit coordinator directive,
stop for a decision before another optimization round; this decision gate
is the remaining block, not machine contention. A pass-gap plot is at
`target/island-profile/round7-pass-gap.png`; all per-run loads and pass data
are in `docs/performance.md`. The WP is not ready for review.
Full rotations passed: valley 0.927%/0.148%, ridge 0.899%/0.183%, street
3.172%/1.220%, forest 0.492%/0.247% crawl/shimmer, all with zero crawl
between re-anchors and passing near-band pins. Forest, valley and beach-sea
captures were inspected. Scoped renderer, terrain, foliage and cache-history
checks pass. The initial cache-history fixture lacked a static instance and
was fixed by adding an explicit tree caster. Clippy findings for test-module
placement and a redundant clone were fixed. The temporary bound test exposed
an invalid receiver-edge case. Its corrected query enforced the unchanged
8% cascade margin while the minimum oracle still checked edge tiles;
the oracle passed before the experiment was removed.

Round 6 completed the revised harness policy and paired driver. Eleven Python
tests pass (3 route, 5 policy/driver, 3 budget); release diagnostic and bare
acceptance test builds pass; `make lint`, formatting and diff checks pass.
`make test` remains outstanding. No production
renderer, shader, version, spec or golden changed. The driver preserves
executables, script/tool hashes, source revision/diff, declared ABAB order
and separate output directories, and samples the host before every replay.
Both diagnostic and acceptance entry points now use that protection.

The first baseline attempt at 01:40 on 2026-11-17 was rejected before any
render: load 18.374 / 9.674 / 4.686, fresh CPU 4.48% busy, 32 CPUs.
The explicitly selected reserved-window policy permits load at most 8 and
CPU activity at most 10%. The one-minute load exceeded its limit; timing
stopped without retrying. Evidence and the preserved unoptimized diagnostic
executable are under `target/island-profile/round6-baseline-routes/`, with
`pair-1-1-bare/preflight.txt` retaining the timestamp and top background
processes. No valid timing result, capture or dump was produced. The
coordinator must provide a passing authorized window before measurement can
resume. Runtime harness validation, baseline attribution, optimization,
rotation checks and acceptance remain outstanding; WPO verify was not run
because it includes timing. No absolute budget claim is made.

Round 5 read the complete dispatch context and confirmed the coordinator's
exclusive reservation and recorded passing preflight exist. The required
fresh preflight, `python games/demo/tools/quiet_profile.py
target/island-profile/round5-host.txt`, failed before any render: load
2.379 / 3.284 / 1.843 on 32 CPUs, fresh CPU activity 7.09% busy, above
the harness's 5% limit. No baseline, component replay, acceptance timing,
build or production optimization ran. Per the reservation's stop-on-contention
rule, timing stopped immediately without retrying the gate. The coordinator
must restore quietness and reserve the remaining measurement work again.
The existing release artifacts were left untouched. Runtime harness
validation, baseline attribution, optimization and all acceptance criteria
remain outstanding. No goldens changed. Verification was not run because
its timing command requires the quiet host that this preflight rejected.

Round 4 stopped at the explicit coordinator dispatch gate. The assigned
checkout has no `target/island-profile/coordinator-host.txt`, and the WP
records no exclusive measurement reservation or passing coordinator
preflight after round 3. No builds, tests, render jobs, timing samples or
production changes were repeated. Preparation remains complete; runtime
validation, baseline measurements, optimization and acceptance verification
remain outstanding. The coordinator must record the reservation and passing
preflight before dispatching another builder. A builder dispatch alone does
not satisfy that gate.

Rounds 1–2 partial implementation: extended the existing timing guard with the island
40 ms limit and independent boundary tests for all three budgets. A pinned
regression uses the recorded WP-0062 measurements; the old guard accepted
that over-budget island. `make -C games/demo foliage-budget-test` passed
3 tests. Added this fast guard test to Verify. No renderer, simulation,
golden, SPEC or version changes.

Blocked before baseline profiling by external machine load. Initial load
26.62 / 16.88 / 17.50 rose to 37.32 / 19.70 / 18.41; a fresh one-second
vmstat sample showed 99% CPU busy (86% user, 13% system). No timing or
render jobs were started. Per the WP quiet-machine rule, the coordinator
must reserve a quiet window before work resumes. Profile per pass and over
the route before optimizing; all four steps remain incomplete. Workspace
lint/test and WPO verify were not run: verify includes the timing job that
must wait for the quiet window. The new guard is expected to reject the
current island, and this partial change does not satisfy acceptance.

Round 2 rechecked quietness before building: load 69.01 / 42.65 / 27.73,
with 87% user, 9% system and 4% idle in a fresh one-second vmstat sample.
`make build` passed (release build in 1m 18s), all 3 guard unit tests
passed again, and `git diff --check` passed. After the build exited, load
was 81.63 / 53.24 / 32.91, with 71% user, 5% system and 24% idle.
The external contention remains, so no render or timing job was started.
No additional implementation changes were made. Workspace lint/test and
WPO verify remain deferred; the WP requires baseline profiling before
optimization and a quiet window for the timing command in Verify.
Reserve that window before redispatch; all acceptance criteria remain open.

Round 3 completed untimed preparation (step 1): added ignored full/bare/gallery
route replays, serial fine/far terrain, foliage mesh, impostor and water
omissions, per-frame CSV and route summaries, original workload counts and
exact final-dump assertions. The diagnostic controls are active only with
profiling. Normal rendering defaults, shaders, simulation, goldens, SPEC and
version are unchanged. See `docs/performance.md` for attribution limits.

Validation: `cargo check -p oxel-demo --test island_profile` passed;
`make -C games/demo island-profile-test foliage-budget-test` passed 6 Python
tests; `cargo clippy -p oxel-render -p oxel-demo --all-targets --locked -- -D warnings`
passed; `make fmt` and `git diff --check` passed.
`make -C games/demo island-profile-build` passed in 29.26 seconds;
`cargo test --release -p oxel-render --lib diagnostic_omissions_require_profiling`
passed 1 test (93 filtered out), with compilation in 22.57 seconds.

After compilation, the non-rendering quiet preflight failed as intended:
load 18.56 / 29.93 / 29.63 on 32 CPUs and fresh one-second CPU activity
45.36% busy. Evidence is in `target/island-profile/preparation-host.txt`.
No timed renders were started. No diagnostic captures or dump checks have
run yet, so their runtime validation remains open. No changed goldens to
inspect. Full workspace lint/test and WPO verify remain deferred; verify
includes the guarded acceptance timing, which requires the coordinator's
quiet reservation. Stop redispatching builders for timing until that window
is reserved; continue with the unchanged full/bare/gallery baseline before
choosing any production optimization. Steps 2–7 and all acceptance criteria
remain open.
