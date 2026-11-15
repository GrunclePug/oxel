---
id: WP-0111
title: Bound the fishing line's draw cost and reset the bobber on every recast
milestone: M4
lane: skills
status: todo
depends_on: [WP-0110]
builder: code
reviewer: review
owns: [crates/oxel-core/src/fishing.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/fishing*, crates/oxel-render/src/bobber.rs, crates/oxel-render/tests/fishing*, games/demo/src/fishing.rs, games/demo/tests/fishing*, games/demo/tests/golden/fishing-*, docs/fishing.md]
delegate: none
mode: single
skills: []
---

## Goal
Drawing a fishing line costs a small, bounded amount every frame wherever the camera is, a new cast never blends with the cancelled line, and the width test checks the whole line from a real character camera.

## Context
- Follows WP-0110 (pixel-wide line end to end), whose review passed with these non-blocking findings; R1-F1 matters before a game relies on fishing. Read its merged code and Handoff.
- **R1-F1, uncapped cube count (`crates/oxel-render/src/bobber.rs`, around 66-91):** the old code capped the line at 16,384 cubes; the per-end thickness change removed the cap, so a first-person player turning with an 8 m line out could generate about 300,000 cube instances every frame. Clip the line at the camera's near plane before sizing it, and restore a hard cap on cubes per line (state it and why it holds visually). Add a test that measures the instance count for a line passing next to the camera.
- **R1-F2, recast blending (around 31-32):** the renderer only treats a bobber as freshly cast before its first tick, so a game that cancels, casts and ticks before taking its snapshot draws one frame blended with the cancelled bobber. Add a cast serial (or a "new cast" flag) on `Bobber` that the renderer uses to skip interpolation, with a test through the real cancel-and-cast path.
- **R1-F3, width tests (`games/demo/tests/fishing.rs`):** the first- and third-person width tests only move the camera, never use a real character camera, overlap, and one skips the 10% of the line nearest the camera. Merge them into one test that measures the whole line from the demo's real first- and third-person cameras.

## Deliverables
- Near-plane clipping and a cube cap with a count test; a cast serial with a recast test; one whole-line width test from real cameras.

## Steps
- [ ] Near-plane clip, hard cap, instance-count test.
- [ ] Cast serial on Bobber; recast test.
- [ ] Merged width test from real cameras.

## Acceptance criteria
1. A line passing beside the camera draws at most the stated cube cap (test), and the line still measures one to two pixels wide where visible.
2. Cancelling, recasting and ticking before the snapshot draws no frame blended with the old bobber (test).
3. One width test covers the whole visible line from the demo's real first- and third-person cameras. Goldens inspected; `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- New fishing behaviour.

## Progress log

## Review

## Try it

## Handoff
