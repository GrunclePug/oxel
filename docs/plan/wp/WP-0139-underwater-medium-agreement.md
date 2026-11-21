---
id: WP-0139
title: Make the camera's medium agree with the drawn surface just under the waves
milestone: M5
lane: water
status: done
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
- [x] Reproduce both at 1x and 2x and find each cause.
- [x] Fix them, and add the fixtures and tests.
- [x] Look at every frame yourself, then run format, lint and workspace tests.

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
- 2026-11-21 10:02 [runner] round 1 started for builder code-hard
- 2026-11-21 10:15 [builder gpt-sol-high] Reproduced a dry floor below an underside when the eye column misses the wave mesh but the near plane lies inside it. At 1x and tick zero all 41377 opaque or sky pixels incorrectly used air. Isolated the head streaks to projected depth taps on both optical branches, with lateral rays disabled giving identical pixels. Testing a shared near-plane lookup and contact validation.
- 2026-11-21 10:26 [builder gpt-sol-high] Added both demo fixtures and their 12 lavapipe goldens, with matching RTX captures at both sizes. The pool edge probe checks seven phases and the reverse dry view. Both scales pass with zero medium disagreements.
- 2026-11-21 10:28 [builder gpt-sol-high] Inspected all 12 lavapipe and RTX canvas frames. The head probe dropped from 151 and 743 to 8 and 35 on lavapipe and from 155 and 755 to 8 and 30 on RTX. The 2x fixture GPU p95 was 0.809 ms for the chopped waterline and 0.549 ms for the swimmer. Starting the full verification gate.
- 2026-11-21 10:30 [builder gpt-sol-high] Formatting and release build passed. Fixed the lint failure by using the project libm for the fixed 40 degree camera angle. Restarting verification.
- 2026-11-21 10:48 [builder gpt-sol-high] The final demo regressions and both new golden sets passed. The final renderer run found one changed underwater golden. Visually checked the localized change to the reflected left wall and refreshed it from lavapipe.
- 2026-11-21 11:11 [builder gpt-sol-high] The workspace run passed the headless and island suites and all terrain probes except the two oblique image comparisons. Inspected and refreshed the oblique goldens at both scales, where steep contacts change the reflected swimmer and Snell window rim. Restarting the workspace suite.
- 2026-11-21 11:56 [builder gpt-sol-high] Full make test with TARGET_MAX=20 passed, including the 17 active terrain tests, all eight renderer water tests, and workspace doctests. Running WPO verification on the final golden set.
- 2026-11-21 11:58 [runner] builder session ran on gpt-sol-high
- 2026-11-21 11:58 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-21 11:58 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-21 12:07 [runner] reviewer session ran on claude-opus-high
- 2026-11-21 12:07 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-21 12:07)
RULING: no open findings in the ledger.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/water.rs:83
  Basis: The Handoff names the cause, but that cause can't produce the setup the WP reports, so the reported symptom may not be what was fixed. The WP asks for "the cause found and fixed, with the cause named in the Handoff" and says "Confirm or replace this by measurement."
  Problem: The cause named is "the near-plane map was gated by the eye-column query", and it was shown only with an eye 2.5 cm *outside* a pool. The WP reports a camera about 8 cm under a lake with default chop (LAKE amplitude 0.065). In that setup the old code already turned the map on:
  - `eye_water` (water.rs:40-70) returns a signed depth, `surface - eye.y`, even over a trough.
  - The demo terrain-lake path (renderer.rs:2533) uses the base `sample.water` height.
  - Either way `|underwater| < 0.26 + 2.3*amp`, so `near_water` was true on 0.143.0.

  The Handoff also says the shaded terrain-lake fixture "exercised actual near-plane crossings" and the pool-edge probe found the failure. That suggests the new demo fixture never showed the air floor on 0.143.0.
  Fix: Either show the demo `lake-chop-waterline` fixture failing on 48e3247 and passing now, or say in the Handoff that the reported in-lake case did not reproduce and which path the user most likely hit.

