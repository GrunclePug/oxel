---
id: WP-0133
title: The water surface from below: Snell's window, total internal reflection and a clean waterline
milestone: M5
lane: water
status: todo
depends_on: [WP-0136]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-physics/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Seen from under the water, the surface looks right. Looking up through Snell's window shows the world above, refracted. Outside the window, total internal reflection mirrors the underwater world. Both ripple with W2's waves. When the camera crosses or straddles the waterline, the frame splits cleanly along the drawn surface. The quality reference is current large open-world games, at both 1x (384x216) and 2x (768x432). This is W5 of the water workstream.

## Context
- **Why it comes before W3 and W4.** The owner moved it ahead of them: swimming just under the surface is a view players see constantly, and it is the worst thing on screen today. W6 (underwater atmosphere) follows it.
- **Reference images** are in `~/water-reference/`. `underwater.png` is the reference for this WP. Builders may look at them, but nothing from them may be committed or copied. The look stays pixel art: detail on a world-anchored texel lattice, stable on the anchored canvas (SPEC 8).
- **Read first:**
  - the Handoffs and Reviews of WP-0128 to WP-0131;
  - SPEC 5.17, 7.11 and 8;
  - `docs/look/water.md`;
  - `oxel_core`'s wave function, `WaterBody::visual_height` (WP-0130).
- **Folded in from WP-0129's review:**
  - **R1-F4:** reflections that land inside the canvas (gentler upward views, and the lakebed frame's upper half) still use an approximation.
  - **R1-F3:** the fallback colour for rays that leave the canvas (`body * e_sky`) is far darker than the far-water colour the composite fogs towards.
- **Folded in from WP-0131's review** (read its Handoff):
  - **The dimmed reflection:** the remaining reflection is dimmed to 35% across the whole frame by the camera's depth alone. That hides reflections placed at the wrong distance rather than fixing them. Replace it with a per-pixel reflection ray.
  - **R1-F3:** the speckle test skips the middle of the frame (the lamp and figure) and checks only blue. The fixture never reproduced the dense speckle a game sees. Reproduce it, with a shadowed point light under the water and a swimmer near the surface, and test every channel over the whole frame.
  - **R1-F4:** the shader's guard against non-finite light values isn't guaranteed on every driver. Avoid producing them: clamp the inputs before the operations that can overflow or divide by zero, rather than testing the results.
  - **R1-F5:** fog on the underside is now placed per screen pixel, not per texel. Restore texel anchoring.
  - **Cost:** the grazing-lake frame from below already costs 6.16 ms GPU at p95 at 2x, out of SPEC 2's provisional 8.0 ms. Keep every frame from below within budget, and say where the time goes.
- **W3 groundwork.** This WP builds only the part of W3 it needs: the Fresnel term for the water-air interface, and a reflection and refraction sampling scheme with a fallback. Use screen-space sampling, with fallbacks to the sky and to the water's scattering colour.
  - Build them as shared pieces that W3 later extends to the view from above.
  - Don't do W3's above-water look here: sky and object reflections seen from above, depth colour, scattering through crests, and sun glitter.
- **Simulation.** The simulation's surface stays flat (SPEC 5.17); swimming is unchanged.
  - The rendered waterline must follow the drawn, wave-displaced surface, not the flat one, so the split never shows a second surface.
  - If that changes how SPEC 5.17 describes camera submersion, update the text and name the change in the Handoff.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080, against SPEC 2's provisional budget: 4.0 ms CPU and 8.0 ms GPU per frame at p95 at 2x, presenting at 2560x1440, with no frame over 16.7 ms.
  - The demo is authored independently.

## Deliverables
1. **Snell's window.**
   - Inside the critical angle (about 48.6 degrees from the surface normal), the sky and the scene above show through, refracted and compressed.
   - The window's edge brightens as Fresnel transmission falls towards it.
   - The surface's normals, displaced by W2, distort the window, with detail on the texel lattice.
2. **Total internal reflection outside the window.**
   - It mirrors the underwater scene: the bed, objects and figures. In-canvas reflections are sampled properly (R1-F4).
   - Rays that leave the canvas fall back to the water's scattering or fog colour (R1-F3).
   - It is attenuated by the water's absorption.
   - There is no speckle, no hard edges and no second surface.
3. **A clean waterline.**
   - When the near plane intersects the surface, each pixel uses the above-water or underwater look by the drawn surface.
   - The line between them is clean and follows the waves.
   - There is no flicker as the camera bobs, and no doubled surface. A figure's head at the surface reads correctly.
4. **Fixed frames in the demo**, at 1x and 2x:
   - under the surface looking up, steep and at about 30 degrees;
   - near-horizontal from 5 to 10 cm under, with a shadowed point light under the water;
   - the camera straddling the waterline;
   - a short sequence of the camera passing up through the surface and back, on a calm lake and in ocean swell.

   Each frame gets lavapipe goldens and RTX 4080 captures through `make -C games/demo water-captures`. Look at every frame yourself, side by side with the reference.
5. **Stability and measurements.**
   - Extend the stability measurements to the frames from below at 1x and 2x, and state the bounds.
   - Record the RTX 4080 costs at 1x and 2x in `docs/performance.md`.
   - Update SPEC 5.17 and 7.11 and `docs/look/water.md`.

## Steps
- [ ] Design the shared Fresnel and reflection and refraction sampling, with fallbacks, so W3 can reuse it from above.
- [ ] Build Snell's window and total internal reflection on W2's displaced surface, then the waterline split along the drawn surface.
- [ ] Add the fixed frames and sequences at 1x and 2x, with goldens and RTX 4080 captures. Iterate on the look against the reference within W5's scope.
- [ ] Measure stability and cost. Run format, lint and workspace tests.

## Acceptance criteria
1. Looking up from below shows Snell's window with refracted sky and scene inside, and total internal reflection of the underwater scene outside. Both are smooth, ripple with the waves, and have no speckle, hard edges or second surface, at 1x and 2x.
2. Straddling and crossing the waterline gives one clean split along the drawn surface, with no doubled surface and no flicker across the sequence. A test checks the split against `visual_height`.
3. R1-F3 and R1-F4 from WP-0129 and R1-F3, R1-F4 and R1-F5 from WP-0131 are resolved, and the frame-wide reflection dimming is replaced.
4. Stability bounds for the frames from below are stated and tested, and the existing stability, crawl, W1 and W2 tests pass.
5. RTX 4080 costs at 1x and 2x are recorded within SPEC 2's provisional budget.
6. Changed goldens, dumps and spec text are named and explained.
7. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W3's look from above (reflections of sky and objects, depth colour, crest scattering and glitter), beyond the shared groundwork.
- W4 foam.
- W6 atmosphere (fog grading, god rays, caustics and particles).
- Simulating waves in physics.

## Progress log

## Review

## Try it

## Handoff
