---
id: WP-0136
title: Close W2's last gaps: lake-shore crests, crests at banks and figures, and calm-water bands
milestone: M5
lane: water
status: todo
depends_on: [WP-0135]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Finish W2's surface before the owner judges it in play and W5 starts. Waves never show over dry lake shores. Crests stay visible where they meet banks and figures. No distance band switches hard on calm or wavy water.

## Context
- **Read first:** WP-0135's Review and Handoff (the dry-bank guard, the distance-band filtering, the `bend-channel` and raised-bank fixtures), SPEC 7.11 and `docs/look/water.md`.
- **The review's findings, all to fix here:**
  - **R1-F1, lakes are unguarded:** the dry-bank guard runs only on river fragments. A lake's surface also extends under its banks and has 0.065 m waves, so a nearly level lake shore can show crests over dry ground.
    - Apply the guard to lakes, and the sea if it applies.
    - Add lake-shore cases to the dry-bank probe.
  - **R1-F2, the guard flattens crests:** it tests against the base triangle's plane extended without limit, and discards a crest whenever the opaque hit behind it is above that plane. That flattens crests where they really sit in front of a surface: a far bank at a grazing angle, or a figure's legs in shallow water.
    - Discard only where the terrain under the fragment is above the drawn surface.
    - Add a fixture with a figure standing in shallow water, and a far bank at a grazing angle, both with waves. The crest outline must stay visible against legs and bank.
  - **R1-F3, calm water still has the arc seam:**
    - **The cause:** calm water keeps the old hard switch between distance levels (nearest-texel snapping when there are no waves).
    - **The test gap:** other per-band terms have no image probe: snap weight, caustic detail and sky blur.
    - **The fix:** make every distance-band transition continuous on calm water as well as wavy water. Add a radial brightness-step probe on `bend-channel` and a calm-lake view, at all wave ticks and both scales.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - Renders must be deterministic, so fresh-process captures and in-test captures must match. If they don't, find out why rather than refreshing references.
  - The demo is authored independently.

## Deliverables
- **Lakes:** the dry-bank guard applied to them, with lake-shore probe cases.
- **The guard:** a terrain-based test, so crests stay visible against legs and far banks, with fixtures.
- **Calm water:** continuous distance bands, with the radial step probe on calm and wavy water.
- **Captures:** new and changed fixtures at 1x and 2x, as lavapipe goldens and RTX 4080 captures.

## Steps
- [ ] Reproduce R1-F1 on a lake shore, R1-F2 against a figure in shallows and a grazing far bank, and the calm-water arc seam, at 1x and 2x.
- [ ] Fix each at its cause, and add the probes and fixtures.
- [ ] Look at every frame yourself. Record any RTX 4080 cost change. Run format, lint and workspace tests.

## Acceptance criteria
1. No wave crest or foam over dry ground on river or lake shores, at any tested phase (test).
2. Crest outlines stay visible against a figure's legs in shallow water and against a grazing far bank (test or measured probe).
3. No brightness step across distance bands on calm or wavy water, on `bend-channel` and a calm lake, at both scales (test).
4. Changed goldens and dumps are named and explained, and the W1, W2, WP-0131 and WP-0135 tests pass.
5. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W3 reflections.
- W4 crest and object foam.
- W5 and W6.

## Progress log

## Review

## Try it

## Handoff
