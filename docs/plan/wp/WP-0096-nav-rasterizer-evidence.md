---
id: WP-0096
title: Prove the faster navmesh rasterizer exact and re-measure terrain scaling
milestone: M4
lane: nav
status: done
depends_on: [WP-0085]
builder: code
reviewer: review
owns: [crates/oxel-nav/src/**, crates/oxel-nav/tests/**, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
The rasterizer changes WP-0085 made for speed are proven byte-exact against WP-0084's rasterizer on every town and terrain-soup tile, and `docs/nav.md`'s terrain scaling evidence measures what it claims.

## Context
- Follows WP-0085 (classify closed navigation geometry once). Its final review left two non-blocking findings.
- **R2-F2, coverage (`crates/oxel-nav/src/evidence.rs`, around 615).** `shared_classification_matches_per_tile` builds tiles with the new rasterizer on both sides, so the crossing cutoff, the column skip, the per-column cursor fill and the flat-interior fast path in boundary cells are compared only with themselves. Their checks against older output are the pinned four-tile hash, the demo goldens and `horizontal_interior_matches_polygon_clipping` (surface spans only). Keep a test-only copy of WP-0084's `cross_triangle` and `fill_solids` (as WP-0085 did for the classifier) and compare the heightfield columns after `rasterize` for every town and soup tile.
- **R2-F1, evidence (`docs/nav.md`, around 217).** The scaling paragraph claims "a fixed terrain tile with identical local triangles, growing only distant geometry", but with the default pad ((5 + 1) x 0.2 m = 1.2 m) tile (0,0) selects x and z in -1.2..65.2, and `soup(64)` stops at 64 m, so `soup(128)` and `soup(256)` add triangles in the tile's own strip. The table's bake column also rises (29.764 / 34.146 / 38.085 ms). Start the fixtures from a soup that already covers the padded tile (for example `soup(66)` or larger, or offset the soups), then put one same-run set of numbers in the table, with the load average.

## Deliverables
- The old-rasterizer comparison test and corrected scaling evidence.

## Steps
- [x] Test-only WP-0084 rasterizer copy; per-tile column comparison over the town and the soups.
- [x] Scaling fixtures that keep the tile's local triangles fixed; re-measure; update `docs/nav.md`.

## Acceptance criteria
1. A test compares, for every town and terrain-soup tile, the heightfield columns after `rasterize` from the current code and from the test-only WP-0084 copy, and requires them identical.
2. `docs/nav.md`'s scaling table uses fixtures whose padded tile triangles are identical across rows (a test checks it), with one same-run set of numbers and the load average; per-tile bake time does not rise with distant geometry beyond measurement noise (state it).
3. The pinned four-tile navmesh hash and all existing navigation tests are unchanged. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
cargo test --release -p oxel-nav --lib evidence::rasterizer_matches_wp0084_every_tile -- --ignored
cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored
make lint
make test
```

## Out of scope
- Further optimization or behaviour changes.

## Progress log
- 2026-11-15 06:27 [runner] round 1 started for builder code
- 2026-11-15 06:29 [builder gpt-sol-medium] Added frozen f896350 rasterizer and all-tile town plus soup column comparisons; added identical padded-input assertion and same-run scaling harness; release compilation underway
- 2026-11-15 06:30 [builder gpt-sol-medium] Frozen WP-0084 comparison passed every town and soup tile; pinned production behavior unchanged
- 2026-11-15 06:30 [builder gpt-sol-medium] Identical padded-input test passed; recorded same-run scaling medians and load averages in docs/nav.md; Try it and Handoff complete
- 2026-11-15 06:32 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 06:32 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 06:32 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 06:35 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 06:35 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 06:35)
RULING: none (the ledger has no open findings).

FINDING R1-F1 NON-BLOCKING crates/oxel-nav/src/evidence.rs:690
  Basis: Coverage. Every soup is flat (y = 0) and has no closed faces, and the town has only horizontal floors and vertical walls. So the frozen-reference comparison never rasterizes a sloped triangle through the boundary-cell clipping path with a non-horizontal normal. It also never compares crossing output against sloped closed shells such as the overlapping roofs from WP-0084.
  Problem: A divergence between the old and new code on sloped surfaces, or on shallow closed shells, would still pass this test. The other soup fixtures in the file (`soup(64)` at evidence.rs:501, `soup(65)` at :457 and `soup(17)` at :475) are also left out. They are flat, so this barely matters.
  Fix: Add `crate::heightfield::tests::roofs(false)` and `roofs(true)` to the fixture list, plus a tilted soup (for example y = 0.3·x). Optionally assert that at least one column is non-empty, so the test cannot pass on two empty fields.

FINDING R1-F2 NON-BLOCKING crates/oxel-nav/src/evidence.rs:426
  Basis: Evidence consistency. `stage_profile` still loops over `soup` sides `[64, 128, 256]` for its prepared-soup scaling lines. That is the fixture R2-F1 identified as changing the padded tile's local triangles. `docs/nav.md:229` tells readers to run `stage_profile`.
  Problem: Anyone who runs the documented `stage_profile` command still gets soup scaling lines whose tile (0, 0) input changes across rows. Those lines can contradict the corrected table.
  Fix: Use `SCALING_SIDES` there too, or drop the soup loop from `stage_profile` now that `scaling_timings` covers it.

FINDING R1-F3 NON-BLOCKING docs/nav.md:283
  Basis: Accuracy of the evidence wording. `/proc/loadavg` refreshes about every 5 s, and `scaling_timings` finishes in about 2.2 s (my run: 2.24 s, with the same load triple before and after). The before and after readings are therefore usually one sample.
  Problem: "both before and after this run" suggests the load was steady for the whole run. It shows only that the run fit inside one load-average sample.
  Fix: Say it as "load average 19.70 / 8.85 / 4.06 at the time of the run".

Checked and found nothing wrong:
- **Reference copy:** `heightfield_reference.rs` matches `git show f896350:crates/oxel-nav/src/heightfield.rs` exactly, apart from the doc comment and the removed `filter`, `is_ledge` and tests. f896350 is the last WP-0084 change to `heightfield.rs`; the next is WP-0085's b3ba923. The copy is compiled only inside the test module.
- **The comparison:** it compares every field of `Span` (`smin`, `smax`, `area`) on every column of every `g.tiles()` coordinate (padding tiles included) for `town(5, 3)` and `soup` sides 66, 128 and 256, after `rasterize` and before filtering. This meets AC1.
- **Padded tile:** with pad = 1.2 m, `soup(66)` covers through 65.2 m. `scaling_padded_tile_input_is_identical` compares the whole `TileInput` with `assert_eq!`, so vertices, triangles and closed-face flags are all checked. The table's 8712 triangles is 66² × 2. `time(3)` and `time(31)` return the median (`times[runs/2]`). This meets AC2.
- **My runs:**
  - `rasterizer_matches_wp0084_every_tile` passed in 1.51 s.
  - `scaling_padded_tile_input_is_identical` passed.
  - `scaling_timings` gave bake medians of 19.11 / 17.85 / 17.51 ms (load 8.26 / 11.12 / 6.69). That agrees with the documented 18.99 / 18.03 / 18.04 ms: flat as the world grows.
  - `cargo clippy -p oxel-nav --all-targets --locked -- -D warnings` is clean.
- **Production code:** no production file changed, so the pinned hash cannot move. The runner reports that `make lint` and `make test` passed; I did not re-run them.
- **Commands:** all three Try it commands exist and do what the WP file says they do.

VERDICT: PASS

## Try it

```sh
cargo test --release -p oxel-nav --lib evidence::rasterizer_matches_wp0084_every_tile -- --ignored
cargo test -p oxel-nav --lib evidence::scaling_padded_tile_input_is_identical
cargo test --release -p oxel-nav --lib evidence::scaling_timings -- --ignored --nocapture
```

The first two commands must pass. The last prints same-run preparation,
selection and bake medians with load averages; warm bakes should remain level
as distant geometry grows.

## Handoff

Added a test-only rasterizer frozen from WP-0084 commit f896350, including its
original surface clipping, crossing generation and winding fill. The comparison
checks every raw heightfield column before filtering for all tiles of the 5x5
town and soups of side 66, 128 and 256. Production code and pinned hashes are
unchanged. Corrected scaling fixtures assert identical padded tile input.
Recorded one release run in docs/nav.md: bake medians 18.992 / 18.025 / 18.040 ms,
load averages 19.70 / 8.85 / 4.06 before and after.