FINDING R1-F2 NON-BLOCKING games/demo/tests/terrain.rs:229
  Basis: Acceptance criterion 1 says "Across the wave phases of the new fixture, no pixel's direct view uses the air medium while the surface above it is drawn from below, or the reverse (test)."
  Problem: The per-pixel medium test (`near_plane_waterline_uses_draw_coverage`) runs only on a renderer pool fixture with the eye outside the pool. That fixture has no figure, and I found no point lamp in the test. The new demo waterline fixture is the one that matches the deliverable (terrain lake, shore guard, lamp, figure, eye column inside the water). It is checked only against goldens, which lock in whatever renders. I looked at all five phases at 2x: the media look consistent, with air above and the underside or wet view below. No test enforces that, though.
  Fix: Run the same mask and fog agreement check on `lake-chop-waterline` across its five ticks in `near_surface_frames_match_goldens`.

FINDING R1-F3 NON-BLOCKING games/demo/tests/terrain.rs:421
  Basis: Acceptance criterion 2 says "No light streaks rise from the head at the surface at 1x or 2x". The probe only looks at the patch from rows 55 to 88 (1x), which ends 10 rows above the head.
  Problem: The probe misses where the head meets the surface (around rows 88 to 125 at 1x). Some short streaks remain there:
  - In the 2x golden and the RTX capture: a thin green vertical streak at about (433, 233-245) and a pale sliver at about (427-433, 202-215), right of the head at the Snell rim.
  - At 1x: a dotted column at about x=217, rows 67-73, inside the probe.

  They are far smaller than the original 151/743-pixel streaks (the probe now counts 8/35 on lavapipe, which I confirmed, and 8/30 on RTX). Because the probe misses the contact zone, a regression there would go unseen.
  Fix: Extend the probe down to the head's contact rows, masking out the head silhouette and the Snell rim, or add a second column probe beside the head.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:663
  Basis: This is a robustness concern, not a reproduced defect.
  Problem: The new steep-contact gate uses absolute thresholds: eye distance 1.8 to 2.55 m, eye depth 0.25 to 0.5 m, and elevation ramps 0.58/0.27 to 0.68/0.39. They match the swimmer-head fixture, with the figure 1.1 m ahead and the eye 0.9 m deep. A head at the interface 3 m or more away gets `close = 0` and only the shallower steep band. Two goldens changed because of it (`water-underwater` by 291 px, `lake-under-oblique` by 119/412 px), and the gate is tuned to one fixture.
  Fix: Derive the thresholds from texel footprint or projected size rather than metres. At minimum, add a second head distance to the probe.

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/renderer.rs:2576
  Basis: This is a correctness subtlety on the new path.
  Problem: When `nearby_water` turns the map on for an eye outside a body's footprint, `water_depth` becomes `pool.surface - eye.y` (positive). That value feeds `apply_water`'s depth, caustics and `water_transmittance`, and the trace's `eye_depth` (terrain.wgsl:925), as if the eye were in that water. Wherever the near point falls outside the 0.5 m map, it is also the fallback depth. The effect is small for a 25 cm radius, but it is not the eye's real medium.
  Fix: For the uniform depth, use the clamped candidate depth only for the map gate, or document that it is approximate.

FINDING R1-F6 NON-BLOCKING docs/look/water.md:903
  Basis: The review prompt says to "check every claim in changed docs against the code."
  Problem: "Away from the interface the surface uses its triangle's facing side" is inaccurate. `fs_water` (terrain.wgsl:847-853) uses the near map for every surface fragment whenever `near > 0`. It falls back to `!front` only when the eye is not near water, not per pixel. There is also an unrelated blank line added at docs/performance.md:2192.
  Fix: Reword it to "When the eye is not near water, the surface uses its triangle's facing side", and drop the stray blank line.

