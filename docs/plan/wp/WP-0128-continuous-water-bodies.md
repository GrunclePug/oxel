---
id: WP-0128
title: Continuous water bodies: river ribbons, smooth lake shores and ocean to the horizon
milestone: M5
lane: water
status: done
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
- [x] Design the course representation in `oxel-core`: points, widths, smoothing, arc length, downhill surface and current. Add coverage and continuity tests, including the outer side of sharp bends.
- [x] Move terrain river streaming to courses, keeping streaming deterministic and independent of load order.
- [x] Draw rivers as continuous ribbons from the shared course. Draw lakes and the sea with smooth shores, and the sea out to the horizon. Remove the seams with sampled water.
- [x] Make shore foam continuous.
- [x] Add the fixed frames at 1x and 2x: lavapipe goldens and RTX 4080 captures. Look at every frame yourself.
- [x] Measure the RTX 4080 cost.
- [x] Update SPEC, docs and README where they describe water.
- [x] Run format, lint and workspace tests.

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
make TARGET_MAX=24 lint
make TARGET_MAX=24 test
make TARGET_MAX=24 build
```

## Out of scope
- Waves and moving geometry (W2).
- Reflections, Fresnel, depth colour, scattering and glitter (W3).
- Crest and object foam, and wet sand (W4).
- The surface seen from below (W5).
- Underwater atmosphere (W6).
- Changing the canvas size, draw distances or stability targets.

## Progress log
- 2026-11-19 23:37 [runner] round 1 started for builder code-hard
- 2026-11-19 23:45 [builder gpt-sol-high] Shared river queries pass the bend and legacy RON tests
- 2026-11-19 23:45 [builder gpt-sol-high] Terrain builds and deduplicates whole courses by upstream cell; focused terrain water tests pass
- 2026-11-20 00:06 [builder gpt-sol-high] Full terrain tests and shared render coverage pass; the RTX 4080 is available through matching cached NVIDIA libraries; rerunning visual evidence after fixing the vertex layout
- 2026-11-20 00:07 [builder gpt-sol-high] Foam passes at both scales with zero missing texels across 288 and 576 sampled shoreline columns per frame
- 2026-11-20 00:10 [builder gpt-sol-high] Inspected all eight lavapipe goldens and all eight RTX 4080 frames; the horizon probe reaches past terrain without an open gap
- 2026-11-20 00:10 [builder gpt-sol-high] RTX 4080 profiling passes the frame budgets at both scales on all fixed frames and the island; 2x island p95 is 2.949 ms CPU and 0.439 ms GPU
- 2026-11-20 00:10 [builder gpt-sol-high] Updated the spec and water, terrain, stability and performance docs; recorded capture paths, API migration and changed goldens
- 2026-11-20 00:53 [builder gpt-sol-high] Initial verification passed format, lint and build. Updated two renderer tests that still assumed the old sea apron ring and per-patch sea quads
- 2026-11-20 00:54 [builder gpt-sol-high] All 22 renderer terrain unit tests now pass; restarting the complete verification gate
- 2026-11-20 01:46 [builder gpt-sol-high] Full verification passed formatting, workspace lint, workspace tests including doctests, and release build; WPO advanced WP-0128 to review
- 2026-11-20 01:46 [runner] builder session ran on gpt-sol-high
- 2026-11-20 01:46 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-20 01:46 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-20 01:58 [runner] reviewer session ran on claude-opus-high
- 2026-11-20 01:58 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-20 01:58)
I found no blocking problems in WP-0128. There are six non-blocking findings and one note for the orchestrator. The ledger had no open findings, so there are no rulings.

**What I checked:**
- **Tests:** I ran three of the WP's Try-it commands and all passed:
  - `cargo test -p oxel-core wide_bends_keep_both_banks_wet_and_the_course_downhill`
  - `cargo test -p oxel-render --lib mesh_covers_the_shared_bend_at_the_same_height`
  - `cargo test -p oxel-demo --test terrain contact_foam_follows_the_visible_bend_and_lake_bank -- --nocapture` (bend and lake each reported 288 shoreline columns at 384x216 and 576 at 768x432, longest foam gap 0 texels)
- **Coverage:** I wrote a separate probe program in my scratch directory, not in the repo. It tested points anywhere within 0.97 of the half-width of the centreline, not just on the cross sections, end caps excluded. There were no dry points:
  - **Test bends** (30°, 60°, 90° and 135° with changing width): 24,151 to 37,673 points each.
  - **Generated rivers, `small.ron`:** 234,850 points.
  - **Generated rivers, the water-frames fixture (15–26 m wide):** 274,507 points.

  The fixture has one strip side that folds over on an inner bend. The water pass doesn't cull back faces, so this makes no hole.
- **Frames:** I looked at all eight new goldens, the RTX 4080 bend-bank capture (it matches the golden) and old versus new `terrain-overview`, `terrain-beach-sea`, `island-0240` and `exact-water-river`. The bend closes with no holes, foam runs along both banks from above, the lake outline is smooth and the ocean reaches the horizon. `island-0240` shows the coast foam now unbroken.
  - The lake frame has a wide white checkered foam band. The probe found the lake bed is under 0.3 m deep for about 12 m from the shore (a 1:40 slope), so that is real shallow water, not a bug.
  - The grey area upstream in bend-bank is the steep upstream reach (about 20% grade) seen at a grazing angle.
- **Measurements:** the 768x432 island `profile.txt` under `target/water/water-profile/` matches the table in `docs/performance.md` (CPU p95 2.949 ms, GPU p95 0.439 ms). All four capture folders exist at both resolutions.
- **Nothing found in:**
  - determinism: no hash maps, no wall-clock time, only `libm` or square roots in simulation code;
  - ordering of courses by id in `stream::water`;
  - the downhill clamp;
  - the shared ribbon between simulation and rendering;
  - the vertex layout, which has a test;
  - the `docs/look/water.md` foam claim (55–100%);
  - the profiler's cost accounting;
  - README scope;
  - `Cargo.lock`, which is unchanged.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/renderer.rs:2590
  Basis: a behaviour change for games. Criterion 6 says "Barrow builds rivers from oxel-terrain and may also place bodies by hand."
  Problem: the 64 m column replacement (`replaces_patch`, `column_rects`) was removed. With a terrain field that doesn't supply `water_geometry` (the trait default is `None`), snapshot and `set_water` bodies are now drawn on top of the sampled water instead of replacing it. Terrain lake rectangles and rivers then appear twice at the same or nearly the same height, which risks z-fighting and colour steps. A wrapper around `WorldField` that forgets to forward `water_geometry` gets this silently; the demo's `Field` needed exactly that fix. With `WorldField`, a hand-placed body over a generated lake also draws on top of the lake instead of replacing it. The Handoff covers the forwarding but not the lost replacement.
  Fix: add the lost replacement to the Handoff, and either keep column replacement for the sampled fallback or make wrappers forward explicitly.

FINDING R1-F2 NON-BLOCKING crates/oxel-terrain/src/lib.rs:42
  Basis: criterion 5 asks that changed outputs be named and explained. The pinned terrain hash and the cache version are changed outputs that a game notices.
  Problem: `GENERATOR_VERSION` goes from 2 to 3 and `PINNED` changes (`crates/oxel-terrain/src/tests.rs:30`), because river channels are now carved from the new course sections. Every game's terrain cache (for example `~/.cache/oxel-demo/terrain`, and barrow's) will regenerate. The Handoff doesn't mention this.
  Fix: add one Handoff line saying generation changed near rivers and caches rebuild.

FINDING R1-F3 NON-BLOCKING games/demo/src/lib.rs:33
  Basis: `docs/crafting.md:60` and `docs/gathering.md:56` document `cargo test -p oxel-demo --no-default-features ...`.
  Problem: `pub mod water_frames;` isn't gated on the `client` feature, yet it uses `oxel_app`, `crate::walk` and `crate::client`. `cargo check -p oxel-demo --no-default-features --lib` gives errors E0432 and E0433 in `water_frames.rs` at lines 5, 12 and 34. That build was already broken before this WP by `stairs.rs:216` (`crate::walk::look_at`), so this adds to an existing failure rather than starting one.
  Fix: put `#[cfg(feature = "client")]` on the module and on the `--water-frame` path in `main.rs`.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/terrain.rs:1048
  Basis: CLAUDE.md, under Coordinates, says "camera-relative f32 on the GPU".
  Problem: the whole-world river and lake buffer is uploaded once with world-origin f32 positions and moved by the camera translation in the shader, as the old sea apron was. The demo's 4 km world is fine (under 1 mm error). For the larger worlds the project plans, rounding error grows with distance from the origin, so the shoreline cut by terrain depth could shimmer as the camera moves.
  Fix: store the vertices relative to a per-course or per-tile origin, the way terrain patches are.

