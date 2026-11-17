---
id: WP-0106
title: Revisit the exact grounding planner off the critical path
milestone: M5
lane: bodies
status: done
depends_on: [WP-0105, WP-0058, WP-0082]
builder: frontier
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, crates/oxel-anim/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Decide, with measurements, whether the exact contact planner WP-0057 developed can replace conventional grounding for the player and the nearest walkers within the tick budget, and if it can, ship it behind the same interface.

## Context
- WP-0057 developed an exact causal contact planner whose accuracy holds at every body size (an exact-rig reference passes every bound over the full recording, and all 660 cancellation cases pass with unrestricted work, peaking at 372 work units), but it couldn't meet its budgets in bounded rounds, so WP-0057 landed conventional grounding instead (decided with Sol, 2026-11-14). Read WP-0057's Handoff, rejected-design evidence and preserved tests (`crates/oxel-physics/tests/support/`) first.
- This WP is deliberately off the game's critical path (after jumping and stairs). Bounded: at most two rounds; if the planner can't meet the tick budget and every accuracy bound by then, record the measurements and close it.
- **Rejected stair solves (WP-0082 review 1):** the demo's stair mode treats a rejected solve from `probe_stair_ground` as a hard gameplay precondition and aborts. State, and implement in the engine's API, what a game does instead: fall back to conventional grounding for that walker (or hold the last good contacts) and keep walking, never abort; update the demo so games don't copy the abort.
- Keep conventional grounding as the default; the planner, if it lands, is selected per walker (player and nearest N), deterministic and save-safe.

**Notes from WP-0082 and WP-0105 reviews (2026-11-15).**
- **Execution budget:** it must cover the worst single-tick searches, not just the p95 cost. WP-0082 measured `Walker::prepare_stair_ground` phase trials plus the recovery re-plan in `probe` taking 20–38 s in a single tick.
- **Smoothness:** the flat-ground gate in `walker.rs` (around the turn reserve) multiplies the smoothly ramped reserve by a step function of terrain. A turn on flat ground that is cancelled into walking onto uneven support can raise lowering by up to 3 cm × scale in one tick, because the reserve reaches lowering through `.max(required + reserve)` and the transition `.max(reach)`, not the ±1.5 cm easing clamp. It's unreproduced; no recording covers it. Ease the reserve change, or latch `terrain` for the transition.
- **Cost:** residents and hostiles call `probe_animation_ground` with `work_limit: u32::MAX` every tick, at any distance, outside the player's grounding budget. Grounding cost grows with headcount; a distance-based detail policy is open (SPEC defers it).

**Re-evaluation note (2026-11-16).**
The block comes from contradictory scope in this file, not exhausted capability.
The Goal and Steps explicitly allow a measured no-go; criteria 0 and 1 require
comparison evidence, while criterion 2 requires integration only if go.
Context also demands a demo edit outside `owns` and a reserve change forbidden
by Out of scope. For the no-go branch, this note supersedes those implementation
requests: rejection fallback and conventional-grounding fixes are deferred to
separately owned follow-up work, not completion gates for this investigation.
Every acceptance criterion, physical bound and Verify command remains unchanged.

The retained evidence supports sending the proposed no-go to independent review:
288 paired measurements cover both terrains, all three heights and the complete
four-release by four-length grid. The 128-unit planner fails all 48 stair cases
and reaches 2.240717 ms in one tick; unrestricted work still fails accuracy and
reaches 192.061954 ms against the 2 ms total simulation budget. The logs confirm
the pinned replay, final lint/format checks, release build and complete
`make test` (exit 0, 2710.932641 s). Passing evidence checks records the failures;
it does not certify the rejected planner or relax conventional bounds.

The orchestrator must retain follow-up work for the engine rejection API and
`games/demo/src/stairs.rs` together, with physics/demo tests and save-continuation
coverage. Recompute conventional contacts for the current gait after rejection;
holding old solved joint angles was rejected by WP-0082 review 2. Separately
scope reproduction and correction of the flat-to-uneven reserve concern and the
pinned 156.407696171 mm calf motion at height 2.1 m, release 211, length 1,
tick 212. Keep the existing supported-current-rejection abort and measured
5690.951152 ms stair search explicitly disclosed as unresolved. The general
distance policy remains deferred as SPEC states. This note neither implements
these fixes nor changes SPEC's certified stair-publication contract.