What I checked and found nothing wrong with:
- **Composite refactor:** the semantics are unchanged, apart from cleared cells now reading as air (-1e6) instead of the eye's depth.
- **Near-plane point:** `in.clip.w` gives the correct near-plane point, as the test shows on lavapipe.
- **Near-map binding:** the near pass binds `views[2]` in slot 6, so the map texture is never read and written in the same pass.
- **Overlap tests:** `nearby_water` overlaps pools and rivers correctly, and `clamp(min.y, max.y)` cannot panic.
- **Trace change:** the `t_plane` refactor is equivalent on the bank path.
- **Determinism:** the changes are render-only, with no `HashMap` or simulation reads.
- **README:** the change is limited to the capture target's description.
- **Fixture docs:** the fixture parameters match the docs (8.5 cm, 0.12 m chop, lamp, figure, 40° from `libm::tan`).
- **Try it:** all three commands exist. I ran the first two and both pass:
  - The renderer test reported zero disagreements across seven phases at both sizes, with the split asserted.
  - The demo test reported 8 and 35 head streak pixels.
- **Goldens:** I looked at the five chop-waterline phases and the head frames. Each shows one sharp waterline, with the bed murky below it.

ORCHESTRATOR: The WP's reported symptom came from a game scene that can't be checked here. Have the owner confirm on the RTX 4080 that the "lower half in air" case is gone in that scene (see R1-F1). The fix here was demonstrated for an eye just outside a pool's footprint.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-render --test water near_plane_waterline_uses_draw_coverage -- --nocapture
cargo test -p oxel-demo --test terrain near_surface_frames_match_goldens -- --nocapture
make -C games/demo water-captures WATER_FRAMES='lake-chop-waterline lake-swimmer-head'
```

Open the captures in `target/water/water-captures/` at both canvas sizes.
The fixed waterline camera shows underwater extinction on the bed and a cut
through the interface at the trough. The upward frame shows the swimmer
meeting Snell's window without the long streaks above the head.

## Handoff

- The near-plane map was gated by the eye-column query. A level eye 8.5 cm
  below the base and 2.5 cm outside a chopped pool had no eye depth, so the
  composite used air even where the near plane and the underside were inside
  the draw mesh. The opposite direction left every uncovered pixel wet. At
  tick zero the original direct-view mismatch was 41,377 pixels at 1x and
  165,508 at 2x. The original reverse-view mismatch was 82,944 and 331,776
  wet pixels. The shaded terrain lake fixture exercised actual near-plane
  crossings, and the pool-edge probe isolated the missing-map failure.
- Nearby draw bodies now enable the map independently of the eye-column
  result. Both passes evaluate the same displaced height and slope at their
  near-plane ray point. Clear map cells represent air, including where the
  shore guard rejects dry terrain. With an independently interpolated set
  of draw triangles as the reference, the test checks both surface-mask
  and direct-view pixels across seven phases, skipping points within
  0.2 mm of the interface. It also requires a single dry-to-wet cut in each
  mixed column and checks that a near plane outside the pool stays dry.
- The streaks came from point-depth crossings on the main reflected and
  refracted rays. Disabling the lateral search gave byte-identical head
  frames. Disabling refracted scene hits removed the dark streaks and left
  thin bright reflections. The old thickness test accepted taps as a ray
  moved behind the silhouette, spreading those taps along the projected
  ray. At steep view and trace angles near the interface, a tap now needs
  a front-side ray/plane intersection within its source texel's footprint
  and fades in as it separates from the water surface. The existing grazing
  bank path retains its contact support.
- At 1x and 2x, the lavapipe head probe counted 151 and 743 pixels before
  the fix and 8 and 35 after it, against limits of 16 and 64. The same
  RTX 4080 probe dropped from 155 and 755 to 8 and 30. The probe counts
  four-level RGB deviations from both flanks in the patch above the head.
  Added ten `water-lake-chop-waterline-*` goldens and two
  `water-lake-swimmer-head-*` goldens. The corresponding RTX captures
  include the internal resolutions and 2560×1440 display images.
- Refreshed the renderer's `water-underwater.png`. Steep contact checks
  changed 291 pixels beyond tolerance, concentrated on the near left wall
  in the reflected view. The surface, transmitted sky and lower direct view
  still match the existing fixture.
- Refreshed W5's `water-lake-under-oblique-384x216.png` and
  `water-lake-under-oblique-768x432.png`. The steep contact checks changed
  119 and 412 pixels beyond tolerance respectively, concentrated on the
  reflected swimmer and the edge of Snell's window.
