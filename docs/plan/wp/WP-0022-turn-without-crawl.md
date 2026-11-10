---
id: WP-0022
title: Hold rotation crawl to the target on detailed materials
milestone: M3
lane: look
status: todo
depends_on: [WP-0038]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/performance.md, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
Turning the camera at moderate speed over detailed scanned materials stays within SPEC 8.6's rotation targets (crawl and shimmer), as it did with flat palette textures, without smearing pixels.

## Context
- WP-0020's `docs/look.md` measured, on the prototype chamber: yaw-slow crawl 0.60% / shimmer 0.26% (meets), yaw-medium crawl 4.39% / shimmer 1.95% against 1.6% / 0.75% (misses). There is no crawl on frames without a re-anchor; all of it comes on re-anchor frames, where continuous-tone texels rarely repeat an exact colour after the canvas jumps. WP-0021 (read its Handoff) made this the only path and recorded the numbers on the demo's scenes in `docs/stability.md`.
- The levers WP-0020 named: a larger re-anchor theta while turning, a coarser mip while turning, or a metric tolerance (comparing colours within a small perceptual distance instead of exact). Also consider: re-anchoring so the new canvas samples the same texel centres (texel snapping makes the shaded value per texel deterministic; if the same texel is visible before and after, why does its colour differ? find out first: lighting evaluated per pixel instead of per texel somewhere, SSAO or fog evaluated in screen space, or mip selection flipping at the anchor). A fix in the cause beats a tolerance. A metric change is a SPEC 8.4 change: allowed, but only if it measures what a viewer sees, and the doc must show both the old and new metric's numbers.
- WP-0026 (sun, sky, cascaded shadows; read its Handoff) measured the sunlit yard's noon turn at 0.596% rotation shimmer, against SPEC 8.6's 0.16% and above the hall's 0.52% regression guard (`crates/oxel-tool/tests/crawl.rs`). Its review deferred the target to this WP.
- No temporal effects (CLAUDE.md conventions). The anchored canvas stays (SPEC 8, decision 15.9); theta and phi are tunable.
- Look at frame strips across a re-anchor before and after (the crawl tool can write frames); describe what visibly changes.

## Deliverables
- The cause of re-anchor crawl on detailed materials, found and written up in `docs/stability.md`; a fix; the crawl table for all SPEC 8.5 paths before and after.

## Steps
- [ ] Measure and find the cause on re-anchor frames (per-stage: albedo, lighting, AO, fog).
- [ ] Fix; re-measure every path; update SPEC 8 if a parameter or the metric changed.

## Acceptance criteria
1. Every SPEC 8.6 rotation path meets its crawl and shimmer targets on the crawl hall, on the demo's tour with scanned materials and on WP-0026's sunlit yard, numbers in `docs/stability.md` beside the WP-0021 numbers.
2. Translation and orbit paths are no worse than before (numbers in the doc).
3. The doc names the cause found, with a frame pair that shows it.
4. `make lint` and `make test` pass; goldens that change are looked at and described.

## Verify
```
cargo test -p oxel-render
make crawl
```

## Out of scope
- Parallax and displacement (WP-0023, WP-0024); new camera paths.

## Progress log

## Review

## Try it

## Handoff