Next builder: reconcile the Handoff's stale scope-decision request and the
comparison report with this ruling, preserve the measurements and reproductions,
then run the WPO gate and hand the no-go to review under the unchanged criteria.
Keep runtime behavior unchanged. Reuse completed evidence while its inputs are
unchanged; do not spend another experimental round or repeat the long workspace
test solely to resolve this documentation conflict. Review may still identify
defects in the measurement work itself.

## Deliverables
- A measured go/no-go, and the planner behind the grounding interface if it's a go.

## Steps
- [x] Re-measure the preserved planner against today's grounding interface and budgets.
- [x] Go: integrate per walker with selection, saves and tests. No-go: record why and close.

## Acceptance criteria
0. A sweep of release frames and release lengths at each body height (stairs and slopes) measures the grounding bounds themselves, not only test exit status, for both the planner and conventional grounding (WP-0082 review 2: a fixed-timing test only bounds the timings it was written for).
1. The Handoff gives the planner's accuracy and tick cost against conventional grounding on the same fixtures, with a go/no-go.
2. If go: planned walkers meet WP-0057's original bounds within the tick budget, others unchanged, saves continue exactly; `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing conventional grounding's behaviour.

## Progress log
- 2026-11-16 06:59 [runner] round 1 started for builder frontier
- 2026-11-16 07:01 [builder gpt-sol-xhigh] Read WP-0057 handoff, rejected candidates and preserved planner entry points plus SPEC 5.15 and stair review evidence. Found the current demo still aborts on supported current rejection in games/demo/src/stairs.rs, outside this WP owns. Measuring independently first; demo fallback integration needs ownership expansion and clarification of the existing certified-publication SPEC contract.
- 2026-11-16 07:07 [builder gpt-sol-xhigh] Restored the round-10 candidate in test support with current API adapters and production diagnostics disabled. Its composed bake adapter passes an independent sampled-rig audit. Added the paired three-height, two-terrain, four-release by four-length numeric harness; starting serial release measurement before any runtime edits.
- 2026-11-16 07:10 [builder gpt-sol-xhigh] Completed all 288 paired release-length measurements without runtime edits. Unrestricted planner peaks at 192.062 ms and still violates the original bounds; bounded 128-unit tall slopes pass only 9 of 16 physical cases and stairs pass 0 of 48. Conventional results and every physical maximum are pinned. Next measure current stair worst-tick searches, add reproducible evidence checks and finish the no-go handoff.
- 2026-11-16 07:13 [builder gpt-sol-xhigh] No-go: 288 paired cases plus current stair tail measurements are complete. Conventional tall slope release 211 length 1 exposes 156.407696171 mm calf_l absolute motion at tick 212, above 150 mm, on unchanged source. Context cleanup conflicts with ownership and explicit conventional-behavior exclusion: recommend a follow-up owning games/demo/src/stairs.rs for fallback plus separate authorization for reserve smoothing; this WP can close its measured no-go independently only if those context items are deferred.
- 2026-11-16 07:20 [builder gpt-sol-xhigh] The complete 288-row pinned replay passes in 53.65 s with original measured values and missing-support counts. Added four active regressions, a reproducible source extractor, make targets, full numeric evidence and no-go Handoff. Release build is running, then WPO verification will validate the reviewable comparison. Required context work remains pending ownership and conventional-behavior scope decisions.
- 2026-11-16 07:20 [builder gpt-sol-xhigh] Locked make build passes with exit 0. Handoff and Try it are complete for the measured no-go; running the mandatory WPO verification now. The documented context ownership and behavior decision remains outstanding and is not claimed fixed.
- 2026-11-16 07:21 [builder gpt-sol-xhigh] First WPO verification rejected three redundant cfg(all()) attributes in the restored reference adapter. Removed those unconditional attributes and updated the extractor, with no planner or measurement input changes. Retrying the mandatory gate.
- 2026-11-16 07:22 [builder gpt-sol-xhigh] Mandatory WPO verify passes with exit 0: ownership, whole-workspace make lint, formatting and Clippy clean. It omits make test, so a separate make test now runs with build jobs 8, test threads 4 and lavapipe threads 2, recording exact completion status. The review status from verify is automatic; outstanding context scope decisions remain documented.
- 2026-11-16 07:35 [builder gpt-sol-xhigh] The explicit capped make test has passed the existing grounding suite and the new comparison regressions; slope and turn goldens, original stair correction and recorded comparison values pass. It has advanced to 11 headless tests. No complete workspace result is claimed yet.
- 2026-11-16 07:43 [builder gpt-sol-xhigh] Full capped make test passes grounding 17 tests in 402.66 s, new comparison regressions 4 tests in 3.97 s, and all 11 headless tests in 467.11 s, with no failed tests so far. Original goldens, save/load and fresh-process replay pass. Island and remaining targets/doc tests are still running.
- 2026-11-16 07:57 [builder gpt-sol-xhigh] The separate capped make test passes the full default stair binary: 12 passed, 8 intended ignores, 443.49 s. Original goldens, saved preparations, representative physical release cases and fresh-process/CLI replay pass. It is now in terrain/render and remaining workspace/doc targets; final command status still pending.
- 2026-11-16 08:07 [builder gpt-sol-xhigh] One uninterrupted capped make test passes completely with exit 0 in 2710.932641 s, all workspace targets and doctests. Comparison evidence, Try it and Handoff are final; runtime and test source stayed frozen. Locked build and earlier WPO checks pass. Running final WPO ownership/format/lint gate on the completed evidence, then recording the outstanding context scope decision.
- 2026-11-16 08:09 [builder gpt-sol-xhigh] Final WPO verify passes with exit 0; full make test and locked make build pass. Set status blocked only for an external scope decision, not planner difficulty. Question: May this WP close its measured no-go while rejection fallback and conventional fixes move to an owned follow-up? Recommend that deferral. Otherwise expand writable scope to games/demo/src/stairs.rs and resolve the explicit ban on conventional behavior changes. No runtime change, version bump, commit, push or reviewer was started.
- 2026-11-16 08:09 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-16 08:09 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-16 08:09 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-16 08:12 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 08:12 [runner] re-evaluation decided revise
- 2026-11-16 08:12 [runner] round 2 started for builder frontier
- 2026-11-16 08:15 [builder gpt-sol-xhigh] Round 2 reconciled the no-go Handoff and comparison report with the re-evaluation ruling. Preserved all 288 measurements, pins, reproductions and runtime/test inputs; confirmed prior locked build and complete make test exit 0 in 2710.932641 s. Deferred engine/demo rejection fallback with save continuation, reserve reproduction and correction, pinned calf motion violation and stair search cost remain explicit follow-ups. No external scope decision remains for this investigation. Running the mandatory WPO gate without another experiment or long workspace test.
- 2026-11-16 08:16 [runner] builder session ran on gpt-sol-xhigh
- 2026-11-16 08:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 08:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 08:20 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 08:20 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-16 08:12)
Revised [WP-0106](/home/grunclepug/code/.worktrees/oxel/t3-aab4e7c3-d350127da8a41599/docs/plan/wp/WP-0106-exact-grounding-planner.md:30) to resolve contradictory scope. The measured no-go can proceed to review; fallback and conventional fixes remain explicit follow-ups. All acceptance criteria and bounds remain unchanged.

