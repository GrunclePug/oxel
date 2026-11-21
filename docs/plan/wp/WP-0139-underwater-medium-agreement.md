---
id: WP-0139
title: Make the camera's medium agree with the drawn surface just under the waves
milestone: M5
lane: water
status: todo
depends_on: [WP-0137]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Just under a wavy surface, the frame never shows a below-water ceiling over an above-water floor. Every pixel's direct view and the surface pass agree on which medium the camera looks through. Where the drawn surface really crosses the near plane, the frame shows a waterline along it, with each side in its own medium. This is a follow-up to W5 (WP-0133).

## Context
- **Read first:** WP-0133's Handoff and Review (the near-plane map from the displaced draw triangles, the optical split, SPEC 5.17's visual split against base-height queries), SPEC 7.11 and `docs/look/water.md`.
- **What a game sees on 0.143.0** (RTX 4080, 1x and 2x):
  - **The setup:** a camera about 8 cm under the base surface of a lake with default chop, level, with a shadowed point light under the water.
  - **The upper half is right:** total internal reflection of the bed and her inverted body.
  - **The lower half renders as if in air:**
    - the bed is perfectly clear, with no underwater fog or scatter;
    - bright patches lie on the bed;
    - a pale sky-coloured band runs along the horizon;
    - her shirt is washed out.
  - **On 0.142.0** the direct view was murky, as expected under water.
- **Likely cause:** the composite decides the camera's medium from `visual_height` at the camera's xz. A trough there drops below the camera, so the direct view counts as in air, while the surface pass still draws the surface from below across the frame. Confirm or replace this by measurement.
- **What's required:**
  - The direct view's medium and the surface pass agree per pixel, at every wave phase.
  - A camera between a trough and the base level either sees one consistent medium, or a real waterline where the drawn surface crosses the near plane.
  - Never a ceiling from below over a floor in air.
- **Smaller issue:** looking up at about 40 degrees, thin vertical light streaks rise from a swimmer's head where it meets the surface, at 2x. Find their cause, for example the lateral reflection search or the trace around an occluder at the surface, and fix it.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
- **The medium fix:** the cause found and fixed, with the cause named in the Handoff.
- **The waterline fixture:** a camera 5 to 10 cm under the base surface, with chop amplitude larger than that depth, level, over several wave phases, with a shadowed point light under the water and a figure. At 1x and 2x: lavapipe goldens and RTX 4080 captures.
- **The medium test:** per pixel, the direct view and the surface pass agree on the medium across the phases.
- **The head streaks:** a fixture looking up at about 40 degrees with a head at the surface, and the cause found and fixed.

## Steps
- [ ] Reproduce both at 1x and 2x and find each cause.
- [ ] Fix them, and add the fixtures and tests.
- [ ] Look at every frame yourself, then run format, lint and workspace tests.

## Acceptance criteria
1. Across the wave phases of the new fixture, no pixel's direct view uses the air medium while the surface above it is drawn from below, or the reverse (test). Where the surface crosses the near plane, there is one waterline.
2. No light streaks rise from the head at the surface at 1x or 2x (test or measured probe).
3. W5's fixtures and tests still pass, and changed goldens are named and explained.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6 atmosphere.
- W3 look from above.

## Progress log

## Review

## Try it

## Handoff
