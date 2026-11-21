---
id: WP-0141
title: Fix flat fog just under the waves and the duplicate silhouette at the surface
milestone: M5
lane: water
status: todo
depends_on: [WP-0140]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Just under a wavy surface, at every wave phase, the direct view is in water and is fogged by the real distance to what it sees: the bed and a figure a few metres away stay visible through the murk. Where a figure meets the surface, there is no duplicate silhouette and no artifact. This follows up W5 (WP-0133) and WP-0139.

## Context
- **Read first:** the Handoffs and Reviews of WP-0133 and WP-0139, especially WP-0139 R1-F1 to R1-F5, plus SPEC 7.11 and `docs/look/water.md`.
- **What a game sees on 0.145.0** (RTX 4080, 1x and 2x):
  - **The view:** a camera about 8 cm under a lake with default chop, level, with a shadowed point light under the water and a figure 3 m away. The bed is about 1.5 m down.
  - **What WP-0139 fixed:** the lower half no longer renders as air.
  - **What's wrong now:** at two of three wave phases, the lower half is a flat, opaque dark green, the colour of maximum fog.
    - At one phase, everything of the figure below the surface is hidden. Only her head shows at the waterline.
    - At the other, she and the bed have vanished.
  - **The control:** at the third phase it is right: a murky bed with her body fogged but visible.
  - **Likely cause:** the direct view's fog distance or transmittance uses the far plane or the surface instead of the opaque hit below the waterline, at some phases. Confirm or replace this by measurement.
  - **Related review finding:** WP-0139 R1-F1 showed its fix only for an eye just outside a pool's footprint. The in-lake case never showed the fault in its fixture.
- **What a game sees looking up at 40 degrees:**
  - **Good:** Snell's window.
  - **What WP-0139 changed:** the head streaks are gone.
  - **What's wrong now:** where the figure's head and shoulders meet the surface, there is a dark, grainy duplicate silhouette above the shoulders and a small bluish blob at the head, at 1x and 2x.
  - **Related review findings:** WP-0139 R1-F3 (the head probe stops 10 rows above the head) and R1-F4 (the head fix uses fixed metre distances tuned to one fixture).
- **Also from WP-0139's review:**
  - **R1-F2:** no per-pixel medium test on the demo lake fixture.
  - **R1-F5:** with the eye just outside a body, the shading treats it as inside.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
1. **The phase sweep fixture.** A camera about 8 cm under a lake with default chop, level, with a shadowed point light under the water and a figure 3 m away over a bed about 1.5 m down. At 1x and 2x, across at least five wave phases, including those where the eye's column is in a trough and on a crest.
   - Lavapipe goldens and RTX 4080 captures.
   - Show it failing on 0.145.0.
2. **Per-pixel tests on that fixture, at every phase:**
   - the medium agrees between the direct view and the surface pass;
   - below the waterline, the direct view's transmittance uses the opaque hit's distance. A figure and bed within a few metres stay visible, so no flat maximum-fog region where opaque geometry is near.
3. **A head-at-surface fixture.** Looking up at about 40 degrees, the probe covers the contact itself. The contact handling scales with distance and size rather than fixed metres, and works for a head at 1, 3 and 6 m. No duplicate silhouette, blob or streaks at 1x or 2x.
4. **R1-F5:** the eye just outside a body uses the correct medium for shading, or the remaining error is measured and documented.
5. **Root causes named** in the Handoff.

## Steps
- [ ] Reproduce both at 1x and 2x on the RTX 4080 and lavapipe, and find each cause.
- [ ] Fix them, and add the fixtures and tests.
- [ ] Look at every frame yourself, then run format, lint and workspace tests.

## Acceptance criteria
1. Across every phase of the sweep, no pixel shows flat maximum fog where opaque geometry is within a few metres below the waterline. The medium agrees per pixel. Both are tested, and both fail on 0.145.0.
2. The head contact shows no duplicate silhouette, blob or streaks at 1, 3 and 6 m, at 1x and 2x, with a probe that covers the contact.
3. W5's and WP-0139's fixtures and tests still pass, and changed goldens are named and explained.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6's atmosphere.
- W3's look from above.

## Progress log

## Review

## Try it

## Handoff
