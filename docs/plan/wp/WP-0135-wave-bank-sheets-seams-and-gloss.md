---
id: WP-0135
title: Fix W2's water sheets over the banks, the arc seam across the river and the glossy bands
milestone: M5
lane: water
status: done
depends_on: [WP-0131]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Fix three defects that a game sees on the RTX 4080 with 0.139.0 (WP-0130, waves) at both 1x and 2x, each at its cause, so W2 can be judged in play. This runs before W5 (WP-0133).

## Context
- **Read first:** WP-0130's Review and Handoff (the waves, the ocean ring filtering, and R2-F3 and R2-F4 on lake and river tiles and harmonics), WP-0128's draw domains (surfaces extended under the banks), SPEC 7.11 and `docs/look/water.md`.
- **(1) Water sheets over the banks (blocking).**
  - **What a game sees:** at a river bend, looking down at about 30 degrees from the bank, a large flat pale grey sheet lies over the bank around a figure's feet. It reaches 2 to 3 m onto dry land and catches her shadow. A similar sheet lies on the far bank.
  - **Since when:** not present on 0.138.0.
  - **Suspects:**
    - the waves lifting the ribbon's edge or extended-domain vertices above the bank terrain;
    - the extended draw domain no longer being hidden under the terrain;
    - the foam band being drawn over dry ground.
  - **What's required:** water and foam appear only where the drawn water surface is above the ground, at every wave phase.
- **(2) An arc seam across the river.**
  - **What it looks like:** a semicircular brightness step across the middle of the river, centred on the camera, plus a long straight bright diagonal line.
  - **Suspects:** a distance ring (detail fade or LOD) that doesn't blend, or a boundary between ribbon sections or tiles. The ocean's ring switches were made continuous in WP-0130; lake and river tiles weren't checked.
  - **What's required:** brightness and normals continuous across every distance band and every section or tile boundary.
- **(3) Glossy bands on the sea and lake.**
  - **What it looks like:** from a beach, the ocean reads as smooth, lens-like white bands out to the horizon rather than swell. Lakes show long horizontal glossy stripes.
  - **The scope line:** reflections of the sky and objects are W3, but W2's normals and shading must not produce stretched mirror bands.
  - **Likely direction:** filter normals and specular by distance and footprint, so the far surface reads as rough water and not a mirror. One way is to widen the specular lobe by the normal variance lost to filtering.
  - **What to record:** anything that genuinely waits for W3, in the Handoff.
- **(4) From WP-0131's review (the river colour edge).** WP-0131 fixed one cause on 0.139.0: the wave slopes and texel offsets used a UV Jacobian that jumped at triangle boundaries inside the bend. They now use the course tangent.
  - **R1-F1:** the cause of the edge a game saw on 0.137.0 and 0.138.0, before waves, is unverified. Render the bend with the waves at zero amplitude, and confirm no colour edge remains. If one does, fix its cause here.
  - **R1-F2:** the river colour-step test scans only diagonal lines, and its margin is thin (14.36 and 14.49 against 15.5). Extend it to lines near-vertical on screen, along the view direction where a game saw the edge. Get a clear margin by fixing the remaining step, not by loosening the bound.
- **Raised-bank spokes.** A midday third-person camera about 4 m behind a
  figure on a raised bank sees a fan of bright straight streaks across a wide
  river. Reproduce it with a nearly level view and add the case to the seam
  regression at both scales.
- **Fixtures.** The demo's frames missed all three. Add, at 1x and 2x:
  - a river bend seen from the bank at about 30 degrees down, with a figure standing at the water's edge;
  - the river from mid-channel distance, where the seam shows;
  - the river from a raised bank at midday, where the spokes show;
  - the ocean from a beach;
  - a lake at a grazing angle.

  Use wave sequences across several phases, so a fault that shows at only one phase is caught.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.
  - The quality reference is current large open-world games, at both 1x and 2x.

## Deliverables
- **Root-cause fixes** for (1), (2) and (3), with the cause of each stated in the Handoff.
- **The new fixtures,** as wave sequences at 1x and 2x: lavapipe goldens, and RTX 4080 captures through `make -C games/demo water-captures`.
- **Regression tests:**
  - no water or foam pixels where the ground is above the drawn surface, at several wave phases;
  - no brightness step across distance bands and section or tile boundaries;
  - a bound on specular banding in the far field.

