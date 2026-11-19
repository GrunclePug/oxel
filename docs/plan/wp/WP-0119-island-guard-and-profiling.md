---
id: WP-0119
title: Steady the island tour's guard and profile the path to 40 ms
milestone: M5
lane: world
status: done
depends_on: [WP-0118]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, games/demo/tests/island_profile.rs, games/demo/tools/**, games/demo/Makefile, SPEC.md, README.md, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
The moving island's lavapipe guard is stable against normal run-to-run variance and confirmed on current master. Profiling then names where the remaining time goes, so the 40 ms goal has a measured path or a measured reason why not.

## Context
- **Decided with Sol, 2026-11-18,** after WP-0118 (report-only):
  - Combining the foliage draws saved about 1.3 ms against the 9 ms needed and was reverted.
  - The same master code measured 48.62 and 49.03 ms on 2026-11-17, then 49.96 and 50.14 ms in WP-0118's window. 50.14 ms is over WP-0061's 50.0 ms per-replay guard. That spread of about 1.5 ms is host and run variance, and the 50.0 guard (0.97 ms of headroom) is too tight.
  - Read WP-0061's and WP-0118's Handoffs and `docs/performance.md` (island sections) first.
- **The guard:** raise the SPEC 2 moving-island exception to **52.0 ms** per complete 1,201-frame lavapipe replay, as provisional headroom: 1.86 ms above the slowest observed replay, against a 1.52 ms spread.
  - Each replay must pass on its own unadjusted mean, including the cold frame, with no pooling and no deductions.
  - Record the 50.14 ms replay as a failure under the old 50.0 guard, with its cause unresolved.
  - Gallery at most 40 ms and paired foliage overhead at most 15 ms are unchanged.
  - 40 ms stays SPEC 2's goal.
- **Confirmation:** confirm master with the normal acceptance sequence in a fresh coordinator-reserved quiet window, using the same preflight and paired alternating-run rules as WP-0061 and WP-0118.
- **Profiling first:** start by isolating water shading and scene-copy costs on the outbound sprint. Advance an optimization candidate only when measurements show a credible path to recovering about 10 ms. Don't repeat the foliage-fusion experiment.
- **From WP-0118's review (2026-11-18):**
  - SPEC 2 (around line 46) still says WP-0118 owns the foliage-fusion experiment and closing the 40 ms gap. Update that wording to name this WP when raising the guard.
  - Any comparison driver here should record, per replay, which variant ran (for example the switch state) in that replay's saved files.
- **Removing the exception:** do so only when every valid complete acceptance replay meets 40.0 ms, with the existing visual, stability and exact-dump checks passing.

**Re-evaluation note (2026-11-18).** The guard and water diagnostic are
prepared. All 29 focused Python tests, the archived WP-0061 evidence check
and `git diff --check master` passed during re-evaluation. The latest recorded
reservation was assigned to WP-0118. WP-0119 has no recorded reservation
or timed replays. The coordinator controls access to the shared host.
`README.md` is included in this WP's ownership because its documented
`foliage-tour` limit needs to match the guard.

Keep this WP blocked until the coordinator records a fresh exclusive
reservation for WP-0119 with its start and expiry (including timezone),
the `quiet` policy and a timestamped passing non-rendering preflight or its
evidence path. Run that preflight after competing builds and renders finish
and keep them out of the reserved window. `QUIET_WINDOW=reserved`
acknowledges the reservation. Hold redispatch until the reservation and
passing preflight are recorded.

Resume at `code-hard`. Confirm the measured master revision and reuse
release binaries built from the current inputs, rebuilding before timing
if those inputs changed. Run the normal acceptance sequence first with
diagnostic world timestamps off, then run the paired water attribution
with timestamps on. Use the per-replay preflight, retain every valid
result including any miss, and stop timing if a preflight fails or the
window expires. Record the two paired outbound-sprint water-pass
differences and scene-copy times before deciding whether a candidate is
warranted. Update the saved acceptance verifier's stale WP-0118 ownership
message while retaining the dated WP-0061 record.

**Quiet window reserved (2026-11-19 03:45 to 07:30 UTC-07, coordinator).**
- **Exclusive timing:** barrow has held all its lanes since 01:25 and no barrow process is running; no other oxel lane runs.
- **Preflight passed** at 03:44 UTC-07 (10:44 UTC) and was written to `target/island-profile/coordinator-host.txt`: policy `quiet`, load 0.97 / 2.03 / 2.62, fresh CPU busy 0.34%, 32 CPUs.
- **Base:** this checkout is on 0.128.0. Master has since changed only physics and turning, not the renderer or the island tour's rendering path, so timings here apply to master.
- **Rules (as in WP-0061 and WP-0118):**
  - re-run `games/demo/tools/quiet_profile.py` before each timing command;
  - after building, wait up to 5 minutes for the 1-minute load to reach 8 or below;
  - fresh CPU busy at most 10%, with the owner's background recorded;
  - paired, alternating complete replays, with the variant recorded per replay;
  - stop if load stays over 8 for 5 minutes while the CPU is busy.
- **Order:** confirmation of master at the 52.0 ms guard first, then profiling of water shading and scene copies.
- **Window end:** at 07:30, record what was measured and stop.
- **Clarification (coordinator, 03:52):** the 8.50 load with 0.44% CPU busy that stopped round 1 was this WP's own preceding replays still in the 1-minute average; lavapipe runs 32 threads. Barrow is held and no other oxel lane runs.
  - Apply the cooldown after every heavy command, replays included, not only after builds: before each timing command, poll every 30 s for up to 5 minutes until the 1-minute load is 8 or below, sleeping between polls.
  - The fresh CPU sample (at most 10%) is the contention check.
  - Stop only if load stays over 8 for 5 minutes while the CPU is busy.
  - Continue the acceptance sequence from the second gallery replay, keeping the five completed replays, then do the water profiling. The window is unchanged.

**Re-evaluation note (2026-11-19).** The 03:52 clarification resolves the
round-3 scheduling question. The `quiet` implementation rejects on its first
failed sample and caps CPU at 5%. The only policy with cooldown is tied to
WP-0061's expired reservation. First, reuse the shared preflight's cooldown
for the current reservation, with its recorded start and expiry, load at
most 8, and fresh CPU busy at most 10%. Keep ordinary `quiet` and
the dated WP-0061 policy intact. Use the updated preflight before each timing
command and replay. Retain all 30-second polls and their background lists.
While load is above 8 and CPU is quiet, wait without rendering. If load
still exceeds 8 after the five-minute cooldown, defer the replay and keep
the evidence. A fresh CPU sample above 10% cannot pass. Quiet load-only
deferrals can be checked again inside the reservation. Stop timing at
expiry. Validate the cooldown, contention and expiry with mocked samples
before resuming.

Keep round 3's five valid replays and the rejected gallery-2 preflight in
`target/island-profile/wp119-confirmation-acceptance/`. Reuse the preserved
release executables and rendering inputs for gallery replays 2–4, with
world timestamps off. Save their preflights, variants, profiles and dumps
at fresh paths and record the updated preflight tool's identity. Check the
complete eight-replay acceptance sequence against each unadjusted budget
and the exact dumps before starting the four water replays.
Proceed within the 03:45–07:30 UTC−07 reservation while it remains exclusive.
If it expires before the pending timing finishes, preserve all results and
leave the remaining timing for a coordinator-reserved window.

## Deliverables
- SPEC 2, the guard and its tests at 52.0 ms; the 50.14 ms failure recorded; master confirmed in a quiet window; a per-pass profile of water shading and scene copies; a candidate only if the evidence supports one.

## Steps
- [x] Raise the guard and its boundary tests to 52.0 ms, update SPEC 2 and `docs/performance.md`, and record the 50.14 ms failure.
- [x] Prepare the water attribution harness and build release replay executables.
- [x] Coordinator records the fresh exclusive quiet window and passing preflight before redispatch.
- [x] Apply and test the shared preflight cooldown for the 2026-11-19 reservation without rendering.
- [x] Resume at gallery replay 2, retaining the five valid round-3 replays, and check the complete acceptance sequence in the reserved window. Each island replay must be at or under 52.0 ms.
- [x] Profile water shading and scene-copy costs on the outbound sprint, with paired replays and per-pass timings.
- [x] Only if a candidate shows a credible path to about 10 ms, prototype it behind a switch with image and dump parity. Otherwise report the profile and stop.
- [x] Record the acceptance and attribution evidence, then complete WPO verification.

## Acceptance criteria
1. SPEC 2, the guard, its boundary tests and `docs/performance.md` state the 52.0 ms per-replay limit, with 40 ms as the goal. The 50.14 ms failure is recorded.
2. Every complete acceptance replay of current master in a reserved quiet window is at or under 52.0 ms (unadjusted, background recorded).
3. A per-pass profile of water shading and scene copies on the outbound sprint is recorded. Any candidate kept meets 40 ms with images and dumps unchanged; otherwise none is kept.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing the look, resolution, draw distances or stability targets; the foliage-fusion candidate (rejected by WP-0118).

## Progress log
- 2026-11-18 03:28 [runner] round 1 started for builder code-hard
- 2026-11-18 03:30 [builder gpt-sol-high] The 52.0 ms per-replay guard, SPEC, docs and boundary tests are updated. All 10 guard tests and archived evidence pass. A fresh coordinator-reserved quiet window with start, expiry and policy is needed for master acceptance and water profiling. Preparing the untimed diagnostic harness.
- 2026-11-18 03:34 [builder gpt-sol-high] Prepared serial full/no-water/full/no-water attribution with separate GPU timings and per-replay metadata. All 19 profiling-tool tests and the focused lavapipe timestamp and pixel parity test pass. Workspace lint passed and workspace tests are running.
- 2026-11-18 04:13 [builder gpt-sol-high] Workspace lint and the complete workspace test run passed, including doc tests, island goldens, exact replay dump and renderer water stability. Building release binaries and the guarded replay executables before handoff.
- 2026-11-18 04:16 [builder gpt-sol-high] Blocked on a fresh coordinator-reserved quiet window for WP-0119. Please record the reservation start, expiry and preflight policy before redispatch. Release and profiling builds passed and artifacts are present. No timed replays or candidate experiment ran. Master confirmation, water attribution and WPO verify remain open.
- 2026-11-18 04:16 [runner] builder session ran on gpt-sol-high
- 2026-11-18 04:16 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-18 04:16 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-18 04:19 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-18 04:19 [runner] re-evaluation decided revise
- 2026-11-18 04:19 [runner] round 2 started for builder code-hard
- 2026-11-18 04:20 [builder gpt-sol-high] Round 2 updated the saved acceptance verifier to name WP-0119 and preserved the dated WP-0061 record. All 29 focused Python tests, archived evidence and git diff --check master passed. Blocked: no exclusive WP-0119 reservation with start, expiry and timezone and no timestamped passing quiet preflight are recorded. Hold redispatch until the coordinator provides both. No timed replays ran; master acceptance, water attribution and WPO verify remain open.
- 2026-11-18 04:21 [runner] builder session ran on gpt-sol-high
- 2026-11-18 04:21 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-18 04:21 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-18 04:23 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-18 04:23 [runner] re-evaluation decided needs-user Can the coordinator reserve an exclusive quiet window for WP-0119 and record its start, expiry, timezone, and timestamped passing quiet preflight before redispatch?
- 2026-11-18 04:23 [runner] re-evaluation needs a user decision: Can the coordinator reserve an exclusive quiet window for WP-0119 and record its start, expiry, timezone, and timestamped passing quiet preflight before redispatch?
- 2026-11-19 03:44 [runner] round 3 started for builder code-hard
- 2026-11-19 03:45 [builder gpt-sol-high] Validated the coordinator reservation and its passing 03:44 preflight. The existing release artifacts match the 0.128.0 baseline inputs. Current master is 36c69304 and the intervening physics changes are outside the tour rendering path per the coordinator. Starting acceptance with world timestamps off.
- 2026-11-19 03:50 [builder gpt-sol-high] Both complete island acceptance pairs passed exact dumps and preflights. Full means are 49.986 and 50.073 ms, with paired bare means of 46.512 and 46.709 ms. The four gallery replays are next within the same acceptance sequence.
- 2026-11-19 03:50 [builder gpt-sol-high] Acceptance stopped before gallery replay 2 when quiet preflight rejected 8.500 one-minute load with 0.44 percent fresh CPU busy. All five completed replays have exact final dumps. The one completed gallery averaged 38.271 ms. Preserving the partial results and recording the block before water timing.
- 2026-11-19 03:51 [builder gpt-sol-high] Blocked on coordinator authorization to retry after the failed per-replay preflight. Partial acceptance and its rejection are recorded in docs/performance.md and Handoff. All 29 focused tests, archived WP-0061 evidence and git diff --check passed. Can the coordinator authorize a fresh attempt with up to five minutes of cooldown between replays when load is above 8 but fresh CPU remains within the quiet limit? Acceptance completion, water attribution and WPO verify remain open.
- 2026-11-19 03:51 [runner] builder session ran on gpt-sol-high
- 2026-11-19 03:51 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-19 03:51 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-19 03:54 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-19 03:54 [runner] re-evaluation decided revise
- 2026-11-19 03:54 [runner] round 4 started for builder code-hard
- 2026-11-19 03:57 [builder gpt-sol-high] Validated the shared reservation cooldown, CPU contention and expiry with mocked host samples. All 29 focused Python tests and archived WP-0061 evidence passed. Resuming acceptance at gallery 2 with preserved release inputs.
- 2026-11-19 03:58 [builder gpt-sol-high] Completed galleries 2 through 4 at 38.055, 38.229 and 38.259 ms. All eight acceptance replays passed individual budgets, matched foliage overhead and exact final dumps. The release diagnostic hash matches the preserved executable. Starting the four water replays.
- 2026-11-19 04:04 [builder gpt-sol-high] Four reserved water replays passed preflights and exact dumps. Outbound water draw deltas were 20.000 and 19.863 ms; scene copies cost 0.372 to 0.380 ms.
- 2026-11-19 04:04 [builder gpt-sol-high] Documented all timing evidence and capture comparisons. Recovering 10 ms from water draws alone would take roughly 83 percent of their complete replay cost. No credible pixel-preserving candidate advanced.
- 2026-11-19 04:04 [builder gpt-sol-high] Recorded acceptance and attribution results, original rejection and reproduction commands. All 31 focused Python tests passed. Starting WPO verification.
- 2026-11-19 04:05 [builder gpt-sol-high] WPO verify passed workspace lint, format and scoped Clippy and set status to review. This invocation did not rerun make test; the complete workspace test and doc test run passed in round 1 and the Rust inputs are unchanged.
- 2026-11-19 04:05 [runner] builder session ran on gpt-sol-high
- 2026-11-19 04:05 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-19 04:05 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-19 04:08 [runner] reviewer session ran on claude-opus-high
- 2026-11-19 04:08 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-18 04:19)
WP-0119 is blocked until the coordinator records a fresh exclusive quiet window with a start, expiry, and passing `quiet` preflight. The next builder should run the current-master acceptance sequence first, then measure water shading and scene-copy costs. I added `README.md` to the package’s ownership because it documents the guard. [Re-evaluation note](/home/grunclepug/code/.worktrees/oxel/t3-84a21da8-353b7d657e94604e/docs/plan/wp/WP-0119-island-guard-and-profiling.md:36)

All 29 focused tests, the archived WP-0061 evidence check, and `git diff --check master` passed. Timed replays and WPO verification remain pending.

DECISION: revise
### After round 2 (gpt-sol-xhigh, 2026-11-18 04:23)
WP-0119 is blocked on a coordinator reservation. The only documented window was assigned to WP-0118. Both builder rounds reached the same scheduling gate.

I confirmed the checkout matches local `master` at `c1966248`. All 29 focused Python tests, the archived WP-0061 evidence check, and `git diff --check master` passed. Current-master acceptance, outbound-sprint water profiling, and WPO verification are pending. Once the window is recorded, resume with acceptance first, then water attribution. [WP-0119 handoff](/home/grunclepug/code/.worktrees/oxel/t3-84a21da8-353b7d657e94604e/docs/plan/wp/WP-0119-island-guard-and-profiling.md:142)

DECISION: needs-user Can the coordinator reserve an exclusive quiet window for WP-0119 and record its start, expiry, timezone, and timestamped passing quiet preflight before redispatch?
### After round 3 (gpt-sol-xhigh, 2026-11-19 03:54)
Revised WP-0119 to apply the coordinator’s five-minute cooldown before each replay. Round 3 stopped before gallery replay 2 at a one-minute load of 8.500 and 0.44% fresh CPU busy. The coordinator attributed the elevated load to the preceding replays and kept the reservation open through 07:30 UTC−07. [WP-0119 re-evaluation](/home/grunclepug/code/.worktrees/oxel/t3-84a21da8-353b7d657e94604e/docs/plan/wp/WP-0119-island-guard-and-profiling.md:81)

The revised steps retain the five completed replays, resume at gallery replay 2, and require the full acceptance check before water profiling. All 29 focused tests, the archived WP-0061 evidence check, five exact dump comparisons, and `git diff --check master` passed. This evaluation ran no new timed replays.

DECISION: revise

## Review
### Review 1, round 4 (claude-opus-high for review, 2026-11-19 04:08)
RULING: none. The findings ledger had no open findings.

FINDING R1-F1 NON-BLOCKING docs/performance.md:733
  Basis: This matters for the WP's goal of naming "a measured path or a measured reason why not" for the 40 ms target. The evidence leaves the "no candidate" conclusion thinner than it reads.
  Problem: Water draws cost 12.08 and 12.03 ms over the full route (`wp119-attribution-report.txt`, "full minus no-water"). Frame time drops by 11.73 and 11.66 ms. That is more than the roughly 10 ms gap, and water is the largest single pass identified. On the sprint, the water pass takes 20 ms for a 384x216 target on lavapipe. Neither the doc nor the harness splits that into vertex and fragment work, patch or level-of-detail count, or overdraw from the apron and patch quadrants. "Identify no image-preserving change of that scale" is a judgement, not a measurement. The 7.8 ms figure only covers the sprint section, while the full-route saving from dropping water is 12 ms. Criterion 3 is still met, because the profile is recorded and no candidate is kept.
  Fix: State that the profile did not split water's vertex and fragment cost. See the ORCHESTRATOR note below for the follow-up.

FINDING R1-F2 NON-BLOCKING games/demo/tools/quiet_profile.py:12
  Basis: The Try-it reproduction for a future window is likely to stop partway through.
  Problem: The cooldown policies are fixed, dated `RESERVATIONS` entries. For a future window, the Try-it block points to ordinary `quiet`, which rejects on its first failed sample and caps CPU at 5%. Round 3 showed that this rejects the sequence partway through on load left over from its own replays: 8.500 one-minute load with 0.44% CPU busy before gallery 2. Any future confirmation needs another code edit adding a dated entry.
  Fix: Take reservation start and expiry as arguments with the 8 load and 10% CPU cooldown limits, and keep the dated entries as records.

FINDING R1-F3 NON-BLOCKING games/demo/tools/check_foliage_evidence.py:78
  Basis: The check of the archived record no longer applies the limit that record was accepted under.
  Problem: `check()` now applies `ISLAND_LIMIT_MS = 52.0` to the dated 2026-11-17 WP-0061 record. `make foliage-budget-evidence` prints "limit 52.0 ms" for replays accepted under 50.0, so an archived mean between 50 and 52 would pass unnoticed. Effect is low, because the record is fixed at 48.623 and 49.033 ms.
  Fix: Pass the limit to `check()` and validate the dated record at 50.0.

FINDING R1-F4 NON-BLOCKING target/island-profile/wp119-confirmation-resumed/resume.py
  Basis: The evidence cannot be reproduced from the repository.
  Problem: Galleries 2–4 were run by an uncommitted `resume.py` in the gitignored `target/` directory. The `identity.json` there records its hash. No committed tool validates the full eight-replay WP-0119 sequence. `check_foliage_evidence.py` only covers the WP-0061 record. I re-checked by hand: all eight means are at or under budget, and all eight final dumps plus the four water dumps match the goldens byte for byte.
  Fix: None needed for this WP. A later acceptance tool could support resuming a sequence.

ORCHESTRATOR: Plan a follow-up that profiles inside the water pass on the outbound sprint: vertex versus fragment work, drawn patch, quadrant and apron counts, and overdraw. At 12 ms over the full route and 20 ms on the sprint, water is the only measured cost larger than the gap to 40 ms.

What I checked and found sound:
- **Timer split** (`renderer.rs` 2468–2605, 2725–2748): 8 timestamp slots now give 7 intervals. Slot 5 sits before the copies, slot 6 between copies and the water pass, and slot 7 after the water pass. `world_gpu[4]` covers the same span as before: tail, copies and water. Rendering does not feed back into the simulation.
- **Renderer test:** `world_timestamps_are_optional_and_preserve_pixels` passes when run here.
- **Driver wiring:** water mode maps `no-water` to `ProfileOmit::Water`, records each replay's variant in `variant.json`, and turns world timestamps on only for diagnostic modes.
- **Try-it commands:** `make -C games/demo foliage-budget-test foliage-budget-evidence island-profile-test` passes: 16 tests, the evidence check, then 21 tests. The `rg` command finds the new section, and the `foliage-tour` and `island-profile-water` targets exist.
- **Doc numbers:** every figure in the new performance section matches the saved evidence. That covers the replay means 46.512, 49.986, 46.709, 50.073, 38.271, 38.055, 38.229 and 38.259 ms, the preflight times and policies, the water deltas 19.999/19.864 and 12.084/12.034 ms, and the copy times. The arithmetic also checks out: 82,944 pixels, 7.8 ms and 83%.
- **Representative of master:** master changed only the walker and turning code since `c1966248`, and the island and tour goldens are unchanged. The island route turns while swimming, which is not a stepping turn. `git merge-tree` against master merges without conflict.
- **README and SPEC:** README changes only the island limit. The SPEC 2 wording names WP-0119 and the removal condition the WP asked for.
- **Acceptance criteria 1–4** are met. Criterion 2 relies on the coordinator approving the 0.128.0 binaries as representative of master.

VERDICT: PASS

## Try it

```sh
make -C games/demo foliage-budget-test foliage-budget-evidence island-profile-test
rg -A100 '^### Provisional moving-island guard' docs/performance.md
```

The guard accepts 52.0 ms and rejects 52.001 ms even when pooling would hide
the failed replay. The evidence target checks the dated WP-0061 record.
The performance report contains the WP-0119 acceptance and water timings.

Build before a fresh coordinator-reserved quiet window. If the coordinator
selects ordinary `quiet`, run the following with unused run names. The
dated `reserved-2026-11-19` policy applies to its recorded window only.

```sh
make build
make -C games/demo island-profile-build
```

```sh
python games/demo/tools/quiet_profile.py target/island-profile/wp119-confirmation-next-host.txt --policy quiet &&
make -C games/demo foliage-tour QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=wp119-confirmation-next &&
python games/demo/tools/quiet_profile.py target/island-profile/wp119-attribution-next-host.txt --policy quiet &&
make -C games/demo island-profile-water QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=wp119-attribution-next
```

The acceptance run checks the complete unadjusted island and gallery means,
paired foliage overhead and exact dumps. The water diagnostic retains four
complete alternating replays. In each `target/island-profile/wp119-attribution-next-water/pair-*/summary.csv`,
read the `outbound-sprint` rows for `scene_copy_ms` and `water_pass_ms`. The
matching `variant.json` identifies whether the replay drew water.

## Handoff

Rounds 3–4 completed the eight acceptance replays in the 2026-11-19
reservation using the existing 0.128.0 binaries (`c1966248`), approved by
the coordinator as representative of master `36c69304` for these routes.
Full island means of 49.986 and 50.073 ms passed 52.0 ms. Paired foliage
overheads were 3.474 and 3.364 ms. Gallery means were 38.271, 38.055,
38.229 and 38.259 ms. All eight replays passed their budgets, fresh
preflights and exact final dumps with diagnostic world timestamps off.
[Performance record](../../performance.md#provisional-moving-island-guard-wp-0119)

The first five valid replays and the rejected 03:50:14 gallery 2
preflight remain under `target/island-profile/wp119-confirmation-acceptance/`.
The three resumed galleries are under
`target/island-profile/wp119-confirmation-resumed/`, with variants,
profiles, host samples, dumps and the updated preflight tool and identity.
The reservation policy waits up to five minutes for load at most 8,
requires at most 10% fresh CPU busy and stops timing at expiry. Ordinary
`quiet` and the dated WP-0061 policy retain their original limits. All 31
focused tests and the archived WP-0061 evidence check passed.

The four water diagnostic replays used the same reservation with world
timestamps on. All preflights and exact final dumps passed. The paired
outbound water-draw costs were 20.000 and 19.863 ms, with scene copies
at 0.372–0.380 ms per frame across the four runs. Full-route water-draw
costs were 12.084 and 12.034 ms. Removing water visibly changes the scene,
and the measurements identify no image-preserving path to a 10 ms gain.
No optimization candidate advanced. The full-render captures were
byte-identical across repeats and matched the committed images within
golden tolerance. All water evidence is in
`target/island-profile/wp119-attribution-water/`.

### Historical handoffs from rounds 1 and 2

Round 2 updated the saved acceptance verifier to name WP-0119 and
preserved the dated WP-0061 record. All 29 focused Python tests, the
archived evidence check and `git diff --check master` passed. The checkout
and local master both point to `c1966248d4029d3fc25f78be459c97a6ed234be9`.

The coordinator records still lack an exclusive WP-0119 reservation and a
timestamped passing `quiet` preflight. Hold redispatch until the coordinator
records both, including the window start, expiry and timezone. No timed
replays ran in this round. Master acceptance, outbound-sprint attribution
and WPO verification remain open.

Step 1 is complete. The guard accepts 52.0 ms per complete moving-island
replay and preserves the 40 ms goal. The 50.14 ms failure under the
previous rule is recorded with its cause unresolved.

The water diagnostic is prepared. It uses the existing water-draw omission,
with copies and attachment loads/stores active in both variants. Separate
timestamps cover the four opaque copies and the water pass. The world
profiling gate keeps these markers off the acceptance path. Per-replay
metadata records the actual variant and world timing setting.

`make fmt`, `make lint`, `make test`, `make build` and
`make -C games/demo island-profile-build` passed. The test run included
the enabled workspace targets and doc tests. All 29 guard and profiling-tool tests
and the archived WP-0061 evidence check passed. The lavapipe timestamp
test reported both intervals and matched pixels with profiling enabled
and disabled.

Master confirmation and the outbound-sprint measurements require a fresh
coordinator-reserved quiet window. The WP-0118 reservation was for its own
comparison. No timed acceptance or diagnostic replays ran for WP-0119,
and candidate selection awaits those results. The coordinator needs to
record the start, expiry and preflight policy before dispatching the
measurement run. WPO verification awaits the open timing criteria.
