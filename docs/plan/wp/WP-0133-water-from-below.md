---
id: WP-0133
title: The water surface from below: Snell's window, total internal reflection and a clean waterline
milestone: M5
lane: water
status: done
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

**Re-evaluation note (2026-11-21).**

R1-F2 remains open under criterion 1. Round 2 resolved the reflected
swimmer silhouette (R1-F1). The dark bank seam moves between rows
and reaches the lower edge of the underside mask. The
fixed-row interior probe reported spans of 10 and 19 texels and missed
the seam. In the round-2 waterline golden, scanning columns
`200 * scale..384 * scale` and rows `100 * scale..110 * scale` finds a
green dip of at least six levels against rows `2 * scale` above and below
in 150 of 184 columns at 1x and 314 of 368 at 2x. The corresponding
RTX captures give 148 and 315.

1. Start by reproducing R1-F2 with a boundary-aware regression on the
   existing renders. Keep the interior check. Scan the underside's
   lower boundary with an underside centre and allow the lower
   comparison to be directly seen submerged bank. Count a candidate
   when an RGB channel is at least six levels below both taps at equal
   offsets of 1 to `3 * scale` rows. Follow candidates in the same
   channel by up to one row per column, bridging up to `2 * scale`
   missing columns. Apply the existing 32 and 64 texel bounds to the
   number of supporting columns along the seam. Show a failure against
   the round-2 waterline at both sizes and check the lamp and lake
   crossing keyframes with the same probe.
2. Trace a failing calm-bank column through hit distance, accepted
   coverage, grazing weight and composite extinction. Calm fixtures
   isolate this from wave slope changes. Separate geometric support
   from attenuation: use depth-consistent submerged geometry to
   establish coverage, and both water path lengths to attenuate it.
   At a continuous bank where the reflected leg tends to zero, the
   result must converge to the directly seen bank under the same
   underwater lighting and eye-path extinction. Recover valid
   same-bank support within the sampling footprint at the transition
   and blend genuinely unsupported or off-canvas rays into the shared
   scattering colour. Keep the reflection of the swimmer and real
   depth edges intact.
