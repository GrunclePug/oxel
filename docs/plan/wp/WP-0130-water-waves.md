---
id: WP-0130
title: Waves and a moving water surface, stable from 1x to 2x canvas
milestone: M5
lane: water
status: done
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
- [x] Design the wave model and settings in `oxel-core`, with determinism and shader-parity tests.
- [x] Build displaced tessellation out to the horizon with distance fade, then the river flow and lake ripples.
- [x] Quantise detail to the texel lattice and extend the stability measurements to water at 1x and 2x.
- [x] Add the fixed sequences: goldens and RTX 4080 captures. Look at every frame yourself, side by side with the reference images, and iterate on the look within W2's scope.
- [x] Measure on the RTX 4080. Run format, lint and workspace tests.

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
- 2026-11-20 11:58 [runner] round 1 started for builder code-hard
- 2026-11-20 12:06 [builder gpt-sol-high] Pinned unchanged replay and fixed-frame dumps. Added deterministic wave profiles and wired the first displaced meshes. Next is renderer and shader parity verification.
- 2026-11-20 12:09 [builder gpt-sol-high] Lavapipe evaluated the production wave shader in 960 cases. The largest f32 versus core height difference was 0.001456 mm against a 0.020 mm bound.
- 2026-11-20 12:14 [builder gpt-sol-high] All six draft scenes render on lavapipe and all three profiles move the water depth at both sizes. Added a stitched ocean grid with morphing and shoreline depth still cuts the moving surface. The first hardware captures exposed coarse grazing normals, which now fade by projected footprint.
- 2026-11-20 12:18 [builder gpt-sol-high] Water-only frozen yaw passed at both scales with zero crawl inside anchors. Across the mesh and phase boundaries, the worst 0.2 mm translation measured 0.4049 percent crawl and 0.1649 percent shimmer. The intermediate 5.6 and 3.9 percent yaw bounds are documented with this separate medium-path scope.
- 2026-11-20 12:20 [builder gpt-sol-high] Inspected both scales and all three ticks on lavapipe and the RTX 4080. All 18 RTX canvas PNGs and 18 display PNGs matched a fresh run byte for byte. Fixed camera dumps match the pinned unchanged run. RTX timings are recorded for the river, lake, ocean and island and meet provisional budgets.
- 2026-11-20 12:20 [builder gpt-sol-high] RTX timings, frame sequences, replay checks and handoff evidence are in place. Running the WPO format, lint, workspace test, build and ownership gates.
- 2026-11-20 14:05 [runner] recovery report: the session on gpt-sol-high failed (api_error: ); 55 files written, 0 deleted since 11:58; 2 of 5 Verify commands fail
- 2026-11-20 14:05 [builder claude-opus-medium] Recovered the cut off session. Replaced chunks_exact with as_chunks in the ocean ring stitch test for clippy 1.100. RTX timings were already recorded. Running verify.
- 2026-11-20 15:39 [runner] builder session ran on claude-opus-medium after fallbacks (gpt-sol-high: api_error ())
- 2026-11-20 15:39 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-20 15:39 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-20 15:46 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-20 15:46 [runner] review 1 requested changes: R1-F1
- 2026-11-20 15:46 [runner] round 2 started for builder code-hard
- 2026-11-20 15:48 [builder gpt-sol-high] Applied separate fundamental and crest sampling filters at each ocean grid spacing and at the shading footprint. Next is full-scene yaw and capture evidence.
- 2026-11-20 15:51 [builder gpt-sol-high] Lavapipe confirmed the coarse spectrum removes the 22-cycle crest and retains the 5-cycle swell. Initial lake full-scene 1x shimmer is 0.4103 percent combined. Testing whether residual horizon bands come from coarse shading cells.
- 2026-11-20 15:54 [builder gpt-sol-high] Compared all three RTX horizon ticks at both scales. Fading the coarse position snap with fine ripple detail removes the large grid bands. The calm control also misses the combined full-scene shimmer target at 1x. Verify now uses plain make commands.
- 2026-11-20 15:58 [builder gpt-sol-high] Both fresh capture runs matched: 24 canvas and 24 display PNGs on RTX 4080, 18 canvas PNGs on lavapipe. The RTX fixture dumps still match the pinned baseline. Archived evidence before the plain make sweep and started the final RTX profile.
- 2026-11-20 16:01 [builder gpt-sol-high] Completed the full-scene lake yaw paths and calm control at both scales. Both exceed the SPEC shimmer target, and the water-only guards pass. All eight final RTX profiles meet budget. The plain sweep dropped target from 14 GiB to 4 GiB, so config.mk retains 6 GiB. Running the WPO gate.
- 2026-11-20 16:05 [runner] builder session ran on gpt-sol-high
- 2026-11-20 16:05 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-20 16:05 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-20 16:23 [runner] settled a reviewer session that outlived its runner (claude-opus-high): ok
- 2026-11-20 16:23 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-20 16:23 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-20 16:23 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-20 16:25 [runner] reviewer session ran on claude-opus-high
- 2026-11-20 16:25 [runner] verified and review passed; done

