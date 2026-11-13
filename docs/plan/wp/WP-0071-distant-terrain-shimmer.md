---
id: WP-0071
title: Hold distant terrain shimmer to the rotation target
milestone: M3
lane: world
status: todo
depends_on: [WP-0062]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-terrain/**, games/demo/tests/**, games/demo/tests/golden/**, Makefile, SPEC.md, docs/terrain.md, docs/stability.md, docs/look.md]
delegate: none
mode: single
skills: []
---

## Goal
Turning in place over generated terrain stays within SPEC 8.6's sunlit outdoor rotation targets (at most 1.6% crawl and 0.25% shimmer, no crawl between re-anchors) at both the valley and the ridge, so distant land no longer flickers when the camera turns.

## Context
- SPEC 8.6 (pixel stability: the anchored canvas, re-anchors, the rotation metric and its targets), 7.6 (texture sampling and the mip bias), 7 (terrain drawing to the horizon). `docs/terrain.md` records the current terrain walk: valley crawl 0.949% / shimmer 0.170%, ridge crawl 1.507% / shimmer 0.933%. Ground under 1 km is at the bound (0.161% valley, 0.145% ridge); far land at the ridge shimmers 1.207% and fills three quarters of the frame. A game measured 0.54% shimmer on a bare-terrain street view turning 120 frames, so this shows in play, not only in the ridge test.
- **Cause, as recorded.** All the shimmer comes at re-anchors, where the canvas is rasterized afresh. Distant ground at grazing angles under high-contrast scanned albedo spans several texels per canvas pixel along the view, and a fresh rasterization lands on another texel.
- **Levers**, cheapest first, each measured on the terrain walk before the next: a coarser mip bias for distant terrain (by distance or by the projected texel footprint along the view); prefiltered or averaged far albedo (a far-field material level that is already the canvas-pixel average); hysteresis at re-anchors as SPEC 8.6 names for translation. Pick what holds the targets with the least visible softening, and show near-ground shots before and after so the look doesn't lose detail where it matters. Lowering the canvas resolution, the targets or the view distance changes the spec: stop and ask.
- **Measuring.** Crawl and shimmer are computed from read-back images in Rust and are deterministic, so they need no quiet machine; frame-time guards (the 40 ms budgets) do. Report shimmer per distance band (under and beyond 1 km) as `docs/terrain.md` does now. Add a third turn on a view like a settlement street on the generated terrain (camera at standing height, a 120-frame turn) and hold it to the same targets.
- Rendering never feeds back: dumps stay identical.

## Deliverables
- The stabilization in the terrain renderer; the terrain walk, ridge and the new street turn meeting SPEC 8.6; updated goldens, each inspected; `docs/terrain.md` and `docs/stability.md` with before and after tables.

## Steps
- [ ] Reproduce the recorded valley and ridge numbers and add the street turn.
- [ ] Try the levers in order, measuring each; keep near-ground detail.
- [ ] Goldens and docs; quiet timing check that the terrain and island budgets still hold.

## Acceptance criteria
1. Valley, ridge and the street turn each meet at most 1.6% crawl and at most 0.25% shimmer overall, with zero crawl between re-anchors (the terrain walk report shows it).
2. Shimmer of ground under 1 km doesn't get worse than today's 0.161% / 0.145%.
3. Near-ground shots before and after are in the Handoff and were inspected; every changed golden is named with why.
4. Frame time on the terrain walk doesn't rise by more than 1 ms (measured on a quiet machine, with the load average reported). Dumps unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-render
make terrain-walk
```

## Out of scope
- Translation shimmer, foliage (WP-0062), water.

## Progress log

## Review

## Try it

## Handoff