3. Require the live lavapipe probe to pass before refreshing goldens.
   Inspect the RTX waterline, lamp and crossing captures at both sizes,
   and repeat the existing stability and timing checks with the final
   shader.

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
- [x] Design the shared Fresnel and reflection and refraction sampling, with fallbacks, so W3 can reuse it from above.
- [x] Build Snell's window and total internal reflection on W2's displaced surface, then the waterline split along the drawn surface.
- [x] Add the fixed frames and sequences at 1x and 2x, with goldens and RTX 4080 captures. Iterate on the look against the reference within W5's scope.
- [x] Measure stability and cost. Run format, lint and workspace tests.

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
make fmt-check
make lint TARGET_MAX=30
make test TARGET_MAX=30
make build TARGET_MAX=30
```

## Out of scope
- W3's look from above (reflections of sky and objects, depth colour, crest scattering and glitter), beyond the shared groundwork.
- W4 foam.
- W6 atmosphere (fog grading, god rays, caustics and particles).
- Simulating waves in physics.

## Progress log
- 2026-11-21 01:43 [runner] round 1 started for builder code-hard
- 2026-11-21 01:46 [builder gpt-sol-high] Traced the underside lookup and composite split. Use bounded projected depth rays and dielectric Fresnel, a shared underwater scattering fallback, and a small near-plane height map rasterized with the displaced mesh.
- 2026-11-21 01:57 [builder gpt-sol-high] Implemented projected optical rays, depth-filtered hits and a near-plane map from the displaced draw mesh. Lavapipe sees the opaque box in both ray branches and passes calm and wave visual-height splits at both scales. Fixed cameras and crossing paths are in place; checking the captures and timings.
- 2026-11-21 02:04 [builder gpt-sol-high] The first RTX crossing frames exposed a clipping band. Blended the interface into the preserved opaque scene close to the near plane and softened the sampled critical rim. The updated lake frames show one optical transition; measuring stability and continuing verification.
- 2026-11-21 02:11 [builder gpt-sol-high] Measured frozen-time water rotation at both scales. Below-water paths hit zero crawl between anchors and a maximum of 3.2622 percent crawl and 2.2766 percent shimmer over each path. Found and fixed a precision issue in face selection at the distant horizon; running final captures and goldens.
- 2026-11-21 02:16 [builder gpt-sol-high] Added and inspected the lavapipe goldens and RTX captures at both canvas sizes. Replaced the near-clip band with an optical transition and retained the existing horizon references after fixing the face sign.
- 2026-11-21 02:16 [builder gpt-sol-high] Recorded the stability bounds and RTX timings. The largest frame p95 values were 2.119 ms CPU and 4.854 ms GPU. The island replay and water goldens passed. Starting the workspace verification gate.
- 2026-11-21 03:04 [builder gpt-sol-high] The workspace run passed the demo water, stability, stairs and replay checks. Updated the expected world shader hash for the finite-light changes and confirmed the pin test passes. The corrected ocean crossing goldens match the final lavapipe horizon.
- 2026-11-21 03:59 [runner] builder session ran on gpt-sol-high
- 2026-11-21 03:59 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-21 03:59 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-21 04:10 [runner] reviewer session ran on claude-opus-high
- 2026-11-21 04:10 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-21 04:10 [runner] round 2 started for builder code-hard
- 2026-11-21 04:11 [builder gpt-sol-high] Traced the rejected depth crossings and captured the review coordinates. Adding mask-aware measurements before changing the shader.
- 2026-11-21 04:14 [builder gpt-sol-high] Continuing past rejected candidates recovered the edges of the grazing silhouette. The center and the lamp bands still reproduce, so I am tracing which geometry the affected rays can reach.
- 2026-11-21 04:17 [builder gpt-sol-high] Ray diagnostics showed short ripples turning grazing reflection above the surface on alternating rows, as well as a fully occluded center behind the swimmer. Testing footprint filtering and a bounded lateral search for that missing coverage.
- 2026-11-21 04:21 [builder gpt-sol-high] Inspected the final 1x RTX captures. The formerly flat grazing column now resolves the bed, and the lamp and waterline show one transition. Lavapipe measured 6.65 levels of occlusion contrast and a 10 texel waterline stripe span, down from 14.43 and 49.
- 2026-11-21 04:24 [builder gpt-sol-high] Inspected both RTX sizes and crossing sequences. All 26 paired dumps match, the 2x horizon sky leak is gone, and frozen-wave stability passes at both scales. RTX frame p95 peaks were 2.118 ms CPU and 7.109 ms GPU. The full water golden run is finishing.
- 2026-11-21 04:28 [builder gpt-sol-high] The combined golden command exited 143 late in the 2x pass. A focused refresh passed all remaining 2x lake and ocean cases. All seven renderer water tests passed, including the displaced near-plane split and the two sampled branches.
- 2026-11-21 04:28 [builder gpt-sol-high] Both island tests passed on the final shader. The remaining lake optical regressions are bounded at both canvas sizes and the GPU measurements are recorded. Starting the full WPO verification gate.
- 2026-11-21 05:09 [builder gpt-sol-high] The full WPO test run advanced past the demo terrain suite. Its 1x and 2x goldens and reflection regression probes passed without blessing. The renderer and remaining workspace suites are running.
- 2026-11-21 05:20 [runner] builder session ran on gpt-sol-high
- 2026-11-21 05:20 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-21 05:20 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-21 05:25 [runner] reviewer session ran on claude-opus-high
- 2026-11-21 05:25 [runner] review 2 requested changes: R1-F2
- 2026-11-21 05:25 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-21 05:30 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-21 05:30 [runner] re-evaluation decided revise
- 2026-11-21 05:30 [runner] round 3 started for builder code-hard
- 2026-11-21 05:34 [builder gpt-sol-high] The live boundary probe rejects round 2 waterline at 160 and 351 columns and lamp at 158 and 392. A calm-bank trace captured 88 percent tap support and 76 percent grazing weight at 2x (700,209), with a 6.03 m eye leg and 0.88 m reflected leg. Checking coverage and resolved bank contacts separately from extinction.
- 2026-11-21 05:38 [builder gpt-sol-high] Bank support now comes from ray contact within the opaque texel footprint and both water legs attenuate independently. The live lavapipe seam probe passed before blessing, with maxima of 23 and 52 columns against 32 and 64. Captures, goldens and timing are next.
- 2026-11-21 05:42 [builder gpt-sol-high] Inspected all RTX captures at both scales against round 2 and the reference. The bank contact line is gone in the waterline, lamp, crossing and grazing captures, and the swimmer reflection still reads. All 32 paired RTX state dumps match byte for byte.
- 2026-11-21 05:45 [builder gpt-sol-high] The first golden command was terminated with exit 143 during 2x terrain frames. Matched the reflected caustic daylight switch to the direct view so the moon cannot drive the reflected caustics, and bounded the final half-float light write. Restarted the final probes and captures under a supervisor with complete output.
- 2026-11-21 05:51 [builder gpt-sol-high] The daylight-correct final shader repeats every bank seam result, and all 32 RTX dumps still match. RTX profiles finished at both sizes with peak p95 CPU 2.034 ms, GPU 6.733 ms, and a worst frame of 9.245 ms. The final lavapipe refresh is proceeding through 2x.
- 2026-11-21 05:55 [builder gpt-sol-high] Lavapipe passed the combined terrain golden run at 1x and 2x. The focused lake crossing capture refreshed four goldens whose old seam passed the whole-frame tolerance. All ten crossing goldens match the final software captures pixel for pixel. Finishing the island replay and frozen-wave measurements.
- 2026-11-21 05:59 [builder gpt-sol-high] Both island replay tests and all seven renderer water tests passed. Frozen-wave paths kept zero crawl between anchors and peaked at 3.3436 percent crawl and 2.3711 percent shimmer below water. Performance, stability, golden changes and the answered finding are recorded. Starting the complete WPO verification gate.
- 2026-11-21 06:40 [builder gpt-sol-high] Workspace verification passed the demo terrain suite without blessing, including both canvas sizes, the refreshed crossing frames and the new boundary regression. The remaining workspace suites are running.
- 2026-11-21 06:52 [runner] builder session ran on gpt-sol-high
- 2026-11-21 06:52 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-21 06:52 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-21 06:57 [runner] reviewer session ran on claude-opus-high
- 2026-11-21 06:57 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-21 05:30)
R1-F2 remains open. The dark seam appears in both lavapipe and RTX 4080 captures. The current test misses it because it excludes the underside boundary and resets when the seam changes rows.

I revised the [WP-0133 Context](/home/grunclepug/code/.worktrees/oxel/t3-d5e7cb99-071eae40880eca5d/docs/plan/wp/WP-0133-water-from-below.md:47) to require a regression that fails on the round-2 renders at both scales and a reflection that meets the directly seen bank continuously. The acceptance criteria are intact. The new text passed the whitespace check. The whole-file diff check flagged existing whitespace in the review.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-21 04:10)
RULING: the ledger had no open findings, so there was nothing to rule on.

FINDING R1-F1 BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:722
  Basis: Acceptance criterion 1, "Both are smooth, ripple with the waves, and have no speckle, hard edges or second surface, at 1x and 2x.", plus a defect reproduced in the WP's own goldens. In `games/demo/tests/golden/water-lake-grazing-384x216.png`, row 30, x=182..210 is a flat `#031413` with a hard step from `#052222` at x=181 and to `#082523` at x=211. In the 768x432 golden, row 60, x=365..420 is flat `#031413`, with `#042121` and `#0A2B28` on either side. Through the total internal reflection, a column of uniform colour with straight sides now runs from the figure's head to the top of the frame at both scales. The pre-WP golden has no such column.
  Problem: `trace_water_ray` returns at the first step whose ray point lies behind the opaque depth. Reflected rays whose screen path crosses the figure's silhouette stop there, fail the contact test, return coverage 0 and fall back to `body`. So instead of the bed behind it, the figure leaves a flat streak with hard edges in the reflection. The calm `lake-waterline` and `lake-under-lamp` frames hide this because there the rays really do hit the figure.
  Fix: when a crossing's taps fail the contact test, treat it as passing behind a foreground object and keep marching. Fall back only when the march ends, or fade coverage across silhouettes.

