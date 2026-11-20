---
id: WP-0128
title: Continuous water bodies: river ribbons, smooth lake shores and ocean to the horizon
milestone: M5
lane: water
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-physics/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Water bodies are continuous surfaces with no holes, seams or broken foam: a river is one ribbon along its course, lakes have smooth shores, and the ocean reaches the horizon. This is step W1 of the water workstream (W1 to W6). The owner judges it before W2 starts.

## Context
- **Why.** The owner wants top-tier water (rivers, lakes and oceans at the level of current large open-world games). Builders may look at the reference images in `~/water-reference/`, but nothing from them may be committed or copied. The look stays pixel art: fine detail stays on a texel lattice. The canvas may later run anywhere from 1x (384x216) to 2x (768x432), so everything here must look right across that range.
- **Performance policy (2026-11-20, SPEC 2).** Lavapipe is for correctness only: goldens, exact dumps and replays. Look and frame cost are judged on the RTX 4080 presenting at 2560x1440, budgeted at 8.0 ms GPU and 4.0 ms CPU per frame (p95) at 2x canvas.
- **The bug.** A river is a chain of straight `River` segments (`oxel_core::water::River`, `from`/`to`/`half_width`/`speed`). The renderer draws one rectangle per segment (`crates/oxel-render/src/water.rs`, `mesh_with_looks`). At every bend the joint leaves a triangular hole from the centreline to the outer bank. Barrow saw wedge-shaped holes across a 15.8 m-wide river. A disc at each segment end closed them in a quick prototype, confirming the cause, but that is a patch, not the fix.
- **The simulation has the same gap.** `River::over` only covers points between a segment's ends (`t` in 0..=1), so a swimmer at an outer bend is in no water at all. The fix belongs in `oxel-core`, not only in the renderer.
- **Other problems:**
  - Terrain lakes and the sea are pools over merged rectangles of samples (`crates/oxel-terrain/src/stream.rs`, `pools`), so lake outlines are blocky.
  - Exact bodies replace sampled terrain water per 64 m column (`replaces_patch`, `column_rects`), which leaves seams.
  - Shoreline foam breaks into dashes along rectangle edges.
  - The ocean stops at the drawn terrain instead of reaching the horizon.
- **Read first:** SPEC 5.17 (water) and 7.11 (water rendering), `docs/look/water.md`, SPEC 8 (the anchored canvas), and the river generator in `oxel-terrain` (`World::river_pieces_in`, `recipe.rs` rivers).

## Deliverables

### 1. A river as one continuous course, in simulation and rendering
- A river is a polyline of surface points with a width at each point. Its centreline is smoothed with tangent-continuous curved joins.
- Width varies smoothly along it, and the surface slopes downhill along the arc length (never uphill).
- The current follows the local tangent.
- `Water::at`, `depth_at` and `current_at`, swimming and fishing all use this course.
- The renderer draws exactly the same surface as one ribbon. Its UVs are world-anchored metres along and across the course, and the flow follows the course.
- One function in `oxel-core` defines the course's centreline, width and height, and both simulation and rendering use it.
- Terrain streaming emits whole courses (or course pieces that join seamlessly across chunk boundaries) with stable ids.

### 2. Smooth lake and sea shores
- The drawn shoreline follows the terrain's interpolated contour, for example by extending the surface under the banks and letting depth make the shore. Nothing shows the sample-grid stair steps.
- If the simulation's pool areas stay rectangles, state why that is safe: the ground covers the excess.

### 3. Ocean to the horizon
- Sea water continues past the terrain's draw distance to the horizon.
- There is no gap between the water and the sky, and no visible seam where near and far water meet.

### 4. No seams with sampled water
- Where exact bodies meet the terrain's sampled water, at any distance and LOD, there are no gaps, overlaps, z-fighting or colour steps.

### 5. Continuous shore foam
- Contact foam is unbroken along river banks, bends and lake shores.
- It stays on the texel lattice and is stable under the anchored canvas.

### 6. Fixed test frames, captured at 1x and 2x
Add these frames in the demo:
- **a river bend:** at least 15 m wide, with a bend of 60 degrees or more and a change of width, seen from the bank and from above;
- **a lake shore;**
- **the ocean to the horizon.**

Capture each frame at `--res 384x216` and `--res 768x432`:
- lavapipe goldens for correctness, committed;
- RTX 4080 captures (`--adapter auto`) for judging the look, written to a documented `target/` path by a make target.

### 7. Measurements
- Record the RTX 4080 GPU and CPU cost of the new water at 1x and 2x on these frames and on the island tour in `docs/performance.md`.
- Update SPEC 5.17 and 7.11 and `docs/look/water.md` to describe the new bodies.

## Steps
- [ ] Design the course representation in `oxel-core`: points, widths, smoothing, arc length, downhill surface and current. Add coverage and continuity tests, including the outer side of sharp bends.
- [ ] Move terrain river streaming to courses, keeping streaming deterministic and independent of load order.
- [ ] Draw rivers as continuous ribbons from the shared course. Draw lakes and the sea with smooth shores, and the sea out to the horizon. Remove the seams with sampled water.
- [ ] Make shore foam continuous.
- [ ] Add the fixed frames at 1x and 2x: lavapipe goldens and RTX 4080 captures. Look at every frame yourself.
- [ ] Measure the RTX 4080 cost.
- [ ] Update SPEC, docs and README where they describe water.
- [ ] Run format, lint and workspace tests.

## Acceptance criteria
1. **Simulation coverage.** Every point within a river course's width, the outer side of every bend included, reports water from `Water::at`. Tests sample bends of 30, 60, 90 and 135 degrees with changing width, and the surface height never rises downstream.
2. **Render coverage.** The drawn river surface matches the simulation's within a stated tolerance in coverage and height, by a test against the shared course. The river bend frames show no holes at 1x or 2x.
3. **Shores.** Lake and sea shore frames show smooth outlines with no stair steps, and the ocean frame reaches the horizon with no gap to the sky.
4. **Boundaries and foam.** No seam is visible between exact and sampled water in the test frames. Shore foam is continuous along the bend and lake shore: no gap longer than a stated number of texels on a sampled shoreline.
5. **Changed outputs explained.** Golden and dump changes elsewhere, swimming dumps over rivers included, are named and explained. Stability and crawl tests still pass.
6. **Measured and handed over.**
   - RTX 4080 costs at 1x and 2x are recorded, within SPEC 2's provisional budget.
   - The Handoff lists the RTX 4080 capture paths and the API changes a game must make. Barrow builds rivers from oxel-terrain and may also place bodies by hand.
7. **Checks.** `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Waves and moving geometry (W2).
- Reflections, Fresnel, depth colour, scattering and glitter (W3).
- Crest and object foam, and wet sand (W4).
- The surface seen from below (W5).
- Underwater atmosphere (W6).
- Changing the canvas size, draw distances or stability targets.

## Progress log

## Review

## Try it

## Handoff
