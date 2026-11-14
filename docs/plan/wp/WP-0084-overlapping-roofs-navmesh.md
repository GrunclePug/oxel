---
id: WP-0084
title: Keep the floor walkable under overlapping roof pieces
milestone: M4
lane: nav
status: todo
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-nav/src/**, crates/oxel-nav/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A building whose roof pieces overlap (two roof slopes crossing at their eaves, a ridge cap over both slopes) bakes a navmesh whose floor stays walkable under the overlap, just as it does under a single roof.

## Context
- Reported on 2026-11-13 by a game baking a longhouse. Two roof pieces overlap at their eaves, and the bake marks a strip of the floor unwalkable across the whole room below the overlap, cutting the room in two. The floor plus the two roofs alone reproduce it. Two plain floor boxes that abut don't. The game works around it by leaving pieces wholly above 2 m out of its navigation input. That workaround drops real geometry, such as a loft or a gallery, so it should go once this is fixed.
- **Likely place:** `crates/oxel-nav/src/heightfield.rs`. `rasterize_tri` marks a span `solid_above` when a downward-facing triangle tops it, merging overlapping spans at about line 187, and `fill_solids` (line 77) joins each such span with the one above it, so closed geometry is solid inside. With two closed solids overlapping in one column, the downward faces and the spans' order can pair the wrong surfaces, so the fill can run down to the floor, or from the floor up to a roof. Find the actual cause with a failing test before changing anything. Fixes that help: decide solidity from enter and exit crossings along the column, which counts overlapping solids correctly; or keep each solid's own interval when spans merge.
- Merged solids must still not open walkable cracks (SPEC 5.6, building layout joins: "Overlapping solids rasterize into merged navigation spans; internal faces do not create walkable cracks"). Boxes, lintels and ceiling slabs must stay solid inside, and an underside must still block a character standing beneath anything lower than her height.
- Determinism: the bake's output for unchanged inputs must be byte-identical (no change to the demo's navmesh unless this bug affected it; if it did, say where in the Handoff).

## Deliverables
- The fix in `oxel-nav`, a unit test with a floor and two overlapping roof pieces, and a building-level test; a SPEC note if the solid-filling rule's wording changes.

## Steps
- [ ] Failing test: floor plus two overlapping sloped roof pieces, with the floor under the overlap unwalkable.
- [ ] Find the cause in span merging or `fill_solids`; fix it.
- [ ] Regression checks for closed boxes, lintels, ceiling slabs and joined solids; demo navmesh unchanged.

## Acceptance criteria
1. A test bakes a floor under two roof pieces that overlap at their eaves (sloped, both well above head height), and every floor cell under the overlap is walkable and connected to both halves of the room. It fails before the fix.
2. The same test with a third roof piece overlapping both, and with a loft floor between the roofs and the ground floor: both floors are walkable where open, and the loft's underside still blocks standing under it where it is low.
3. The existing heightfield and building navigation tests pass unchanged: closed boxes stay solid inside, joined overlapping solids leave no walkable cracks, and doorways still pass.
4. The demo's navmesh and NPC positions are unchanged (recorded resident positions, npc goldens).
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
make lint
make test
```

## Out of scope
- Any game's content; navmesh performance; new navigation features.

## Progress log

## Review

## Try it

## Handoff
