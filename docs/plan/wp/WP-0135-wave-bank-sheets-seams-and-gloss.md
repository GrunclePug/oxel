---
id: WP-0135
title: Fix W2's water sheets over the banks, the arc seam across the river and the glossy bands
milestone: M5
lane: water
status: todo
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
- **Fixtures.** The demo's frames missed all three. Add, at 1x and 2x:
  - a river bend seen from the bank at about 30 degrees down, with a figure standing at the water's edge;
  - the river from mid-channel distance, where the seam shows;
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
- [ ] Reproduce each defect at 1x and 2x on the RTX 4080 and lavapipe, and find each cause.
- [ ] Fix each at its cause, and add the fixtures and regression tests.
- [ ] Look at every frame yourself. Record any RTX 4080 cost change. Run format, lint and workspace tests.

## Acceptance criteria
1. No water surface or foam shows over dry bank at any tested wave phase, at 1x or 2x (test), and the cause is named.
2. No arc or line seams across the river at distance bands or section and tile boundaries (test), and the cause is named. The river colour step is measured along diagonal and view-direction lines, with waves and at zero amplitude, with a clear margin under its bound.
3. The far sea and lake read as rough water without stretched mirror bands at 1x and 2x, with banding bounded by a test. Anything left for W3 is named.
4. Changed goldens and dumps are named and explained, and the W1 and W2 tests, stability and crawl tests pass.
5. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W3's reflections of the sky and objects, Fresnel from above, depth colour and glitter.
- W4 foam beyond keeping the shore foam off dry ground.
- W5 and W6.

## Progress log

## Review

## Try it

## Handoff
