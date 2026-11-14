---
id: WP-0096
title: Prove the faster navmesh rasterizer exact and re-measure terrain scaling
milestone: M4
lane: nav
status: todo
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
- [ ] Test-only WP-0084 rasterizer copy; per-tile column comparison over the town and the soups.
- [ ] Scaling fixtures that keep the tile's local triangles fixed; re-measure; update `docs/nav.md`.

## Acceptance criteria
1. A test compares, for every town and terrain-soup tile, the heightfield columns after `rasterize` from the current code and from the test-only WP-0084 copy, and requires them identical.
2. `docs/nav.md`'s scaling table uses fixtures whose padded tile triangles are identical across rows (a test checks it), with one same-run set of numbers and the load average; per-tile bake time does not rise with distant geometry beyond measurement noise (state it).
3. The pinned four-tile navmesh hash and all existing navigation tests are unchanged. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored
make lint
make test
```

## Out of scope
- Further optimization or behaviour changes.

## Progress log

## Review

## Try it

## Handoff