FINDING R1-F2 BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:721
  Basis: Acceptance criterion 1, as quoted in R1-F1, plus defects reproduced in the goldens:
  - `water-lake-under-lamp-384x216.png`, x=300: rows 102, 104 and 105 are `#071916`/`#071A17`, between `#112B27` and `#14312C`.
  - The 768x432 lamp golden, x=600: rows 203–205 and 209–210 are `#071916`, between `#14312C`/`#183935`.
  - `water-lake-waterline-384x216.png`, x=300: rows 102 and 105 are `#071916`, between `#173430` and `#14312C`.

  The same lines run from the figure to the right edge in `lake-crossing` at ticks 0, 45 and 60, and diagonally in `lake-grazing`.
  Problem: at the reflection's horizon, the reflected trace switches between hit and miss from one row to the next. The miss rows fall to `body`, which is darker than the reflected bed on both sides, so thin dark lines a pixel or a few pixels tall cross the reflection at 1x and 2x. The brighter reflection this WP adds makes them stand out. The old goldens had the same values against a dark background.
  Fix: make reflected coverage continuous near the horizon, for example by fading by hit distance toward the composite's far-water colour instead of falling to `body` per row. Fixing R1-F1 may remove part of this. Add a whole-frame check for full-width single-row steps on underside pixels.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:458
  Basis: a visible line in the new ocean crossing frames, against the "no doubled surface" aim of criterion 2. In `water-ocean-crossing-768x432.png` at x=400, rows 217–226 are a bluish `#0C2834`, with `#0A1F1D` above and below. The same band appears at ticks 45 and 60 and at 1x.
  Problem: the cause is most likely this one. Underwater pixels with no geometry (`dist <= 0`, where the sea floor ends) get `open_sky` and are then fogged with `water_visibility`, which still lets about 5% of the sky through. The result is a bright line at the horizon that reads like a second surface. The code path predates this WP, but the new ocean frames show it.
  Fix: treat underwater pixels with no geometry as infinitely far, so they take the pure water colour.

