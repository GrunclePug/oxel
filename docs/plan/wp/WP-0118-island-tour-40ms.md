---
id: WP-0118
title: Close the island tour's remaining gap to the 40 ms lavapipe budget
milestone: M5
lane: world
status: done
depends_on: [WP-0061]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/island_profile.rs, games/demo/tools/**, games/demo/Makefile, SPEC.md, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
The moving island tour on lavapipe meets SPEC 2's 40 ms mean frame time per complete replay, so WP-0061's 50 ms exception can be removed.

## Context
- Follows WP-0061, which was accepted on 2026-11-17 under a narrow SPEC 2 exception (decided with Sol): the island is capped at 50.0 ms per complete replay, and 40 ms stays the goal.
  - **Retained changes:** CPU instance rejection, conservative terrain-shadow culling and static sun caching.
  - **Measured:** complete 1,201-frame replays at 48.623 and 49.033 ms, of which world 36.7–37.0, shadows 7.1, composite 2.4 and CPU prepare 1.4. That is a gap of about 9 ms. Read WP-0061's Handoff and `docs/performance.md` (the island section) first.
- **The candidate:** WP-0061's builder proposed one combined foliage coverage-and-lit draw per batch, drawn before terrain.
  - It must preserve cutout, fade, surface locking and discard-aware depth semantics.
  - It targets the roughly 12.4 ms instrumented coverage stage, but must save at least 9.0 ms net in normal profiling. Added overdraw or changed depth ties could defeat it.
  - gprofng sampling was about 72% unresolved inside lavapipe's JIT, so no single hot shader is identified.
- **Quiet timing:** this needs a coordinator-reserved quiet window, with the same preflight and paired alternating-run rules WP-0061 used.

**Re-evaluation note (2026-11-17).** Round 1 reached the scheduling boundary
the WP requires. The disabled candidate and six-view parity evidence exist;
this evaluation independently compared both capture directories byte for
byte and checked their final dump against the committed island golden. All
match the recorded hashes. The builder reports passing format, lint, tests
and release build; no timed replay or WPO verification log exists for this
round. Sparse captures do not establish complete-render-history or rotation
parity. This is a coordinator scheduling dependency, not evidence that
`code-hard` needs escalation or that the experiment failed its budget.

**Re-evaluation note (2026-11-17).** Round 2 correctly stopped at the
unchanged dispatch gate. Its session log reports no repeated build, render
or timing; the run directory still contains no WP-0118 verification log.
The current WP records no replacement reservation or passing coordinator
preflight. This is the same unresolved scheduling dependency, not another
failed optimization attempt. Keep the prepared candidate and prior evidence;
there is no basis for escalation, a user design decision or an unmeasured
revert.

**Coordinator action before another builder round:** keep `status: blocked`
until the coordinator records the exclusive window's start and expiry with
timezone, selected policy, and the timestamped passing non-rendering
preflight output or its evidence path here. The coordinator must also keep
competing builds and renders out of that window. This evaluation's `revise`
decision is not authorization for immediate redispatch. If no window is
available, leave the scheduling dependency pending without another builder
round or re-evaluation of the same unchanged block. Resume `code-hard` only
after that external state changes and the reservation is still valid;
continue with the remaining harness preparation and measurements below.

**Dispatch gate:** keep this WP blocked until the coordinator records a new
exclusive reservation here, with its start, expiry, selected preflight policy
and passing non-rendering coordinator preflight. Keep competing build and
render jobs out of the window. The WP-0061 reservation and its dated 10%-CPU
policy expired at 08:00 UTC−07; neither a builder dispatch nor
`QUIET_WINDOW=reserved` renews them. Use the existing `quiet` policy for a
new reservation unless the coordinator explicitly authorizes another policy
and its expiry. Do not redispatch a builder merely to request a reservation
or repeat completed preparation. A passing host sample alone does not
reserve the machine, and this evaluation makes no host-contention claim.

Once the gate is satisfied, resume at `code-hard` with the remaining checks
below. Preserve existing evidence and reuse unchanged artifacts; finish any
needed harness changes, builds and functional tests before timing. The
existing terrain/forest rotation tests use default `RenderConfig` and do
not exercise the disabled fusion switch: candidate rotation coverage must
explicitly enable it in the already-owned tests/tools. Every complete replay
and rotation command still requires a fresh passing preflight inside the
reservation. Declare ABAB order and run count before measuring, retain every
valid result including misses, record background without deduction, and
stop at expiry. Do not extend the old policy or select passing reruns. All
acceptance criteria and the promote-or-fully-revert outcome remain unchanged.

**Quiet window reserved (2026-11-18 01:23 to 05:30 UTC-07, coordinator).**
- **Exclusive timing:** barrow has no running lanes, and no other oxel lane runs.
- **Preflight passed** at 01:22 UTC-07 (08:22 UTC) and was written to `target/island-profile/coordinator-host.txt`: policy `quiet`, load 0.45 / 0.33 / 0.58, fresh CPU busy 1.56%, 32 CPUs.
- **Rules for this window (as in WP-0061):**
  - re-run `games/demo/tools/quiet_profile.py` before each timing command;
  - after building, wait up to 5 minutes for the 1-minute load to reach 8 or below;
  - fresh CPU busy at most 10%, with the owner's background recorded;
  - paired, alternating baseline and candidate complete replays;
  - stop if load stays over 8 for 5 minutes while the CPU is busy.
- **Window end:** at 05:30, record what was measured and stop. The coordinator reserves another window if needed.

## Deliverables
- The combined foliage draw, measured; if it closes the gap, the exception is removed from SPEC 2 and the guard is set back to 40 ms.

## Steps
- [x] Prepare the disabled combined foliage draw and pre-edit six-view image/exact-dump evidence (round 1); preserve it without overwriting captures.
- [x] Coordinator-only dispatch gate (still pending after round 2): retain blocked status; record the new exclusive window with timezone, policy, expiry and timestamped passing coordinator preflight evidence before resuming the builder. Do not treat re-evaluation as satisfying this gate.
- [x] Prepare candidate-enabled complete-replay checks, finish functional checks and release builds, and preserve the WP-0061 retained-renderer baseline with fusion off and its executable/input identity before timing.
- [x] In the reserved window, compare baseline/candidate/baseline/candidate with normal profiling on the complete island and gallery routes via `island-profile-compare` and `PROFILE_COMPARE_ARGS=--foliage-fusion`. Render every tick, validate all captured images and exact final dumps, retain every valid replay and record unadjusted per-replay means with preflight/background evidence. CPU sampling and world-substage instrumentation are not acceptance timings.
- [x] Candidate-enabled terrain/forest rotation validation is inapplicable. The candidate missed 40 ms and was fully reverted before promotion checks.
- [x] Fully revert the experiment, including the switch and experiment-only hooks and tests, and report its measurements. Both candidate replays missed 40 ms. The SPEC 2 exception and acceptance guard remain at 50 ms in this WP.
- [x] Update the measured report and Handoff for the chosen outcome, run the Verify commands and required final checks, then run WPO verification. Do not repeat unchanged long checks or regenerate unchanged evidence.

## Acceptance criteria
1. Either: every complete island replay is at or under 40.0 ms mean (unadjusted, recorded background), the exception is removed from SPEC 2 and the guard enforces 40 ms; or the experiment is reported with measurements and fully reverted, and the 50 ms exception stands.
2. Images (goldens) and dumps are unchanged, or any change is named, inspected and approved as a correctness-equivalent change.
3. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing the look, resolution, draw distances or stability targets.

## Progress log
- 2026-11-17 11:22 [runner] round 1 started for builder code-hard
- 2026-11-17 11:24 [builder gpt-sol-high] Read WP-0061 retained evidence and added untimed six-view island parity capture with pinned existing final dump. Baseline capture is waiting for the shared Cargo build lock. Timing needs a new coordinator-reserved quiet window; the only recorded reservation expired at 08:00. Preparing the candidate after recording unchanged-renderer pixels.
- 2026-11-17 11:25 [builder gpt-sol-high] Recorded six unchanged-renderer island images and exact final golden dump before editing production rendering; baseline parity run passed in 11.57 seconds after a 1m18s build. Added disabled fusion switch using existing discard-aware lit shader before terrain; next compare against frozen pixels.
- 2026-11-17 11:27 [builder gpt-sol-high] Disabled foliage fusion matches all six pre-edit island RGBA captures exactly; both complete simulation dumps match the committed golden. Inspected captures and recorded baseline hashes in docs/performance.md. All 17 profiling-tool tests pass. Workspace fmt/lint/test is running; timed ABAB comparison and complete-render/rotation validation require a new coordinator reservation.
- 2026-11-17 11:29 [builder gpt-sol-high] Blocked on coordinator scheduling: reserve a new quiet measurement window and specify its preflight policy and expiry before timed ABAB runs. The only documented window expired at 08:00. Untimed candidate implementation and six-view pre-edit parity passed; workspace fmt and lint pass; workspace tests are still running through the long stair audit. No performance result or contention claim is made.
- 2026-11-17 12:03 [builder gpt-sol-high] make fmt lint test passed, including all workspace targets and doc tests; no enabled test failed. Six pre-edit image comparisons and exact final golden dump remain passing. Running the release build before final handoff; timing remains blocked on a new coordinator reservation.
- 2026-11-17 12:04 [builder gpt-sol-high] Untimed preparation complete: disabled fusion switch, candidate-only ABAB driver flag, six byte-identical pre-edit island captures, exact golden dump, evidence hashes and Try it/Handoff documented. All 17 Python tests, make fmt lint test, make build and git diff --check pass. Status remains blocked: coordinator must reserve a new quiet timing window before complete replay comparison, rotation validation and promotion-or-revert decision; SPEC 2 and the 50 ms guard are unchanged. WPO verify deferred until those steps are complete.
- 2026-11-17 12:04 [runner] builder session ran on gpt-sol-high
- 2026-11-17 12:04 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-17 12:04 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-17 12:08 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-17 12:08 [runner] re-evaluation decided revise
- 2026-11-17 12:08 [runner] round 2 started for builder code-hard
- 2026-11-17 12:08 [builder gpt-sol-high] Round 2 dispatch gate remains unmet: the current WP records no new exclusive reservation, start, expiry, selected policy or passing coordinator preflight. Restored status blocked and documented handoff. Coordinator must record the reservation and preflight before redispatch. No implementation, build, test, render or timing repeated; existing candidate and evidence preserved. WPO verification deferred while measurement and promote-or-revert criteria remain open.
- 2026-11-17 12:09 [runner] builder session ran on gpt-sol-high
- 2026-11-17 12:09 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-17 12:09 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-17 12:11 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-17 12:11 [runner] re-evaluation decided revise
- 2026-11-17 12:11 [runner] round 3 started for builder code-hard
- 2026-11-17 12:12 [runner] paused at the orchestrator's request when its session was cancelled; round not counted; status in_progress
- 2026-11-18 01:23 [runner] round 3 started for builder code-hard
- 2026-11-18 01:23 [runner] recovery report: the runner stopped while it was writing; 1 files written, 0 deleted since 12:11; 0 of 3 Verify commands fail
- 2026-11-18 01:26 [builder claude-opus-medium] Round 3 in reserved window 01:23-05:30 UTC-07. Built profile binaries; preserved fusion-off baseline copy target/wp118-baseline (sha bf79c8b5, HEAD f466a48). Declared 8 replays ABAB: island full x4 then gallery x4, A=fusion off baseline, B=fusion on, quiet policy, run wp118-r3. Waiting for load at most 8 then timing.
- 2026-11-18 01:34 [builder claude-opus-medium] ABAB done 01:27-01:33, all preflights passed. Island A 49.96 and 50.14 ms, B fusion 48.72 and 48.68 ms; gallery unchanged 38.8-38.9. Images and dumps identical A vs B and goldens match. Misses 40 ms, so experiment fully reverted; performance.md, Try it and Handoff updated; 50 ms exception stands. Running verify.
- 2026-11-18 01:35 [runner] builder session ran on claude-opus-medium
- 2026-11-18 01:35 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 01:35 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-18 01:35 [runner] no route for the reviewer (review): no route left for 'review'. Failed here: none. Unavailable: gpt-sol-xhigh: T3 model 'gpt-6.2-sol' is absent from recorded capabilities for codex; refresh with orchestrator_capabilities(search=...) or configure t3.models; round not counted; status review; run stopped
- 2026-11-18 01:50 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-18 01:50 [runner] check scope: 0 changed package(s) and 0 dependent(s) of 11: none
- 2026-11-18 01:50 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-18 01:58 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-18 01:58 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-18 01:58 [runner] round 4 started for builder code-hard
- 2026-11-18 01:59 [builder gpt-sol-high] Round 4 confirmed only documentation differs from the reverted renderer and the final verification skipped workspace tests. Running the full make test target to supply the missing evidence.
- 2026-11-18 02:01 [builder gpt-sol-high] Validated Try it and recorded R1-F1 fixed. Corrected world-pass savings, closed replay and revert steps, marked candidate rotation inapplicable, and linked the 50.14 ms cap failure to WP-0119. Full reverted-tree make test is running.
- 2026-11-18 02:35 [builder gpt-sol-high] Full make test passed on the reverted tree with zero failures. Recorded the log and closed R1-F2. Running final WPO verification.
- 2026-11-18 02:36 [runner] builder session ran on gpt-sol-high
- 2026-11-18 02:36 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 02:36 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 02:38 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 02:38 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-17 12:08)
Revised [WP-0118](/home/grunclepug/code/.worktrees/oxel/t3-8dc9853d-11dfaac71841f523/docs/plan/wp/WP-0118-island-tour-40ms.md:29) to block redispatch until the coordinator records a new reservation, then require candidate rotation validation and paired measurements.

The scheduling block is valid. Saved images and dumps match; `git diff --check` passes. Goal and acceptance criteria remain unchanged.

DECISION: revise
### After round 2 (gpt-sol-xhigh, 2026-11-17 12:11)
Revised [WP-0118](/home/grunclepug/code/.worktrees/oxel/t3-8dc9853d-11dfaac71841f523/docs/plan/wp/WP-0118-island-tour-40ms.md:39) and restored `blocked`. The coordinator must record a new exclusive reservation and passing preflight before redispatch.

Acceptance criteria and existing work are unchanged. `git diff --check` passes; no builds, renders or tests repeated.

DECISION: revise

## Review
### Review 1, round 3 (gpt-sol-xhigh for review, 2026-11-18 01:58)
FINDING R1-F1 BLOCKING docs/plan/wp/WP-0118-island-tour-40ms.md:169
  Basis: Review brief, “Check that the WP's '## Try it' section gives commands that exist and would show the work (a wrong or missing command is BLOCKING).”
  Problem: Try it points to the report without a command to retrieve the result. The experiment was reverted, so there is no live feature to demonstrate.
  Fix: Add `rg -A40 '^\*\*WP-0118 measurement ' docs/performance.md`. I ran it and confirmed it prints all eight measurements and the outcome.

FINDING R1-F2 BLOCKING docs/plan/wp/WP-0118-island-tour-40ms.md:108
  Basis: Criterion 3, “`make lint` and `make test` pass.”
  Problem: The final WPO log records passing lint and formatting. The builder confirmed WPO skipped `make test` because the revert left zero changed packages. The earlier WP-0118 test pass was on the tree with the disabled experiment still present. [Final verification log](/home/grunclepug/code/rust/oxel/.orchestration/runs/WP-0118/attempt-3-verify.log:1)
  Fix: Record a passing `make test` on the reverted tree.

FINDING R1-F3 NON-BLOCKING docs/performance.md:965
  Basis: The performance summary should agree with the saved measurements.
  Problem: The report gives a 1.3–1.4 ms world-pass saving. Recomputing from the raw frame CSVs gives 1.221 ms for the first pair and 1.429 ms for the second.
  Fix: Report 1.22 and 1.43 ms per pair, or about 1.32 ms on average.

FINDING R1-F4 NON-BLOCKING docs/plan/wp/WP-0118-island-tour-40ms.md:216
  Basis: The handoff should let the next session tell which work remains.
  Problem: The handoff still directs a new reservation and replay, and the checklist leaves the completed comparison and revert open. Following those directions would repeat timing with a flag that has already been removed.
  Fix: Label the earlier handoffs as historical and mark the completed replay comparison and revert in the checklist.

I verified all eight frame counts, timing summaries and quiet preflights. All eight final dumps match their committed goldens exactly. The six complete-replay island captures are byte-identical across A and B and pass the project’s golden tolerance. The diff contains only documentation, `git diff --check` passes, and I found no renderer, determinism, golden, or SPEC regression. Both fusion runs missed 40 ms. The 50.14 ms baseline diagnostic also exceeded the numeric 50 ms limit. [Measurement report](/home/grunclepug/code/.worktrees/oxel/t3-8dc9853d-11dfaac71841f523/docs/performance.md:940)

ORCHESTRATOR: The Steps still list candidate rotation validation without a condition, while the handoff treats it as a promotion check. Clarify its disposition for the fully reverted experiment. [Rotation step](/home/grunclepug/code/.worktrees/oxel/t3-8dc9853d-11dfaac71841f523/docs/plan/wp/WP-0118-island-tour-40ms.md:101)

VERDICT: CHANGES_REQUESTED
### Review 2, round 4 (claude-opus-high for review, 2026-11-18 02:38)
**WP-0118 review 2 verdict: PASS.** Both blocking findings from review 1 are resolved, and nothing new is blocking. I edited no files.

**What I checked**
- **The renderer is fully reverted.** Compared with `a7ea94c`, only `docs/performance.md` and the WP file changed. Searching the tree outside `docs/` and `target/` finds no `foliage_fusion`, `foliage-fusion` or `experimental_foliage` code; the only match is the existing exception text at `SPEC.md:46`. `git diff --check` passes.
- **The measurement table matches the saved evidence.**
  - All eight `summary.csv` means agree with the table: 49.958, 48.721, 50.139 and 48.678 ms for the island, and 38.82, 38.79, 38.91 and 38.93 ms for the gallery.
  - Island replays have 1,201 frames and gallery replays have 721.
  - Every preflight passed the `quiet` policy, with 1-minute load 4.42–7.26 and fresh CPU busy 0.78–2.40%.
  - The world-time savings work out to 1.22 and 1.43 ms, and the stated gap of about 8.7 ms is right.
- **Images and dumps are unchanged.**
  - The four island replays' captures are byte-identical at every tick.
  - Ticks 0, 240, 420 and 540 match the sparse parity hashes. Ticks 780 and 1200 differ from them in both configurations alike, as the doc says.
  - Island dumps match `games/demo/tests/golden/island-1200.ron` exactly (`c722f8c5…`), and gallery dumps match `tour-720.ron` exactly (`efb47ccd…`).
- **The WP-0119 link is right.** The file exists and records the 50.14 ms miss and the provisional 52.0 ms guard.

RULING R1-F1 RESOLVED: The Try it command `rg -A44 '^\*\*WP-0118 measurement ' docs/performance.md` exists. I ran it, and it prints the whole measurement section, the WP-0119 note and the Outcome paragraph.

RULING R1-F2 RESOLVED: `target/wp0118-round4-make-test.log` (written 02:35) shows 933 tests passed and 0 failed across all `test result` lines, with no FAILED or `error` lines. It contains no fusion test. The source tree has no changes outside the two docs since `a7ea94c`, so the run covers the reverted tree.

FINDING R2-F1 NON-BLOCKING target/island-profile/wp118-r3-comparison/pair-1-*/command.json
  Basis: The evidence for a later audit should show, for each run, which configuration it used.
  Problem: Nothing saved per replay records whether fusion was on or off. In `command.json` only the binary differs (`baseline.bin` against `diagnostic.bin`), and the two have the same SHA-256 (`bf79c8b5…`). `run.txt` has no fusion field, and `identity.json` records `foliage_fusion: true` only once for the whole comparison. Which runs were A and which were B can only be inferred from the steady ~1.2–1.4 ms drop in world time on the B runs. The round 1 handoff says the driver "records the switch in metadata", but that only holds at the comparison level.
  Fix: No change is owed now, since the experiment is reverted. A future A/B driver should write each run's environment and config flags into `run.txt` or `command.json`.

