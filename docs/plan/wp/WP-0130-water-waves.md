---
id: WP-0130
title: Waves and a moving water surface, stable from 1x to 2x canvas
milestone: M5
lane: water
status: todo
depends_on: [WP-0129]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-physics/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Water moves: real, deterministic wave geometry on oceans, lakes and rivers, with per-body settings, and detail that fades with distance out to the horizon. It must look right and stay stable at any canvas scale from 1x (384x216) to 2x (768x432). This is W2 of the water workstream. The owner judges it before W3 starts.

## Context
- **The aim.** The owner wants water at the level of current large open-world games; the reference images are in `~/water-reference/`. Look at them for the motion and scale of the swell. Nothing from them may be committed or copied.
- **The look stays pixel art.** Fine detail (ripples, chop) is quantised to a world-anchored texel lattice, stable on the anchored canvas (SPEC 8), with no shimmer or swimming at any scale between 1x and 2x.
- **Read first:** WP-0128's and WP-0129's Handoffs, SPEC 5.17, 7.11 and 8, and `docs/look/water.md`.
- **Today's surface** is flat or a river's downhill slope, with river speed only advecting the visual normals.
- **Policy.** Lavapipe is for correctness (goldens, dumps, replays). Look and cost are judged on the RTX 4080 (SPEC 2): 4.0 ms CPU and 8.0 ms GPU per frame at p95 at 2x, presenting at 2560x1440, with no frame over 16.7 ms; provisional.
- **Simulation.** SPEC 5.17 keeps the simulation surface flat (or the river's slope) and makes waves visual only. Keep that unless a change is clearly needed; changing it needs the owner's approval.
  - Put the wave function in `oxel-core`, as pure deterministic arithmetic of position and simulation time (no std transcendentals; `oxel_core::math`). Then games and later work (the waterline split in W5, floating objects) can query the same displaced height that is drawn. The shader evaluates the same function in f32, and a test bounds the difference.
  - Say in the Handoff how swimmers and the camera relate to the moving surface now, and what W5 must handle.

## Deliverables
1. **Per-body wave settings.**
   - Ocean swell: long, directional waves with a few components and a sharp crest shape, for example a small sum of trochoidal waves.
   - Lake ripples: short, wind-driven chop.
   - River current: flow-advected ripples that follow the WP-0128 course, faster where the current is faster.
   - Terrain fields supply defaults per body kind, and games can override them per body (as with `WaterLook`).
2. **Real displaced geometry.**
   - Tessellation follows the camera and is dense near it, coarser with distance, out to the horizon.
   - No cracks between levels, and no gaps against shores, the horizon or the W1 seams.
   - Detail fades with distance so the far ocean neither aliases nor shimmers.
   - Normals and shading use the same displaced surface.
3. **Stability at every scale.**
   - Small detail is quantised to a world-anchored texel lattice and holds up at 1x and 2x.
   - The waves' motion is the only motion: the lattice must not crawl or swim against the world as the camera moves or turns.
   - Extend the stability or crawl measurements to water frames at 1x and 2x, and state the bounds.
4. **Fixed frames in the demo**, at 1x and 2x, each as a short sequence (for example three captures some ticks apart, so the motion shows):
   - ocean swell to the horizon;
   - lake ripples at a shore;
   - the river bend with its current.

   Each frame gets lavapipe goldens and RTX 4080 captures through `make -C games/demo water-captures`. Frames are bitwise identical between fresh runs on the same adapter.
5. **Measurements.** RTX 4080 GPU and CPU costs at 1x and 2x, on these frames and the island tour, recorded in `docs/performance.md` against SPEC 2's provisional budget. Update SPEC 5.17 and 7.11 and `docs/look/water.md`.

## Steps
- [ ] Design the wave model and settings in `oxel-core`, with determinism and shader-parity tests.
- [ ] Build displaced tessellation out to the horizon with distance fade, then the river flow and lake ripples.
- [ ] Quantise detail to the texel lattice and extend the stability measurements to water at 1x and 2x.
- [ ] Add the fixed sequences: goldens and RTX 4080 captures. Look at every frame yourself, side by side with the reference images, and iterate on the look within W2's scope.
- [ ] Measure on the RTX 4080. Run format, lint and workspace tests.

## Acceptance criteria
1. Waves are deterministic: same time and position give the same height. The f32 shader evaluation stays within a stated tolerance of `oxel-core`'s, and replays and dumps are unchanged unless named and explained.
2. Ocean, lake and river each show their own motion in the fixed sequences at 1x and 2x. The far ocean reaches the horizon without cracks, gaps or aliasing.
3. Water stability measurements at 1x and 2x are within stated bounds, and the existing stability and crawl tests pass.
4. RTX 4080 costs at 1x and 2x are recorded and within the provisional SPEC 2 budget. If the GPU couldn't be used, the Handoff says what is still unmeasured.
5. W1's guarantees hold: no holes or seams, foam continuity and simulation coverage.
6. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Reflections, Fresnel, depth colour, scattering and glitter (W3).
- Crest and object foam, and wet sand (W4). Keep W1's shore foam working on the moving surface.
- The surface from below and the waterline split (W5).
- Underwater atmosphere (W6).
- Simulating waves in physics.

## Progress log

## Review

## Try it

## Handoff