FINDING R1-F4 NON-BLOCKING games/demo/tests/terrain.rs:724
  Basis: test strength for R1-F3 from WP-0131.
  Problem: the speckle check now covers every channel over the whole frame, as asked. But its threshold went from 7 to 20 and its limit from 1/4 to 75/150 (190/360 for the lamp). Over the whole frame it mostly counts legitimate texture: the old and new `lake-grazing` goldens give the same counts, [12,20,22] against [12,21,23]. So a speckle field of amplitude under 20, or of up to about 75 texels, would pass. It also misses the lines in R1-F2. The Handoff says the original dense speckle was never reproduced.
  Fix: apply the old threshold to underside-mask pixels (mask bit 8) only, with a tight limit.

FINDING R1-F5 NON-BLOCKING docs/plan/wp/WP-0133-water-from-below.md:170
  Basis: criterion 6, "Changed goldens, dumps and spec text are named and explained."
  Problem: `island-0540` flips from an above-water view of the swimmer to a fully underwater view, with total internal reflection overhead. I ran `oxel-demo headless --island` to tick 540; its shot matches the new golden pixel for pixel. The dump shows the swimmer's feet at y=-1.4585 and the third-person pivot 1.6 m above them, which puts the eye about 0.14 m above base sea level, inside the 0.56 m swell. The change is correct under the new classification, but "also shows the new surface optics" doesn't explain it. The island's third-person swimming camera will now pass in and out of swell crests.
  Fix: say this in the Handoff.

FINDING R1-F6 NON-BLOCKING docs/performance.md:1590
  Basis: the accuracy of the recorded costs.
  Problem: several rows have "Max GPU after 1 s" below their GPU p95. For example, 2x lamp has 0.590 against 4.701, and 2x waterline 2.618 against 4.854. The numbers match the raw `profile.txt` files, so the GPU p95 values are driven by the first 60 of 180 frames. For the lamp, 0.590 equals the composite p95, which suggests the world-pass timestamps are missing after the first second. The budget conclusion holds either way.
  Fix: add a sentence on this, or check why the lamp run's GPU frame after the first second records only the composite.

ORCHESTRATOR: `lake-crossing` at tick 30 (eye 11 cm above calm water) shows hard horizontal brightness bands on the surface seen from above. That is W3's above-water look, outside this WP, but W3 should take it as an input.

Where I found nothing:
- **Snell's window:** the rim is smooth with a slight brightening just inside it.
- **Optics and fixes folded in:** Fresnel and refraction continuity, and the near-plane map's mapping match `vs_water_near`. The composite split is right, and the reflected-ray fallback now matches the composite's water colour (R1-F3 of WP-0129). Input clamping (R1-F4 of WP-0131) and texel-anchored underside fog (R1-F5) are in place.
- **Frames and tests:** the demo fixtures and crossing paths and the stability probe and its bounds are sound. Both new renderer tests pass. I ran them: 629 and 1527 box pixels, and dry/wet splits at both scales and amplitudes.
- **Text and commands:** the spec and doc claims match the code. README and `Cargo.lock` are within scope. The "Try it" commands exist.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-21 05:25)
RULING R1-F1 RESOLVED: The flat column with straight sides has gone from both grazing goldens.
- **What row 30 shows now:** in `water-lake-grazing-384x216.png`, x=176..216 has only a 9-pixel dip (`#052121` to `#031918`, about 8 green levels), not the old 29-pixel flat `#031413` column.
- **What the column shows:** at 1x and 2x it is now the swimmer's reflection, bent by the waves, with the legs splitting near the top of the frame.
- **RTX check:** the RTX 4080 capture `target/water/water-captures/384x216/lake-grazing/shot-000000.png`, written after the final shader edit, matches it.
- **Test:** the green-loss check (6.65 and 6.82 against a bound of 10) covers the region.
- Some one-pixel dark vertical streaks remain in that reflection (R2-F1 below). Their shape follows the reflected legs, so I can't show they are misses, and they don't keep this finding open.

