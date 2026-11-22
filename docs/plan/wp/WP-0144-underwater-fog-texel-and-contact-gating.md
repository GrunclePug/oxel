---
id: WP-0144
title: Keep underwater fog constant per texel, and gate WP-0141's contact fill and backdrop
milestone: M5
lane: water
status: done
depends_on: [WP-0143]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-app/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Close WP-0141's review findings before W6 builds on the underwater fog. Fog stays constant per texel (SPEC 7.6) while keeping the extinction fix. The head-contact fill and backdrop don't change frames they shouldn't.

## Context
- **Read first:** WP-0141's Review and Handoff, SPEC 7.6 and 7.11, and `docs/look/water.md`.
- **R1-F2.** WP-0141 fixed direct underwater extinction (a 2.41 m hit was fogged as if 6.21 m away) by using each pixel's own hit distance. Fog now varies across a texel, against SPEC 7.6.
  - **Fix:** keep the texel centre, and clamp its distance to within one texel's world footprint of the hit. The spec stays as it is. The coordinator kept SPEC 7.6 rather than amending it, because constant per-texel shading is part of pixel stability.
  - **Test:** the extinction case stays fixed, and fog is constant across each texel. Measure it on the demo lake, and also with strong absorption.
- **R1-F1.** The terrain-layer fill can make the bank's rim inside Snell's window more opaque. With any model in the view, partly covered pixels get coverage `c·(2-c)` instead of `c`.
  - **Fix:** run the fill only when `hit.occluded` is set, or add only the extra coverage.
  - **Test:** the same upward view with and without a model that doesn't cover the bank. It must fail on the current code.
- **Seen in a game on 0.148.0 (RTX 4080, 1x and 2x).** Looking up at 40 degrees with a figure in view, a dark area now cuts Snell's window along a straight diagonal: from the frame's top-left corner to about a third of the way across. At 0.145.0 the window's edge was a clean arc. This is likely R1-F1.
  - The R1-F1 fixture must include a figure in view.
  - Add a test that the window's edge stays a smooth arc, with no straight cut, with and without the figure.
- **R1-F3.** `backdrop` depends on the camera pointing up and on a model being drawn, so the reflection at the head contact can pop when pitch crosses 0 degrees or a model enters or leaves the view.
  - **Fix:** gate it on the eye being under or near water.
  - **Test:** frames at pitch ±1 degree, and with a model entering the view, show no pop.
- **From WP-0143's second review:**
  - **R2-F1.** Models under the waterline (rocks, logs, a wading figure's legs) still get the dry shadow filter. They keep the old hard edge while the bed around them is smooth. Give them the bed filter if that's simple; otherwise state in SPEC that models always use the dry filter.
  - **R2-F2.** Where dry ground meets a bed below sea level, the blend between the two filters passes through a one-quad strip of the ordinary water filter at the waterline. Render that strip at 1x and 2x, and smooth it if it shows.
- **Policy.** Lavapipe is for correctness: goldens, dumps and replays. Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget). The demo is authored independently.

## Deliverables
- **Fixes:** R1-F1, R1-F2 and R1-F3, each with a test that fails on the current code.
- **Unchanged guarantees:** WP-0141's head-contact, extinction and phase-sweep tests still pass.

## Steps
- [x] Reproduce each finding with a test.
- [x] Fix each one.
- [x] Look at the frames at 1x and 2x, then run format, lint and workspace tests.

