---
id: WP-0085
title: Classify closed navigation geometry once, not once per tile
milestone: M4
lane: nav
status: todo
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

## Deliverables
- One classification per geometry (or per reaching component), tests that it matches the per-tile result, and current timings in `docs/nav.md`.

## Steps
- [ ] Measure the current per-tile and whole-bake cost (town, and a large terrain soup) as the baseline.
- [ ] Classify once (or per reaching component); prove identical tile inputs.
- [ ] Re-measure; update `docs/nav.md`'s timings table.

## Acceptance criteria
1. A test bakes every tile of the town and of a multi-tile terrain soup both ways (the WP-0084 classification per tile, and the new shared one) and requires identical tile inputs and identical navmesh bytes.
2. The pinned four-tile navmesh hash, WP-0084's regression tests (including the tilted seam case), the demo's resident positions and npc goldens are unchanged.
3. Release timings in `docs/nav.md`: the town's whole bake within 10% of the pre-WP-0084 0.59 s figure, and the terrain soup's per-tile cost no longer growing with the world's triangle count (state the numbers).
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored
make lint
make test
```

## Out of scope
- New navigation features; changing what the classification decides.

## Progress log

## Review

## Try it

## Handoff