Verification passed. Confirmed the complete 288-case grid and prior full-test success.

DECISION: revise

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-16 08:20)
**Review of WP-0106 (round 1): no blocking findings. VERDICT: PASS.**

What I checked:
- **Try it targets.** `make -n -f docs/grounding-comparison.mk check sweep stair-tail` expands to the expected `cargo test` commands, and `config.mk` defines `CARGO`. `cargo test -p oxel-demo --test grounding_comparison` gives 4 passed and 2 ignored in 3.76 s, as the Try it section says.
- **Data matches across all four sources.** I recomputed every row of the report table in `docs/grounding-comparison.md` from `docs/grounding-comparison.json`: maxima, physical passes per 16 cases, worst p95, worst tick and peak work. Everything matches, including 9/16 and 6/16 on the tall slope, 0/48 on stairs, 192.061954 ms at tall slope release 149 length 3 tick 201, and 15,590 units of work. All 288 rows of the RON fixture match the JSON. Both raw logs match the JSON on physical values (288/288). The comparison log also matches on timings.
- **Pinned cases match the claims.** Planner at 128 units, height 2.1 m, release 149, length 9: 31.715358377 mm sole error first at tick 192. Conventional, height 2.1 m, release 211, length 1: 156.407696171 mm `calf_l` motion at tick 212. The stair tail log matches the stair table.
- **The comparison is fair.** The archived walker records the same movement its own `step` would (walk direction × `gaits.walk` × `TICK_DT`), in the same order, before it probes. The adapters are sound: `pelvis_z: None` and `canonical: false` keep the behaviour from before WP-0082. The baked reach table is checked against the real rig to 1e-10. The timer leaves out rig sampling and the measurement rays, as the report says. Clip restarts use an eight-tick fade, the same as the demo's `ANIM_FADE`.
- **Stair API claims hold** (`crates/oxel-physics/src/walker.rs:2070-2121`):
  - A current rejection returns no pose and leaves the last certificate in the history.
  - A forecast failure alone still publishes a pose.
  - `work` is always 0.
  - `games/demo/src/stairs.rs:113` still has the abort, as the report says.
