---
id: WP-0109
title: Rename the water-body ID, validate fishing saves, and draw a steady line
milestone: M4
lane: skills
status: todo
depends_on: [WP-0102]
builder: code
reviewer: review
owns: [crates/oxel-core/src/fishing.rs, crates/oxel-core/src/water.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/fishing*, crates/oxel-render/src/bobber.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/tests/fishing*, games/demo/src/fishing.rs, games/demo/tests/fishing*, games/demo/tests/golden/fishing-*, SPEC.md, docs/fishing.md]
delegate: none
mode: single
skills: []
---

## Goal
Fishing's public API has unambiguous names, a bad save can't crash it, and the line and bobber look steady on the pixel canvas.

## Context
- Follows WP-0102 (fishing building blocks), whose review passed with these non-blocking findings. A game is about to build on this API, so the rename goes first.
- **R1-F4, name clash (`crates/oxel-core/src/fishing.rs`, around 10):** `oxel_core::fishing::BodyId(u64)` names a water body, while `oxel_asset::BodyId(u32)` already names a skinned body (used by `Skinned::body`). Rename it to `WaterBodyId` everywhere (core, demo, docs, SPEC).
- **R1-F5, panics on a bad save (around 53):** `CatchTable`, `Timing` and `FishingLine` derive `Deserialize` and skip their constructors' checks: a save with `total: 0` panics in `Rng::below(0)`, and one in Reeling with `caught: None` panics at an `expect`. A panic means a bug, never bad input: deserialize through `#[serde(try_from = ...)]` (or equivalent) so a loaded value is re-validated and a bad one fails the load with an error, with tests.
- **R1-F7, steady drawing (`crates/oxel-render/src/bobber.rs`, around 13; SPEC 8):** the line is a 2 mm cuboid, far thinner than a pixel at 384x216, so it rasterizes dotted and will likely flicker as the camera moves. Size it to about a pixel at its distance (or draw it as a line), and interpolate the bobber between the previous and current snapshots like other keyed things, so it doesn't jump once per tick while casting and reeling. Check crawl on a short camera turn with a line out, and update the golden (inspect it).
- **R1-F3, SPEC 5.7:** add `pub bobbers: Vec<Bobber>` to the 5.7 `Snapshot` listing, and say how bobbers are interpolated (after R1-F7).
- **R1-F6, demo dumps (`games/demo/src/fishing.rs`, around 121):** dumps are built from a fresh `Sim::new(101)`, so every header says `tick: 0` while the scenario runs to 29, and the demo's SaveLoad step is a RON round trip of `State` rather than `save::write`/`save::restore`. Set the dump tick from the scenario's tick, and use the real save path in the demo's SaveLoad step.

## Deliverables
- The rename, validated deserialization, a pixel-wide interpolated line and bobber, SPEC 5.7, corrected demo dumps.

## Steps
- [ ] Rename to `WaterBodyId`.
- [ ] Validated deserialization with failing-save tests.
- [ ] Line thickness and bobber interpolation; crawl check; golden.
- [ ] SPEC 5.7; demo dump ticks and real save path.

## Acceptance criteria
1. No public `BodyId` remains in `oxel_core::fishing`; `WaterBodyId` is used throughout.
2. Loading a save with an invalid catch table or an inconsistent line state fails with an error, never a panic (tests).
3. The line renders unbroken at native resolution in the golden (inspected), the bobber is interpolated between ticks, and a short camera turn with a line out stays within SPEC 8.6's crawl targets.
4. SPEC 5.7 lists `bobbers`; demo dumps carry the scenario tick and the demo saves through `save::write`/`save::restore`. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- New fishing behaviour.

## Progress log

## Review

## Try it

## Handoff
