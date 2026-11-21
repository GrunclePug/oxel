---
id: WP-0131
title: Find and fix the underside speckle, the second surface just under the water, and the river colour edge
milestone: M5
lane: water
status: todo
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
- [ ] Reproduce (a) with a shadowed point light under the water and a grazing upward view, (c) with the camera 5 to 10 cm under the surface, and (b) at the river bend, at 1x and 2x on the RTX 4080 and on lavapipe. Find each cause.
- [ ] Fix each at its cause, and add the regression tests.
- [ ] Look at every frame yourself. Record RTX 4080 costs if they change. Run format, lint and workspace tests.

## Acceptance criteria
1. The underside fixture shows no isolated black or blue pixels, no hard diagonal edge and no dark band at 1x or 2x. A test bounds isolated-pixel outliers, and the cause is named.
2. The near-surface fixture shows one surface overhead and no second surface below the camera at 1x or 2x. A test checks which side of the surface the camera is on, and the cause is named.
3. The river shows no hard colour edge at the bend. Any look boundary between bodies blends, a test checks the step, and the cause is named.
4. Changed goldens and dumps are named and explained. Stability, crawl and the W1 and W2 tests pass.
5. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Snell's window, total internal reflection, in-canvas reflection tracing and the waterline split (W5), beyond making the existing approximation clean.
- W3 light and colour.

## Progress log

## Review

## Try it

## Handoff