FINDING R2-F2 NON-BLOCKING docs/performance.md:943
  Basis: The doc's summary of the background load should match what the preflights recorded.
  Problem: The doc lists the background as "river, browser, Discord, t3code". The preflights also recorded `ahwoo_client` at 9.2% (lifetime CPU), the largest background process, plus `openrgb` and two `claude` sessions. The full list is in the preflight files, so nothing was deducted or hidden; the summary is just incomplete.
  Fix: Name `ahwoo_client` in the summary, or say "see per-replay `preflight.txt`".

ORCHESTRATOR: `SPEC.md:46` still says "WP-0118 owns the foliage-fusion experiment and closing the 40 ms gap". Once this WP merges, that is out of date, because closing the gap moves to WP-0119 or a later WP. Changing the SPEC needs the owner's approval, and WP-0119 already plans to edit this exception, so WP-0119 should update the owner wording in the same change.

VERDICT: PASS

## Try it

From the main checkout, read the eight replay means, capture comparisons,
and the reason for reverting the experiment.

```sh
rg -A44 '^\*\*WP-0118 measurement ' docs/performance.md
```

## Handoff

Round 4 ran `make test` on the reverted tree. It exited 0 after all enabled
workspace targets and doc tests passed. The full log is at
`target/wp0118-round4-make-test.log`.

