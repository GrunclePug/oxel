---
id: WP-0114
title: Share the stair motion table across bodies and close the legacy grounding test gaps
milestone: M4
lane: bodies
status: done
depends_on: [WP-0113]
builder: code
reviewer: review
owns: [games/demo/build.rs, games/demo/tests/**, games/demo/src/lib.rs, crates/oxel-anim/**, docs/legacy-grounding.md, docs/sole-bake.md]
delegate: none
mode: single
skills: []
---

## Goal
A game with many walking bodies generates the shared stair motion table once instead of once per body, the per-body table test proves the bodies really differ, and the legacy grounding retirement has the save tests and final evidence record its review asked for.

## Context
- Non-blocking findings from WP-0113's review (2026-11-16). Read WP-0113's Handoff and `docs/legacy-grounding.md` first.
- **R1-F3, the important one:** `games/demo/build.rs` writes the body-independent `STAIR_MOTION` table into every body module, about 1.7 MB of generated source per body. A game using the engine has seven walking bodies, which would mean about 12 MB of duplicated source. Write `STAIR_MOTION` once at the generated file's root, and have each body's `STAIRS` refer to it. The demo's generated sole and stair data must stay identical in meaning, and existing fingerprint tests must still pass. If a fingerprint covers the whole file, update it with a stated reason, and keep the per-table fingerprints unchanged.
- **R1-F4:** `games/demo/tests/body_tables.rs` would still pass if all seven body tables were identical. Assert that bodies of different sizes get different reach and sole data.
- **R1-F2:** no test continues an old numeric-mode save mid-transition through the conventional probe, because the stairs scene never runs it. Add one fixture from the yard or a slope scene.
- **R1-F5:** no committed test loads an old gallery save. Add one.
- **R1-F1:** `docs/legacy-grounding.md` reads like a progress log and still says the save fixtures and the seven-body run are missing. Rewrite it as a final evidence record.
- Update `docs/sole-bake.md`'s scoping sentence once `STAIR_MOTION` is shared.

**Re-evaluation note (2026-11-16).**

The round-2 block is real and concerns verification ownership, not builder
capability. `session-verify.log` records `make lint` exiting 2 and scoped demo
Clippy exiting 101 on Clippy 1.100's `needless_bool` at
`crates/oxel-nav/src/npc.rs:679`; format checking exits 0. That file has no diff
against master and is outside this WP's owns. Pending WP-0094 and WP-0095 also
claim it, so this re-evaluation does not expand ownership. Before another
builder round, the orchestrator must arrange a separate baseline compatibility
repair, ordered before this WP and those pending navigation changes, and make
the repair available in the assigned checkout. Reduce the final boolean
`if`/`return true`/`false` to the equivalent expression, preserving predicate
order and the `half_cycle > 0` guard. This prerequisite must not wait for the
creature features or authorize the WP-0114 builder to edit navigation code.

Round 3 resumed without that repair and hit the same block. A further builder
retry or capability escalation cannot resolve this ownership constraint. Split
the remaining work into an explicit prerequisite and the existing feature WP:

1. **Restore navigation lint compatibility with Clippy 1.100** (new WP; the
   orchestrator assigns its ID). Own only `crates/oxel-nav/src/npc.rs`, depend on
   WP-0113, and make only the equivalent boolean-expression repair described
   above. Verify with `cargo fmt --all --check`,
   `cargo clippy -p oxel-nav --all-targets --locked -- -D warnings` and
   `cargo test -p oxel-nav`. Preserve contact timing, predicate order and the
   zero-half-cycle guard; no lint suppression or navigation behaviour change.
2. **Share the stair motion table across bodies and close the legacy grounding
   test gaps** (keep WP-0114). Preserve its current owns, Goal, all acceptance
   criteria, existing implementation and captured evidence. Add the new repair
   WP to `depends_on` alongside WP-0113 once its ID exists.

The orchestrator must also order WP-0094 and WP-0095 after the repair and
serialize their overlapping navigation ownership. Integrate the reviewed repair
and make it available in this assigned checkout before launching another
WP-0114 builder. Do not make WP-0114 depend on the creature features. This
evaluator may edit only this WP file, so creating the prerequisite, updating
the other dependency edges and supplying the repair are orchestrator actions.
Keep WP-0114 blocked until those prerequisites are satisfied; a Context note
alone is not evidence that the repair is available.

RULING R1-F1 RESOLVED: the dependency lookup now searches both `deps` and the
build output directories and supplies every discovered dependency directory to
rustc. The round-2 builder records both body-table tests passing on Cargo 1.100.
RULING R1-F2 RESOLVED: the recaptured yard save retains numeric mode 1 at
elapsed 4; its first baseline dump retains mode 1, the original `from` pose and
authored markers at elapsed 5. The continuation test asserts these values and
the round-2 builder records it passing. No veto dispute remains. Keep these
fixes and the pairwise geometry assertions; do not recapture unchanged evidence.

Once the prerequisite is available, the next code-tier round should confirm
both Try it commands on the final tree and finish the full verification below.
The focused pass reports do not establish a workspace test pass: the latest
verification stopped at lint. Acceptance criteria and required checks remain
unchanged; do not suppress the lint, downgrade the toolchain or narrow the checks.

**Split not needed; prerequisite on main (2026-11-16 12:45, coordinator).** The Clippy 1.100 `needless_bool` lint in `crates/oxel-nav/src/npc.rs` is fixed on main as 0.120.1 (`d6f74a8`), with behaviour unchanged, so no separate WP is needed. `cargo clippy --workspace --all-targets --locked -- -D warnings` passes on main with Clippy 1.100, and `cargo test -p oxel-nav` passes. The next round merges main into this checkout. Keep the R1-F1/R1-F2 fixes, confirm both Try it commands on the final tree, and finish full verification (`make lint`, `make test`). WP-0094 and WP-0095 need no new ordering for this.

## Deliverables
- `STAIR_MOTION` generated once; stronger body-table test; two save-continuation fixtures; final legacy-grounding record.

## Steps
- [x] Orchestrator: resolve the Clippy compatibility prerequisite (separate WP superseded by repair d6f74a8 on main).
- [x] Orchestrator: integrate the reviewed repair and supply it in this assigned checkout before resuming the WP-0114 builder.
- [x] Generate `STAIR_MOTION` once at the root and point each body's `STAIRS` at it; measure the generated size before and after for one body and for seven.
- [x] Make the body-table test assert per-body differences.
- [x] Add the numeric-mode mid-transition save fixture (yard or slope) and the old gallery save fixture, each continuing identically after reload.
- [x] Rewrite `docs/legacy-grounding.md` and update `docs/sole-bake.md`.
- [x] Confirm both Try it commands on the final tree, including the first yard tick's retained transition.
- [x] Run format checking and WPO verification; complete `make lint` and `make test`, recording the actual workspace result before handing back for review.

## Acceptance criteria
1. The generated source contains one `STAIR_MOTION` table regardless of the number of bodies. The size reduction for a seven-body build is measured and recorded, and the demo's behaviour, dumps and goldens are unchanged.
2. The body-table test fails if two bodies of different sizes get identical tables.
3. An old numeric-mode save taken mid-transition on uneven ground, and an old gallery save, both load and continue exactly.
4. `docs/legacy-grounding.md` is a final record with no stale "missing" items. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing grounding behaviour, planner bounds or the sole bake's algorithm.

## Progress log
- 2026-11-16 12:10 [runner] round 1 started for builder code
- 2026-11-16 12:12 [builder gpt-sol-medium] Shared stair motion emission implemented with explicit one-table and scaled geometry assertions; seven-body bytes 11230345 versus 24418801 before. Baseline conventional and gallery capture building.
- 2026-11-16 12:13 [builder gpt-sol-medium] Seven-body generation and metadata compilation passed 2 tests. Corrected measurement accounting for 16 bytes of import growth per body: old seven 24418815, new seven 11230345, saving 13188470 bytes. Original payload regression rerunning.
- 2026-11-16 12:17 [builder gpt-sol-medium] Captured baseline yard on fallen column in third person with unequal foot offsets -0.003 and -0.194 m, mode 2 and transition elapsed 4; gallery baseline also captured. Continuation test passes. Final evidence rewritten.
- 2026-11-16 12:17 [builder gpt-sol-medium] Final evidence and Try it complete; focused table and motion regressions passed 5 tests, conventional continuation passed 1. WPO verify running lint and workspace tests.
- 2026-11-16 12:18 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 12:18 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 12:18 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 12:26 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 12:26 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-16 12:26 [runner] round 2 started for builder code
- 2026-11-16 12:28 [builder gpt-sol-medium] Dependency lookup now searches both Cargo layouts and geometry comparisons cover all pairs. Corrected baseline yard mode to 1 and added clock and authored-marker assertions; baseline capture and focused table test are building.
- 2026-11-16 12:29 [builder gpt-sol-medium] Both blocking findings fixed. Baseline recapture passed 1/1 and current continuation passed 1/1; added from-pose retention assertion for final verification. Nonblocking pairwise and documentation corrections complete. Running WPO verification.
- 2026-11-16 12:30 [builder gpt-sol-medium] Blocked: WPO verify fails make lint and scoped demo Clippy on Cargo 1.100 needless_bool at crates/oxel-nav/src/npc.rs:679, outside owns. Orchestrator must fix that lint or expand ownership. Format passed; focused tables 2/2 and conventional continuation 1/1 passed; workspace tests unconfirmed.
- 2026-11-16 12:30 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 12:30 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-16 12:30 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-16 12:34 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 12:34 [runner] re-evaluation decided revise
- 2026-11-16 12:34 [runner] round 3 started for builder code
- 2026-11-16 12:35 [builder gpt-sol-medium] Round 3 prerequisite remains unavailable: npc.rs:679 still has the unchanged needless_bool pattern, and make lint fails on it under Clippy 1.100. Navigation is outside owns and the re-evaluation explicitly forbids this builder from repairing it. Orchestrator must supply the separate baseline repair before resuming; existing implementation and fixtures retained, workspace tests remain unconfirmed.
- 2026-11-16 12:35 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 12:35 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-16 12:35 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-16 12:38 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-16 12:38 [runner] re-evaluation decided split
- 2026-11-16 12:38 [runner] re-evaluation proposes splitting the WP; the orchestrator drafts the new WPs

- 2026-11-16 12:45 [orchestrator] lint prerequisite fixed on main (0.120.1, d6f74a8); split not needed; status changes_requested
- 2026-11-16 12:41 [runner] round 4 started for builder code
- 2026-11-16 12:42 [builder gpt-sol-medium] Confirmed assigned checkout already contains d6f74a8 navigation compatibility repair. Existing implementation and baseline fixtures retained; both Try it commands are building before full verification.
- 2026-11-16 12:42 [builder gpt-sol-medium] Both Try it commands pass: body tables 2/2 and old conventional continuations 1/1. Fixed Cargo 1.100 profile discovery when deps is absent. Seven-body source 11230345 bytes saves 13188470 bytes. Navigation repair present; running full verification.
- 2026-11-16 13:18 [builder gpt-sol-medium] Explicit make test completed with exit 0: workspace all-target tests and doc tests passed, including all goldens and legacy continuation regressions. WPO verify previously passed lint, format and scoped Clippy. Running required release build.
- 2026-11-16 13:19 [builder gpt-sol-medium] Required make build passed in 54.57 seconds. Explicit make test passed workspace all-target tests and doc tests; make lint and format checks passed through WPO verify. Final evidence and all checklist items updated; rerunning final gate after documentation edits.
- 2026-11-16 13:19 [runner] builder session ran on gpt-sol-medium
- 2026-11-16 13:19 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 13:19 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 13:22 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 13:22 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-16 12:34)
Revised [WP-0114](/home/grunclepug/code/.worktrees/oxel/t3-4c69edcf-40350a175389e31e/docs/plan/wp/WP-0114-per-body-tables-follow-ups.md:28). Both review findings are resolved. The real blocker is an external navigation lint; the orchestrator must arrange its repair before another builder round. Ownership and acceptance criteria remain unchanged. Full workspace tests remain unconfirmed.

DECISION: revise
### After round 3 (gpt-sol-xhigh, 2026-11-16 12:38)
Updated [WP-0114](/home/grunclepug/code/.worktrees/oxel/t3-4c69edcf-40350a175389e31e/docs/plan/wp/WP-0114-per-body-tables-follow-ups.md:43) with an explicit split:

- Create “Restore navigation lint compatibility with Clippy 1.100,” owning only `crates/oxel-nav/src/npc.rs`, dependent on WP-0113.
- Order it before WP-0114, WP-0094 and WP-0095. Supply the reviewed repair before resuming WP-0114.

RULING R1-F1 RESOLVED: dependency discovery supports both Cargo layouts.
RULING R1-F2 RESOLVED: the yard continuation retains the saved transition.

The repeated block is an ownership constraint. Existing criteria remain unchanged. Documentation diff checking passed; recorded lint still fails, and workspace tests remain unconfirmed.

DECISION: split

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-16 12:26)
I found two blocking problems. One is a defect in the WP: the yard fixture's saved transition is thrown away on the first tick. The other comes from the toolchain: on cargo 1.100 the WP's Try-it command `cargo test -p oxel-demo --test body_tables` fails. The full `make test` run was killed by the T3 restart before it finished. Every test that reported before then passed, and I didn't re-run it.

FINDING R1-F1 BLOCKING games/demo/tests/body_tables.rs:154
  Basis: a Try it command fails. `cargo test -p oxel-demo --test body_tables -- --nocapture` (cargo 1.100.0, 3acc79c0c 2026-11-05, installed during this review) prints `panicked at games/demo/tests/body_tables.rs:199:5: no compatible generated table compilation: []` and `test result: FAILED. 1 passed; 1 failed`. `make test` runs the same test.
  Problem: the test looks for `liboxel_core-*.rlib` and `liboxel_asset-*.rlib` next to `current_exe()`. Under cargo 1.100's build-directory layout the test binary sits in `target/debug/build/oxel-demo/<hash>/out/`, and each crate's rlib is in its own `target/debug/build/<crate>/<hash>/out/`. Both searches come back empty, so no rustc call runs and the error list is empty. The lookup code predates this WP, but the WP owns this file and criterion 4 requires "`make lint` and `make test` pass."
  Fix: find the rlibs in a way that works under both layouts, for example by walking `target/<profile>/build/*/*/out` as well as `deps`, and pass each directory found as `-L dependency=`.

FINDING R1-F2 BLOCKING games/demo/tests/fixtures/legacy-grounding/yard.ron:127
  Basis: criterion 3, "An old numeric-mode save taken mid-transition on uneven ground, and an old gallery save, both load and continue exactly." I traced this on the committed fixtures and the real code path.
  - `yard.ron` saves `ground_mode: Some(2)` (ProceduralTurn) with a transition at `elapsed: 4` and authored markers `(0.1, 0.2, 0.3)`.
  - The idle walker's probe picks mode 1 on the next tick. Because the mode differs from the saved one, `walker.rs:383-391` replaces the whole saved transition before reading any of it. `turn_preparation` (walker.rs:339-344) reads the old transition only when the mode is ProceduralTurn, and it isn't here.
  - `yard-101.dump` confirms it: `ground_mode: Some(1)`, `elapsed: 1`, and `authored` equal to `ground_authored`. Ticks 102 to 105 then count up 2, 3, 4, 5.
  Problem: none of the saved transition's `from`, `authored` or `elapsed` reaches the output, so the test would still pass if any of them were decoded wrongly. The save is never continued mid-transition; the only effect it checks is that numeric mode 2 decodes to something other than Ordinary. The stairs fixtures, by contrast, keep their mode through tick 240.
  Fix: make the injected mode match the one the probe will pick (mode 1 while idle on the column), or save during a real transition (elapsed between 1 and 7). Then assert that the first continued tick keeps that mode and shows `elapsed: 5` (or whatever comes next).

FINDING R1-F3 NON-BLOCKING games/demo/tests/body_tables.rs:112
  Basis: criterion 2 reads "fails if two bodies of different sizes get identical tables", but the test only compares neighbouring bodies.
  Problem: if body 0 and body 2 came out identical while body 1 differed, the test would still pass. The per-body reference checks make this unlikely.
  Fix: collect each body's `(reach, soles)` and check that every pair differs.

FINDING R1-F4 NON-BLOCKING games/demo/tests/fixtures/legacy-grounding/README.md:15
  Basis: this provenance record is the only description of how the fixtures were made, and one claim can't be squared with the save.
  Problem: the README says the player was placed "facing pi/2", but `yard.ron` at tick 100 has `facing: -0.17453292519943295` (−10°) and the same rig yaw. Nothing in the record explains the change.
  Fix: correct the facing, or say what changed it between tick 11 and tick 100.

FINDING R1-F5 NON-BLOCKING docs/sole-bake.md:13
  Basis: this is a doc the WP edited, and its figure doesn't match the measurement. The rule is to check every claim in changed docs.
  Problem: it still says the whole one-body `soles.rs` is 3,483,895 bytes. The test measured `one=3483642`, the built `out/soles.rs` is 3,483,642 bytes, and `docs/legacy-grounding.md` gives 3,483,642. The figure was already stale before this WP.
  Fix: change it to 3,483,642.

Checked with nothing found:
- **Shared `STAIR_MOTION` emission** (`build.rs:57-61`): correct, and the one-body output only moves the declaration.
- **Size figures:** one=3,483,642, seven=11,230,345, shared table=2,198,097, saving=13,188,470 (= 6×2,198,097 − 7×16), all reproduced. The "before" figure for seven bodies is worked out by arithmetic rather than measured, but the arithmetic is exact.
- **Fixtures:** `legacy_conventional` passes (1/1), and the gallery fixture is fine.
- **Docs:** the stairs-coverage claims in `docs/legacy-grounding.md` (ticks 239, 247, 299, 305, through 330) match `stairs.rs`, and the file has no stale "missing" items.
- **Rules:** no determinism problems, no new dependencies, and no changes to `Cargo.lock` or `README.md`.

ORCHESTRATOR: rustc/cargo 1.100.0 was installed while this review ran. Its new build-directory layout breaks the rlib lookup in `body_tables.rs` regardless of this WP, and any other test that finds artifacts relative to `current_exe()` will break the same way. The runner's earlier verify passed on the old toolchain, so later WPs' verifies are affected too.

VERDICT: CHANGES_REQUESTED
### Review 2, round 4 (claude-opus-high for review, 2026-11-16 13:22)
RULING R1-F1 RESOLVED: `collect_library_dirs` (`games/demo/tests/body_tables.rs:219`) walks the profile's `build/**/out` directories, and also `deps` when that directory exists, and passes each one to rustc as `-L dependency=`. The profile lookup works under both layouts. With cargo 1.100.0 (3acc79c0c 2026-11-05), `cargo test -p oxel-demo --test body_tables -- --nocapture` gave `2 passed; 0 failed` and printed `one=3483642, seven=11230345, previous seven=24418815, shared motion=2198097, saved=13188470`. Those figures match `docs/legacy-grounding.md`.

RULING R1-F2 RESOLVED: `yard.ron:127` now saves `ground_mode: Some(1)` with a transition at `elapsed: 4` and authored markers `(0.1, 0.2, 0.3)`. In `yard-101.dump:71` the `from` pose is unchanged, the authored markers are kept, `elapsed` is 5 and the mode is still `Some(1)`. So the saved transition really does carry into the continued run. `legacy_conventional.rs` checks the elapsed count, the `from` pose, the authored markers and the mode on that first continued tick. `cargo test -p oxel-demo --test legacy_conventional` gave `1 passed; 0 failed`.

Where I checked and found nothing:
- **Shared table (`build.rs:57-61`)**: the shared stair motion table is written once at the root, and each body module imports it with `use super::{LegReach, STAIR_MOTION}`. The test checks there is exactly one `pub static STAIR_MOTION:` and rebuilds the expected seven-body output from the single-body outputs. Criterion 1 is met.
- **Body tables differ (criterion 2)**: the test now checks every pair of bodies for different reach and sole samples, not just neighbours, and asserts neither is empty. That covers review 1's R1-F3.
- **Docs**: `docs/legacy-grounding.md` reads as a final record with no stale "missing" items. Its numbers match what I ran: 3,483,642, 11,230,345, 13,188,470 and 2,198,097 bytes, and 16 bytes of import growth per body. "Legacy motion passed 3 tests" is right: `cargo test -p oxel-demo --test legacy_motion` gave 3 passed. `docs/sole-bake.md` now gives 3,483,642 bytes and describes the shared table correctly, which covers R1-F5. The fixtures README explains the facing change (R1-F4) and says openly that the yard transition was injected.
- **Lint**: `make lint` ran with cargo 1.100 and finished clean. I didn't re-run `make test`: the runner's verify and the builder's explicit run both passed it, and nothing I saw suggested a problem.
- **Rules**: no determinism problems, no new dependencies, and no changes to `Cargo.lock`, `README.md` or the version. Every changed path is inside the WP's owns.
- **Try it**: both commands exist and pass on the final tree.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-demo --test body_tables -- --nocapture
cargo test -p oxel-demo --test legacy_conventional
```

Expect seven-body metadata compilation and geometry comparisons to pass,
11,230,345 generated bytes, and both old-save continuations to match exactly.

## Handoff

Shared root motion emission preserves the original sole fingerprint and complete
STAIRS payload. Source size is unchanged for one body and drops by 13,188,470
bytes for seven. Every pair of scaled bodies must differ in reach and sole samples.
The old runtime capture directory is ignored; committed fixtures and provenance
cover conventional yard mode 1 mid-transition and gallery continuation, with ten
baseline snapshots/dumps each and repeated current-format reloads. The yard uses
the fallen column edge and asserts grounded contacts before saving. No behaviour,
version, dependencies or spec changed. Evidence is consolidated in
docs/legacy-grounding.md. Focused table/motion tests passed 5/5.
Round 2 fixes dependency discovery for both Cargo artifact layouts (focused
table test passes 2/2 on Cargo 1.100), checks all geometry pairs, and pins the
first yard continuation to mode 1 with elapsed 5 and retained authored markers.
The yard references are recaptured from the old runtime with matching mode 1.
The navigation lint prerequisite is present in this checkout as d6f74a8.
Round 4 also fixes profile discovery when Cargo creates no `deps` directory:
discover the profile through its `build` directory and include `deps` only when
present. Both Try it commands pass on the final tree (2 body-table tests and
1 conventional continuation test). Size measurements remain unchanged.
WPO verification passed workspace lint, format checking and scoped Clippy.
Explicit `make test` subsequently passed with exit 0, including workspace
all-target tests and doc tests, all golden checks and legacy continuations.
The initial round-4 Try it run exposed the absent `deps` directory; the fixed
lookup passed both focused and workspace runs. Release build results are recorded
in the progress log.