- **Rules.** No changes to SPEC, README, Cargo files or runtime source. No `as` casts or banned simulation APIs in the new harness. `Instant` sits under an `#[expect]` with a reason. The acceptance criteria are met: criterion 0 by the 288-case grid run for both methods, criterion 1 by the Handoff together with the report it links, and criterion 2 doesn't apply because the result is no-go.

```
FINDING R1-F1 NON-BLOCKING docs/grounding-comparison-extract.py:16
  Basis: The report calls this script the record of the exact source adapters (docs/grounding-comparison.md:153), so it should reproduce the committed file.
  Problem: Running it on docs/grounding-planner-round10.json and then rustfmt gives a file that differs from crates/oxel-physics/tests/support/grounding_exact_reference.rs by three blank lines (around 3003, 3044 and 3199), where `#[cfg(not(test))]` was replaced by an empty string. The committed file was hand-tidied afterwards.
  Fix: Remove the whole `#[cfg(not(test))]` line, newline included, so the output matches exactly.

FINDING R1-F2 NON-BLOCKING games/demo/tests/grounding_comparison.rs:445
  Basis: The no-go rests on the restored candidate behaving like the WP-0057 round-10 build, and only one of the three adapters has a fidelity check.
  Problem: Nothing re-runs a recorded WP-0057 result (for example one of the 660 cancellation cases) on the restored candidate. That leaves the `factor` term reordering and the GroundShape defaults unchecked against history. The 16/16 slope passes at 1.4 and 1.8 m are only indirect support.
  Fix: Optionally pin one WP-0057 cancellation case to show the restored candidate still passes it.

FINDING R1-F3 NON-BLOCKING docs/grounding-comparison.md:75
  Basis: The report says a missing support ray is a failure (line 26), but its table does not show these events.
  Problem: The stair cases with length 9 at 1.8 m and 2.1 m record 6–11 missing-support events per case: 14 at 1.8 m and 21 at 2.1 m in each method's totals. The counts are the same for all three methods, which suggests the fixture or the body controller rather than the grounding method. The report doesn't explain them. The verdict doesn't depend on it, since those cases fail other bounds.
  Fix: Add a missing-support column or a sentence explaining that the counts are the same for every method.
