---
id: WP-0134
title: Underwater atmosphere: depth fog, god rays, seabed caustics and drifting particles
milestone: M5
lane: water
status: todo
depends_on: [WP-0146, WP-0149]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Being under water feels like being in water: light and colour grade with depth and distance, shafts of sunlight fall through the surface, caustics move on the bed, and particles drift. The quality reference is current large open-world games, at both 1x (384x216) and 2x (768x432). This is W6 of the water workstream, run straight after W5.

## Context
- **Reference images** are in `~/water-reference/`. `underwater.png` is the reference for this WP. Builders may look at them, but nothing from them may be committed or copied. The look stays pixel art: every effect is quantised to a world-anchored texel lattice and stable on the anchored canvas (SPEC 8). Nothing may smear pixels over time (no temporal effects).
- **Read first:**
  - WP-0133's Handoff, the view from below;
  - WP-0130's wave function and `visual_height`;
  - SPEC 5.17, 7.11 and 8;
  - `docs/look/water.md`, which covers the underwater atmosphere and caustics that exist today.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080, against SPEC 2's provisional budget: 4.0 ms CPU and 8.0 ms GPU per frame at p95 at 2x, presenting at 2560x1440.
  - Everything is deterministic: a function of simulation time, position and seeds, never of wall-clock time or render state fed back.
  - The demo is authored independently.

## Deliverables
1. **Depth fog grading.**
   - Colour and visibility grade with the light's path through the water: depth below the surface and distance from the camera, using each body's `WaterLook` (absorption, scattering).
   - Shallows read turquoise and depths read deep blue, shifting with time of day.
   - The step at the waterline split is continuous.
2. **God rays.**
   - Shafts of sunlight fall through the surface, shaped by W2's waves and moving with them.
   - Surface shadows and underwater geometry occlude them.
   - They fade with depth and distance, quantised to the lattice.
3. **Seabed caustics.**
   - Upgrade the existing caustics so they follow W2's actual surface: they move with the waves, scale with depth, and fade with depth and distance.
   - They fall only on the opaque scene, as WP-0129 arranged.
4. **Drifting particles.**
   - Sparse, texel-sized motes, seeded and world-anchored, carried by the current where there is one.
   - They are lit by the graded light and fade with distance.
   - They are deterministic for a given seed and time.
5. **Fixed frames in the demo**, at 1x and 2x, each as a short sequence where motion matters:
   - along the bed in shallow water;
   - looking up towards the sun;
   - deep water;
   - a river with current.

   Each frame gets lavapipe goldens and RTX 4080 captures through `make -C games/demo water-captures`. Look at every frame yourself, side by side with the reference.
6. **Stability and measurements.**
   - Extend the stability measurements to the underwater frames at 1x and 2x.
   - Record the RTX 4080 costs at 1x and 2x.
   - Update SPEC 7.11 and `docs/look/water.md`.

## Steps
- [ ] Grade the fog and colour by depth and distance from each body's look, continuous across the waterline.
- [ ] Add god rays and wave-driven caustics from W2's surface.
- [ ] Add seeded drifting particles.
- [ ] Add the fixed frames and sequences at 1x and 2x, with goldens and RTX 4080 captures. Iterate on the look against the reference.
- [ ] Measure stability and cost. Run format, lint and workspace tests.

## Acceptance criteria
1. The underwater frames show depth-graded colour and fog, god rays, wave-driven caustics on the bed, and drifting particles at 1x and 2x. All are quantised to the lattice, with no temporal smearing.
2. Every effect is deterministic: fresh runs on the same adapter are bitwise identical, and replays and dumps are unchanged unless named.
3. Stability bounds for the underwater frames are stated and tested, and the existing W1, W2 and W5 tests pass.
4. RTX 4080 costs at 1x and 2x are recorded within SPEC 2's provisional budget.
5. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W3's look from above.
- W4 foam.
- Audio.
- Physics changes.

## Progress log

## Review

## Try it

## Handoff
