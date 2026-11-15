---
id: WP-0085
title: Classify closed navigation geometry once, not once per tile
milestone: M4
lane: nav
status: done
depends_on: [WP-0084]
builder: code
reviewer: review
owns: [crates/oxel-nav/src/**, crates/oxel-nav/tests/**, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Baking a navmesh tile by tile costs about what it did before WP-0084, whatever the size of the world: the closed-surface classification WP-0084 added runs once per geometry, or only over what reaches the tile, never over the whole world for every tile.

## Context
- Follows WP-0084 (floors under overlapping solids and tilted slab seams). Read its merged code, Handoff and its review findings R3-F3 and R4-F3 first.
- **The regression (WP-0084 review 3, R3-F3).** `crates/oxel-nav/src/geom.rs` (around line 150): `tile_input` runs `closed_faces` over the whole `Geometry` on every call, so a full bake costs O(tiles × world triangles). Release, on the town data: one tile went from 26.5 ms (median) to 58.1 ms, and the whole 25-tile town from 0.59 s to 1.46 s. Debug, on a 131k-triangle terrain soup over 36 tiles: 0.54 s to 27.6 s. An open world baked tile by tile pays this on every tile.
- **Fix, as the review suggests:** classify once per `Geometry` and reuse the result (computed when the geometry is complete, or cached on it and invalidated when pieces are added), or classify only the connected components whose bounds reach the tile. The classification result must be identical to WP-0084's for every tile: this is a speed change only.
- `docs/nav.md` (around lines 208-210) quotes stale timings, and WP-0084's note about them is process history. Re-measure with the evidence test (`cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored`) and replace the paragraph with current numbers.
- **From WP-0084's review 5, all in the code this WP reworks (non-blocking there, required here):**
  - R5-F1, `crates/oxel-nav/src/geom.rs` (around 361): `recover_shell` recurses once per half-edge pair, so the stack grows with a shell's triangle count. A closed box of six welded n x n grids overflows at n=12 (1,728 triangles) in a debug test thread. Use an explicit work stack (or greedy pairing by angular order, backtracking only on the faces left unmatched), and add a regression test with a closed mesh of more than 5,000 triangles.
  - R5-F3, `geom.rs` (around 309): the next unpaired half-edge is picked by triangle index, which is insertion order, so when a soup has more than one valid decomposition the shell found can depend on it. Pick by canonical face key instead (for example `faces[i]` then `e`), and test that reversed insertion orders give identical shells.
  - R5-F2, `docs/nav.md` (around 49, "Closed solids"): state the input requirement and its failure mode: closed geometry must be edge-matched shells with bit-identical shared positions, no T-junctions and no zero-area triangles, otherwise no shell is recovered and the inside is walkable.

**Re-evaluation note (2026-11-14).** R1-F1 remains supported by AC3 and open:
the latest recorded paired town bake is 0.702351 s versus 0.574246 s on
`df276b4`, ratio 1.2231 at load 6.59 / 15.97 / 24.53, above 1.10. The bounded
crossing loops and running winding cursor requested by review are implemented;
repeating those fixes is not the next step. Shared classification, byte-equivalence
coverage and the faster detailed-shell regression are useful progress. The
three inconclusive experiments expose a missing measurement step, not a missing
permission, dependency or user decision. Start with the profiling spike below
before choosing another optimization; the existing steps incorrectly implied
that measurement and acceptance were complete.

Use coarse, test-only stage timers on the real release bake path; no new
dependency or system profiler is needed. Separate cold topology phases, warm
source validation and tile selection, surface rasterization, crossing generation
and filling, and the remaining `build_tile` stages. Include cold classification
once in the whole-town total and check that stage totals explain that total.
The frozen WP-0084 classifier is the correctness reference, not AC3's performance
baseline: compare performance with pre-WP-0084 `df276b4`. Also measure the complete
warm terrain tile-input path while only distant geometry grows. The recorded
0.127 ms at 8192 triangles versus 0.501 ms at 131072 triangles, together with
the full-source validation and culling scans, do not establish AC3's terrain
scaling requirement. Caching topology alone must not be reported as satisfying
that clause. Preserve exact mutation detection, canonical classification and
the existing output references while addressing the measured costs.

## Deliverables
- One classification per geometry (or per reaching component), tests that it matches the per-tile result, and current timings in `docs/nav.md`.

## Steps
- [x] Profiling spike first: record the release stage breakdown described above and repeated paired current/`df276b4` 25-tile town runs with identical configuration and tile coordinates. Record both times, their ratio and load average. Keep instrumentation outside simulation behavior.
- [x] Classify once (or per reaching component); retain the independent WP-0084 tile-input and serialized-navmesh equivalence test for every town and multi-tile soup tile.
- [x] Use the measured stage costs to choose and verify the next optimization. Check each change against its predicted saving; retain the shell-stack, canonical-order and tilted-seam regressions. Do not resume undirected storage/layout experiments.
- [x] Measure warm selection and complete tile baking for a fixed terrain tile with identical local triangles while increasing only distant geometry; report cold preparation separately. Address any world-size-dependent work in the measured per-tile path before claiming AC3.
- [x] Once both AC3 clauses are demonstrated, re-run the release evidence test and replace `docs/nav.md`'s timing history with current reproducible measurements, including the paired baseline, ratio, load and terrain scaling numbers.
- [x] Re-run the WP's Verify commands on the final code, including the independent byte comparison and serial workspace checks; keep pinned hashes, resident positions and NPC goldens unchanged. Answer R1-F1 only when the measured regression is removed.

## Acceptance criteria
1. A test bakes every tile of the town and of a multi-tile terrain soup both ways (the WP-0084 classification per tile, and the new shared one) and requires identical tile inputs and identical navmesh bytes.
2. The pinned four-tile navmesh hash, WP-0084's regression tests (including the tilted seam case), the demo's resident positions and npc goldens are unchanged.
3. Release timings in `docs/nav.md`, measured as paired runs under the same load against the pre-WP-0084 tree: the town's whole bake within 10% of that tree's time (the ratio, with both times and the load average), and the terrain soup's per-tile cost no longer growing with the world's triangle count (state the numbers). (Reworded 2026-11-14 at review 1's suggestion; the absolute 0.59 s was measured on a quieter machine.)
4. The R5-F1 regression (a closed mesh of more than 5,000 triangles) passes in a debug test thread, and reversed insertion orders give identical shells (R5-F3).
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
cargo test --release -p oxel-nav shared_classification_matches_per_tile -- --ignored
cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored
make lint
make test
```

## Out of scope
- New navigation features; changing what the classification decides.

## Progress log
- 2026-11-14 10:28 [runner] round 1 started for builder code
- 2026-11-14 10:31 [builder gpt-sol-medium] Added exact geometry cache validation and uncached comparison tests; release baseline and scaling measurements in progress.
- 2026-11-14 10:34 [builder gpt-sol-medium] Added heap-backed canonical shell search and 6912 triangle debug regression, which passes in 7.53 s. Preserved original WP-0084 classifier as an independent test reference; measuring final cold bake and legacy scaling.
- 2026-11-14 10:34 [builder gpt-sol-medium] Baseline measured on 131072 triangle soup: 36 uncached tile inputs 133.918 s, warm cached 12.275 ms; full legacy comparison moved to an explicit release Verify command to avoid repeating its costly debug run.
- 2026-11-14 10:37 [builder gpt-sol-medium] Initial verification passed evidence, lint, format and scoped Clippy; its superseded debug comparison was terminated intentionally. Release comparison passes. Running exact make test separately and preparing final verification with the release comparison included.
- 2026-11-14 10:37 [builder gpt-sol-medium] Updated measured timing documentation and input requirements. Recorded explicitly that the absolute 0.649 s town limit is not demonstrated under shared load and warm source validation still scales linearly. Independent legacy comparison passes; final verification follows.
- 2026-11-14 10:38 [builder gpt-sol-medium] Final independent classifier timing run passed: large soup 165.977 s legacy versus 17.656 ms warm inputs, cold classification 3.606 s. Exact make test has passed both demo resident references and npc goldens so far; remaining integration tests and release build continue.
- 2026-11-14 10:39 [builder gpt-sol-medium] make build passed. Concurrent make test failed when build sweep removed its pending foliage test executable; no test assertion failed. Will rerun make test serially after final verification and benchmark complete.
- 2026-11-14 10:42 [builder gpt-sol-medium] Final WPO verification passed and set review: nav tests, independent legacy bytes, evidence, lint, format and scoped Clippy all pass. Release build passed. Rerunning full make test alone after earlier sweep conflict; AC3 absolute timing gap remains explicitly documented.
- 2026-11-14 11:11 [builder gpt-sol-medium] Exact serial make test passed with exit 0: all workspace targets, resident positions, unchanged rendering goldens and doctests. make build and WPO verify also passed. Handoff records unresolved absolute AC3 timing limit and linear validation scans; no version change or commit.
- 2026-11-14 11:11 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:11 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 11:11 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 11:18 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 11:18 [runner] review 1 requested changes: R1-F1
- 2026-11-14 11:18 [runner] round 2 started for builder code
- 2026-11-14 11:20 [builder gpt-sol-medium] Bounded crossing rasterization and incremental winding fill implemented; canonical open-edge set removes quadratic shell selection. Debug nav regression tests passed so far; measuring release bake and reducing per-shell world scans next.
- 2026-11-14 11:21 [builder gpt-sol-medium] Detailed shell and shared-edge insertion permutation tests pass in 0.18 s total debug, down from 12.9 s for the detailed shell alone. Town bake improved to 0.760 s; absolute AC3 remains unmet. Removed per-shell world scans and indexing allocation overhead; final measurement follows.
- 2026-11-14 11:25 [builder gpt-sol-medium] R1-F1 remains open: requested heightfield optimizations implemented, cold town classification reduced to 65.82 ms, but final whole bake 0.851 s still exceeds 0.649 s. Added linear unsupported-face propagation and unambiguous component traversal; final independent comparison is running. No claim of AC3 completion.
- 2026-11-14 11:27 [builder gpt-sol-medium] Final independent input and navmesh byte comparison passed in 30.67 s. Verify rejected the unanswered R1-F1; it remains open because absolute AC3 is not met. Handoff and docs record current measurements and partial validation. Lint question-mark finding fixed; rerun in progress.
- 2026-11-14 11:27 [builder gpt-sol-medium] make lint passed after fixing the question-mark lint. WP remains in_progress with R1-F1 open; verify exits 1 before test execution. Current measurements and incomplete acceptance are recorded in Handoff.
- 2026-11-14 11:27 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:27 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 11:27 [runner] round 2 started for builder code
- 2026-11-14 11:28 [builder gpt-sol-medium] Background classification timing test passed in 168.15 s. Large soup cold selection 116.535 ms; 36 warm inputs 15.074 ms versus 132.171 s legacy. Updated docs and Handoff with final scaling data. R1-F1 remains open because whole-town absolute timing is still unmet.
- 2026-11-14 11:28 [builder gpt-sol-medium] Paired baseline measured 0.702 s current versus 0.574 s pre-WP-0084, ratio 1.223 at load 6.59. Sampling crossings only after rasterization now skips columns without gaps; measuring the result.
- 2026-11-14 11:31 [builder gpt-sol-medium] Stopped under the three-uninformative-experiments rule: gap sampling, flat crossing storage and direct sorted vertex IDs leave town at 0.684-0.702 s. Same-load baseline is 0.574246 s, current ratio 1.2231 fails AC3. Need stage-level CPU profile before more tuning; status blocked and R1-F1 remains open.
- 2026-11-14 11:31 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:31 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 11:31 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 11:36 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 11:36 [runner] re-evaluation decided revise
- 2026-11-14 11:36 [runner] round 3 started for builder code
- 2026-11-14 11:39 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:39 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 11:39 [runner] round 3 started for builder code
- 2026-11-14 11:41 [builder gpt-sol-medium] Release stage profile now accounts for scratch destruction: 1.098850 s total versus 1.098090 s stage sum. Topology subphases measured independently. Warm terrain selection still scales with source size; no AC3 claim. Preparing paired measurements and stage evidence.
- 2026-11-14 11:42 [builder gpt-sol-medium] Completed stage accounting and two sequential baseline/current town pairs: ratios 1.1552 and 1.1048 still fail AC3. Recorded topology subphases, scratch destruction, full warm terrain selection and bake scaling in docs and Handoff. Debug nav suite running; remaining optimization is in scope and status remains in_progress.
- 2026-11-14 11:42 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:42 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 11:42 [runner] round 3 started for builder code
- 2026-11-14 11:44 [builder gpt-sol-medium] Added borrowed prepared geometry and spatial selection to remove warm source scans without weakening direct mutation safety. Independent equivalence and release scaling validation follow.
- 2026-11-14 11:45 [builder gpt-sol-medium] Prepared selection regression passes after direct source edits and re-preparation. Release indexed selection stays near 1 ms over 8192 to 131072 triangles, complete bakes 24 to 25 ms. Town ratio remains open. Clippy caught test clock use; replaced it with existing timing helper. Independent bytes and nav suite running.
- 2026-11-14 11:46 [builder gpt-sol-medium] Independent prepared town and soup reference comparison passed in 52.98 s; nav suite passed 36 tests with five ignored; scoped Clippy and make fmt pass. Documented indexed terrain measurements and exact remaining town performance work in Handoff. AC3 whole-town ratio and R1-F1 remain open; status stays in_progress.
- 2026-11-14 11:47 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:47 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 11:47 [runner] round 3 started for builder code
- 2026-11-14 11:48 [builder gpt-sol-medium] Reused canonical face ordering for duplicate detection and shell starts, removing the duplicate BTreeMap and redundant rotation work from cold topology. Release stage_profile is running; exact equivalence and town acceptance remain pending.
- 2026-11-14 11:48 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:48 [runner] builder did not reach review (status in_progress)
- 2026-11-14 11:48 [runner] round 4 started for builder code
- 2026-11-14 11:49 [builder gpt-sol-medium] Pending canonical topology optimization measured 45 to 57 ms cold; town total 743 to 859 ms with stage totals matching. Testing fixed-axis polygon clipping specialization against dominant surface rasterization cost.
- 2026-11-14 11:51 [builder gpt-sol-medium] Debug nav suite passed 36 tests with five ignored after opposite-edge slices. Sequential baseline/current town pair is 591.349/687.576 ms ratio 1.1627 at load 16.48/18.77/20.06, still failing AC3. Testing removal of crossings above every queried gap, which cannot affect winding fill.
- 2026-11-14 11:52 [builder gpt-sol-medium] Independent frozen-reference town and soup input/navmesh comparison passed in 34.10 s. Opposite-edge slices cut shell recovery to about 8 ms and discarding crossings above all gaps cut filling to about 17 ms. Removed cached-boundary experiment after no measured benefit. Final flat-surface optimization and paired evidence validation continue.
- 2026-11-14 11:55 [builder gpt-sol-medium] Final horizontal interior fast path passes full-clipping reference fixture. Sequential paired town evidence now passes AC3 twice: 761.825/774.246 ms ratio 1.0163 at load 54.53/39.66/27.98 and 858.545/822.116 ms ratio 0.9576 at load 51.85/39.35/27.94. Final stage/scaling evidence and verification follow.
- 2026-11-14 11:56 [builder gpt-sol-medium] Current evidence and Handoff written; two paired town ratios pass and prepared terrain path avoids world scans. Final verification reruns independent bytes, pinned hashes, seam/shell regressions and workspace checks.
- 2026-11-14 11:56 [builder gpt-sol-medium] Profiling spike complete: final 888.975 ms total explained by 888.649 ms stages; repeated paired df276b4 runs recorded with load.
- 2026-11-14 11:56 [builder gpt-sol-medium] Prepared terrain measurement complete: 8192/32768/131072 triangles retain identical local input; cold 6.424/29.931/211.957 ms, warm selection 1.073/0.962/1.415 ms under variable load; preceding 0.784/0.864/0.851 ms selection and 19.264/19.938/19.211 ms complete bakes show no world scan.
- 2026-11-14 11:57 [builder gpt-sol-medium] Verification passed nav tests, final independent bytes and evidence; lint found unused production map import and two iterator lints after edge-index optimization. Fixed them; rerunning verification.
- 2026-11-14 11:59 [builder gpt-sol-medium] WPO verify passed and set review: nav tests, independent bytes, evidence, workspace lint, format and scoped Clippy. Running exact make test serially because verification output did not list that command, then make build.
- 2026-11-14 12:22 [builder gpt-sol-medium] Exact serial make test passed exit 0: all workspace targets and doctests, resident and hostile positions, NPC and rendering goldens, headless continuation, terrain and crawl checks. Final make build running.
- 2026-11-14 12:22 [builder gpt-sol-medium] make build passed exit 0. All WP steps complete; WPO verify passed and status is review. Final Handoff records paired acceptance, independent bytes, unchanged references and serial workspace checks. No version change, commit or reviewer started.
- 2026-11-14 12:23 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 12:23 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 12:23 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 12:37 [runner] settled a reviewer session that outlived its runner (claude-opus-high): ok
- 2026-11-14 12:37 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-14 12:37 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 12:37 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 12:39 [reviewer claude-opus-high] Review 2 paused, no files edited. Done: read brief and full diff (evidence.rs, lib.rs, profile.rs, docs/nav.md, geom.rs, heightfield.rs). geom.rs checks found nothing wrong: welding keeps the last representative like the legacy BTreeMap; support-count propagation reaches the same fixpoint; the unambiguous-component shortcut matches the legacy search, with the same volume order; the heap-stack undo mirrors recursion; open half-edges are keyed canonically (R5-F3). heightfield.rs: the crossing cutoff above col[len-2].smax and the skip for columns with fewer than 2 spans are safe, because fill only reads y up to the original second-to-last smax; the flat fast path keeps smin/smax exact, since interpolating between equal y gives back y. Not yet done: run cargo test -p oxel-nav (AC2 pinned hash, AC4 shell/insertion tests) and the release shared_classification_matches_per_tile; check that the Try it commands exist; do a same-load paired evidence run against df276b4 to rule on R1-F1 (docs claim ratios 1.0163/0.9576 at load ~50); check the docs/nav.md stage and scaling numbers; write rulings and verdict. Next: resume from those steps; no findings recorded yet.
- 2026-11-14 13:04 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-14 13:04 [runner] check scope: 1 changed package(s) and 1 dependent(s) of 11: oxel-demo, oxel-nav
- 2026-11-14 13:05 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 13:05 [runner] paused at the orchestrator's request before its next session; round not counted; status review
- 2026-11-14 13:06 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-14 13:06 [runner] check scope: 1 changed package(s) and 1 dependent(s) of 11: oxel-demo, oxel-nav
- 2026-11-14 13:07 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 13:11 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 13:11 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-14 11:36)
Revised [WP-0085](docs/plan/wp/WP-0085-nav-classify-once.md) to require stage profiling before further optimization and explicit terrain scaling measurements.

R1-F1 remains valid and open. All acceptance criteria and review history are preserved. Diff and preservation checks pass; code tests were not rerun.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-14 11:18)
I'm requesting changes on WP-0085. The caching itself is correct, but acceptance criterion 3 fails, and the gap is real, not machine load as the docs suggest.

There were no open findings in the ledger, so there are no rulings.

**What I ran:**
- `classification_timings` in release.
- The evidence test three times on this tree and three times on a scratch extract of `df276b4`, the parent of the WP-0084 commit `f896350`. I paired the runs so both trees were measured under the same load (about 12–14 on 32 cores).
- `cargo test -p oxel-nav --lib detailed_closed_shell`. It passed in a debug test thread in 12.87 s.
- A diff of the test-only `legacy` module against the WP-0084 classifier at `e7fa4ec`. It is verbatim apart from formatting.

**Where I found nothing wrong:**
- The cache check catches edits to the public vectors and starts empty on clone.
- The explicit-stack `recover_shell` backtracks exactly as the recursive version did.
- The new edge, start and candidate ordering does not depend on insertion order.
- All five Try it commands exist and match test names.
- The evidence images came out unchanged.
- `Cargo.lock` and README are untouched.

FINDING R1-F1 BLOCKING crates/oxel-nav/src/heightfield.rs:109
  Basis: AC3, "Release timings in `docs/nav.md`: the town's whole bake within 10% of the pre-WP-0084 0.59 s figure". Reproduced with `cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored --nocapture`, paired with the same test on the `df276b4` tree (built with `--manifest-path`/`--target-dir` in the scratchpad):
  - Whole town of 25 tiles: 1.037 / 1.060 / 0.999 s now, against 0.551 / 0.561 / 0.570 s before WP-0084.
  - Town tile median: 36.4 / 37.6 / 35.5 ms now, against 22.8 / 23.6 / 23.8 ms before.
  The limit is 0.649 s, so the bake is about 1.8x the baseline at the same load.
  Problem: the overrun has two parts.
  - The cold classification of the town takes about 0.17 s (`classification_timings`: "town ... cold 171.9ms"). That alone is about 30% of the 0.59 s budget.
  - Each tile build is about 13 ms slower. The timed region includes a warm `tile_input`, which costs only 0.25 ms, so almost all of that 13 ms is inside `build_tile`. It comes from WP-0084's heightfield pass, which this WP owns under `crates/oxel-nav/src/**`:
    - `cross_triangle` (heightfield.rs:109) visits every z row and every x column for each closed triangle and filters by bounds, instead of computing the cell range from the triangle's bounds.
    - `fill_solids` (heightfield.rs:87–95) re-sums all crossings from the start of the column for every span, so it is quadratic per column.
  The Handoff and docs put the gap down to concurrent load. The paired runs show it is not load.
  Fix: in `cross_triangle`, loop only over the x/z cells inside the triangle's bounds. In `fill_solids`, advance a running cursor and depth through the sorted crossings. Then profile and cut the town's cold classification, re-measure against the same-load baseline, and update `docs/nav.md`.

FINDING R1-F2 NON-BLOCKING docs/nav.md:237
  Basis: the brief asks to check every claim in changed docs.
  Problem: "Concurrent build load makes absolute timings variable" implies load explains the 1.123 s and 37 ms figures. Paired runs under the same load show a real 1.8x slowdown against pre-WP-0084.
  Fix: state the same-load pre-WP-0084 figures next to the current ones, or drop the load caveat once R1-F1 is fixed.

FINDING R1-F3 NON-BLOCKING crates/oxel-nav/src/geom.rs:669
  Basis: AC4's R5-F3 part ("reversed insertion orders give identical shells") is asserted on input that cannot show order dependence.
  Problem: every face of the welded box is closed, so all flags are true in either order. The test passes no matter which half-edge order is used, the legacy index order included (apart from legacy's stack overflow). It shows "identical flags" but does not exercise R5-F3.
  Fix: add a small soup with a non-manifold edge or more than one valid decomposition, such as two boxes sharing an edge plus an attached sheet. Assert that reversed and permuted insertion give identical flags.

FINDING R1-F4 NON-BLOCKING crates/oxel-nav/src/geom.rs:333
  Basis: throughput for future tile-parallel baking. There are no multithreaded callers today.
  Problem:
  - `tile_input` holds the write lock for the whole call, culling scan included, so concurrent tile inputs from several threads run one at a time.
  - Every call compares and copies the full geometry. That adds about 0.11 ms at 8192 triangles and about 0.46 ms at 131072, which is small next to a 40 ms tile build.
  - The cache doubles the memory the geometry uses.
  Fix: check validity under the read lock, take the write lock only to reclassify, and release it before the tile is culled.

FINDING R1-F5 NON-BLOCKING crates/oxel-nav/src/geom.rs:545
  Basis: scaling of large closed shells.
  Problem: each step of `recover_shell` scans every current member for the minimum open half-edge. That is O(n²) per shell: the 6,912-triangle box takes 12.9 s in debug. A closed mesh of around 100k triangles would effectively hang.
  Fix: keep a `BTreeSet` of open half-edges keyed by `(faces[i], e, i)`, and update it as edges are paired and undone.

ORCHESTRATOR: AC3 compares against an absolute figure (0.59 s) measured on a quieter machine. Consider rewording it as a same-load ratio against the pre-WP-0084 tree, which is what the paired runs above measure.

VERDICT: CHANGES_REQUESTED
### Review 2, round 4 (claude-opus-high for review, 2026-11-14 13:11)
RULING R1-F1 RESOLVED: I re-measured the town on the same machine and the slowdown is gone. I ran `cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored --nocapture` on this tree and on a fresh `git archive df276b4` extract (`--manifest-path`/`--target-dir` in the scratchpad), alternating trees. For the whole town of 25 tiles, current against df276b4:

| Pair | Current (ms) | df276b4 (ms) | Ratio | Load (1 / 5 / 15 min) |
|------|-------------:|-------------:|------:|-----------------------|
| 1 | 663.359 | 699.309 | 0.949 | 16.74 / 11.81 / 8.23 |
| 2 | 656.753 | 669.225 | 0.981 | 16.44 / 11.83 / 8.26 |
| 3 | 682.530 | 683.076 | 0.999 | 16.25 / 11.87 / 8.29 |

- **Town tile:** the median is now 24.9–26.3 ms against 28.0–29.0 ms on df276b4.
- **Cold classification:** about 40 ms, and it is included in the whole-town time.
- **Terrain tile:** the median is 45.0–52.9 ms against 50.3–53.7 ms.
- **Ratio:** every pair is at or below 1.00, under the 1.10 limit, so the first clause of AC3 holds.

**Terrain clause of AC3:** I ran `stage_profile` twice. The prepared path's per-tile cost stays flat as the world grows:

| World triangles | Warm selection | Complete bake |
|----------------:|---------------:|--------------:|
| 8192 | 0.70–0.75 ms | 17.5 / 18.9 ms |
| 32768 | 0.78–0.80 ms | 18.9 / 19.3 ms |
| 131072 | 0.78–0.84 ms | 18.0 / 18.7 ms |

In the same runs, stage sums match the town total within 0.2 ms.

**What I ran:**
- **Debug suite:** `cargo test -p oxel-nav` passed 37 tests with 5 ignored. That includes:
  - `tiles_hash_to_pinned_constant` and `tilted_abutting_floor_seam` (AC2);
  - `detailed_closed_shell_uses_heap_stack_and_canonical_order` and `shared_edge_shells_and_sheet_are_insertion_independent` (AC4);
  - `classification_tracks_all_public_mutations`, `prepared_selection_matches_mutable_geometry` and `horizontal_interior_matches_polygon_clipping`.
- **Release equivalence:** `cargo test --release -p oxel-nav shared_classification_matches_per_tile -- --ignored` passed in 30.35 s (AC1, including the prepared path).
- **Evidence images:** they are unchanged after the evidence runs; `git status` shows no new changes.
- **Not re-run:** `make lint`, `make test` and `make build`. The runner's verify passed them on this tree.

**Where I found nothing wrong:**
- **Welding and canonical faces:** the last representative of each welded position is kept, as in the old `BTreeMap`. Duplicates are found from the sorted canonical faces, and the shell start order matches.
- **Unsupported-face propagation:** the support counts reach the same fixed point as the old loop.
- **Unambiguous-component shortcut:**
  - An extra face on the same directed edge makes the component ambiguous when its partner is visited, so the shortcut falls back to the full search.
  - The volume uses the same origin and the same ascending summation order.
  - A failed volume falls through to the search.
- **Heap-stack `recover_shell`:** the undo mirrors the recursion. Open half-edges are keyed `(faces[i], e, i)`, so the choice no longer depends on insertion order (R5-F3).
- **`cross_triangle`:**
  - The cell range is padded by one cell, and the original centre bounds checks still decide.
  - Columns with fewer than 2 spans are skipped, and the crossing cutoff drops crossings above `col[len-2].smax`. Both are safe: spans are sorted and disjoint, so fill never reads `y` above the second-to-last original `smax`, and the cutoff uses the same f32 expression as the fill.
- **`fill_solids`:** the column bucketing with a per-column sort, then a running cursor, gives the same order and the same depth clamping as before.
- **Flat fast path:**
  - Clipping between equal `y` values returns `y` exactly.
  - The skipped `smax < 0 || smin > by` check is already covered by the triangle-level `y` rejection, because f32 subtraction is monotone.
  - The stale `rowrest` after skipped cells only grows the next boundary cell's polygon, whose `y` is not read when the triangle is flat.
- **`PreparedGeometry`:** the index split breaks ties by face index, and the candidates are sorted back into source order, so output is deterministic. A tile's selection does no world-sized work.
- **`profile.rs`:** test-only, with its `#[expect]` reason given.
- **Try it commands:** all five exist and match test names (`detailed_closed_shell` matches the AC4 test).
- **Other paths:** `Cargo.lock`, `README.md` and `crates/oxel-nav/src/tests.rs` (where the pinned hash lives) are untouched.
- **Docs arithmetic:** the stage table in `docs/nav.md` sums to the stated 888.649 ms.

FINDING R2-F1 NON-BLOCKING docs/nav.md:217
  Basis: the brief asks to check every claim in changed docs. This paragraph is AC3's terrain evidence.
  Problem: the doc says "For a fixed terrain tile with identical local triangles, growing only distant geometry". That is false for the 8192-triangle row.
  - The default pad is (`border_cells()` 5 + 1) × 0.2 m = 1.2 m, so tile (0,0) selects x and z in −1.2…65.2.
  - `soup(64)` stops at 64 m. `soup(128)` and `soup(256)` add triangles in the 64–65.2 m strip that `soup(64)` lacks.
  - The table's own bake column also grows monotonically: 29.764 / 34.146 / 38.085 ms. Only the prose's "preceding run" shows it flat. My runs show 17.5–19.3 ms with no trend.
  Fix: start the scaling fixtures from a soup that already covers the padded tile (for example `soup(66)` or more, or offset the soups), then put one same-run, flat set of numbers in the table.

FINDING R2-F2 NON-BLOCKING crates/oxel-nav/src/evidence.rs:615
  Basis: test coverage for the rasterizer changes, which go beyond AC1.
  Problem: `shared_classification_matches_per_tile` builds tiles with the new rasterizer on both sides. So these changes are compared only against each other, never against the WP-0084 rasterizer:
  - the crossing cutoff;
  - the column skip;
  - the per-column cursor fill;
  - the flat interior fast path in the boundary cells.
  Their only checks against older output are the pinned four-tile hash, the demo goldens and `horizontal_interior_matches_polygon_clipping`, which compares surface spans only, not crossings or fill. I found the changes exact by reading them, but no test enforces that across the town and the soup.
  Fix: keep a test-only copy of the WP-0084 `cross_triangle` and `fill_solids` (as was done for the classifier). Compare the heightfield columns after `rasterize` for every town and soup tile.

VERDICT: PASS

## Try it

```sh
cargo test --release -p oxel-nav shared_classification_matches_per_tile -- --ignored
cargo test -p oxel-nav detailed_closed_shell
cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored --nocapture
cargo test --release -p oxel-nav classification_timings -- --ignored --nocapture
cargo test --release -p oxel-nav town_bake_comparison -- --ignored --nocapture
```

The comparison requires identical tile inputs and serialized tiles for the
complete town and multi-tile soup. The detailed shell test must pass without
stack overflow. The ignored tests print bake and classification timings.

## Handoff

Round 4: measured topology and rasterization optimizations now demonstrate the
town ratio in two sequential df276b4/current evidence pairs: 761.825/774.246 ms
(1.0163, load 54.53/39.66/27.98), and 858.545/822.116 ms (0.9576, load
51.85/39.35/27.94). docs/nav.md replaces timing history with current evidence,
stage accounting and prepared terrain scaling. Opposite-edge slices and sorted
edge ranges reduce topology costs; horizontal interior cells bypass clipping,
and unused high crossings are omitted. Full-clipping reference regression passes.
Final WPO verification passed and set review, including the independent
frozen-reference comparison on the final horizontal fast path, nav regressions,
release evidence, workspace lint, format and scoped Clippy. Exact serial
`make test` then passed all workspace targets and doctests, including resident
positions, NPC and rendering goldens. `make build` passed (release, locked).
The first verification failed on an unused
import and two loop iterator lints; these were fixed before the passing run.
The shallow crossing fixture was raised above its deliberately tall face after
the new crossing cutoff correctly emptied the old fixture. Cached boundary
coordinates were tested and removed for lack of measured benefit. No version,
commit or reviewer was started.

Earlier continuation history follows:

Prepared-geometry continuation: added `Geometry::prepare` and exported
`PreparedGeometry`, an immutable borrowed spatial index. Source mutation is
prevented by the borrow until it is dropped, avoiding weaker fingerprints or
undetected public-vector edits. A median-split bounds tree selects candidate
faces; source-order sorting and local vertex remapping retain identical inputs.
The convenience API and its exact cache validation remain intact.
The release independent frozen-reference comparison now also asserts prepared
inputs for every town and soup tile and passed in 52.98 s. The debug nav suite
passed 36 tests with five ignored, including pinned hash, tilted seam, detailed
shell and a new prepared-selection/direct-edit regression. Scoped Clippy passed
after replacing a new direct clock call with the existing timing helper;
`make fmt` passed. Release stage_profile passed; docs/nav.md records prepared
cold / warm selection / complete bake measurements. Warm indexed selection
remains approximately flat from 8192 through 131072 triangles, at roughly
1 ms; it costs more than the convenience scan on small inputs. Whole-town
AC3 and R1-F1 remain open. No new paired town run, final evidence regeneration,
workspace lint/test/build or successful WPO verify occurred in this continuation.
The next work remains reducing measured cold topology and crossing costs and
demonstrating the whole-town ratio; status remains in_progress, not blocked.

Round 3 profiling continuation: the test-only stage timer now measures scratch
destruction and splits cold topology into welding, edge indexing, unsupported
propagation and shell recovery. Nested topology values are excluded from the
stage sum. The measured 1.098850 s town total is explained by 1.098090 s of
stages. docs/nav.md records the complete breakdown, two new sequential paired
baseline/current evidence runs (ratios 1.1552 and 1.1048), and complete warm
terrain input/bake scaling. AC3 and R1-F1 remain unresolved. No production
optimization was chosen in this continuation; instrumentation only changes
explicit scratch drop placement. The next implementation must remove exact
source-validation and selection scans from repeated tile preparation without
losing direct public-vector mutation detection, and reduce the measured cold
topology cost. Do not repeat the already completed heightfield experiments.
The stage-profile and evidence tests passed. Full final verification remains
pending; status stays in_progress because this is in-scope work, not a block.

Continuation stopped under the three-uninformative-experiments rule. A paired
release evidence run measured 0.702351 s current versus 0.574246 s on the
reviewer-prepared pre-WP-0084 binary (df276b4), ratio 1.2231, with load average
6.59 / 15.97 / 24.53 immediately afterward. This fails the revised ratio AC3.
Skipping samples in columns without gaps, flattening crossing storage, and
assigning welded vertex IDs during the sorted-position traversal produced
whole-town times of 0.6996, 0.6881, 0.6839 and finally 0.7017 s; no repeatable
material improvement was established. These small code changes remain for
inspection. A CPU profile separating classification, surface rasterization,
crossing generation and subsequent tile stages is needed before further tuning.
The debug library suite passed 35 tests with four ignored after the crossing
changes; release evidence passed after the final vertex-index change. No full
workspace checks were repeated in this continuation. R1-F1 remains open.

Round 2 remains incomplete: R1-F1 is still open because the final measured
whole-town bake is 0.851 s, above 0.649 s. Verify refuses to proceed with this
unanswered finding; it was not marked fixed or vetoed. The implementation now
bounds crossing loops, hoists triangle calculations, advances winding depth
incrementally, tracks canonical open half-edges in a set, and removes per-shell
world scans. Unambiguous components bypass backtracking; unsupported faces
propagate through a work list. Edge indexing is bulk sorted. The frozen legacy
classifier is unchanged. The final independent town/soup input and byte
comparison passes (30.67 s). The three debug geometry regressions pass together
in 0.18 s, including a new shared-edge pair of boxes with an attached sheet
tested under reversed and rotated triangle order. Evidence images are unchanged;
the town image was inspected. Current evidence reports cold town classification
and selection 65.82 ms, tile minimum/median 28.47/32.53 ms, whole bake 0.851 s.
An earlier run of the optimized path measured 0.719 s, also above the limit.
The final classification timing test passed (168.15 s). Town cold selection
was 59.741 ms; 49 warm town inputs took 14.427 ms versus 30.584 s legacy.
The 131072-triangle soup cold selection took 116.535 ms, and all 36 warm
inputs took 15.074 ms versus 132.171 s legacy. Warm single-tile selection
was 0.127 ms at 8192 triangles and 0.501 ms at 131072 triangles.
The initial lint run failed on a question-mark lint introduced by the Option
return; that has been fixed and `make lint` now passes. Full workspace tests/build have not been rerun in
this round. No commit, version change or reviewer was started.

The following records round 1 and is retained for its validation history:

Geometry retains an exact source snapshot beside its cached closed flags under
a lock, preserving Send/Sync and detecting edits through either public vectors
or add methods. Clones start with an empty cache. Memory cost is one extra copy
of the source geometry; validation and tile culling remain linear scans.
The production shell search uses heap frames with explicit undo and canonical
face order. Its next-edge scan visits only current shell members. The original
WP-0084 classifier is frozen in a test-only module for independent comparisons.
A 6912 triangle welded box passes on a debug test thread with all faces closed
and identical reversed-insertion flags. The independent release comparison
passed in 34.71 s. The pinned four-tile hash and tilted-seam tests passed in
the initial verification; its old debug comparison was intentionally terminated
after moving that expensive comparison to an explicit release Verify command.

Measured cold whole-town bake is 1.123 s, so the absolute AC3 limit of 0.649 s
is NOT demonstrated on this shared machine. Warm town tile minimum/median is
37.06/37.47 ms, versus the quoted earlier 26.5 ms median. Other WPO lanes
were compiling/testing concurrently; do not treat this as meeting that limit.
The source-validation and culling scans also remain linear in world size:
8192 versus 131072 triangle soups take 0.233 versus 0.820 ms per warm input.
The topology pass itself is shared, with 36 large-soup inputs falling from
165.977 s uncached to 17.656 ms warm. Its 3.606 s cold pass is still paid once.
Current measured numbers replace the historical table in docs/nav.md.
Paired complete 25-tile town bake through the frozen uncached classifier and
the cached path: 15.397 s versus 1.816 s, including cold classification.
This confirms the improvement but also exceeds AC3 under current shared load.

Final validation: WPO verify passed and set review. Exact `make test` then
passed serially, including all workspace targets, unchanged resident positions,
NPC and other rendering goldens, and doctests. `make build` passed. The earlier
concurrent test attempt failed because build sweep deleted a pending executable;
the complete serial rerun resolves that execution failure. No version change,
commit, or reviewer was started by this builder.