RULING R1-F2 STILL-OPEN: The dark line at the reflection's horizon is fainter but still runs across the frame at both sizes, in the lavapipe goldens and the RTX capture alike.
- **Columns of the waterline and lamp goldens:**
  - `water-lake-waterline-384x216.png`, x=300: row 105 is `#0C2522`, between `#16332F` (row 103) and `#14312C` (row 106).
  - Same file, x=350: row 104 is `#17302E`, between `#213E3B` and `#223F3D`.
  - `water-lake-under-lamp-384x216.png`, x=300: row 105 is `#0D2724`, between `#16332F` and `#14312C`.
  - `water-lake-waterline-768x432.png`, x=700: row 209 is `#102826`, between `#1C3735` and `#244240`. That is 15 to 26 green levels darker than its neighbours.
- **RTX:** `target/water/water-captures/384x216/lake-waterline/shot-000000.png` has the same values: `#0D2522` at (300,105) and `#17302E` at (350,104).
- **Length of the line:** I scanned every column right of the figure for a dip of 6 or more green levels against the rows 2 above and below, within the horizon band.

  | Golden | Columns with the dip | Median depth (green levels) |
  |---|---|---|
  | `lake-waterline` 384x216 | 151 of 184 | 10 |
  | `lake-under-lamp` 384x216 | 150 of 184 | 10 |
  | `lake-crossing` 384x216, ticks 0 and 60 | 98 and 99 of 184 | 8 |
  | `lake-waterline` 768x432 | 311 of 368 | 11 |
  | `lake-under-lamp` 768x432 | 326 of 368 | 11 |

  At normal brightness, a crop of the 1x waterline golden shows one dark line from the figure to the right edge.
- **Why the stripe test misses it:** `check_underside_reflection` (games/demo/tests/terrain.rs:745-770) measures 10 and 19 texels, but it can't see this line, for two reasons.
  - It needs all three sampled rows to be in the underside mask, which by construction drops the underside's lowest rows. There the surface meets the bank and the horizon, which is where the line is.
  - Its run resets whenever the line moves by one row. The line does: it is on row 105 at x=300 and row 104 at x=350.
- **Likely cause:** most likely the grazing fade `smoothstep(0.0, 0.025, -dot(dir, up))` in `underwater_reflection` (terrain.wgsl:991), plus the transmittance of the two path lengths.
  - Together they fade the last degree or so of the reflected image towards `body`.
  - Total internal reflection is total at grazing, so the reflected bank should meet the directly seen bank with no seam.
- **Still owed:**
  - Remove or rework that grazing fade so the reflection meets the bank continuously.
  - Extend the stripe check to the underside's lower boundary: one row in the mask, the row below allowed to be outside it, and a run that follows the line within ±1 row.

FINDING R2-F1 NON-BLOCKING games/demo/tests/terrain.rs:805
  Basis: test strength for the "no speckle, hard edges" part of criterion 1. `check_grazing_speckle` counts a pixel only if it differs from all four neighbours by 7 or more. A one-pixel-wide dark streak several rows tall matches its vertical neighbours, so it is never counted.
  Problem: in the grazing column (1x x=170..230, rows 0..80) the new golden has 64 pixels that are 7 or more green levels darker than both horizontal neighbours. The pre-WP golden has 3.
  - Vertical runs at 1x reach 9 pixels (x=185) and 8 (x=204).
  - At 2x (x=340..460, rows 0..160) there are 172 such pixels against 10 before, with runs of 19 and 24 at x=411 and x=415.
  - Many of them are `#031413`, the darkest colour in that region.
  - They may be the reflected shoes stretched by the ripples rather than misses; I couldn't separate the two without the trace's coverage.
  Fix: add a horizontal-only isolation check on the underside mask (a pixel darker than both horizontal neighbours, in runs of 3 or more rows), and confirm whether these streaks have zero coverage.

ORCHESTRATOR: The lamp fixture's caps (100 at 1x, 245 at 2x) sit just above its measured counts ([88, 80, 80] and [224, 189, 195]). Within 1x rows 1..102, all of those outliers fall in x=170..215, which is the striped shirt of the reflected figure: real texture, not speckle. The reflected bed at x=215..383 has 0–3 outliers per channel, against 1–7 for the directly seen bed. A cap that tight works mostly as a golden pin. Excluding the figure's reflected footprint would let a meaningful cap be set.

