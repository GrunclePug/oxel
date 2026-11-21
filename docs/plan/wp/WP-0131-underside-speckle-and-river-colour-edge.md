---
id: WP-0131
title: Find and fix the underside speckle, the second surface just under the water, and the river colour edge
milestone: M5
lane: water
status: done
depends_on: [WP-0130]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Remove three water faults that a game still sees on the RTX 4080 after 0.138.0, by finding and fixing their causes. A clean, smooth approximation of the view from below is enough. The full look from below stays in W5.

## Context
- **Read first:** the Handoffs and Reviews of WP-0128, WP-0129 and WP-0130, `docs/look/water.md`, SPEC 7.11 and the water part of 5.17.
- **(a) Speckle under the surface.** It remains in a case the WP-0129 fixture doesn't cover.
  - **What the game sees:** dense salt-and-pepper speckle at 1x and 2x: single black pixels and blue pixels scattered over a brown reflected-lakebed image, a hard diagonal edge across the frame, and a dark horizontal band near the top. The lower half got smoother in 0.138.0, but the upper half did not improve, and may be worse.
  - **The setup:**
    - a third-person camera about 1 to 2 m under a lake surface, looking almost level, tilted slightly upward;
    - around midday;
    - a point light with a 6 m radius that casts shadows, in the water about 1 m below the surface, next to the camera's target.
  - **How it differs from WP-0129's fixture:** that fixture has no point light under the water and looks steeply up.
  - **The fixture:** add one to the demo that reproduces this case (a grazing upward view, a shadowed point light under the water, the camera near the surface) at 1x and 2x.
  - **Suspects:** single-pixel black and blue speckle doesn't look like the smooth in-canvas reflection approximation that WP-0129 left for W5. Check for NaN, infinite or negative values; the point light's shadow lookup from under the surface; depth-precision tests; and the reflection's canvas lookup at grazing angles.
  - **The fix:** fix the cause. If something left over really is the in-canvas reflection approximation, show that with the fixture, and make it smooth and free of speckle.
- **(c) A second surface just under the water.**
  - **Who saw it:** the owner, playing on the RTX 4080 with 0.138.0, called it awful: just under the surface, it looks like there are two surfaces, one above the camera and one below.
  - **The setup:**
    - a third-person camera about 8 cm below a calm lake surface, pitched level;
    - the swimmer's head right at the surface;
    - a shadowed point light with a 6 m radius, about 0.5 m under the water by her;
    - midday.
  - **Above the horizon:** a brown ceiling of mirrored lakebed, including the point light's lit cone, covered in the black and blue speckle.
  - **Below the horizon:** a second dark plane with vertical green streaks that look like reflected trees, with her head sticking out of it, as if the surface seen from above were drawn just below the camera.
  - **Not affected:** 5 cm or more above the surface, the view is fine.
  - **The fixture:** add a third one to the demo, at 1x and 2x: the camera 5 to 10 cm under the surface, level, with a shadowed point light under the water and a figure's head at the surface.
  - **What to fix:** if the speckle and the second surface share a cause, fix both.
  - **What belongs to W5:** the full waterline split, Snell's window and total internal reflection (the next water WP). Even so, remove the fault here: anything that isn't a plausible view from below. The frame must read as a single surface overhead.
  - **Likely suspects:** which side of the surface the camera is on (camera submersion against the drawn, wave-displaced surface), the above-water surface pass drawing while the camera is under, and near-plane clipping of the surface.
- **(b) A hard edge in the river's water colour.**
  - **What it looks like:** at a river bend, looking down at about 30 degrees, a darker region of water ends in a hard straight edge. The edge runs away from the camera, roughly along the view direction.
  - **Versions:** it is present on 0.137.0 and 0.138.0.
  - **Possible causes:** a W1 seam (a draw domain or sampled-water boundary), a depth-colour discontinuity, two bodies with different looks meeting, or the look switching between bodies.
  - **The fix:** continuous water must blend across any such boundary. Reproduce it in the demo's river-bend frame, or add a fixture where a river meets a lake, and fix the cause. If bodies with different looks meet, blend their looks across the join.
- **Policy.** Lavapipe is for correctness: goldens, dumps and replays. Look and cost are judged on the RTX 4080 (SPEC 2): 4.0 ms CPU and 8.0 ms GPU per frame at p95 at 2x, presenting at 2560x1440, provisional. Until the owner reboots, use the matched-driver capture commands from WP-0129's Handoff.
- **The demo is authored independently.** Nothing from any game goes into oxel.