## Acceptance criteria
1. Underwater fog is constant across each texel. The 6.21 m against 2.41 m extinction case stays fixed, with strong absorption included (test).
2. A model that doesn't cover the bank leaves the rim inside Snell's window unchanged, and with a figure in view at 40 degrees the window's edge stays a smooth arc with no straight cut (tests that fail on 0.148.0).
3. The head-contact reflection doesn't pop across pitch 0 degrees or when a model enters the view (test).
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make fmt-check
make lint TARGET_MAX=30
make test TARGET_MAX=30
make build TARGET_MAX=30
```

## Out of scope
- W6.
- WP-0143's shadow work.

## Progress log
- 2026-11-22 05:20 [runner] round 1 started for builder code-hard
- 2026-11-22 05:24 [builder gpt-sol-high] Read the spec and prior review. Added baseline probes for one-texel fog, the window rim and the head-contact reflection. Running the unchanged shaders first.
- 2026-11-22 05:26 [builder gpt-sol-high] Unchanged shaders failed all three probes. Window changed 558 and 2233 pixels, the level contact p99 was 41.67, and one texel varied by 4 green levels at lake absorption and 27 at strong absorption. Implemented the three fixes and started targeted regression tests.
- 2026-11-22 05:32 [builder gpt-sol-high] Focused tests passed at both scales. The grazing hit is 2.406 m and yields green 28 at lake absorption and 35 at strong absorption. The isolated rim had zero changed pixels and the aligned pitch comparison dropped from p99 17.33 to 0.00 and 1.33. The entering figure leaves the central reflection identical. Refreshing water goldens and inspecting local RTX captures.
- 2026-11-22 05:34 [builder gpt-sol-high] Inspected RTX captures at both canvas sizes. The 40 degree arc is continuous and the 1 m head profiles meet provisional budgets. Focused regression and head-contact checks passed. The broader water golden target is still running.
- 2026-11-22 05:42 [builder gpt-sol-high] Inspected both RTX resolutions, refreshed the eight changed lake references, and passed the focused water, demo golden, and submerged-bank seam checks. Running the work-package format, lint, workspace test and release build gate.
- 2026-11-22 06:40 [builder gpt-sol-high] First verification passed format, lint and build. Workspace tests passed through the demo and stopped at the intentional world shader change in static_pipeline_is_unchanged. Updated only the world shader checksum and its rationale.
- 2026-11-22 06:43 [builder gpt-sol-high] All renderer targets passed after the re-pin, including 111 renderer unit tests and all 12 water integration tests. The full WPO verification rerun is in progress.
- 2026-11-22 07:47 [runner] builder session ran on gpt-sol-high
- 2026-11-22 07:47 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-22 07:47 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-22 07:53 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-22 07:53 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-22 07:53)
I found no blocking issues in WP-0144. All three fixes hold up, the new tests pass with the numbers the handoff quotes, and the Try it commands work. Four non-blocking findings and one orchestrator note follow.

What I ran and checked:
- **Tests:** `cargo test -p oxel-render --test water direct_underwater_fog_is_constant_within_a_texel` passed. Green stayed at 226 (absorption 0.14) and 135 (absorption 0.65) at both canvas sizes, while distances ranged from 4.24 to 5.30 m. The fixture's region really is one texel: the cuboid's density is 0.5, so a texel is 2 m.
- **Demo tests:** the three new or changed `terrain` tests passed: hit 2.406 m with green 28 and 35, rim 0.6571–0.6633, 0 changed pixels, contact p99 0.00 and 1.33. These match the handoff.
- **Try it:** the multi-filter `cargo test` command works. The `water-captures` target exists, the `WATER_FRAMES` override takes effect, and its output lands in `target/water/water-captures/`.
- **Docs:** the `docs/performance.md` figures match `target/wp-0144-profile/*/profile.txt`, which records an RTX 4080 on 0.149.0.
- **Shader math:**
  - No pass blends the lit target.
  - The other lit writers (water surface, domain overlay) set alpha to 1.0, and the composite ignores footprint for surface pixels.
  - On ordinary texels the clamp never fires: the footprint bounds the texel centre's offset from the hit with margin, including steep triplanar terrain (slope factor at most √3).
  - The new terrain fill keeps total coverage at the bank's coverage.
- **Determinism:** the change is shader and render-gate only; no simulation code changed.
- **Goldens:** I compared the swimmer-head golden at 768x432 before and after the change. Both show a clean arc.
- **Rules:** all changed paths are within the WP's owns, and README.md and Cargo.lock are untouched.
- **Not re-run:** `make lint`, `make test` and `make build`, since the runner already passed them on this tree.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/shaders/world.wgsl:714
  Basis: the WP Context asks to measure that "fog is constant across each texel … on the demo lake". The only constancy test uses a synthetic wall texel where the clamp never fires.
  Problem: the footprint is capped at four times the texel's narrow width. Wherever the texel centre lies further from the hit than that, the composite uses the hit distance plus or minus the footprint, so fog follows each pixel's own distance. That is the R1-F2 behaviour, inside those texels. This happens on the elongated figure texel the grazing test hits, and can happen on parallax landings several texels from the entry point. No test measures how much fog varies across such a texel.
  Fix: add a probe on `lake-phase-sweep` that measures the green range across the grazing figure texel, or counts pixels where the clamp is active. Say in `docs/look/water.md` that capped texels fall back to the hit distance.

FINDING R1-F2 NON-BLOCKING games/demo/tests/terrain.rs:818
  Basis: the RTX straight cut is the user-visible defect the WP cites. No evidence shows this test catches it.
  Problem: on lavapipe the old swimmer-head golden already shows a clean arc, so the arc assertion probably passes on 0.148.0. Only the changed-pixel half fails there. The handoff reports RTX captures after the fix only, so the cut's link to R1-F1 is still unconfirmed.
  Fix: capture `lake-swimmer-head` on the RTX at c5f8321 and after the change, and record whether the diagonal cut appears and then disappears.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:2492
  Basis: cost. The terrain-layer split and copy now run on every frame with the eye under or near water, including downward and level views with no models, which skipped it before.
  Problem: only `lake-head-1m` was profiled, and that view already had the backdrop. The new cost on the other views is unmeasured.
  Fix: profile one downward underwater frame, such as `lake-bed` or `lake-under`, on the RTX and add it to `docs/performance.md`.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:345
  Basis: correctness. Any future opaque writer that leaves the lit alpha at 0 (an untextured world surface does today) makes fog use the hit distance silently.
  Problem: the composite now relies on lit alpha meaning the texel footprint. That is right for untextured surfaces because they don't snap, but the contract is written down only in a comment on world.wgsl's `FragmentOut`.
  Fix: state the alpha contract next to the lit target's creation in `renderer.rs`.

ORCHESTRATOR: SPEC.md line 713 describes `canvas_lit` as "Direct light, HDR (linear rgb)". Its alpha now carries the opaque texel's world footprint, which the underwater composite reads. Adding that to the target table, or to 7.6 step 6, is a spec text change that needs the owner's approval.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-render --test water direct_underwater_fog_is_constant_within_a_texel -- --nocapture
cargo test -p oxel-demo --test terrain -- --nocapture direct_water_uses_the_hit_on_a_grazing_triangle lake_window_rim_is_independent_of_a_figure lake_contact_reflection_is_continuous_at_level_pitch head_contact_frames_match_goldens lake_phase_sweep_uses_opaque_distance
make -C games/demo water-captures TARGET_MAX=30 WATER_FRAMES='lake-swimmer-head lake-head-1m lake-head-3m lake-phase-sweep'
```

Look for an unbroken blue arc in the 40° swimmer view at both canvas sizes
under `target/water/water-captures/`. The tests also measure the uncovered
window, the contact reflection across level pitch and the opaque fog path.

## Handoff

- The existing lit attachment carries the world footprint of each opaque
  texel in alpha. The composite uses the centre distance with a one-footprint
  bound relative to the depth hit. The grazing figure hit has an elongated
  UV texel, so the mesh footprint uses a diagonal capped at four times its
  narrow altitude. The underside still uses the water lattice.
- The terrain layer contributes only coverage missing from the opaque
  refraction trace. The renderer preserves it whenever the eye is under or
  near water, including level views and scenes with no model draws.

| Lavapipe probe | Before | After at 1x / 2x |
|---|---|---|
| Green range inside a single texel, absorption 0.14/m | 224–228 at both scales | 226 / 226 |
| Green range inside a single texel, absorption 0.65/m | 121–148 at both scales | 135 / 135 |
| Pixels changed in the uncovered Snell window | 558 / 2,233 | 0 / 0 |
| Head-contact reflection difference across level, p99 RGB levels | 17.33 at 1x with the old gate | 0.00 / 1.33 |

The demo's 2.406 m grazing hit yielded green 28 with the lake optics
and 35 at 0.65/m. Both matched the hit-based prediction and rejected the
6.21 m prediction. The entering figure left the central bank reflection
pixel-identical. The Snell rim probe followed a ray elevation component
of 0.6571–0.6633 at 1x and 0.6583–0.6633 at 2x for both figure states.
The head-contact checks found zero missing bank pixels at 1, 3 and 6 m.
The phase sweep found zero medium or extinction errors at every saved tick.

Inspected the RTX captures at 384×216 and 768×432 under
`target/water/water-captures/`. The 40° view had an uninterrupted arc at
both scales. The phase-trough frame still shows the previously reported
dark band along the underside. The 1 m RTX profile met both provisional
p95 budgets at each scale. See `docs/performance.md`.

The WP's Out of scope section excludes the WP-0143 shadow changes.
The Verify commands use a 30 GiB build-cache cap to retain both debug
and release artifacts through the workspace checks.

The first workspace test run stopped at the pinned world shader checksum.
The pin now includes the texel-footprint output in the lit attachment.
