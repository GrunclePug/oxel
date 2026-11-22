---
id: WP-0132
title: Bring the outdoor water scenes under the shimmer target and tidy W2's wave edges
milestone: M5
lane: water
status: todo
depends_on: [WP-0134]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
The demo's outdoor water scenes (lake shore and ocean horizon) meet SPEC 8.6's rotation shimmer target at 1x and 2x, with the waves on, and W2's wave surface has no untested or unfiltered edges left.

## Context
- **Read first:** WP-0130's Review and Handoff, SPEC 8 (8.6 in particular), `docs/stability.md` (the WP-0130 lake yaw section) and `docs/look/water.md`.
- **The measurement.** WP-0130 measured the lake-shore scene on the standard `yaw-slow` and `yaw-medium` paths against SPEC 8.6's 0.25% shimmer target.
  - **With the waves calm:** 0.3490% at 1x and 0.3121% at 2x.
  - **With the waves on:** 0.4103% at 1x and 0.3574% at 2x.
  - **What follows:** most of the excess predates the waves, from the shore, the terrain or the shallows, and the waves add about 0.05 to 0.06 percentage points. WP-0130's own bounds cover water pixels only.
- **What to do.**
  - Find which pixels and which surfaces carry the shimmer at the lake shore, for example terrain texels near the water, the shore foam, the shallows modulation, or the water's own detail.
  - Fix the causes so the full scene meets 0.25% at both scales, with the waves on.
  - Don't buy it by softening the look. SPEC 8 puts sharpness first: if the target truly can't be met without visible softening, measure the trade-off and report it instead of making it.
- **The ocean horizon is unmeasured.** The final review of WP-0130 found that its full-scene measurements cover only the lake-shore camera. The ocean horizon has only a water-only shimmer bound, about 15 times the outdoor target. Its full-scene tests are also ignored and assert nothing.
  - Measure the ocean horizon on the full scene too.
  - Make the full-scene water stability tests assert their bounds. If they stay ignored for run time, make them assert when run and add a make target.
- **Probe gaps from WP-0137's review:**
  - **R1-F1:** the straight-seam probe fails only above 7.5, while the scene's own steps reach 6.04, and the worst step always sits at the edge of the search range. Widen the range and set a bound with a clear margin.
  - **R1-F2:** the 2x calm-lake band keeps a 3.1 bound with no stated reason, and measures 3.06 with the bed removed. Find what makes it, then justify the bound or tighten it.
  - **R1-F4:** the reflection blend in `terrain.wgsl` doesn't match the proportional blend the docs describe. Make code and docs agree.
  - **R1-F5:** the beach dry-bank check at tick 60 has 10 shoreline pixels against a minimum of 8. Reframe the shot so the minimum has margin.
- **WP-0140 R1-F4:** apart from the foam, depth and absorption, and shadow modes, the `--water-debug` knockouts are only checked to change water pixels. Compare each one with an equivalent scene authored without that term.
- **From WP-0144's review:**
  - **R1-F1:** where the fog clamp engages (elongated or grazing texels), fog follows each pixel's own distance again. Add a probe on `lake-phase-sweep`, and a note in `docs/look/water.md`.
  - **R1-F3:** the terrain-layer copy now runs on every underwater frame. Profile `lake-bed` or `lake-under` on the RTX 4080, and record the result in `docs/performance.md`.
- **WP-0145 R1-F1:** add a unit test that the caster view labels terrain skirts and terrain correctly: `shadow_mesh(.., true)` and `shadow_mesh(.., false)` produce the same indices per mask.
- **Small W2 follow-ups from WP-0130's review:**
  - **R2-F1:** test `WaterBody::visual_height`, which later floating objects and the waterline will rely on, against the drawn surface.
  - **R2-F3:** measure whether river or lake geometry pops when the camera crosses a mesh tile, and fix it if it does.
  - **R2-F4:** filter lake and river crest harmonics by grid spacing, as the ocean now does.
- **Policy.** Lavapipe is for correctness: goldens, dumps and replays. Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget). The demo is authored independently.

## Deliverables
- **The lake shore and ocean horizon:** the cause of the shimmer in each, named per surface, and a fix that brings both full scenes under 0.25% at 1x and 2x with the waves on. Add both scenes to the stability tests, with asserted bounds.
- **The R2 items:** a `visual_height` test, a tile-crossing pop measurement (and fix if needed), and lake and river harmonic filtering.

## Steps
- [ ] Break the lake-shore shimmer down by surface at 1x and 2x, calm and with waves.
- [ ] Fix the causes and add the full-scene bound to the stability tests.
- [ ] Do the R2 follow-ups.
- [ ] Look at the frames on the RTX 4080 and lavapipe, then run format, lint and workspace tests.

## Acceptance criteria
1. The lake-shore and ocean-horizon scenes, with the waves on, each measure at most 0.25% shimmer on `yaw-slow` and `yaw-medium` at 1x and 2x, in tests that assert it. Alternatively, the Handoff shows by measurement that this would need visible softening, and states the trade-off.
2. `visual_height` is tested against the drawn surface. Lake and river harmonics are filtered by grid spacing, and tile-crossing pops are measured.
3. Changed goldens and dumps are named and explained, and the W1 and W2 tests pass.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W3 light and colour.
- W4 foam.
- W5 underside.
- Changing SPEC 8's targets.

## Progress log

## Review

## Try it

## Handoff