Where I found nothing:
- **Composite (R1-F3 of this WP):** underwater pixels with no geometry now return `water_color` (composite.wgsl, `apply_water`, the `dist <= 0.0` branch).
- **Continued march:** rejected crossings are now skipped. Continuing past them only costs time: up to 17 steps of 9 bisections each, plus 2 lateral traces. That cost is recorded as 7.109 ms GPU p95 at 2x, within the 8.0 ms budget.
- **Lateral rays:** `cross(dir, up)` degenerates safely when looking straight up, because `normalize(dir ± 0)` is still defined.
- **Try it:** `water-captures` and `water-profile` exist in games/demo/Makefile, `lake-under-oblique`, `lake-under-lamp`, `lake-crossing` and `ocean-crossing` are in `WATER_FRAMES`, and the test `near_plane_split_follows_visual_height` exists.
- **Captures:** the RTX captures are newer than the final terrain.wgsl edit and match the lavapipe goldens at the coordinates I checked.

VERDICT: CHANGES_REQUESTED
### Review 3, round 3 (claude-opus-high for review, 2026-11-21 06:57)
RULING R1-F2 RESOLVED: The dark line along the reflection's horizon is gone at both sizes, in the lavapipe goldens and in the RTX captures.
- **The probe passes.** I ran `cargo test -p oxel-demo --test terrain lake_reflection_meets_the_submerged_bank -- --nocapture`. It passed in 114.53 s.
  - At 1x the longest seam spans were 9 for the waterline, 23 for the lamp, and 18, 0, 0, 13 and 17 for the crossing at ticks 0, 15, 30, 45 and 60.
  - At 2x they were 30, 52 and 43, 0, 0, 37, 34.
  - All are within the 32 and 64 limits. They match the Handoff's table exactly.
- **The old fixed-row scan.** This is the scan from the re-evaluation note: columns `200*s..384*s`, rows `100*s..110*s`, a green dip of 6 or more against the rows `2*s` above and below.
  - On the current goldens it finds 21 columns of 184 for the 1x waterline (151 before) and 26 for the 1x lamp.
  - At 2x it finds 129 of 368 for the waterline (311 before), 148 for the lamp, and 147–155 across the crossing ticks.
  - On the RTX captures written at 05:46, after the last shader edit at 05:44, it finds 18 and 27 at 1x, and 131 and 141 at 2x.
- **What the remaining 2x dips are.** I marked every dip pixel on the 2x waterline and lamp goldens. They are short, scattered marks that follow the reflected ripple chevrons. Their rows are spread almost evenly over the 20-row band, with no peak: counts of 8 to 25 per row. They form no line.
- **Pixel values.**
  - At (300, 100..109) in the 1x waterline golden, the old `#0C2522` at row 105 is now `#183835`, about as bright as the rows around it.
  - At x=700 in the 2x golden, rows 202..215 vary by at most 8 green levels and have no isolated dark row.
- **Visual check.** Magnified crops at 2.5x gain show the reflected bank joining the directly seen bank with no seam, in the 2x waterline golden, its RTX capture and crossing tick 45. The swimmer's reflection is still there.
- **What the re-evaluation asked for.**
  - The new probe follows the seam within the same channel with ±1 row of drift per column and bridges gaps of up to `2*scale` columns. It allows directly seen bank below an underside centre, and it renders live, not from the goldens.
  - The interior check `check_underside_reflection` still runs, at `games/demo/tests/terrain.rs:284` and `:304`.
- **The shader change.** In `trace_water_ray`, the bank fallback is computed correctly: `t_plane = hi + dot(sample_pos - p, n) / dot(dir, n)`. It only counts a hit that projects inside that tap's own texel. The reflected leg and the eye leg are attenuated separately: by `water_transmittance(..., hit.distance)` in the shader, and by `length(center)` in the composite. The reflected caustics use the same phase (eye xz mod 32), time (`tick/60`) and sun as the composite's direct view (`look.rs:441-445`, `water.rs:403-408`, `renderer.rs:2765`).

FINDING R3-F1 NON-BLOCKING games/demo/tests/terrain.rs:379
  Basis: test strength. Step 1 of the re-evaluation asked the probe to "show a failure against the round-2 waterline at both sizes".
  Problem: The tree keeps no round-2 render or fixture. The only evidence that the probe rejects the old seam (160 and 351 columns) is the builder's progress log. At 2x, the lamp frame measures 52 against a limit of 64, so the margin is narrow, and nothing in the tree shows how the probe behaves on a known-bad frame.
  Fix: add a small unit test of `underside_boundary_span` on a synthetic image. Draw a one-row dip that drifts between rows, with a mask whose lower boundary is directly seen bank, and assert that it is counted over the full width.

