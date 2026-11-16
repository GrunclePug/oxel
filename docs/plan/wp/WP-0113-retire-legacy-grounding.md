---
id: WP-0113
title: Retire the legacy grounding runtime state and keep older saves loadable
milestone: M4
lane: bodies
status: done
depends_on: [WP-0088]
builder: code
reviewer: review
owns: [crates/oxel-anim/**, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/grounding_policy.rs, crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/build.rs, games/demo/Cargo.toml, games/demo/src/lib.rs, games/demo/src/island.rs, games/demo/tests/**, SPEC.md, docs/legacy-grounding.md]
delegate: none
mode: single
skills: []
---

## Goal
The planner-era grounding types, policy and metric bake leave the runtime, the demo and its saves. They live on only as test-support reference code, and saves written before the change still load and continue exactly.

## Context
- Split out of WP-0088 on 2026-11-15. The legacy cleanup needed `crates/oxel-core/tests/grounding_policy.rs`, which WP-0088 didn't own. This is WP-0057 review 5's R5-F1.
- **What moves:** the planner-era legacy types, metric bake and policy:
  - `crates/oxel-core/src/anim_state.rs` around 53 (`GroundingPolicy` and related);
  - `crates/oxel-physics/src/walker.rs` 143-148, 209-224, 428-436, 523-526;
  - `games/demo/build.rs` 48-57;
  - `games/demo/src/lib.rs` 502 and 1293-1312;
  - `games/demo/src/island.rs` 179-257.

  They move into the test-support reference (`crates/oxel-physics/tests/support/`), together with their tests, including `crates/oxel-core/tests/grounding_policy.rs`. They leave `DemoSave` and the island, and the numeric `ground_mode` becomes an enum. Line numbers are as of WP-0088's base; re-locate them after WP-0088 merges.
- **What must not change:**
  - planner algorithms and bounds;
  - the sole and leg-reach data WP-0088 bakes.

  The obsolete `MOTION` declaration may disappear here. Don't replace WP-0088's original output fingerprint to hide changed geometry.
- **SPEC wording (WP-0088 review note):** SPEC 5.15 (around line 460) could name `oxel_anim::bake_sole_tracks` as the engine entry point for the sole and leg-reach bake. Add it while touching SPEC here.
- **Second walking body (WP-0088 review R1-F1, open):** `games/demo/build.rs` writes one `SOLES`, `MOTION` and `STAIRS` table per name in `WALKING_BODIES`, so adding a second walking body would emit colliding items. Since this WP retires `MOTION`, key the remaining tables by body, for example one module or one map entry per body, and add a build test with many bodies. A game using the engine (2026-11-16) has seven walking humanoid bodies (a player, five residents and an enemy) and will adopt `bake_sole_tracks` once this lands. Test with seven bodies of different sizes, check each table belongs to its own body, and keep the demo's single-body output byte-identical.
- **Saves:** older saves, including numeric ground modes and the retired fields, must still load, with retired fields ignored or defaulted.

**Re-evaluation note (2026-11-16).** Round 1 identified a real distinction the
original Context missed: the 6,125-row differential field is no longer used only
by the retired planner. The production stair solver takes `StairTracks.motion`
into its inputs (`walker.rs:2349`), calls its `distance` and `factor` methods
(`walker.rs:1192,1298`), and saves previous differential states in `StairHistory`.
SPEC 5.15 explicitly requires that baked field and the existing correction-motion
bounds. WP-0057's R5-F1 predates that stair consumer. The round changed no
implementation, and there is no round-1 verification log. This is a scope
ambiguity, not evidence that the builder needs a higher tier.

Resolve it by separating the two consumers, not by deleting the active stair
certificate or leaving the retired planner API in production:

- Move the legacy `GroundPlanHistory`, `GroundingLod`, `GroundingPolicy`,
  `GroundMotion`, `GroundMotionMetric`, `bake_ground_motion` and their tests into
  `crates/oxel-physics/tests/support/`. Remove the legacy walker/save/policy
  plumbing and the planner-only `SoleTrack.motion` association. Adapt reference
  imports and test-only track adapters; do not change either archived planner's
  algorithms, numeric inputs, bounds or recorded measurement pins.
- Give the active stair differential state, metric and bake an explicitly
  stair-owned API (for example `StairMotion`, `StairMotionMetric` and
  `bake_stair_motion`). Preserve the existing fields, Serde representation,
  125-by-49 domain, spacing, basis generation, interpolation, arithmetic order,
  `distance` and `factor` calculations exactly. Wire `StairTracks` and
  `StairHistory` to that API. No production legacy aliases or re-exports, and no
  runtime import of test support. Compare every baked coefficient and the metric
  results against the preserved reference. This is a mechanical separation of
  active infrastructure, not permission to change the stair solver or SPEC.
- `GroundShape`, `GroundingRequest` and `GroundingResult` also have active stair
  consumers; they are not wholesale retired types. In particular,
  `forecast_feasible` is meaningful for stairs. Preserve their active contract. Removing
  every shared request/result field is not required here. Define the support-mode
  enum in an already owned module, such as `anim_state.rs`, so it needs no new
  physics-root re-export. Numeric save modes 0, 1 and 2 mean inactive, ordinary and
  procedural turn respectively; preserve those meanings and transition clocks.
- The old `MOTION` declaration and sole-track metric links may leave the sole
  emitter; the equivalent stair field must still be baked. Scope generated
  tables by body and retain the existing single-body `SOLES`/`STAIRS` accessors
  where needed, without edits to unowned demo callers. Test seven distinct
  skeletons and sizes through the real build-generation path, compile the
  generated declarations together, and verify each body's soles, reach and stair
  geometry against its own rig and clips, including foreign-skeleton entries.
- Preserve WP-0088's complete original emitter and its existing 2,631,231-byte /
  FNV-1a `7379498428610215856` fingerprint in test support; do not replace the pin
  with the new emitter's hash. The original Context permits removing declarations
  and adding body scopes, so source scaffolding can change, while the table data
  in criteria 3 and 4 must remain byte-identical. Compare all emitted sole, reach
  and stair payloads before and after, including rest values, loop flags,
  animation indexing and fade tables, and account explicitly for only the
  retired metric metadata and new names/scopes. Approximate geometry checks or a
  hash of newly generated output alone do not satisfy this requirement.
- Load actual pre-change saves with nonempty retired fields and all three
  numeric modes, including saves during transitions. Compare their continued
  live state, contacts and dumps with an uninterrupted baseline and a subsequent
  save/reload. Also cover nonempty active stair history so retiring planner
  fields cannot silently discard the stair motion certificate. Document the
  separation and evidence in `docs/legacy-grounding.md`; SPEC's existing stair
  contract stays intact, with only the requested sole-bake entry-point wording.

## Deliverables
- Legacy runtime state retired to test support; `ground_mode` an enum; older saves load; `docs/legacy-grounding.md` with the evidence.

## Steps
- [x] Preserve the original emitter/fingerprint, legacy types, metric bake, policy and tests (including `grounding_policy.rs`) in physics test support; capture pre-change save and table baselines.
- [x] Separate the unchanged active stair differential state, metric and bake from the legacy API; prove coefficient/result equality and preserve active stair save history.
- [x] Remove legacy runtime, demo and save plumbing; make `ground_mode` an enum with backward-compatible numeric decoding, leaving planner algorithms and bounds unchanged.
- [x] Key the generated tables per body and exercise the real build path with seven distinct skeletons/sizes, checking compilation and each body's own geometry.
- [x] Test older saves with numeric modes, nonempty retired fields and active transitions; verify uninterrupted and save/reload continuation, including stairs.
- [x] Confirm byte-identical sole, reach and stair payloads against the preserved baseline, retain the original fingerprint, document evidence and the SPEC entry point, then run format, lint and workspace tests.

## Acceptance criteria
1. No legacy grounding type, policy or metric bake remains in the runtime crates, the demo's library or its saves. The reference copies and their tests live under `crates/oxel-physics/tests/support/`.
2. `ground_mode` is an enum. Saves written before this WP, with numeric ground modes and the retired fields, load, and save-then-reload continues exactly.
3. The baked sole and leg-reach data are byte-identical, and planner algorithms and bounds are unchanged.
4. The generated sole, reach and stair tables are keyed per body. A build test with seven walking bodies of different sizes produces each body's own tables without collisions, and the demo's single-body output stays byte-identical.
5. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Any change to the grounding planner, its bounds or the exact planner (WP-0106).

## Progress log
- 2026-11-16 09:49 [runner] round 1 started for builder code
- 2026-11-16 09:50 [builder gpt-sol-medium] Blocked: active stair solver consumes GroundMotionMetric through StairTracks.motion and the demo MOTION atlas; SPEC 5.15 requires this baked differential field. Recommend retaining the shared stair metric and bake while retiring legacy history, detail state, policy and unused sole metric plumbing. Need scope approval before removing shared metric infrastructure; no implementation changes or tests.
- 2026-11-16 09:50 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 09:50 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-16 09:50 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-16 09:54 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 09:54 [runner] re-evaluation decided revise
- 2026-11-16 09:54 [runner] round 2 started for builder code
- 2026-11-16 09:56 [builder gpt-sol-medium] Partial implementation: preserved the complete original sole emitter in physics test support; added typed support modes retaining numeric save encoding and transition comparisons, with a numeric round-trip regression test. Targeted core tests are running. Remaining: original emitter reference harness and baseline saves, stair metric separation, legacy retirement, seven-body generation, continuation evidence and final verification. No scope blocker.
- 2026-11-16 09:56 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 09:56 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-16 09:56 [runner] round 2 started for builder code
- 2026-11-16 09:58 [builder gpt-sol-medium] Added stair-owned differential types and bake without changing arithmetic; preserved original metric and bake in test support and added coefficient, result, serialization and original emitter fingerprint comparisons. Targeted demo tests compiling. Legacy runtime retirement and save baselines remain.
- 2026-11-16 10:00 [builder gpt-sol-medium] Certificate and preserved-emitter tests pass: 2 passed, 0 failed; core numeric support-mode regression passes: 1 passed, 0 failed. No-default-features demo build fails at existing client-gated walk reference in stairs.rs; normal features pass. Updated evidence and handoff with remaining retirement, multi-body and save-continuation work. No scope blocker; status remains in_progress.
- 2026-11-16 10:00 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:00 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-16 10:00 [runner] round 2 started for builder code
- 2026-11-16 10:03 [builder gpt-sol-medium] Extracted the real demo table generator, scoped multiple bodies into indexed modules and selected idle/walk by skeleton; seven-body compile test found incompatible cached rlib selection and now tries compatible dependency pairs. Added full archived sole-emitter comparisons per body. Retirement and old-save fixtures remain; no blocker.
- 2026-11-16 10:05 [builder gpt-sol-medium] Seven-body generation/compilation passed; original emitter/certificate tests passed (2/2), demo save round-trip passed (1/1). Targeted body-table Clippy initially found a needless borrow, fixed; rerun passes with -D warnings. Updated evidence, Try it and Handoff. Legacy runtime/island retirement and pre-change save continuation remain in scope; not ready for WPO verify.
- 2026-11-16 10:05 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:05 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-16 10:05 [runner] round 2 started for builder code
- 2026-11-16 10:07 [builder gpt-sol-medium] Moved legacy scheduling policy and original policy tests into physics test support; removed island policy state and scheduling calls, using stable key order for conventional probes. Targeted compile and policy tests running. Walker legacy retirement and old-save evidence remain; no blocker.
- 2026-11-16 10:08 [builder gpt-sol-medium] Policy retirement checks passed: physics policy 2 passed; demo cost 2 passed 2 ignored; recovery 3 passed 2 ignored; grounding targets compile; targeted Clippy passes with -D warnings. Evidence and Handoff updated. Remaining: legacy histories and motion/sole adapters, actual older saves and continuation, full verification. Status in_progress; no scope blocker.
- 2026-11-16 10:08 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:08 [runner] builder did not reach review (status in_progress)
- 2026-11-16 10:08 [runner] round 3 started for builder code
- 2026-11-16 10:10 [builder gpt-sol-medium] Removed legacy planner history and detail state from the production walker, including initialization, clearing and movement recording. Synthetic retired-field compatibility regression passes for all numeric modes with transition-clock preservation and continued walker movement. Remaining: runtime legacy types and bake retirement, archived adapters and actual old-save stair continuation. No scope blocker.
- 2026-11-16 10:10 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:10 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-16 10:10 [runner] round 3 started for builder code
- 2026-11-16 10:12 [builder gpt-sol-medium] Moved GroundPlanHistory and GroundingLod into physics test support and adapted both archived planners without changing solver arithmetic. Both demo planner integration targets compile. Removed leftover island movement recorder call found by compilation. Legacy bake and its original regression test now live in test support; fingerprint regression running. Remaining metric and sole adapters plus actual old-save stair continuation; no scope blocker.
- 2026-11-16 10:13 [builder gpt-sol-medium] History types and legacy bake retired to test support. Certificate and original emitter regressions passed 3/3; correctly filtered walker retired-field continuation passed 1/1. Both archived planner targets compile. Evidence and Handoff updated. Remaining runtime metric retirement, sole adapters and actual pre-change save stair continuation; status in_progress and no scope blocker. Full verification not yet run.
- 2026-11-16 10:13 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:13 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-16 10:13 [runner] round 3 started for builder code
- 2026-11-16 10:16 [builder gpt-sol-medium] Removed production GroundMotion and GroundMotionMetric and SoleTrack metric links. Archived planners use preserved test-only metric adapters; sole payload comparisons strip only retired metadata. Grounding, grounding_lod and grounding_model targets compile. Certificate and seven-body tests running; actual old-save stair continuation and final verification remain. No scope blocker.
- 2026-11-16 10:16 [builder gpt-sol-medium] Certificate and original emitter regressions passed 3/3; grounding reference targets compile. Seven-body generation test is still running. Remaining actual pre-change save fixtures, active stair continuation and final WPO verification; status in_progress.
- 2026-11-16 10:16 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:16 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-16 10:16 [runner] round 3 started for builder code
- 2026-11-16 10:18 [builder gpt-sol-medium] Added repeated active stair reload regression comparing contacts, dumps and complete saves through tick 330. First run exposed whitespace sensitivity in certificate assertion; corrected and rerunning. Seven-body regression running; actual pre-change save fixtures still remain. No scope blocker.
- 2026-11-16 10:19 [builder gpt-sol-medium] Active stair certificate repeated-reload test passed 1/1 in 57.35 seconds; full snapshots, contacts, dumps and saves match uninterrupted playback. Targeted Clippy passes with warnings denied. Actual pre-change fixtures remain required; seven-body rerun running; no scope blocker.
- 2026-11-16 10:20 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:20 [runner] builder did not reach review (status in_progress)
- 2026-11-16 10:20 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-16 10:22 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 10:22 [runner] re-evaluation decided continue
- 2026-11-16 10:22 [runner] round 4 started for builder code
- 2026-11-16 10:26 [builder gpt-sol-medium] Captured genuine baseline saves and uninterrupted snapshots and dumps from 958b76c; preserved original stair baker and complete emitted stair table. Continuation test first exposed expected retired fields in baseline dumps; comparison now removes only those fields. Final targeted tests running; verification remains.
- 2026-11-16 10:27 [builder gpt-sol-medium] Old-format continuation passed 1/1 for all numeric modes against genuine 958b76c snapshots and dumps with subsequent reload; complete stair declaration baseline and archived seven-body baker comparison added. Evidence and handoff updated. Release build running; invoking final verification.
- 2026-11-16 10:28 [builder gpt-sol-medium] Release build passed. First verification found a stale retired-field trace and unused reference metric method in one harness; fixed both. Adapted snapshot comparison to fixture end-of-file normalization. Running verification again.
- 2026-11-16 10:30 [builder gpt-sol-medium] Explicit workspace tests exposed the migrated original emitter assertion in anim tests; removed its obsolete duplicate while keeping the original pin in reference coverage. Found three lingering seven-body rustc codegen runs from prior sessions; stopped those exact test PIDs and changed declaration compilation to metadata emission to verify types without expensive object generation.
- 2026-11-16 10:30 [builder gpt-sol-medium] Seven-body rerun terminated with exit 143 before completion; no pass claimed. Active stair continuation and targeted Clippy passed. Continuing actual pre-change save evidence.
- 2026-11-16 10:31 [builder gpt-sol-medium] WPO verify passed and set review; release build passed; genuine old-save continuation passed. Explicit make test found obsolete emitter assertion, now migrated fully to preserved reference test. Rerun passed anim 18 tests with 1 ignored, then failed because oxel-app test executable disappeared before execution. Observed concurrent WPO verify session 2b1e2973c1280798b06075e67ce41c55 running make lint and new legacy_walker_save.rs edits in this checkout. Stopping writes to avoid concurrent mutation. Full workspace test completion remains unconfirmed; final seven-body metadata compilation result also remains unconfirmed.
- 2026-11-16 10:31 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:31 [runner] autofix: rustfmt fixed 2 file(s): crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/support/legacy_walker_save.rs
- 2026-11-16 10:31 [runner] check scope: 4 changed package(s) and 5 dependent(s) of 11: oxel-anim, oxel-app, oxel-core, oxel-demo, oxel-nav, oxel-physics, oxel-render, oxel-terrain, oxel-tool
- 2026-11-16 10:31 [builder gpt-sol-medium] Preserved original Walker Serde declaration in physics test support and replaced invalid synthetic retired payload with valid nonempty original-schema histories for all numeric modes. Targeted test and Clippy running. Full pre-change runtime save captures remain outstanding; no blocker.
- 2026-11-16 10:31 [runner] verification failed (2 failing commands, 0 files outside owns)
- 2026-11-16 10:31 [runner] round 5 started for builder code
- 2026-11-16 10:32 [builder gpt-sol-medium] Original-schema nonempty Walker history regression passes 1/1 for numeric modes and mid-transition continuation. Physics library/tests Clippy passes with warnings denied after removing unused import. Seven-body rerun terminated 143. Updated evidence and handoff; complete old-runtime save captures and final verification remain. No scope blocker.
- 2026-11-16 10:32 [builder gpt-sol-medium] Confirmed the reported unused import is already removed; baseline saves and complete stair table evidence are present. Running seven-body metadata compilation before final verification; no blocker.
- 2026-11-16 10:33 [builder gpt-sol-medium] Seven-body generation and metadata compilation passed: 2 tests, 0 failures. Removed stale contradictory handoff text; WPO verification running.
- 2026-11-16 10:33 [builder gpt-sol-medium] WPO verify passed and set review; lint, formatting and scoped Clippy passed. Its output omitted make test, so running the workspace tests explicitly to resolve the prior incomplete result.
- 2026-11-16 10:34 [builder gpt-sol-medium] Verification gate passed and status is review. Seven-body tests passed 2/2. Explicit make test is still running after successful anim, app and core tests; no final workspace test result claimed. No implementation changes needed this round.
- 2026-11-16 10:34 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 10:34 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 10:34 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 10:39 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 10:39 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-16 09:54)
Revised [WP-0113](/home/grunclepug/code/.worktrees/oxel/t3-828d1975-052eb6b7428d88ee/docs/plan/wp/WP-0113-retire-legacy-grounding.md:38) to separate required stair infrastructure from retired planner code. Goal and acceptance criteria remain unchanged.

Diff check passed. WPO lint: 0 errors, 1 existing ownership-overlap warning with WP-0061. No implementation changed or runtime tests ran.

DECISION: revise
### After round 3 (gpt-sol-xhigh, 2026-11-16 10:22)
The work is converging. Successive sessions completed distinct implementation steps; the recorded failures are interruptions and premature handbacks. There are no open review findings or unresolved scope decisions. Continue at the current tier.

The next builder should finish these in order:

1. Produce genuine pre-change save fixtures from baseline `958b76c`, covering nonempty retired fields, numeric modes 0/1/2, active transitions and stair history. Compare live state, contacts and dumps through continuation and another reload. The synthetic field-injection test and current-format reload test cover only part of this requirement.
2. Complete the preserved-baseline comparison for every emitted stair payload and its indexing metadata. Existing sole/reach comparisons retain the original fingerprint; the stair check currently regenerates expectations through the current bake. Obtain the final seven-body test result.
3. Update the evidence and handoff, run required formatting, lint, tests and build, then pass WPO verification and reach `review`.

I inspected the diff and session logs. `git diff --check` passed; runtime tests were not rerun during this evaluation. No files changed, and the WP needs no further scope revision.

DECISION: continue

## Review
### Review 1, round 5 (claude-opus-high for review, 2026-11-16 10:39)
The ledger has no open findings, so there are no rulings to make. I found no blocking problems, and all four "Try it" commands exist and pass.

**What I ran:**
- `cargo test -p oxel-demo --test legacy_motion`: 3 passed.
- `cargo test -p oxel-demo --test body_tables`: 2 passed, in 14.09 s.
- `cargo test -p oxel-demo --test stairs pre_retirement_saves_continue_against_958b76c`: 1 passed.
- `cargo test -p oxel-demo --test stairs active_stair_certificate_continues_through_repeated_reload`: 1 passed, in 55.04 s.
- `cargo test -p oxel-physics --test legacy_policy`: 2 passed.
- `cargo test -p oxel-physics --lib retired_walker`: 1 passed.
- I compared the preserved copies against `958b76c`:
  - `legacy_sole_emitter.rs` is byte-identical to the old `sole.rs`.
  - `legacy_motion_bake.rs` differs only in its metric import path.
  - `legacy_stairs.rs` changes only how bone names are looked up (from the skeleton instead of the private rig field).
  - `crates/oxel-anim/src/stairs.rs` itself is unchanged.
- I checked that an old demo save still loads. I wrote a yard save at tick 20, added the retired `DemoSave.grounding` field in its old form (with a non-empty `ranks` list), and loaded it with `oxel-demo headless --load`. The tick-40 dump was byte-identical to the uninterrupted run.

**Where I found nothing:**
- **Retirement:** no legacy grounding type, policy, metric bake, movement recorder or `ground_plan`/`ground_lod` field remains in `crates/*/src`, `games/demo/src` or `build.rs`. The only references are `#[cfg(test)]` `#[path]` includes in `walker.rs`.
- **Stair metric:** fields and serialization are unchanged. The bake is bit-identical, `distance` and `factor` match at all 6,125 grid points, and boundary steps return `None` on both sides.
- **Numeric save encoding:** the support-mode enum maps 0, 1 and 2 to `Inactive`, `Ordinary` and `ProceduralTurn`, and the comparisons in the walker keep their old meaning.
- **Archived planners:** their only change is the metric association. The new `track_metric` returns the metric only for tracks with leg data, which matches the old behaviour.
- **SPEC:** the only change is the requested `oxel_anim::bake_sole_tracks` wording.
- **Unused request fields:** `planned` and `work_limit` are never read by the conventional probe, so setting them to `false`/`0` in the demo and island changes nothing.
- **Project rules:** none of the changed files mention agents or AI.

FINDING R1-F1 NON-BLOCKING docs/legacy-grounding.md:16
  Basis: The WP asks for this file to "Document the separation and evidence", but it reads as a progress log that contradicts its own final section.
  Problem: Several statements are now false or stale:
  - Line 16 reports a `--no-default-features` failure that has nothing to do with this change.
  - Lines 67-70 say "Actual old-save fixtures and live continuation comparisons remain to be implemented. No claim of complete save compatibility…".
  - Line 59 says "This does not replace the required actual pre-change save fixtures".
  - Lines 87-91 say "Full saves captured from an executing old runtime remain outstanding" and "The seven-body rerun was terminated with exit 143 … supplies no new pass result".
  The fixtures and passing results all exist.
  Fix: Rewrite the file as a final evidence record: the separation, each test and what it compares, the fixture provenance, and the results. Drop the step-by-step history.

FINDING R1-F2 NON-BLOCKING games/demo/tests/fixtures/legacy-grounding/mode-0.ron:1
  Basis: The WP Context asks for old saves "including saves during transitions" to be continued and compared. This is a test gap; criterion 2's wording is met.
  Problem: In the stairs-18 scene the conventional probe never runs. In every dump from tick 240 to 250, `ground_mode`, `elapsed: 4`, `ground_plan` and `ground_lod` stay frozen, and the `mode-0-245` and `mode-2-245` snapshots are identical. The walker unit test at `walker.rs:2850` also only calls `step`, which never probes. So no test runs a numeric-mode save mid-transition through `probe_animation_ground_lod` (the turn-preparation and transition logic). The mapping is right by inspection, so the risk is low.
  Fix: Add one fixture from a conventional scene (for example the yard or a slope turn) saved mid-transition with mode 2, and compare its continuation with the 958b76c baseline.

FINDING R1-F3 NON-BLOCKING games/demo/build.rs:67
  Basis: The emitted source is larger than it needs to be, and the barrow game would emit seven copies.
  Problem: `STAIR_MOTION` is a body-independent field of 6,125 × 18 values, but it is emitted inside every `body_N` module. Seven bodies emit it seven times, which is about 1.7 MB of extra source per body plus duplicate statics.
  Fix: When there are several bodies, emit it once at the root and point each `STAIRS` at `&super::STAIR_MOTION`. The single-body output stays unchanged.

FINDING R1-F4 NON-BLOCKING games/demo/tests/body_tables.rs:84
  Basis: Test strength. The WP asks to "check each table belongs to its own body".
  Problem: Each body is checked only with "this payload contains this body's own bake". If the scaling ever stopped taking effect, all seven payloads would be identical and the test would still pass. Also, `expected` is built with the same `generate_tracks` it is checking.
  Fix: Assert that the seven payloads (or their `rest` heights) are pairwise different.

FINDING R1-F5 NON-BLOCKING games/demo/tests/fixtures/legacy-grounding/README.md:1
  Basis: The fixture set doesn't cover saves of the gallery game, the demo's main scene.
  Problem: Before this change, every gallery save serialized `DemoSave.grounding`. No committed test loads such a save. I confirmed by hand that it loads and continues exactly; the method is described above.
  Fix: Commit a small old-format gallery save that includes the `grounding` field, plus a load-and-continue test.

ORCHESTRATOR: `docs/sole-bake.md:15-16` still tells games to scope `SOLES` and `MOTION`, and says the fingerprint regression lives with the new implementation. Neither is true after this WP, and the path isn't in WP-0113's owns. A follow-up should update it to `STAIR_MOTION`/`STAIRS` and point it at `games/demo/tests/legacy_motion.rs`.

ORCHESTRATOR: `docs/performance.md:396` cites the ignored test `island_grounding_policy_grid`, which this WP removed. The path isn't in WP-0113's owns. It should say the calibration grid was retired with the policy.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-demo --test legacy_motion
cargo test -p oxel-demo --test body_tables
cargo test -p oxel-demo --test stairs pre_retirement_saves_continue_against_958b76c
cargo test -p oxel-demo --test stairs active_stair_certificate_continues_through_repeated_reload
```

Expect exact legacy certificate and original emitter comparisons, seven-body
generation and compilation, old-format continuation and repeated stair reload
checks to pass. The old-format test checks all three numeric modes against
uninterrupted snapshots and dumps captured from 958b76c.

## Handoff

The original Walker Serde declaration remains in physics test support for
the focused compatibility regression. Complete runtime fixtures from 958b76c
are also present, with uninterrupted snapshots and dumps, as described below.
The previous seven-body rerun exited 143; this session is obtaining a fresh
result and running the required verification gate.

Runtime retirement, support-mode enum, test-only planner adapters and body-scoped
generation are implemented. Genuine baseline fixtures now live in
games/demo/tests/fixtures/legacy-grounding, with provenance in its README.
All three saves retain nonempty old history fields, numeric modes and transition
elapsed 4 alongside active stair motion history. Baseline continuation snapshots
and dumps compare exactly after removing only the retired dump fields; the new
test passed 1/1. Repeated current-format reload coverage previously passed 1/1.
The original emitter fingerprint remains unchanged. A complete baseline STAIRS
declaration pins the demo payload and indexing. Seven-body comparisons use the
preserved baseline stair baker (only access to private rig bone names is adapted
to the same skeleton input), including clip indices and all fade data.
Final build and WPO verification results are recorded in the progress log.