FINDING R1-F5 NON-BLOCKING games/demo/src/water_frames.rs:59
  Basis: deliverable 6 asks for "a bend of 60 degrees or more and a change of width".
  Problem: the camera picker accepts any width change of at least 0.05 m. The bend it picked changes half-width only from about 9.3 to 9.7 m, about 0.8 m of total width, which is hard to see in the frame. It also scores against grade, yet the chosen reach still falls about 20%, so the upstream river reads as a steep grey sheet in bend-bank.
  Fix: require a visible width change (for example at least 2 m) and a gentler grade.

FINDING R1-F6 NON-BLOCKING crates/oxel-core/src/water/river.rs:313
  Basis: correctness for authored courses (`River::new` is public).
  Problem: a hairpin control point that makes a 180° reversal gives a quadratic join whose tangent is zero mid-span. `normalize_or_zero` then collapses both banks onto the centreline at that cross section, which makes a pinch in the ribbon and its coverage. Generated grid rivers can't reverse (they turn at most 135°), so this only affects hand-authored courses.
  Fix: reject or split reversing joins, or fall back to the leg direction when the tangent is zero.

ORCHESTRATOR: the WP asks for SPEC 5.17 and 7.11 to be updated, but SPEC 5.7 (snapshot water no longer replaces sampled water by column; terrain fields can own generated water) and 5.19 (whole courses with upstream-cell ids) changed too. They follow from the deliverables, but the owner may want to see the 5.7 behaviour change before W2.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-core wide_bends_keep_both_banks_wet_and_the_course_downhill
cargo test -p oxel-render --lib mesh_covers_the_shared_bend_at_the_same_height
cargo test -p oxel-demo --test terrain continuous_water_frames_match_goldens
cargo test -p oxel-demo --test terrain contact_foam_follows_the_visible_bend_and_lake_bank -- --nocapture
make -C games/demo water-captures
make -C games/demo water-profile
```

Look for both banks closing around the bend, a continuous shallow foam band,
and an unbroken ocean at the horizon. The foam test prints the longest gap
on the visible bank in canvas texels.

## Handoff

- Use `River::new(Vec<RiverPoint>, speed)` for authored courses and
  `River::straight(from, to, half_width, speed)` for a straight channel.
  Rivers now expose `points()` and `sections()`. Legacy serialized
  straight rivers still read.
- Keep the usual `TerrainSource` and `stream::water` calls. The
  `TerrainChunk::rivers` ids now identify whole courses by upstream cell.
  The `Pool` areas from terrain use `Area::TerrainRect`. With a custom
  field around `WorldField`, forward `water_geometry()` and `sea_look()`.
  Set the generated palette through `WorldField::with_water_looks`.
- Hardware captures are in
  `target/water/water-captures/{384x216,768x432}/{bend-bank,bend-above,lake-shore,ocean-horizon}/`.
  Each directory has `shot-000000.png`, `display-000000.png` and `run.txt`.
  Timing reports are in the matching `target/water/water-profile/` paths,
  plus each resolution's `island/profile.txt`.
- Render coverage is checked within 0.1 mm of simulation height. The
  contact-foam test allows up to three canvas texels between samples and
  measured zero across 288 columns at 1x and 576 columns at 2x on each bank.
- The renderer goldens `water-coast`, `water-lake` and `water-river` show
  the contact-foam and river UV changes. Demo `exact-water-sea` shows the
  continuous ocean. `exact-water-river` and `exact-water-river-flow` use the
  new channel and a camera at its closest section. `terrain-beach`,
  `terrain-beach-sea`, `terrain-cliff`, `terrain-overview`, `terrain-ridge`
  and `terrain-ridge-dusk` show the ocean and terrain-following shores.
  Island frames 0, 240, 420, 540 and 780 show the coast and the swim
  through the ocean surface. The island replay still matches the pinned
  final dump and reproduces its mid-swim dump exactly. The straight-river
  swimmer drift test and the new bend query tests pass.
- The RTX 4080 run used NVIDIA 620.70.06 userspace libraries from the
  package cache to match the running kernel driver. See
  `docs/performance.md` for all ten runs and frame and water-pass costs.
- Verification raises the workspace build-output cap locally to retain
  the capture and profile files during workspace checks.