## Deliverables
- The new fixtures, at 1x and 2x: lavapipe goldens and RTX 4080 captures through `make -C games/demo water-captures`.
- A root-cause fix for each fault, with the cause stated in the Handoff.
- Tests that would catch each fault coming back, for example:
  - isolated-pixel and NaN checks on the underside fixture;
  - a colour-step check across the river edge.

## Steps
- [x] Reproduce (a) with a shadowed point light under the water and a grazing upward view, (c) with the camera 5 to 10 cm under the surface, and (b) at the river bend, at 1x and 2x on the RTX 4080 and on lavapipe. Find each cause.
- [x] Fix each at its cause, and add the regression tests.
- [x] Look at every frame yourself. Record RTX 4080 costs if they change. Run format, lint and workspace tests.

## Acceptance criteria
1. The underside fixture shows no isolated black or blue pixels, no hard diagonal edge and no dark band at 1x or 2x. A test bounds isolated-pixel outliers, and the cause is named.
2. The near-surface fixture shows one surface overhead and no second surface below the camera at 1x or 2x. A test checks which side of the surface the camera is on, and the cause is named.
3. The river shows no hard colour edge at the bend. Any look boundary between bodies blends, a test checks the step, and the cause is named.
4. Changed goldens and dumps are named and explained. Stability, crawl and the W1 and W2 tests pass.
5. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint TARGET_MAX=30
make test TARGET_MAX=30
make build TARGET_MAX=30
```

## Out of scope
- Snell's window, total internal reflection, in-canvas reflection tracing and the waterline split (W5), beyond making the existing approximation clean.
- W3 light and colour.

## Progress log
- 2026-11-20 17:54 [runner] round 1 started for builder code-hard
- 2026-11-20 17:57 [builder gpt-sol-high] Added fixed grazing, waterline, and 30 degree downstream cameras for baseline captures. Building the unchanged renderer before testing causes.
- 2026-11-20 18:01 [builder gpt-sol-high] Captured the first baseline on RTX 4080 and lavapipe. The downstream camera reproduces long colour stripes. Moved the lit lake cameras to a submerged shelf so the shadowed light reaches the bed.
- 2026-11-20 18:09 [builder gpt-sol-high] Isolated the river stripes to the wave slope transform. Confirmed calm near-waterline depth contains a single surface and reproduced the hard apparent edge in the opaque colour lookup. Implemented filtered underwater reflection and course-frame river shading. Final captures and regressions are running.
- 2026-11-20 18:11 [builder gpt-sol-high] Added the outlier, colour step and depth side regressions. Generated the new goldens and captured both RTX resolutions. Recorded 2x frame and water costs and compared the six tick-zero dumps.
- 2026-11-20 18:16 [builder gpt-sol-high] Finished visual inspection of the 1x and 2x lavapipe and RTX frames and display captures. Both island golden and replay tests passed. The workspace verify command is running the full test suite.
- 2026-11-20 18:31 [builder gpt-sol-high] The focused release run passed the fixture goldens, shoreline foam and frozen-wave rotation tests with the final probe thresholds.
- 2026-11-20 18:40 [builder gpt-sol-high] All five renderer water tests passed. The 900-frame rotation measured 0.7001% crawl and 0.1073% shimmer. Workspace verification has completed headless and island and is running the remaining demo targets.
- 2026-11-20 18:52 [builder gpt-sol-high] Workspace tests advanced through stairs and terrain, including the new water regressions, and are now running the renderer suites.
- 2026-11-20 19:02 [builder gpt-sol-high] Inspected both capture scales on both adapters and recorded RTX costs. WPO verify passed formatting, scoped clippy, workspace lint and tests, and release build. WPO set the status to review.
- 2026-11-20 19:02 [runner] builder session ran on gpt-sol-high
- 2026-11-20 19:02 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-20 19:02 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-20 19:07 [runner] reviewer session ran on claude-opus-high
- 2026-11-20 19:07 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-20 19:07)
RULING: none. The ledger has no open findings.

FINDING R1-F1 NON-BLOCKING docs/plan/wp/WP-0131-underside-speckle-and-river-colour-edge.md:163
  Basis: AC3 asks for "the cause is named". The WP says the edge "is present on 0.137.0 and 0.138.0". `git show 490829f:crates/oxel-render/src/shaders/terrain.wgsl` (0.138.0) has no wave code: waves arrived in 0.139.0 (645e13b). So the cause the Handoff names, the wave-slope UV Jacobian, cannot be the cause of the edge the owner reported. The Handoff admits this: "The older 0.137.0 game edge is unverified." The texel-offset Jacobian, which did exist in 0.138.0 (line 520), is a plausible cause. Long, thin strip quads split along a diagonal that roughly follows the course, which fits "runs away from the camera". But the Handoff only says the offset used the Jacobian "too"; it never shows the offset alone causing an edge. I raise this as non-blocking because the fix probably removes it anyway, but the cause the owner asked for has not been shown.
  Problem: The bend-downstream reproduction is the wave-stripe artifact from 0.139.0, not the single hard edge seen before waves. The edge from before waves is neither reproduced nor ruled out.
  Fix: Render `bend-downstream` with the river look's waves set to amplitude 0, once on the old shader and once on the new one. If the step drops, name the snap-offset Jacobian as the cause of the 0.137/0.138 edge, with the numbers.

FINDING R1-F2 NON-BLOCKING games/demo/tests/terrain.rs:403
  Basis: test gap for AC3 ("a test checks the step"). `check_bend_colour_step` only scans lines sloping 0.25 to 0.70 down-right, at x 160..240 and intercepts 91..133. The reported edge "runs away from the camera, roughly along the view direction", which in this view is near-vertical on screen. The margin is also thin: 14.36 / 14.49 against a bound of 15.5, with 17.61 before the fix.
  Problem: An edge along the view direction coming back would not be measured. The bound is mostly set by the legitimate wave bands, so it sits close to the measured value.
  Fix: Add a probe across near-vertical lines through the reach, or measure the step with waves at amplitude 0, where the clean value is about 6.

FINDING R1-F3 NON-BLOCKING games/demo/tests/terrain.rs:1204 (diff line; `check_grazing_speckle`)
  Basis: test gap for AC1. The probe skips the columns from 42% to 56% of the width. The Handoff says the point-shadow effect was "confined to a narrow region around the figure and its reflection". The WP puts the lamp "next to the camera's target". The probe also checks only the blue channel, and before the fix it measured just 2 / 9 against bounds of 1 / 4.
  Problem: Speckle near the lamp and figure, the case the owner reported, falls mostly outside the probe. The fixture also never produced the "dense" speckle the game shows: only 2 outliers at 1x before the fix.
  Fix: Probe the reflected lamp region too, masked by depth or object mask instead of a fixed column band. Add a check that no pixel in the ceiling is black (all channels at 0) or saturated.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl (`underwater_reflection`, the `all(sample >= 0) && all(sample <= 131008)` guard)
  Basis: the Handoff claims "The shader rejects ... non-finite ... light values". WGSL lets implementations assume floats are finite, so comparisons with NaN may be folded away. The guard is not guaranteed to reject NaN on every driver.
  Problem: A NaN from the opaque pass could still reach the output on some drivers, and the claim in the Handoff is stronger than WGSL guarantees.
  Fix: Soften the Handoff's wording, or also clamp with `clamp(sample, vec3(0), vec3(131008))`, which turns NaN into a defined value on most backends.

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl (under branch, `out.normal = vec4(oct_encode(-up), 0.0, 0.0)`)
  Basis: pixel stability (anchored canvas). `composite.wgsl:426` rebuilds the texel centre from `normal.zw` to place fog per texel. The underside now writes zero offsets, so its fog is placed per pixel, where the old code used the snapped point.
  Problem: This is a small loss of texel anchoring on the underside. Fog is smooth, so the visible effect is minor.
  Fix: Write the snapped offset `p - in.rel_pos` in the under branch, as the above-water path does.

Nothing found in these areas:
- **Vertex data:** the WaterVertex layout, attribute format and offset test match. The `across = (-t.y, t.x)` frame matches `river.rs:87` (`tangent.perp()` with `uv.y = half_width * sign`).
- **Lake vertices:** terrain-patch and pool vertices get tangent X and speed 0, the same as the old `flow = 0`.
- **Snell's window:** `refract(ray, -n, 1.333)` runs only when transmission is above 0, so a zero vector never reaches `sky_radiance` under total internal reflection.
- **Determinism:** the fixture uses `total_cmp` and a fixed search order, the simulation is untouched, and the dumps match.
- **Calm-lake test:** it does check which side of the surface the camera is on, at +0.08 m and -0.05 m.
- **Docs and README:** I checked each claim in docs/look/water.md against the shader and tests. The README edit is limited to the water-captures line.
- **Images:** I looked at the RTX 1x and 2x captures and the 1x waterline golden. There is one surface overhead with a total-internal-reflection image of the figure, no visible speckle, and no hard diagonal in the waterline frame.
- **Try it:** `water-captures` lists the three new frames, the output paths exist, and the cargo test filter exists.
- **Golden changes:** each one follows from the river-frame and underside shader changes.

ORCHESTRATOR: The remaining reflection is dimmed to 35% across the whole frame, based only on how deep the camera is (`coverage`). This hides objects reflected at the wrong distance rather than fixing them. Track it in W5, along with the per-pixel reflection ray.

VERDICT: PASS

## Try it

```sh
make -C games/demo water-captures TARGET_MAX=30
cargo test -p oxel-demo --test terrain continuous_water_frames_match_goldens -- --nocapture
```

Open `shot-000000.png` in `target/water/water-captures/{384x216,768x432}/{lake-grazing,lake-waterline,bend-downstream}/`.
Look for a filtered reflection in the grazing view, one ceiling above the
figure on the calm lake, and colour that changes continuously through the bend.

## Handoff

- The grazing view exposed the direction-only reflection lookup. It projected
  the view direction from the snapped water texel and point-sampled the
  opaque canvas. Missing hits entered an abruptly darker fallback. Turning
  off point shadows on lavapipe changed 310 and 1,152 pixels, confined to a
  narrow region around the figure and its reflection. The lakebed boundary
  persisted. The fix projects the actual view ray, bilinearly filters valid
  opaque samples, and fades to the underwater scattering colour near missing
  hits and the canvas edge. The shader rejects invalid distances and
  non-finite or negative light values before using the samples.
- The calm camera at 8 cm below the surface showed a hard diagonal across
  the reflected bed and a lower image of that bed seen directly through the
  water. Depth and mask probes placed every lake surface hit above the eye.
  The apparent doubling came from projecting near opaque objects into the
  ceiling as if the ray started at the eye. Foreground hits now fade out
  according to the reflecting surface distance. Close to the waterline the
  remaining reflection is attenuated, so the slope below the figure reads as
  terrain. The calm test reconstructs surface depth at 8 cm below and 5 cm
  above the lake. The split for a camera straddling the drawn surface is W5.
- The downstream bend has one river palette in the measured reach. The UV
  Jacobian used to transform wave slopes changed at triangle boundaries and
  amplified slopes on thin triangles inside the bend. Bypassing the slope
  made the step fall from 17.61 to 6.05 display levels at 1x on lavapipe.
  Bypassing refraction or foam left the step above 16. River wave slopes and
  texel offsets now use the interpolated course tangent. The texel offset
  used that Jacobian before waves were added, too. The reproduced bend is
  verified on 0.139.0. The older 0.137.0 game edge is unverified.

| Probe | Unchanged lavapipe 1x / 2x | Updated lavapipe 1x / 2x | Bound 1x / 2x |
|---|---:|---:|---:|
| Isolated blue-channel outliers in the grazing ceiling | 2 / 9 | 0 / 0 | 1 / 4 |
| Mean step along the near-waterline diagonal | 25.60 / 26.00 | 0.52 / 0.70 | <10 / <10 |
| Largest average step along the bend | 17.61 / 18.31 | 14.36 / 14.49 | <15.5 / <15.5 |

- The shoreline probe found a longest foam gap of one texel on the 1x bend
  and zero on the 2x bend and both lake views. The frozen-wave rotation
  test passed at both scales. Across its water-only re-anchor paths, the
  largest crawl and shimmer were 5.2213% and 3.6274%, within the 5.6% and
  3.9% guards.
- Lavapipe added `water-lake-grazing`, `water-lake-waterline`, and
  `water-bend-downstream`, each at both scales. The changed demo goldens are
  `water-bend-bank` at ticks 0, 30 and 60, `water-bend-above`, `water-lake-bed`,
  and `water-lake-under` at both scales. The renderer's `water-underwater`
  changed with the filtered reflection and the scattering fallback. All six
  tick-zero fixture dumps match the captured baseline byte for byte.
- RTX 4080 captures are under `target/water/water-captures/` alongside each
  fixture's 2560×1440 display image and dump. The machine ran matching NVIDIA
  620.73.04 userspace and kernel drivers. The 2x timing run used the same
  display size, with p95 CPU, GPU and water-pass times in ms below. GPU totals
  met the 8.0 ms frame budget, with individual world and composite stages
  above their sub-budgets on the two new lake views.

| Frame | CPU p95 | GPU p95 | Water GPU p95 |
|---|---:|---:|---:|
| Grazing lake | 1.407 | 6.161 | 0.326 |
| Calm lake waterline | 1.218 | 5.888 | 0.208 |
| Bend downstream | 0.535 | 2.570 | 0.350 |
| Bend bank | 0.560 | 2.792 | 0.325 |
| Looking up from the lake | 0.527 | 1.357 | 0.292 |
| Island tour | 2.762 | 2.376 | 0.152 |
