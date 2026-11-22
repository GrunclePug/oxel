---
id: WP-0144
title: Keep underwater fog constant per texel, and gate WP-0141's contact fill and backdrop
milestone: M5
lane: water
status: todo
depends_on: [WP-0143]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-app/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Close WP-0141's review findings before W6 builds on the underwater fog. Fog stays constant per texel (SPEC 7.6) while keeping the extinction fix. The head-contact fill and backdrop don't change frames they shouldn't.

## Context
- **Read first:** WP-0141's Review and Handoff, SPEC 7.6 and 7.11, and `docs/look/water.md`.
- **R1-F2.** WP-0141 fixed direct underwater extinction (a 2.41 m hit was fogged as if 6.21 m away) by using each pixel's own hit distance. Fog now varies across a texel, against SPEC 7.6.
  - **Fix:** keep the texel centre, and clamp its distance to within one texel's world footprint of the hit. The spec stays as it is. The coordinator kept SPEC 7.6 rather than amending it, because constant per-texel shading is part of pixel stability.
  - **Test:** the extinction case stays fixed, and fog is constant across each texel. Measure it on the demo lake, and also with strong absorption.
- **R1-F1.** The terrain-layer fill can make the bank's rim inside Snell's window more opaque. With any model in the view, partly covered pixels get coverage `c·(2-c)` instead of `c`.
  - **Fix:** run the fill only when `hit.occluded` is set, or add only the extra coverage.
  - **Test:** the same upward view with and without a model that doesn't cover the bank. It must fail on the current code.
- **Seen in a game on 0.148.0 (RTX 4080, 1x and 2x).** Looking up at 40 degrees with a figure in view, a dark area now cuts Snell's window along a straight diagonal: from the frame's top-left corner to about a third of the way across. At 0.145.0 the window's edge was a clean arc. This is likely R1-F1.
  - The R1-F1 fixture must include a figure in view.
  - Add a test that the window's edge stays a smooth arc, with no straight cut, with and without the figure.
- **R1-F3.** `backdrop` depends on the camera pointing up and on a model being drawn, so the reflection at the head contact can pop when pitch crosses 0 degrees or a model enters or leaves the view.
  - **Fix:** gate it on the eye being under or near water.
  - **Test:** frames at pitch ±1 degree, and with a model entering the view, show no pop.
- **From WP-0143's second review:**
  - **R2-F1.** Models under the waterline (rocks, logs, a wading figure's legs) still get the dry shadow filter. They keep the old hard edge while the bed around them is smooth. Give them the bed filter if that's simple; otherwise state in SPEC that models always use the dry filter.
  - **R2-F2.** Where dry ground meets a bed below sea level, the blend between the two filters passes through a one-quad strip of the ordinary water filter at the waterline. Render that strip at 1x and 2x, and smooth it if it shows.
- **Policy.** Lavapipe is for correctness: goldens, dumps and replays. Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget). The demo is authored independently.

## Deliverables
- **Fixes:** R1-F1, R1-F2 and R1-F3, each with a test that fails on the current code.
- **Unchanged guarantees:** WP-0141's head-contact, extinction and phase-sweep tests still pass.

## Steps
- [ ] Reproduce each finding with a test.
- [ ] Fix each one.
- [ ] Look at the frames at 1x and 2x, then run format, lint and workspace tests.

## Acceptance criteria
1. Underwater fog is constant across each texel. The 6.21 m against 2.41 m extinction case stays fixed, with strong absorption included (test).
2. A model that doesn't cover the bank leaves the rim inside Snell's window unchanged, and with a figure in view at 40 degrees the window's edge stays a smooth arc with no straight cut (tests that fail on 0.148.0).
3. The head-contact reflection doesn't pop across pitch 0 degrees or when a model enters the view (test).
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6.
- WP-0143's shadow work.

## Progress log

## Review

## Try it

## Handoff