## Review
### Review 1, round 1 (gpt-sol-xhigh for review, 2026-11-20 15:46)
FINDING R1-F1 BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:531  
Basis: Acceptance criterion 2, “The far ocean reaches the horizon without cracks, gaps or aliasing.”  
Problem: The 4 m ocean grid samples the full sharpened wave profile. Sharpening doubles the highest x frequency from 11 to 22 cycles per 128 m, above the grid’s Nyquist limit of 16. That crest detail aliases into a lower-frequency wave while displacement is still active. The saved RTX captures also show coarse grid bands directly below the horizon at both scales. [1x capture](/home/grunclepug/code/.worktrees/oxel/t3-16c39455-6b9bd966bc58434f/target/water/water-captures/384x216/ocean-horizon/shot-000000.png) · [2x capture](/home/grunclepug/code/.worktrees/oxel/t3-16c39455-6b9bd966bc58434f/target/water/water-captures/768x432/ocean-horizon/shot-000000.png)  
Fix: Filter the crest harmonics by grid spacing before sampling each parent surface, then check the horizon sequence at both scales.

FINDING R1-F2 NON-BLOCKING games/demo/tests/terrain.rs:386  
Basis: The new water-only test passes its stated bounds. Full-scene stability with active waves remains unmeasured against SPEC 8.6.  
Problem: The new probe runs a 45-frame medium yaw and excludes land pixels. It measured up to 3.4367% shimmer on water. The existing full-scene water test uses a calm authored pool, so it does not cover this case. [New probe](/home/grunclepug/code/.worktrees/oxel/t3-16c39455-6b9bd966bc58434f/games/demo/tests/terrain.rs:341) · [Existing probe](/home/grunclepug/code/.worktrees/oxel/t3-16c39455-6b9bd966bc58434f/crates/oxel-render/tests/water.rs:302)  
Fix: Run the standard slow and medium yaw paths on a full scene with active waves and report the results against SPEC 8.6.

The shader parity, motion goldens, frozen rotation, and shoreline foam tests passed. Shader parity peaked at 0.001456 mm against the 0.020 mm bound. Saved captures matched byte for byte across runs on each adapter, fixed-frame dumps matched the baseline, and all eight recorded RTX profiles met budget. Both Make targets exist. The runner reports that lint, workspace tests, and build passed.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-20 16:25)
RULING R1-F1 RESOLVED: Each ocean grid now passes its own spacing as the filter footprint (`ocean_height` → `water_wave(..., spacing)`, terrain.wgsl:495–511). That includes the parent grid during a morph (terrain.wgsl:533). `waves.wgsl` fades the crest harmonic on `2.0 * cycles`, so it is gone before 0.42 cycles per sample, which is below the 0.5 Nyquist limit.

I checked the numbers for the 4 m grid:
- The (11,7) component's second harmonic sits at 0.815 cycles per sample, and its sharpness is 0.
- The (8,−3) component's second harmonic sits at 0.534, also 0.
- The (5,1) swell keeps its full fundamental at 0.159.

I re-ran `cargo test -p oxel-render --lib shader_wave_heights_match_core -- --nocapture` on lavapipe. It printed `wave height shader/core max difference 0.000001456 m` and passed, including `harmonic(22.0) < 0.00001` and `harmonic(5.0) > 0.6`. I also looked at the RTX captures in `target/water/water-captures/{384x216,768x432}/ocean-horizon/shot-0000{00,60}.png` (written 15:55, after the shader edits at 15:48 and 15:53) and the 768×432 tick-30 lavapipe golden. The swell below the horizon is continuous, and the coarse grid bands from review 1 are gone.

FINDING R2-F1 NON-BLOCKING games/demo/tests/terrain.rs:437
  Basis: Round 2 changed how the ocean is shaded far from the camera. In the distance, ocean texels now blend toward the continuous position (`snap_weight`, terrain.wgsl:595), and this applies to the ocean (`kind == 1`) only. The new full-scene SPEC 8.6 measurement runs only on the lake-shore camera, so the changed path is measured only by the water-only frozen probe.
  Problem: `full_scene_lake_rotation` always uses `snapshot(2)` (lake shore). The ocean horizon, the one view that changed in round 2, has no full-scene slow/medium yaw result. Its water-only medium-yaw bound (3.9% shimmer) is about 15 times the SPEC 8.6 outdoor bound.
  Fix: Run the same full-scene slow/medium yaw (waves and calm) on `snapshot(3)` at 1x and 2x, and add the rows to `docs/stability.md`.

FINDING R2-F2 NON-BLOCKING games/demo/tests/terrain.rs:357
  Basis: The water-only per-path bounds (5.6% crawl, 3.9% shimmer) were set about 12% above the measured values. `docs/stability.md` states them, so acceptance criterion 3 is met as written, but the bounds only catch regressions and say nothing about SPEC 8.6.
  Problem: The real check against the spec is the full-scene shimmer, and the ignored `full_scene_*` tests have no assertion at all. A later regression in full-scene water shimmer would go unnoticed.
  Fix: Add a regression assertion to `full_scene_lake_rotation` at the measured values plus slack, as SPEC 8.6 does for paths that miss their ceilings ("the tests hold those paths to their measured values instead"). Keep it `#[ignore]` if the run time requires.

