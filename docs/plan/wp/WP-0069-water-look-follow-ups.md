---
id: WP-0069
title: Give underwater views each body's own look and keep distant sea at chunk corners
milestone: M4
lane: app
status: done
depends_on: [WP-0065]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-app/tests/**, games/demo/tests/**, games/demo/tests/golden/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
Diving into a body of water with its own look shows that look underwater, the distant sea never drops out near a chunk corner, a camera below sampled sea is always drawn as underwater, and the headless runner's own save and load path is tested with water.

## Context
- Follows WP-0065 (game water bodies and per-body `WaterLook`), whose reviews passed with four non-blocking findings. SPEC 5.7 (snapshots, water), 7 (water rendering).
- **Underwater look (R1-F2).** `crates/oxel-render/src/shaders/composite.wgsl` still uses the fixed underwater extinction `vec3(0.48, 0.095, 0.045)`, so diving into the demo island's brown river shows the sea's tint. Pass the absorption and scatter of the body containing the eye in `WaterFrame` and use them in the composite; bodies without a look keep today's defaults (existing goldens byte-identical).
- **Distant sea at chunk corners (R2-F1).** `replaces_patch` (`crates/oxel-render/src/water.rs`) tests a whole terrain patch against body bounds, ignoring the patch's quadrant mask and chunk residency. With the eye at a chunk corner (for example (63.9, 63.9) on the small island recipe), a level-2 parent drawing a quadrant outside the 3x3 residency can lose its sampled water when a body lies in an overlapping resident chunk, leaving a dry 64 x 64 m hole about 180 m out. Test per drawn quadrant and residency, and add a test with the eye at a chunk corner that fails before the fix.
- **Submersion with bodies present (R2-F2).** `crates/oxel-render/src/renderer.rs` disables the sampled-terrain submersion fallback for every `Some` water set (`underwater > 0.0 || exact.is_some()`). SPEC 5.7 says only an empty set removes it. Use the empty-set test, and add a test with a free camera below sampled sea outside the bodies' columns.
- **Runner load path (R1-F5).** The water test drives `SimRunner`, `Session::replay` and `Renderer::render` directly. Add a headless run through `oxel_app`'s runner with `--save-at` and `--load` beside a river, comparing PNG bytes with a straight run.

## Deliverables
- Per-body underwater extinction; quadrant-aware distant sea; the SPEC 5.7 submersion rule; a runner-level save/load water test; goldens where the river underwater view changes, each inspected.

## Steps
- [x] Underwater look per body, defaults unchanged.
- [x] Quadrant- and residency-aware patch replacement, chunk-corner test.
- [x] Submersion fallback only for an empty set, free-camera test.
- [x] Headless `--save-at` / `--load` water test.
- [x] SPEC 5.7 and docs.

## Acceptance criteria
1. Under the river, the composite uses the river's look (a test or golden shows it); under the sea or a body without a look, output is byte-identical to before.
2. The chunk-corner test fails on the old code and passes; the island walk goldens are unchanged.
3. A camera below sampled sea with a non-empty body set renders underwater (tested).
4. A headless run saved and loaded beside a river gives the same PNG bytes as a straight run.
5. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-render
cargo test -p oxel-app --test water
make test
make build
```

## Out of scope
- New water features (waves, flow maps beyond WP-0065), any game's water.

## Progress log
- 2026-11-12 22:41 [runner] round 1 started for builder code-hard
- 2026-11-12 22:47 [builder gpt-sol-high] Recorded unchanged water golden baseline: one test passed, including byte equality for default lake, river, underwater and coast. Added optical selection, quadrant ranges, sampled submersion fix and runner CLI save-load coverage; regression tests are compiling.
- 2026-11-12 22:47 [builder gpt-sol-high] Headless runner test passed: --save-at tick 2 and --load produce identical PNG bytes at ticks 2 through 5, including river removal at tick 4.
- 2026-11-12 22:48 [builder gpt-sol-high] Chunk-corner regression passes with per-quadrant replacement and fails under a whole-parent replacement mutation at pixel 60687: sampled sea [202,203,203] becomes exposed seabed [129,135,91]. Checking the original non-empty-set submersion guard next.
- 2026-11-12 22:49 [builder gpt-sol-high] Optical tests pass independently for absorption and scatter; original default golden bytes remain unchanged. Restoring the original exact.is_some submersion guard makes the free-camera regression fail; fix restored.
- 2026-11-12 22:49 [builder gpt-sol-high] Sampled submersion remains enabled for non-empty water sets and disabled for explicit empty sets, with rendered regression coverage.
- 2026-11-12 22:49 [builder gpt-sol-high] Clarified SPEC 5.7 quadrant replacement and containing-body underwater optics; wrote Try it and evidence. Starting full verification.
- 2026-11-12 22:57 [builder gpt-sol-high] First verify passed make lint, renderer tests, app water tests, release build and workspace clippy. Format check caught two strengthened optical assertions edited after its initial fixer; rerunning verify to format them and complete workspace tests.
- 2026-11-12 23:01 [builder gpt-sol-high] WPO verify passed and set review: lint, renderer tests, both app water tests, release build, format check and workspace clippy. Running make test directly because the verifier used its original scoped command list and did not execute the added full-workspace test entry.
- 2026-11-12 23:34 [builder gpt-sol-high] Full make test passed with exit 0: workspace all-target tests and doctests. Existing island walk, terrain walk, exact-water sea and river, and original default water goldens all passed without regeneration. New corner/submersion and underwater optics regressions passed. WPO verify already passed and status remains review.
- 2026-11-12 23:34 [runner] builder session ran on gpt-sol-high
- 2026-11-12 23:34 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 23:34 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 23:39 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 23:39 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-12 23:39)
No open findings in the ledger; this is review 1.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/water.rs:243
  Basis: The WP says to "Pass the absorption and scatter of the body containing the eye … and use them in the composite". A non-default scatter isn't used as written: green is multiplied by 0.035/0.018 (about ×1.94), blue by 0.055/0.028 (about ×1.96) and red by 1. That changes the colour of every styled body underwater. For example, the brown `[0.06, 0.025, 0.008]` becomes `[0.06, 0.049, 0.016]`, which leans olive. The two ratios are unexplained magic numbers.
  Problem: The scaling differs per channel, so underwater colour no longer follows the body's authored scatter. The special case for the default scatter exists only to keep the default output byte-identical, because the scaled default only rounds to the same values.
  Fix: Scale all three channels by one factor, or give `WaterLook` an explicit underwater scatter. Either way, put the conversion in one named constant with a comment explaining it.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/water.rs:606
  Basis: Efficiency. `replaces_patch` runs for every drawn quadrant of every visible patch, every frame. Each call allocates a `Vec` and recomputes every body's 64 m column bounds.
  Problem: Allocation and repeated work scale with patches × 4 × bodies on the render path. Every call gets the same result.
  Fix: Compute the column rectangles once per frame in `render` and pass them in as a slice.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:2255
  Basis: The new SPEC 5.7 sentence reads "Sampled submersion remains a fallback outside exact bodies for non-empty sets". The code applies the fallback wherever `bodies.depth_at(eye) == 0`. That includes points inside a body's replaced 64 m columns, where sampled water is no longer drawn. Example: an eye above an exact pool's surface but below the field's sampled water level for that column gets underwater fog with no water drawn there. This follows the WP's own instruction ("Use the empty-set test"), so it isn't blocking.
  Problem: The SPEC wording ("outside exact bodies") and the README wording ("Outside resident body columns…") read narrower than the code's behaviour.
  Fix: Either reword SPEC and README to "when the eye is under no exact body", or skip the fallback when the eye's column is replaced.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:21
  Basis: The project rule is to keep Rust and WGSL structs in sync by hand, with a comment pointing to the matching struct.
  Problem: The comment "// Matches `GpuComp` in look.rs." now sits above the new `struct WaterFrame` instead of `struct Comp`. The Rust `WaterFrame` comment (`water.rs:653`) still names only `terrain.wgsl`, but the struct is now mirrored in `composite.wgsl` too.
  Fix: Move the `GpuComp` comment back above `struct Comp`. Add "Matches `WaterFrame` in water.rs" above the WGSL `WaterFrame`, and name `composite.wgsl` in the Rust comment.

Where I found nothing wrong:
- **Criterion 1:** `submerged_body_uses_its_absorption_and_scatter` passes. It shows that absorption and scatter each change the opaque seabed pixels independently. It also shows that a styled body away from the eye leaves the default image byte-identical. `WaterLook::default()` absorption is `[0.48, 0.095, 0.045]` and its mapped scatter is `[0.004, 0.035, 0.055]`, the same as the old constants. The existing water goldens pass unchanged. I looked at `target/water-underwater-brown.png`: brown water with a warm, visible seabed.
- **Criterion 2:** Quadrant bits match `NodeKey::child` and `select` (bit 0 is +x, bit 1 is +z). The old code removed every patch overlapping a body, which is a superset of the builder's mutation that failed the test, so the corner test also fails on the old code. Existing goldens pass per the builder's `make test` log.
- **Criteria 3 and 4:** The tests exist and pass.
- **Uniforms and selection:** The Rust `GpuComp` and WGSL `Comp` layouts agree, and the WaterFrame uniform buffer is sized with `size_of`. `eye_look` matches `Water::at` (highest surface wins, first body on a tie). `over` is private in oxel-core, so copying its logic is justified.
- **Determinism and docs:** No simulation or determinism impact. The README and SPEC changes stay within the WP.
- **Try it:** All three commands exist and pass:
  - `cargo test -p oxel-render --test water`: 5 passed
  - `cargo test -p oxel-app --test water`: 2 passed
  - `cargo test -p oxel-demo --test terrain chunk_corner`: 1 passed

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-render --test water
cargo test -p oxel-app --test water
cargo test -p oxel-demo --test terrain chunk_corner
```

The water fixtures check body optics and original default PNGs; the runner test compares saved/loaded river PNG bytes. The chunk-corner fixture checks distant sea and a free camera below sampled sea outside exact columns. Inspect `target/water-underwater-brown.png` for the brown underwater river and visible seabed.

## Handoff

The original water golden test passed before edits and after the optical change, including exact PNG equality for default lake, river, underwater and coast fixtures. No existing golden was regenerated. The new brown underwater river capture was inspected: brown attenuation, warm seabed and visible caustics. Highest-surface and first-on-tie look selection, missing look entries, separate absorption/scatter changes, quadrant coverage and runner save/load are covered.

Negative controls: suppressing a whole parent when any quadrant has an exact replacement fails the corner test at pixel 60687 (sea [202,203,203] versus exposed seabed [129,135,91]); restoring the original `exact.is_some()` submersion guard fails the outside-body underwater image comparison. Both mutations were removed. The first corner mutation attempt failed to compile because its loop inferred i32; the test was rerun with an explicit u8 loop and produced the expected regression failure.
