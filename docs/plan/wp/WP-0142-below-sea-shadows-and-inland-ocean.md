---
id: WP-0142
title: Fix the shadow edge on below-sea-level river beds and the ocean showing inland (including the flat fog under it)
milestone: M5
lane: water
status: todo
depends_on: [WP-0140]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Remove the two seams that a game still sees in river water on 0.146.0, each fixed at its cause. Edge A is a shadow discontinuity on the refracted bed. Edge B is continuous ocean showing through inside an inland river. Inland ground below sea level must never show the ocean, whether in rivers, lakes or depressions.

## Context
- **Read first:**
  - WP-0140's Handoff and the `--water-debug` modes;
  - WP-0128, which covers the continuous ocean to the horizon and the extended draw domains;
  - SPEC 7.5, which covers shadows and sun cascades;
  - SPEC 7.11 and `docs/look/water.md`.
- **What the game measured.** It ran every `--water-debug` mode on the RTX 4080 at 2x, at one tick, and measured the mean brightness step across each edge over the same rows (0 to 765 scale).
- **Edge A: the main hard edge.**
  - **Steps by mode:**

    | Mode | Step |
    |---|---|
    | `off` | 9.0 |
    | `no-shadows` | 1.5 |
    | `no-bed-colour` | 0.6 |
    | `no-transmission` | 1.3 |
    | `no-depth-absorption` | 31.7 |
    | `no-reflected-sky` | 26.2 |
    | caustics, foam, lattice, course frame, refraction offset, shore height, reflection trace | 8.7 to 10.7 |

  - **What it is:** the bed seen through the water is shadowed on one side of a straight, world-fixed line and lit on the other.
  - **The `domain` view shows no boundary there.** The whole area is one river ribbon.
  - **Suspects:**
    - the sun shadow map's depth range or cascade coverage clipping terrain below sea level (the bed is about 1.2 to 1.5 m below y = 0), so part of it falls outside the light's near or far range or a cascade split and defaults to shadowed;
    - shadow bias at a cascade edge on underwater terrain.
- **Edge B: the fainter line.**
  - **What it is:** a domain boundary. The `domain` view shows a continuous-ocean region of about 200 x 150 px inside an inland river bend. It runs from mid-channel to the near bank, and its edge lies exactly on the seam.
  - **Steps by mode:** `no-transmission` lowers the step to 2.6. The other modes leave it at 5.5 to 9.1.
  - **Suspects:** a hole in the river ribbon there, possibly from WP-0140's inside-bank collapse, through which the sea-level ocean shows over a bed below sea level; or the ocean winning the depth test against the ribbon.
  - **The deeper issue:** the continuous ocean must be confined to where the sea actually is.
- **Edge B also causes WP-0141's flat fog.** The game traced the flat, maximum-fog lower half just under a river surface to this bug.
  - **Heights:** the eye is at about y = 0.32, 5 to 8 cm under a river ribbon whose base is about 0.37 to 0.40. Sea level and the ocean base are at y = 0. The bed is about -1.2 under the eye and under a figure 3.3 m ahead.
  - **What `--water-debug domain` shows at a failing phase:** the upper half is the river ribbon seen from below, and the whole lower half is the continuous ocean seen from above. It is a flat, opaque sheet just under the eye that hides the bed and the figure.
  - **At a control phase:** only a thin ocean sliver remains at the horizon.
  - **Why it varies with phase:** the ocean's swell (about 0.56 m) moves its surface across the eye.
  - **Knockouts don't help:** none restores the bed at the failing phases (`no-depth-absorption`, `no-transmission`, `no-reflection-trace`, `no-shore-height`).
  - **What to add:**
    - a fixture with the eye a few centimetres under a river ribbon whose bed is below sea level, level, with a figure and a shadowed point light, over several ocean swell phases, at 1x and 2x;
    - a test that, once the ocean is confined, the bed and figure stay visible and the medium agrees per pixel at every phase. It must fail on 0.146.0.
- **To reproduce in the demo.** Author independently, copying nothing from the game:
  - a generated inland river whose bed lies 1 to 2 m below sea level (base y = 0);
  - a bend like WP-0140's `river-seam` reach;
  - the sun from behind-left;
  - an inland depression or lake below sea level, with no sea connection.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
1. **Fixtures.** Add these at 1x and 2x, with lavapipe goldens and RTX 4080 captures:
   - the below-sea-level river bend with sun from behind-left;
   - the inland below-sea-level depression or lake.

   Run every `--water-debug` mode on them and compare against the game's table.
2. **Edge A.** Name its cause and fix it, so underwater terrain is covered by the sun's shadow cascades over its whole depth range. Add a test that the bed's shadow is continuous across cascade and depth-range boundaries, and show that the test fails on 0.146.0.
3. **Edge B.** Name its cause and fix it, so the continuous ocean never shows inland. Add a test: in the domain view of the inland fixtures, no ocean pixel appears, the river ribbon has no holes at the inside bend, and both checks fail on 0.146.0.
4. **Documentation.** Update SPEC 7.11, and 7.5 if the shadow range changes, plus `docs/look/water.md`.

## Steps
- [ ] Reproduce both edges in the demo at 1x and 2x, and confirm the knockout pattern.
- [ ] Fix each at its cause, and add the tests.
- [ ] Look at every frame yourself. Record any RTX 4080 cost change. Run format, lint and workspace tests.

## Acceptance criteria
1. The below-sea-level bed shows no shadow edge at 1x or 2x, and a test that fails on 0.146.0 checks this.
2. No continuous-ocean pixels appear inland, and the river ribbon has no holes at the inside bend. Tests that fail on 0.146.0 check both.
3. Just under a river whose bed is below sea level, the bed and the figure stay visible, and the medium agrees, at every swell phase at 1x and 2x. A test that fails on 0.146.0 checks this.
4. WP-0140's seam fixtures and the W1 to W5 tests still pass. Changed goldens are named and explained.
5. `make lint`, `make test` and `make build` pass.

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
