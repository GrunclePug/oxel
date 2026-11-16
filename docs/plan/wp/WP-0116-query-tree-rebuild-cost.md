---
id: WP-0116
title: Measure and bound the collision query tree rebuild when colliders move
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0115]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/**, docs/stair-save-determinism.md, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
Moving colliders (doors, hostiles) cost a measured, bounded amount of simulation time per tick, and save continuation stays exact.

## Context
- Non-blocking finding R1-F1 from WP-0115's review (2026-11-16). Read WP-0115's Handoff and `docs/stair-save-determinism.md` first.
- WP-0115 made scene queries use a query tree built from the current enabled collider bounds in insertion order. It rebuilds the whole tree after any geometry change (`crates/oxel-physics/src/lib.rs`, `Physics::step` and `rebuild_queries`). In the demo, a geometry change can happen about once per hostile per tick, and every tick while a door swings. Nobody has measured the cost.
- It matters for:
  - games with many moving bodies (one game using the engine has seven walking humanoids plus doors);
  - the island tour's frame budget (SPEC 2, and WP-0061's 40 ms lavapipe target).
- **If the cost matters, a likely fix:** keep a static tree that rebuilds only when static geometry changes, plus a small moving-collider set that is queried by brute force or a tiny rebuilt tree. Merge the results in a fixed, deterministic order so traversal order still depends only on saved state, as WP-0115 requires.

## Deliverables
- Measured rebuild cost in the demo's worst cases, recorded in `docs/performance.md`; a bounded design if needed, with exact save continuation kept.

## Steps
- [ ] Measure the simulation tick time with and without moving colliders: a door swinging, and the island tour with hostiles. Use `make profile` and a focused benchmark of `rebuild_queries` at realistic collider counts, and record the numbers.
- [ ] If the rebuild costs more than 0.25 ms per tick in the worst case on this machine (release build), split static and moving colliders as described in Context, keeping a deterministic order.
- [ ] Re-run WP-0115's physics and demo continuation fixtures and the stairs and grounding tests; record the new numbers.

## Acceptance criteria
1. `docs/performance.md` records the measured query-tree cost per tick for the door-swing and hostile cases, before and after any change.
2. The worst-case cost is at most 0.25 ms per simulation tick (release build, this machine), or the measurements show it already was.
3. WP-0115's save-continuation fixtures still pass byte-identically, and no dump or golden changes.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing Rapier's own broad phase for the physics pipeline; render-side costs.

## Progress log

## Review

## Try it

## Handoff
