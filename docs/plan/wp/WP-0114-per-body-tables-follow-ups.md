---
id: WP-0114
title: Share the stair motion table across bodies and close the legacy grounding test gaps
milestone: M4
lane: bodies
status: todo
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

## Deliverables
- `STAIR_MOTION` generated once; stronger body-table test; two save-continuation fixtures; final legacy-grounding record.

## Steps
- [ ] Generate `STAIR_MOTION` once at the root and point each body's `STAIRS` at it; measure the generated size before and after for one body and for seven.
- [ ] Make the body-table test assert per-body differences.
- [ ] Add the numeric-mode mid-transition save fixture (yard or slope) and the old gallery save fixture, each continuing identically after reload.
- [ ] Rewrite `docs/legacy-grounding.md` and update `docs/sole-bake.md`; run format, lint and workspace tests.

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

## Review

## Try it

## Handoff