ORCHESTRATOR: The demo's lake-shore scene breaks SPEC 8.6's outdoor shimmer bound (≤0.25%) even with waves turned off. The calm control measures 0.3490% at 1x and 0.3121% at 2x, and active waves add 0.06 and 0.05 percentage points (docs/stability.md, WP-0130 section). This WP did not cause it and does not own fixing it. A follow-up WP should either bring the demo's outdoor water scenes under 0.25% or record a SPEC 8.6 exception for them, as was done for foliage.

Other checks found no issues:
- **Try it commands:** all four exist. `water-captures` and `water-profile` are in `games/demo/Makefile`, and the test names match: `frozen_wave_rotation_stays_on_the_canvas`, plus the `full_scene_` filter, which matches the two ignored tests.
- **README:** the one-line change describes what this WP changed.
- **Cargo.lock:** unchanged.
- **Docs against code:**
  - SPEC 5.17 and 7.11 and `docs/look/water.md` match the code: wave lengths (128/|f|), amplitudes, fade ranges, the 0.020 mm parity bound and the per-grid filtering.
  - The handoff's claim that the 22-cycle crest is dropped and the 5-cycle swell kept matches the shader arithmetic and the test.
- **Determinism:** the core uses `libm::sin` and a wrapping u32 clock, with no HashMap and no wall-clock time.

VERDICT: PASS

## Try it

```sh
make -C games/demo water-captures
make -C games/demo water-profile
cargo test -p oxel-demo --test terrain frozen_wave_rotation_stays_on_the_canvas -- --nocapture
cargo test --release -p oxel-demo --test terrain full_scene_ -- --ignored --nocapture
```

Open ticks 0, 30 and 60 under
`target/water/water-captures/{384x216,768x432}/{bend-bank,lake-shore,ocean-horizon}/`.
Look for the river ripples following the bend, closely spaced wind chop at
the lake's shore, and broad ocean crests that flatten toward the horizon.
If the installed NVIDIA userspace version differs from the running kernel
module, use the [matching local driver command](WP-0129-water-underside-and-shallows.md#handoff).

## Handoff

- `WaterLook::waves` selects the visual profile and amplitude by draw body.
  The generated defaults cover sea, lake and river. The CPU
  `WaterWaves::displacement` function matches the production GPU evaluator
  to 0.001456 mm over 960 lavapipe cases with a 0.020 mm guard. Rasterized
  heights include triangle interpolation and the ocean grid's harmonic
  filtering. The 4 m grid drops the 22-cycle crest harmonic while retaining
  the 5-cycle swell. The RTX and lavapipe horizon sequences at both scales
  show continuous broad swell where the old coarse shading grid was visible.
- Swimmers, breath, and the camera's underwater classification all use the
  flat or sloped simulation surface. The drawn crest or trough can pass a
  swimmer's eyes or the camera while that classification stays the same.
  W5 needs to split rays at the visually displaced waterline and reconcile
  the optical transition with the base-height simulation.
- The depth probe demonstrates motion for all three bodies at both canvas
  sizes. A stitched-edge test checks the sea through the 1000 km apron.
  The shore probe preserves W1's contact band, and the pinned island replay
  dump remains in place.
- Inspected the 18 motion captures on each adapter at both resolutions. The
  RTX 4080 reproduced all 24 canvas PNGs, including still views, and the
  corresponding 2560×1440 display PNGs byte for byte in fresh processes.
  Lavapipe reproduced the 18 motion PNGs and their dumps byte for byte.
  The fixed-camera dumps
  at ticks 0, 30 and 60 match those taken before the implementation.
  The unchanged SHA-256 values are the same for all three cameras.

  | Tick | SHA-256 |
  |---:|---|
  | 0 | `b84fbfa291fb5683d9348303ddfd9cca821696e578e0fd3b4b4333067c59fe84` |
  | 30 | `5f3b939f7c13fecd7e3eb5da21c07c1a3730a5294fd2c8dee8dd6daf7a0acac6` |
  | 60 | `02463f2788dcb2d2089444241b61dde332e7041dcde914323e5880d44839d025` |

- The fixed-time water turn measured zero crawl between anchors at both
  scales. The largest crawl and shimmer across the two 0.2 mm crossings
  were 0.4953% and 0.2380%, within the 1.0% and 0.25% guards.
  Standard full-scene lake-shore yaw passed the combined SPEC 8.6 crawl
  bound. Combined shimmer measured 0.4103% at 1x and 0.3574% at 2x,
  above the 0.25% bound. The calm control measured 0.3490% and 0.3121%.
  `docs/stability.md` has the per-path and boundary results.
- The RTX 4080 ran with matching NVIDIA 620.70.06 libraries from the local
  package cache. At 2x, the island tour reached p95 2.439 ms CPU and 0.437 ms
  GPU. The highest GPU p95 among the fixed cameras was 0.447 ms at the lake
  shore. All eight runs met the provisional budgets. Raw paths and per-pass
  times are recorded in `docs/performance.md`.