FINDING R3-F2 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:729
  Basis: accuracy of the reflected leg's attenuation.
  Problem: `tap_distance = mix(hi, t_plane, bank)` takes the bank-plane distance by the `bank` weight even when that tap's own contact support (`contact * valid`) is larger than `bank`. In that case `support` comes from the direct contact, but the distance is still pulled towards `t_plane`. The two distances differ by at most about one texel's depth, so the visible effect is small.
  Fix: take `t_plane` only when `bank` exceeds the contact support, for example `select(hi, mix(hi, t_plane, bank), bank > contact * valid)`.

ORCHESTRATOR: The RTX profile for the 2x lamp reports "GPU frame after first second: max 0.794 ms", against a p95 of 6.733 ms. The 1x lamp stays near 3 ms throughout, with a max after the first second of 2.985 ms. So at 2x the steady-state frames cost less GPU time than at 1x, which points to clocks ramping up or to how the timestamps are recorded, not to the shader. The budget comparison still holds, because the p95 covers the slow first second. A separate profiling task should explain the gap before these numbers are used to set the final budget.

Where I found nothing:
- **The new optics code:** `water_optics.wgsl`, the composite's `apply_water` and `apply_air` split, and the near-plane map lookup.
- **Stability:** the `lake-under` crawl and shimmer bounds of 3.6% and 2.6% in the test match `docs/stability.md`.
- **Performance:** the `docs/performance.md` figures for the 2x lamp (6.733, 5.700, 2.355, 0.623, 0.794 ms) match `target/water/water-profile/768x432/lake-under-lamp/profile.txt`. The profiles were written at 05:47–05:49, after the final shader edit.
- **Try it:** the test `lake_reflection_meets_the_submerged_bank` exists and passes. The `water-captures` and `water-profile` targets are unchanged from review 2.

VERDICT: PASS

## Try it

```sh
make -C games/demo water-captures TARGET_MAX=30 WATER_FRAMES="lake-under lake-under-oblique lake-bed lake-grazing lake-under-lamp lake-waterline lake-crossing ocean-crossing"
make -C games/demo water-profile TARGET_MAX=30 WATER_FRAMES="lake-under lake-under-oblique lake-bed lake-grazing lake-under-lamp lake-waterline lake-crossing ocean-crossing"
cargo test -p oxel-render --test water near_plane_split_follows_visual_height
cargo test -p oxel-demo --test terrain lake_reflection_meets_the_submerged_bank -- --nocapture
```

Open the two canvas sizes under `target/water/water-captures/`. Look for
the refracted bank in the oblique window, the reflected swimmer and lit
bed in the grazing fixture, and the single air-to-water transition at
ticks 15 and 45 of both crossings. On the calm lake, follow the far bank
to the right of the figure where the reflection meets the directly seen
bed. The seam probe reports its longest dark run at each scale.

## Handoff

- Water-to-air Fresnel and a shared projected-depth trace produce the
  transmitted and reflected scene. Reflected light travels a separate
  attenuated leg before the composite applies the view leg. Misses use
  sky or the same scattering colour as the underwater composite. The
  existing steep lake fixture had green level 28 in the off-canvas
  reflection patch at both scales. It now measures 30, within the
  tested 29–31 range.
- The near-plane map comes from the displaced draw triangles. Visible
  fragments use the rasterized face, and the nearest surface shading
  fades into the preserved opaque scene as the surface is clipped.
  SPEC 5.17 now distinguishes the optical split from the base-height
  simulation queries, and 7.11 describes the optics and local map.
- The lap across the calm lake and the ocean bob path capture ticks 0,
  15, 30, 45 and 60. The slope-based split is tested at both scales
  against `WaterBody::visual_height` within mesh interpolation tolerance.
  The opaque-box test independently changes each ray branch. The lamp
  probe exercises its shadow by comparing the reflected pixels with
  point shadows disabled and checks the whole frame for isolated RGB
  changes. The original dense speckle report did not have a matching
  baseline capture in the demo.
- The shared trace continues past rejected depth crossings. For the
  reflected ray, two lateral searches fill missing coverage when the
  ray passes behind foreground geometry inside the canvas. This uses
  the available background on either side of an occluder. At grazing
  angles, the underside filters the short ripple slopes into the
  broad normal and fades the reflected light by the two path lengths.
  Empty submerged pixels contribute pure water scattering, removing
  the ocean crossing's blue horizon band.