Round 3 ran in the coordinator's reserved window (01:23–05:30 UTC−07, `quiet`
policy). It rebuilt the profile binaries and preserved the fusion-off
baseline executable. After waiting for the load to drop from 20.7 to 6.8, it
ran the declared eight ABAB replays: four complete island replays, then four
gallery replays. Every preflight passed. The island measured A 49.96 / 50.14 ms
against B 48.72 / 48.68 ms. Fusion saved 1.22 and 1.43 ms of world time in
the two pairs. Gallery means ranged from 38.79 to 38.93 ms. Captures and
dumps were identical across A and B and matched the goldens. No result was
dropped. Both candidate replays missed 40 ms, so the renderer, tests and
profiling tools were restored. The revert made candidate rotation validation
and the other promotion checks inapplicable. Timing finished at 01:33.

The 50.14 ms baseline replay failed the 50.0 ms limit in effect during this
experiment. [WP-0119](WP-0119-island-guard-and-profiling.md) tracks that
failure, the provisional 52.0 ms guard and confirmation on master in a quiet
window.

### Historical handoffs from rounds 1 and 2

Round 2 checked the revised dispatch gate against the current WP. No new
exclusive reservation, start/expiry, selected policy or passing coordinator
preflight is recorded. Restored blocked status as the gate requires. The
coordinator must record those before redispatch; this builder cannot reserve
the shared machine. No implementation, build, test, render or timing was
repeated, and existing evidence is preserved. WPO verification remains
deferred because the measurement and promote-or-revert criteria are open.

