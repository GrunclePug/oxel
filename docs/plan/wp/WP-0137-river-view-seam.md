---
id: WP-0137
title: Find the straight seam along the view at a river bank, and tighten the W2 and W5 probes
milestone: M5
lane: water
status: todo
depends_on: [WP-0133]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Find and remove the faint straight seam a game sees in river water along the view direction, and make the W2 shore and band tests strong enough that the old faults would fail them.

## Context
- **Read first:** the Handoffs and Reviews of WP-0131, WP-0135 and WP-0136, SPEC 7.11 and `docs/look/water.md`.
- **The seam.** A game on 0.141.0 sees a faint vertical seam in river water at a bend.
  - **The view:** a third-person camera on a gently sloping bank about 1 m above the water, about 30 degrees down, with a figure at the edge.
  - **What it looks like:** the seam runs straight up the middle of the frame, from the shore to mid-channel, along the view direction.
  - **History:** a similar edge was reported on 0.137.0 and 0.138.0, before waves. WP-0131, WP-0135 and WP-0136 each removed a related cause in their fixtures (the UV Jacobian, band snapping, calm-water blending), but none isolated this one.
  - **Possible causes:**
    - a boundary between river sections or terrain patches;
    - an exact-body draw domain meeting sampled water;
    - a shading frame, lattice or texel-offset discontinuity along a course or tile edge;
    - the depth or colour of the bed seen through the water;
    - a terrain material level switch (`terrain.wgsl`, the hard material LOD) seen through the water.
- **How to work.** Reproduce it in the demo with the view above at 1x and 2x, on the RTX 4080 and lavapipe, with waves on and calm.
  - Isolate the cause by knockouts: bed colour, transmission, sky response, foam, lattice and course offsets, section and tile ids.
  - Fix it there.
  - If the demo can't reproduce it, say what was tried and what a game would need to send to reproduce it.
- **Test gaps from WP-0136's review:**
  - **R1-F1:** at 2x the calm-lake band probe can't tell the old shader from the new (2.87 old against a 3.1 bound). Separate the bed's own contribution, including the terrain material switch, then set a bound the old shader fails.
  - **R1-F2:** the dry-bank probe accepts shots with very little shoreline in frame (10 shoreline pixels at 1x on `ocean-beach` at tick 60). Set a minimum shoreline count per shot from the measured counts.
  - **R1-F3:** crests show against the figure's legs only at tick 60, and the far-bank crest count barely moved. Add a wave phase where crests reach the legs, and a more grazing far-bank view, so the test separates the old guard from the new.
- **Probe gaps from WP-0133's reviews (W5):**
  - **The lamp fixture's speckle caps** (100 at 1x, 245 at 2x) sit just above the measured counts. Nearly all the counted outliers are the reflected figure's striped shirt, which is real texture. Exclude the figure's reflected footprint, then set a cap that would catch speckle coming back, not one that only pins the golden.
  - **R3-F1:** nothing shows the waterline seam probe failing on a known-bad frame, and the 2x lamp frame sits at 52 against a limit of 64. Add a unit test on a synthetic image with a drifting one-row dip, and check the margin.
  - **R3-F2:** the reflected leg's distance (`terrain.wgsl`, the bank-plane blend) leans towards the bank plane even when direct contact is the stronger hit. Fix it if it's simple, or name the at-most-one-texel error in `docs/look/water.md`.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
- **The seam:** reproduced in a demo fixture at 1x and 2x, with its cause named and fixed, and a test that fails on the old shader. If it can't be reproduced, a report of what was tried.
- **The test gaps:** the R1-F1, R1-F2 and R1-F3 probe changes, each shown to fail on the code before WP-0136 where it applies.

## Steps
- [ ] Reproduce the seam, isolate it by knockouts, and fix it.
- [ ] Tighten the three W2 probes and the W5 lamp and waterline probes.
- [ ] Look at every frame yourself. Run format, lint and workspace tests.

## Acceptance criteria
1. The river-bank view shows no straight seam along the view direction at 1x or 2x, with waves on and calm (test). The cause is named, or the Handoff reports why it couldn't be reproduced.
2. The calm-lake band, dry-bank and crest probes each fail on the pre-WP-0136 shader and pass now. The W5 lamp speckle cap excludes the reflected figure and has real margin, and the waterline seam probe fails on a synthetic drifting dip.
3. Changed goldens and dumps are named and explained, and the W1, W2 and W5 tests pass.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W3 reflections.
- W4 foam.
- W6 atmosphere.

## Progress log

## Review

## Try it

## Handoff