- The calm-bank trace at 2x pixel (700, 209) in round 2 had a 6.03 m eye
  leg and a 0.88 m reflected leg. Green transmittance across the two
  legs was about 0.50. The trace accepted 88% of the footprint, then
  the angle multiplier reduced that to 67%. Removing the angle and
  reflected startup fades still left a 108-column run at lake crossing
  tick 45 at 2x. The final trace checks the ray's intersection with
  partially submerged depth planes within their original texel
  footprint, recovering the submerged bank and using its hit distance.
  The direct and reflected bank use the same underwater light extinction
  and texel-snapped caustic calculation.
- The new boundary probe follows dips of six levels in the same RGB
  channel over one row of drift per column and up to two base pixels
  of missing support. It accepts directly visible opaque bank below an
  underside centre. The fixed-row interior check still runs separately.
  The live probe measured these spans before the golden refresh:

  | Frame | Round 2 at 1x / 2x | Round 3 at 1x / 2x |
  |---|---:|---:|
  | Calm waterline | 160 / 351 | 9 / 30 |
  | Lamp | 158 / 392 | 23 / 52 |
  | Lake crossing, tick 0 | 30 / 288 | 18 / 43 |
  | Lake crossing, tick 15 | 0 / 0 | 0 / 0 |
  | Lake crossing, tick 30 | 0 / 0 | 0 / 0 |
  | Lake crossing, tick 45 | 197 / 396 | 13 / 37 |
  | Lake crossing, tick 60 | 30 / 287 | 17 / 34 |

  The limits are 32 and 64 supporting columns at 1x and 2x respectively.
  In the RTX waterline captures, the original fixed-offset scan finds a
  dip in 18 of 184 columns at 1x and 131 of 368 at 2x, down from 148 and
  315. The captures show bank texture joining across the old line and
  retain the reflected swimmer. All 32 paired RTX state dumps match.
- The lavapipe grazing fixture's occluded patch lost 14.43 and 14.52
  green levels relative to its surroundings before the fixes. It now
  loses 5.38 and 5.63 at 1x and 2x against a bound of 10. The longest
  coherent stripe on the calm waterline fell from 49 and 88 texels to
  15 and 20, against bounds of 32 and 64. The stripe test scans the
  entire underside mask at each lake crossing keyframe. The speckle
  test uses a 7-level threshold in each RGB channel on that mask.
  Grazing outlier counts are [0, 5, 6] and [1, 12, 12], within caps of
  10 and 20 per channel. The lamp measures [90, 77, 80] and
  [221, 188, 198], within caps of 100 and 245. Turning off point
  shadows changes 438 and 1,335 reflected pixels in the lamp fixture.
- Bounded the point-light input, half-vector and shadow-direction
  denominators, and the HDR values before their half-float conversion
  in the opaque and underside passes.
  The first workspace run passed the water cases and failed the old
  world-shader source hash. The pin now records those intentional
  changes. The renderer's shadow-shader hash remains as before.
- Added goldens at both sizes for `lake-under-oblique`,
  `lake-under-lamp`, and the five lake and ocean crossing ticks.
  Updated `water-underwater` in the renderer and the demo's
  `lake-under`, `lake-bed`, `lake-grazing` and `lake-waterline`
  views at both sizes for the new optics. At `island-0540` the eye is
  about 0.14 m above the base sea level and below the local swell.
  The third-person swimming camera now passes through crests, so this
  frame shows the submerged scene and its overhead reflection. The
  dump goldens still match. The bank fix refreshed the grazing, waterline,
  oblique and lamp goldens at both sizes, plus lake crossing ticks 0, 45
  and 60. The visible seam in ticks 0 and 60 covered fewer pixels than
  the normal image tolerance, so those four goldens were copied from the
  final lavapipe captures. The runner captures at ticks 15, 30 and 45
  matched the integration-test goldens exactly.
  The captured tick-zero dump SHA-256 remains
  `b84fbfa291fb5683d9348303ddfd9cca821696e578e0fd3b4b4333067c59fe84`.
- RTX captures for both canvas sizes are under
  `target/water/water-captures/`, with the 2560×1440 display frames
  alongside. The highest RTX 4080 p95 values were 2.034 ms CPU and
  6.733 ms GPU. The 2x oblique water pass reached 2.971 ms p95,
  including the reflection search. The slowest GPU frame was 9.245 ms.
  The profile table and the frozen-wave bounds are in
  `docs/performance.md` and `docs/stability.md`.