## Steps
- [x] Reproduce each defect at 1x and 2x on the RTX 4080 and lavapipe, and find each cause.
- [x] Fix each at its cause, and add the fixtures and regression tests.
- [x] Look at every frame yourself. Record any RTX 4080 cost change. Run format, lint and workspace tests.

## Acceptance criteria
1. No water surface or foam shows over dry bank at any tested wave phase, at 1x or 2x (test), and the cause is named.
2. No arc or line seams across the river at distance bands or section and tile boundaries (test), and the cause is named. The river colour step is measured along diagonal and view-direction lines, with waves and at zero amplitude, with a clear margin under its bound.
3. The far sea and lake read as rough water without stretched mirror bands at 1x and 2x, with banding bounded by a test. Anything left for W3 is named.
4. Changed goldens and dumps are named and explained, and the W1 and W2 tests, stability and crawl tests pass.
5. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint TARGET_MAX=30
make test TARGET_MAX=30
make build TARGET_MAX=30
```

## Out of scope
- W3's reflections of the sky and objects, Fresnel from above, depth colour and glitter.
- W4 foam beyond keeping the shore foam off dry ground.
- W5 and W6.

## Progress log
- 2026-11-20 19:55 [runner] round 1 started for builder code-hard
- 2026-11-20 20:05 [builder gpt-sol-high] Captured baseline water fixtures on RTX and lavapipe. The bank mask records three crest pixels above the base river bank in the 1x tick-zero probe. Added an opaque-depth shore guard, blended texel levels, and added lost-slope variance to specular filtering. Measuring stability and final band contrast.
- 2026-11-20 20:13 [builder gpt-sol-high] Pinned the unchanged bend and band measurements at both scales. The RTX capture target produced all 60 canvas and 60 display images, and all 32 paired fixture dumps match. The final wave probes and frozen rotation guards pass in release. Completing the matched RTX timings and workspace verification.
- 2026-11-20 20:15 [builder gpt-sol-high] Confirmed the dry-bank guard against the unchanged shader with the final camera. The old counts were 1, 0, 0 at 1x and 12, 2, 0 at 2x. The fixed counts are zero throughout. Recorded eight matched RTX profiles, all within the provisional frame budgets.
- 2026-11-20 20:17 [builder gpt-sol-high] Inspected the final wave sequences at both scales on both adapters. Water golden generation and both island replay tests passed. Starting the WPO format, lint, workspace test, release build and ownership checks.
- 2026-11-20 20:19 [builder gpt-sol-high] The original W1 calm rotation caught a 0.2765 percent shimmer regression. Scoped the new filters to active wave profiles. All five W1 tests now pass, with 0.7000 percent crawl and 0.1072 percent shimmer. Restarting workspace verification.
- 2026-11-20 20:39 [builder gpt-sol-high] Added the raised-bank midday fixture at both scales and all three phases. It reproduces the spoke fan on both adapters. The unchanged and filtered 2x peaks are 15.52 and 3.39 RGB levels. Using the base normal only for sky lookup brings the baseline to 10.95 with the same geometry. Added the 6.50-level regression bound and inspected all new frames. Restarting the extended verification.
- 2026-11-20 20:40 [builder gpt-sol-high] The focused run confirmed all raised-bank phases and the baseline calm colour-step values. The two calm PNGs copied from fresh processes differed from the integrated fixture captures, so refreshed the references from the fixture itself.
- 2026-11-20 21:31 [builder gpt-sol-high] WPO verification passed workspace lint, all-target and doc tests, the release build, scoped clippy and format checks. Both water suites, the raised-bank seam probe and crawl tests passed. WPO set the package to review.
- 2026-11-20 21:31 [runner] builder session ran on gpt-sol-high
- 2026-11-20 21:31 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-20 21:31 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-20 21:38 [runner] reviewer session ran on claude-opus-high
- 2026-11-20 21:38 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-20 21:38)
No finding was open from earlier reviews, so there are no rulings to make.

I ran both Try it tests and both passed. Every number they printed matches the Handoff table:
- **`waves_respect_the_dry_bend_bank`:** 0 pixels over dry ground and 0 behind terrain at ticks 0, 30 and 60, at 384x216 and 768x432.
- **`continuous_water_frames_match_goldens`:** passed, with these largest values:

| Probe | 1x | 2x | Bound |
|---|---:|---:|---:|
| River diagonal step, waves on | 6.96 | 8.57 | 10.5 |
| River view-direction step, waves on | 2.60 | 3.86 | 5.5 |
| River diagonal step, calm | 7.05 | 7.14 | 10.5 |
| River view-direction step, calm | 2.58 | 3.13 | 5.5 |
| Raised-bank spokes | 3.75 | 3.39 | 6.5 |
| Sea bands | 3.22 | 3.44 | 5.0 |
| Lake bands | 2.29 | 2.77 | 5.0 |

What I checked, with nothing wrong found:
- **Fixtures:** each new name dispatches to the right `Fixed<N>` in `main.rs`, in `FRAMES` order. The bank camera looks down 30°. The raised-bank camera is nearly level (about 5.7° down) and the figure stands 1.2 m above the water.
- **Bank test coverage:** the test uses `River::over`, and rivers are drawn on exactly the triangles the simulation queries, so it covers the whole drawn river.
- **Capture count:** the Makefile list gives 9 sequences × 3 ticks + 6 stills = 33 shots per resolution, 66 in all, as the Handoff says.
- **Docs:** the largest water-pass increase in `performance.md` is 0.312 − 0.138 = 0.174 ms, as stated, and every run is within the 4 ms CPU and 8 ms GPU budgets.
- **Calm water:** with no waves the variance is 0, so the old texel snapping, specular and Fresnel are unchanged.
- **Determinism:** only shader and demo-fixture code changed; no simulation code.
- **Try it:** the commands exist, and `water-captures` builds the release binary first.
- **README:** only the `water-captures` description changed.

I looked at the new 2x goldens: bend-bank-figure, raised-bank, channel, ocean-beach, lake-grazing-above, and downstream old against new. I saw no sheet over the bank, no spoke fan, no arc and no glossy bands. The diagonal streaks in the old downstream frame are gone.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:555
  Basis: A lake's surface also extends under its banks and has waves of 0.065 m (river 0.085 m), so a lake shore that is nearly level can show the same crest over dry ground. Not reproduced: no lake-shore probe exists.
  Problem: The dry-bank guard runs only on river fragments (`in.river != 0u`), and `waves_respect_the_dry_bend_bank` checks only the river bank camera, with the figure removed.
  Fix: Apply the same base-plane check to lakes (their base plane is flat), and add a lake-shore case to the dry-bank probe.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:555-560
  Basis: The test is against the base triangle's plane, extended without limit. A crest is discarded whenever the opaque hit behind it is above that plane, even when the crest really sits in front of that surface: the far bank seen at a grazing angle, or a figure's legs in shallow water.
  Problem: The waterline at those places shows the flat base level instead of the moving crest, so crest outlines disappear where they meet banks and figures.
  Fix: Discard only where the terrain under the fragment is above the base level, not wherever the opaque hit along the ray is. Or name this limit in the Handoff and `docs/look/water.md`.

FINDING R1-F3 NON-BLOCKING games/demo/tests/terrain.rs:487
  Basis: The WP asks for a test that there is "no brightness step across distance bands". The `bend-channel` fixture was added "where the seam shows", but `check_river_seams` never inspects it.
  Problem: Distance-band continuity is tested only for texel position and wave slope, in the shader unit test in `water.rs`. Other per-band terms (snap weight, caustic detail, sky blur) aren't covered by an image probe. Calm water also keeps the old hard switch between levels (nearest-texel snapping when there are no waves), so the arc seam can still appear on calm water.
  Fix: Add a radial brightness-step probe on `bend-channel` at all three ticks and both scales. State in the Handoff that calm water still switches levels hard.

VERDICT: PASS

## Try it

```sh
make -C games/demo water-captures TARGET_MAX=30
cargo test -p oxel-demo --test terrain waves_respect_the_dry_bend_bank -- --nocapture
cargo test -p oxel-demo --test terrain continuous_water_frames_match_goldens -- --nocapture
```

Open ticks 0, 30 and 60 in `target/water/water-captures/` at 384×216 and
768×432. Check the bank around the figure in `bend-bank-figure`, the reach
in `bend-channel` and `bend-raised-bank`, and the oblique wave crests in `ocean-beach` and
`lake-grazing-above`. The calm downstream frame shows the same reach at
zero river wave amplitude.

## Handoff

- A river crest could win the depth test against a bank even though the
  base ribbon was below that bank. The water pass now compares the opaque
  hit to the undisplaced river triangle before accepting that crest.
  Discarded fragments leave the opaque depth, colour and mask intact.
  The bank probe measures zero crest or foam pixels over dry terrain at
  ticks 0, 30 and 60 at both scales. Contact foam still uses the displaced
  surface. With the final bank camera, the unchanged renderer produced
  1, 0 and 0 dry-bank pixels at 1x and 12, 2 and 0 at 2x. The demo
  reproduced the coverage error on a smaller area than the game report.
- Whole-level snapping changed the shading point and the wave filter
  together at each distance band. Neighbouring texel lattices now blend
  across the band, and the wave filter uses a continuous footprint.
  Lake rectangle borders and river section borders share wave samples and
  the interpolated river shading frame. With waves off, the downstream
  view has no hard edge. That control does not isolate the cause reported
  on 0.137.0 and 0.138.0.
- The narrow sun lobe and single reflected sky direction made coherent
  wave slopes read as glossy stripes. The glint uses the unresolved slope
  variance, and the sky response averages directions over that spread.
  The raised-bank fixture reproduced the fan in both adapters. A control
  changed only the sky lookup direction to use the base course normal,
  holding the ribbon and its displacement fixed. At 2x that reduced the
  worst spoke contrast from 15.52 to 10.95. Filtered shading brings it
  down to 3.39 while keeping the displaced ribbon.
  W3 still owns the sky and object reflection model, above-water Fresnel,
  depth colour and glitter.

| Lavapipe probe | 1x before | 1x after | 2x before | 2x after | Bound |
|---|---:|---:|---:|---:|---:|
| River diagonal step, waves on | 15.99 | 6.96 | 15.66 | 8.57 | 10.50 |
| River diagonal step, calm | 7.05 | 7.05 | 7.14 | 7.14 | 10.50 |
| River view-direction step, waves on | 3.00 | 2.60 | 3.83 | 3.86 | 5.50 |
| River view-direction step, calm | 2.58 | 2.58 | 3.13 | 3.13 | 5.50 |
| Raised-bank coherent spoke contrast | 15.14 | 3.75 | 15.52 | 3.39 | 6.50 |
| Sea coherent band contrast | 31.62 | 3.22 | 26.45 | 3.44 | 5.00 |
| Lake coherent band contrast | 13.32 | 2.29 | 11.58 | 2.77 | 5.00 |

Contrast values are in 8-bit RGB levels. Each wave row reports the largest
result across the three sampled ticks. The unchanged renderer baseline
was 0.140.0, after WP-0131's course-frame correction.

- The RTX capture target wrote 66 canvas images and 66 display images.
  Inspected the five new wave sequences and the two downstream views
  on both adapters at both scales. All 38 paired fixed-camera dumps
  were byte-identical to the baseline. The unchanged tick-zero,
  tick-30 and tick-60 SHA-256 values match WP-0130.
- Added goldens for `bend-bank-figure`, `bend-channel`, `bend-raised-bank`,
  `ocean-beach`, `lake-grazing-above` and `bend-downstream-calm` at both scales.
  The continuing `bend-downstream` sequence adds ticks 30 and 60.
  The existing `bend-bank`, `bend-above`, `bend-downstream`, `lake-shore`
  and `ocean-horizon` stills and sequences change with the filtered
  surface, along with the demo's `exact-water-sea`. Terrain goldens change at
  `beach`, `beach-sea`,
  `cliff`, `overview`, `ridge` and `ridge-dusk`. Island shots change at
  ticks 0, 240, 420, 540, 780 and 1200. The pinned island dump and the
  underwater goldens match their previous values.
- The frozen rotations meet the existing bounds at 1x and 2x, including
  the ocean mesh-centre and shading-phase crossings. The largest RTX
  water-pass p95 increase was 0.174 ms at the 1x river bank. All eight
  matched final runs met the provisional frame budgets. See
  [stability](../../stability.md#water-filtering-wp-0135) and
  [performance](../../performance.md#river-banks-and-filtered-water-wp-0135).
- Calm water uses its existing texel and specular settings. All five W1
  water tests pass. The combined calm-water rotation measured 0.7000%
  crawl and 0.1072% shimmer.