```

Orchestrator notes:
- **Rejection fallback follow-up.** Open the follow-up WP that owns both the engine rejection API and the abort at `games/demo/src/stairs.rs:113`, with tests of saved games continuing exactly. After a rejection, the walker should recompute conventional contacts for the current gait, not hold old angles.
- **Production defect: 156.4 mm.** Conventional grounding on the slope (2.1 m, release 211, length 1, tick 212) breaks the active 150 mm motion bound. It's a reproduced, pinned defect in what ships today and needs its own WP.
- **Stair search cost.** The stair API's p95 is 1180 ms at 2.1 m and its worst tick 5.69 s, against a 2 ms tick budget. This is the shipping stair path and needs a WP.
- **Turn reserve** on flat-to-uneven ground still needs to be reproduced. The distance policy stays deferred, as SPEC says.
- **WPO verify skips `make test`** even though the WP's Verify block names it. The builder ran it separately (exit 0, 2710.9 s).

VERDICT: PASS

## Try it

```sh
make -f docs/grounding-comparison.mk check
make -f docs/grounding-comparison.mk sweep
make -f docs/grounding-comparison.mk stair-tail
```

Run from the main checkout after merge. `check` runs four regression tests.
`sweep` checks all 288 method/terrain/height/release/length rows against the
recorded physical results, first violations, work and status counts. Expect
the no-go measurements, including physical failures, to remain visible even
when the evidence checks pass. `stair-tail` asserts the physical bounds at
all three heights while reporting p95, p99 and worst-tick search cost. Run the
two timing targets serially; they do not require a GPU or screenshots.

## Handoff

### Measured no-go, 2026-11-16

The bounded planner investigation is **no-go**. Production code, conventional
behavior, saves, assets, golden images, dependencies, SPEC and version are
unchanged. No selection or save integration is proposed. No parameter tuning
or second experimental round was needed to make that decision. Builder round 2
reconciles this handoff and the comparison report with the re-evaluation ruling;
the measurements, reproductions and runtime/test inputs remain unchanged.

`docs/grounding-comparison.md` explains the fixtures and method, and
`docs/grounding-comparison.json` retains every numeric result. The preserved
round-10 candidate is restored under physics test support with only current
API adapters, including the existing exact composed-geometry bank. Its
diagnostic recording and archived test solvers are disabled for production-path
timing. `docs/grounding-comparison-extract.py` records the adapters. Independent
real-rig checks cover every walk phase, both fades, all leg geometry fields
and the neutral-plane bias, not just markers.

All three methods (unchanged conventional, planner at the current 128-unit
limit, and unrestricted planner) ran the same controller and current clocks
on both the 20-degree slope and complete hall at heights 1.4/1.8/2.1 m.
Releases 149/161/199/211 cross lengths 1/3/5/9, for 288 full recordings.
Every case measures final planted soles against real support, every bone's
absolute motion, and every bone's authored-relative correction change. It
continues after rejection and after the first violation. Original limits
remain 30/150/30 mm; the report records missing support, solver flags and
actual physical bounds separately.

At 128 units, slope maxima (sole/absolute/correction, mm) are
26.512/83.116/28.076 at 1.4 m, 25.998/99.923/28.370 at 1.8 m,
and 34.288/118.899/31.896 at 2.1 m. Tall slopes pass only 9/16 cases;
stairs pass 0/48. Worst per-case p95 / worst individual tick are
1.828303 / 2.240717 ms. No request exceeds its work limit. These already
consume nearly all or more than the full 2 ms simulation budget for one
walker and do not satisfy accuracy.

Unrestricted work does not restore accuracy across the new timing grid:
tall slopes pass 6/16 and stairs 0/48. Peak work is 15,590 units;
worst per-case p95 is 8.807660 ms, worst individual tick 192.061954 ms
(tall slope, release 149, length 3, tick 201). Current stair preparation,
including phase trials and recovery inside the timer, separately passes
three representative physical runs but reaches 5690.951152 ms in one tick
(1.8 m, release 161, length 1, tick 276). Its per-height p95 values are
10.572631, 11.570256 and 1180.076500 ms. Its `work` result remains zero,
so it cannot enforce the execution budget through that field. The unchanged
WP-0082 51-case physical report is reused, not regenerated or claimed as a
new cost sweep. No quiet-machine or hard latency guarantee is claimed.

Conventional timing over the paired grid has worst per-case p95 0.034706 ms
and maximum 0.126791 ms. Its accuracy against the original three bounds is
fully recorded, including the approved retirement of the 30 mm correction
bound. A newly measured tall-slope release at 211 for one tick has calf_l
absolute motion 156.407696171 mm at tick 212, above the still-active 150 mm
limit. That unchanged-source case is pinned and logged; no conventional fix
is smuggled into this comparison.

Validation retained from round 1:

- Initial release numeric sweep: 1 passed, exit 0, 52.44 s, all 288 rows.
- Current stair search tail: 1 passed, exit 0, 81.40 s, all three heights.
- Scoped release regressions: 4 passed, 2 ignored, exit 0, 1.80 s.
- Full numeric replay against independent pins: 1 passed, exit 0, 53.65 s,
  all 288 rows, including rejection and missing-support counts.
- `git diff --check` passes.

Raw logs are `.orchestration/tasks/wp0106-comparison.log`,
`wp0106-stair-tail.log`, `wp0106-active-tests.log` and
`wp0106-pinned-sweep.log`. The initial regression attempt exposed a RON tuple
encoding mistake (three tests failed); the first pin replay exposed a wrongly
assumed zero missing-support count (one test failed). Both harness issues
were fixed without changing or re-recording runtime results. The successful
replay compares against the original recorded counts. `make build` also passes
with exit 0 (locked release build, 30.40 s). WPO verification passes with exit
0 after removing three redundant unconditional cfg attributes from the archive
adapter: whole-workspace `make lint`, formatting check, Clippy and ownership
checks are clean. This is a compile/lint adapter fix, not a solver change.
The configured verifier omits `make test` despite the WP Verify block, so an
explicit capped `make test` ran separately and **passed with exit 0 in
2710.932641 s**, uninterrupted, including all workspace targets and doctests.
Limits were build jobs 8, test threads 4 and lavapipe threads 2. Grounding
passes 17 tests (22 ignored) in 402.66 s; the four new comparison regressions
pass in 3.97 s; all 11 headless tests pass in 467.11 s; the default stair
binary passes 12 tests (8 intended ignores) in 443.49 s. Original images,
save/load, fresh-process replay, island checks and pixel-crawl regressions
pass. Its persistent log and exact completion status are
`wp0106-workspace-test.log` and `wp0106-workspace-test.json` under
`.orchestration/tasks/`. No runtime or test source changed during or after
this run; only documentation and progress records were updated.
Final WPO verification also passes with exit 0 after the full test run;
`wp0106-verify-final.log` records the clean ownership, formatting, lint and
Clippy checks. No test process remains running.

### Deferred follow-up work

The 2026-11-16 re-evaluation resolves the scope decision raised in round 1:
the measured no-go can proceed to independent review under the unchanged
acceptance criteria and physical bounds. Rejection fallback and conventional
fixes are deferred follow-up work, rather than completion gates for this
investigation. Passing the evidence checks records the planner's failures;
it does not certify the planner or relax conventional grounding's bounds.

The orchestrator must retain a follow-up owning the engine rejection API and
`games/demo/src/stairs.rs` together, including physics/demo tests and exact
save-continuation coverage. After rejection, recompute conventional contacts
for the current gait and keep walking. Holding old solved joint angles was
rejected by WP-0082 review 2. The demo's supported-current-rejection abort
remains unresolved; this investigation does not change SPEC's certified
stair-publication contract.

Separately scope reproduction and correction of the flat-to-uneven turn-reserve
concern and the pinned 156.407696171 mm calf_l absolute motion at height 2.1 m,
release 211, length 1, tick 212. The measured 5690.951152 ms stair search also
remains unresolved. General grounding detail scheduling remains deferred as
SPEC states. These findings remain visible in the retained measurements and
reproductions; no runtime fix is claimed.

Round 2 reuses the completed pinned replay, release build and full workspace
test because their inputs are unchanged, as directed by the re-evaluation.
Only the documentation reconciliation and mandatory WPO gate are repeated.