Round 1 completed untimed preparation. Added disabled
`RenderConfig::experimental_foliage_fusion`, reusing the existing lit shader
with discard-aware depth writes before terrain and skipping the later foliage
draw. No shader, default, SPEC, guard, version or committed golden changed.
The diagnostic driver clears inherited fusion settings, enables fusion only
for B in optimization ABAB pairs, records the switch in metadata and rejects
it for acceptance runs.

Captured baseline images before editing production rendering. Six island
views (ticks 0/240/420/540/780/1200) match the candidate exactly; both simulations
step all 1200 ticks and match the committed final dump. Baseline and candidate
tests passed (11.57/11.10 seconds, not frame-budget measurements). Inspected
all six views; `docs/performance.md` records baseline hashes and limitations.
All 17 profiling-tool tests pass. Complete-render history and rotation parity
are still outstanding; sparse views alone do not certify the experiment.

Timing cannot start without a coordinator-reserved quiet window. None is
recorded for WP-0118; WP-0061 and the helper only record the expired 01:28–08:00
UTC−07 window. This is a reservation dependency, not a host contention claim.
The coordinator must reserve a new window, specify its applicable preflight
policy/expiry and keep competing builds/renders out. Then build/preserve the
baseline diagnostic executable with fusion off and compare the candidate via
`island-profile-compare` with `PROFILE_COMPARE_ARGS=--foliage-fusion`, declaring
all complete ABAB pairs in advance. Validate all captures/dumps and rotation;
retain every valid replay. Promote only if every normal complete island replay
meets 40 ms, otherwise revert the experiment fully. The 50 ms exception stands
until that outcome is known. WPO verification remains deferred until the
measurement and decision steps are complete.

Validation completed: `make fmt lint test` passed, including every enabled
workspace target and doc test; `make build` passed (release build, 50.62 s).
The 17 Python profiling-tool tests and both explicit parity runs passed.
No performance replay ran. WPO verify was not run because steps 2–3 and
full candidate replay/rotation validation require the missing reservation.
