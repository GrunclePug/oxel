---
id: WP-0072
title: Use each body's scatter as authored underwater, and tidy the water frame
milestone: M4
lane: app
status: done
depends_on: [WP-0069]
builder: code
reviewer: review
owns: [crates/oxel-render/src/water.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/src/shaders/composite.wgsl, crates/oxel-render/src/shaders/terrain.wgsl, crates/oxel-render/tests/**, games/demo/tests/**, games/demo/tests/golden/**, SPEC.md, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Underwater, a styled body's colour follows the scatter its author set; the water frame does no repeated per-patch work; SPEC and README say exactly where the sampled underwater fallback applies; and the Rust and WGSL struct sync comments are in the right places.

## Context
- Follows WP-0069, whose review passed with four non-blocking findings. SPEC 5.7 (snapshots, water), 7 (water rendering).
- **Scatter as authored (R1-F1).** `crates/oxel-render/src/water.rs` (around line 243) scales a non-default scatter per channel: green by 0.035/0.018 (about 1.94), blue by 0.055/0.028 (about 1.96), red by 1. The brown `[0.06, 0.025, 0.008]` becomes `[0.06, 0.049, 0.016]` and leans olive. Use the body's scatter as authored (with the default look unchanged, so existing goldens stay byte-identical), or, if the ratios exist for a reason, name them as constants with that reason and apply them the same way to the default. Show the brown river underwater before and after.
- **Per-frame work (R1-F2).** `replaces_patch` (around line 606) allocates and recomputes every body's 64 m column bounds for every drawn patch quadrant, every frame. Compute the column rectangles once per frame in `render` and pass a slice.
- **Fallback wording (R1-F3).** The code applies the sampled underwater fallback wherever `bodies.depth_at(eye) == 0` (`renderer.rs`, around line 2255), including inside a body's replaced columns. SPEC 5.7 and the README say "outside exact bodies". Reword both to say what the code does (it follows WP-0069's instruction); this documents the built behaviour and is approved.
- **Sync comments (R1-F4).** In `composite.wgsl` the comment "Matches `GpuComp` in look.rs." now sits above `struct WaterFrame`; move it back above `struct Comp`, add "Matches `WaterFrame` in water.rs" above the WGSL `WaterFrame`, and name `composite.wgsl` in the Rust `WaterFrame` comment.

## Deliverables
- Scatter used as authored (or documented constants); once-per-frame column rectangles; SPEC 5.7 and README wording; comments.

## Steps
- [ ] Scatter; before and after shot of the brown river underwater.
- [ ] Column rectangles once per frame.
- [ ] SPEC 5.7 and README wording.
- [x] Sync comments.

## Acceptance criteria
1. Underwater, a body's scatter reaches the composite as authored (a unit test checks the uniform for the brown river look); default-look goldens are byte-identical, and any changed golden is named and was inspected.
2. `replaces_patch` takes precomputed rectangles; no allocation per call (shown in the code and the Handoff).
3. SPEC 5.7 and README describe the fallback as the code applies it.
4. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-render --test water
cargo test -p oxel-app --test water
```

## Out of scope
- New water features; any game's water.

## Progress log
- 2026-11-13 00:08 [runner] round 1 started for builder code
- 2026-11-13 00:11 [builder claude-opus-low] All four steps done: authored scatter with unit test, per-frame column rects, SPEC and README wording, sync comments; running verify
- 2026-11-13 00:14 [runner] builder session ran on claude-opus-low
- 2026-11-13 00:14 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 00:14 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-13 00:17 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-13 00:17 [runner] review 1 requested changes: R1-F1
- 2026-11-13 00:17 [runner] round 2 started for builder code
- 2026-11-13 00:17 [builder claude-opus-low] R1-F1 fixed: Try it command names the brown underwater test; running verify
- 2026-11-13 00:19 [runner] builder session ran on claude-opus-low
- 2026-11-13 00:19 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 00:19 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-13 00:22 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-13 00:22 [runner] verified and review passed; done

## Review
### Review 1, round 1 (gpt-sol-xhigh for review, 2026-11-13 00:17)
FINDING R1-F1 BLOCKING docs/plan/wp/WP-0072-underwater-look-follow-ups.md:62
  Basis: Review prompt: “Check that the WP's '## Try it' section gives commands that exist and would show the work (a wrong or missing command is BLOCKING).”
  Problem: The command passes but filters out `submerged_body_uses_its_absorption_and_scatter`, the only test that writes `target/water-underwater-brown.png` (crates/oxel-render/tests/water.rs:300). It leaves that image missing or stale.
  Fix: Use `cargo test -p oxel-render --test water submerged_body_uses_its_absorption_and_scatter`.

No other correctness, spec, or determinism findings. The new uniform test, exact default-golden checks, and brown-water test passed. Before/after captures inspected. Supplied Verify results passed; full `make test` was not rerun.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (gpt-sol-xhigh for review, 2026-11-13 00:22)
RULING R1-F1 RESOLVED: The corrected “Try it” command runs the intended test (1 passed) and writes `target/water-underwater-brown.png`; output inspected.

No new correctness, spec, test-gap or determinism findings. The scatter uniform unit test and exact default-golden test passed. Before/after captures inspected. Runner-reported Verify commands passed; full `make test` was not rerun. No source or documentation files edited.

VERDICT: PASS

## Try it
```
cargo test -p oxel-render --test water submerged_body_uses_its_absorption_and_scatter
```
Open `target/water-underwater-brown.png`: the brown river seen from below is a warm brown, no longer olive.

## Handoff
- R1-F1: `water::frame` (pure, split out of `WaterRenderer::write`) passes a non-default scatter through as authored; the default look still maps to `[0.004, 0.035, 0.055]`. Unit test `underwater_scatter_reaches_composite_as_authored` checks the brown uniform is `[0.06, 0.025, 0.008]` (old code gave `[0.06, 0.049, 0.016]`, so it fails there) and pins the default values. All goldens byte-identical (`cargo test -p oxel-render --test water` passes unchanged; no golden regenerated). Before and after shots: `.orchestration/tasks/brown-before.png`, `.orchestration/tasks/brown-after.png` (after is warmer brown, before olive).
- R1-F2: new `water::column_rects(&Water)` runs once per frame in the water pass (`renderer.rs`); `replaces_patch` takes `&[(DVec2, DVec2)]` and allocates nothing.
- R1-F3: SPEC 5.7 and README now say sampled submersion applies wherever the eye is in no exact body, including inside replaced columns.
- R1-F4: `composite.wgsl` comments fixed (WaterFrame -> water.rs, Comp -> look.rs); the Rust `WaterFrame` comment names composite.wgsl.
