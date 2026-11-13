---
id: WP-0069
title: Give underwater views each body's own look and keep distant sea at chunk corners
milestone: M4
lane: app
status: todo
depends_on: [WP-0065]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-app/tests/**, games/demo/tests/**, games/demo/tests/golden/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
Diving into a body of water with its own look shows that look underwater, the distant sea never drops out near a chunk corner, a camera below sampled sea is always drawn as underwater, and the headless runner's own save and load path is tested with water.

## Context
- Follows WP-0065 (game water bodies and per-body `WaterLook`), whose reviews passed with four non-blocking findings. SPEC 5.7 (snapshots, water), 7 (water rendering).
- **Underwater look (R1-F2).** `crates/oxel-render/src/shaders/composite.wgsl` still uses the fixed underwater extinction `vec3(0.48, 0.095, 0.045)`, so diving into the demo island's brown river shows the sea's tint. Pass the absorption and scatter of the body containing the eye in `WaterFrame` and use them in the composite; bodies without a look keep today's defaults (existing goldens byte-identical).
- **Distant sea at chunk corners (R2-F1).** `replaces_patch` (`crates/oxel-render/src/water.rs`) tests a whole terrain patch against body bounds, ignoring the patch's quadrant mask and chunk residency. With the eye at a chunk corner (for example (63.9, 63.9) on the small island recipe), a level-2 parent drawing a quadrant outside the 3x3 residency can lose its sampled water when a body lies in an overlapping resident chunk, leaving a dry 64 x 64 m hole about 180 m out. Test per drawn quadrant and residency, and add a test with the eye at a chunk corner that fails before the fix.
- **Submersion with bodies present (R2-F2).** `crates/oxel-render/src/renderer.rs` disables the sampled-terrain submersion fallback for every `Some` water set (`underwater > 0.0 || exact.is_some()`). SPEC 5.7 says only an empty set removes it. Use the empty-set test, and add a test with a free camera below sampled sea outside the bodies' columns.
- **Runner load path (R1-F5).** The water test drives `SimRunner`, `Session::replay` and `Renderer::render` directly. Add a headless run through `oxel_app`'s runner with `--save-at` and `--load` beside a river, comparing PNG bytes with a straight run.

## Deliverables
- Per-body underwater extinction; quadrant-aware distant sea; the SPEC 5.7 submersion rule; a runner-level save/load water test; goldens where the river underwater view changes, each inspected.

## Steps
- [ ] Underwater look per body, defaults unchanged.
- [ ] Quadrant- and residency-aware patch replacement, chunk-corner test.
- [ ] Submersion fallback only for an empty set, free-camera test.
- [ ] Headless `--save-at` / `--load` water test.
- [ ] SPEC 5.7 and docs.

## Acceptance criteria
1. Under the river, the composite uses the river's look (a test or golden shows it); under the sea or a body without a look, output is byte-identical to before.
2. The chunk-corner test fails on the old code and passes; the island walk goldens are unchanged.
3. A camera below sampled sea with a non-empty body set renders underwater (tested).
4. A headless run saved and loaded beside a river gives the same PNG bytes as a straight run.
5. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-render
cargo test -p oxel-app --test water
```

## Out of scope
- New water features (waves, flow maps beyond WP-0065), any game's water.

## Progress log

## Review

## Try it

## Handoff
