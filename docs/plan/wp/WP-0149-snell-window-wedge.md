---
id: WP-0149
title: Snell's window diagnostics, and the flat wedge beside a distant bank seen from near the bed
milestone: M5
lane: water
status: todo
depends_on: [WP-0148]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-app/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
A game can see why a pixel under water shows the window, total internal reflection or the fallback colour. The flat wedge that cuts Snell's window in a game's view from near a river bed is found and removed. WP-0146's leftovers are closed. This runs before W6.

## Context
- **Read first:** WP-0146's Context (the corrected game data), Handoff and Review, WP-0133's optics, SPEC 7.11 and `docs/look/water.md`.
- **The game's frame.**
  - **The setup:**
    - the eye is about 1.35 m below a river's base and 0.19 m above the bed, pitched up 0.7 rad, with a vertical field of view of 60 degrees;
    - a gentle bank about 10 to 13 m away rises 0.4 to 1.4 m above the water towards the upper left;
    - a figure stands on the bed 1.6 m ahead with her head at the surface;
    - river ribbon water only, at tick +10 with alpha 1.0.
  - **The wedge:** a flat wedge (mean 66 with a standard deviation of 0.00, the plain scatter fallback) cuts the window's left edge along a straight line that matches the bank-top silhouette.
  - **What the knockouts showed:** none of them change it.
- **WP-0146 R1-F1.**
  - WP-0146's shallower refraction sample only acts inside `window > 0`, through `transmission = window * central_weight`. A pixel at the exact fallback has transmission of about 0, so that change can't reach the wedge.
  - In WP-0146's fixture the window's edge didn't move, so its fix addressed a different symptom: sky under the tree line.
  - The likely cause is upstream of `window`. Something next to the bank pushes `nv` below the critical angle: the surface normal `n` used there, or the ray itself.
- **WP-0146's other findings:**
  - **R1-F2.** Mixing two refracted samples at up to half weight ghosts tree trunks and hazes the refracted bank. Use more taps, or a coverage-weighted blend.
  - **R1-F3.** The regression test only checks that the bank's material shows. Add a row-by-row smoothness bound on the window's edge.
  - **R1-F4.** `docs/look/water.md` says the figure stands at the waterline. She stands on the bed with her head at the surface.
- **Policy.** Lavapipe is for correctness: goldens, dumps and replays. Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget). The demo is authored independently.

## Deliverables
1. **A `--water-debug snell-window` mode.**
   - It tints underwater surface pixels by their branch: transmitted window, total internal reflection, or fallback.
   - It encodes the window weight, `nv` and the transmission.
   - It marks pixels whose normal or ray came from a different source than their neighbours, such as the shore map, a section or tile edge, or the near-plane map.

   Document it with the other modes, so the game can read it back at the wedge pixels.
2. **A demo fixture matching the corrected geometry above,** at 1x and 2x. Run the new mode on it.
   - If the fixture reproduces the wedge, find the cause upstream of `window` and fix it, with a test that fails on 0.152.0.
   - If it doesn't, record the new mode's readings for comparison with the game's.
3. **WP-0146 R1-F2, R1-F3 and R1-F4 fixed.**

## Steps
- [ ] Add the `snell-window` mode, with a test that it changes only what it names.
- [ ] Build the near-bed fixture, then reproduce and fix the wedge, or record the readings.
- [ ] Fix R1-F2 to R1-F4, look at the frames on both adapters, then run format, lint and workspace tests.

## Acceptance criteria
1. The `snell-window` mode works in all runners at 1x and 2x, is off by default, and changes no dumps (tests).
2. Either the wedge is reproduced and fixed, with a test that fails on 0.152.0 and a smooth window edge checked row by row, or the Handoff records the mode's readings on the fixture.
3. Refracted samples don't ghost thin features. The window-edge smoothness bound is tested, and the doc is corrected.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6.
- W3.
- Shadows.

## Progress log

## Review

## Try it

## Handoff
