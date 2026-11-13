---
id: WP-0072
title: Use each body's scatter as authored underwater, and tidy the water frame
milestone: M4
lane: app
status: todo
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
- [ ] Sync comments.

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

## Review

## Try it

## Handoff
