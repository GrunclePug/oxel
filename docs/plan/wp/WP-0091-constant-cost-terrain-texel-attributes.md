---
id: WP-0091
title: Find a constant-cost way to give each terrain texel one set of attributes
milestone: M3
lane: world
status: todo
depends_on: [WP-0071]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-terrain/src/**, crates/oxel-tool/src/**, games/demo/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Find out, with measurements, whether terrain texels can each get one set of shading attributes (position, normal, weights, macro variation) whichever pixel or triangle draws them, at a cost within +1 ms per frame on both adapters. If so, build it; if not, say what would.

## Context
- Follows WP-0071 (distant terrain shimmer), which landed only the terrain G-buffer contract correction. Read its Context decisions, Handoff, `docs/terrain.md`'s cost breakdown and its preserved experimental lookup (source, logs, quiet timings) first.
- **What WP-0071 proved:** resolving the attributes on the terrain triangle containing each primary texel centre, instead of extrapolating along the pixel's own triangle (SPEC 7.11), holds the valley and ridge turns within SPEC 8.6's targets with their near-ground guards. But its per-pixel triangle search cost +1.9 ms on RTX (world pass 2.71 against 1.23 ms) and +14.6 ms on lavapipe in quiet paired timing, and two bounded optimizations (a same-raster-triangle shortcut, a frozen lookup morph) gained nothing. It also needed the composite to receive terrain's displacement along the normal (an HDR-alpha offset with a terrain mask), which the 2D texel-centre offset drops.
- **Constant-cost candidates to evaluate first, cheapest first:** a baked per-texel attribute field (the terrain's texel attributes written into a texture per patch and level as patches build, off the render thread like WP-0040's patches, so a pixel does one fetch); evaluating the heightfield analytically at the texel centre (terrain is a regular grid, so its containing triangle is computable from the texel's position without a search); or carrying per-triangle data that makes the containing triangle the pixel's own. Measure each one's cost before building it out.
- **Must hold:** eye-only morphing (SPEC 7.11: a function of eye position, never of direction), patch and level-boundary consistency, a containment fallback, exact texel identity, coherent composite centres, unchanged dumps, at most +1 ms on both adapters in quiet paired timing, and room for WP-0061's island budget.
- The street turn's own target is WP-0089's; report the street with each candidate but don't chase it here.
- SPEC 7.1, 7.6 and 7.11 change only for the implementation that passes; decide the wording with Sol at that point.

## Deliverables
- A cost and accuracy comparison of the candidates; the winning representation built and validated, or a report naming what would be needed.

## Steps
- [ ] Reproduce WP-0071's valley/ridge results and costs from its preserved evidence.
- [ ] Prototype and measure each candidate's cost and accuracy (loaded timings as relative evidence only).
- [ ] Build the best one fully; quiet paired timing in a coordinator-reserved window.

## Acceptance criteria
1. Valley and ridge meet at most 1.6% crawl and 0.25% shimmer, zero crawl between re-anchors, and their pinned near-ground ratios (valley 116,045 / 71,938,626, ridge 15,748 / 10,691,078) or better; the street turn is reported.
2. Frame time on the terrain walk rises by at most 1 ms on both lavapipe and the GPU, in quiet alternating timing against the tree before this WP.
3. Near-ground shots before and after are in the Handoff and were inspected; every changed golden is named; dumps unchanged. `make lint` and `make test` pass.
4. Or, if no candidate meets 1 and 2: the Handoff gives each candidate's measured cost and accuracy and names the change that would meet them.

## Verify
```
make lint
make test
```

## Out of scope
- Colour history or temporal filtering (SPEC 8.8); the street turn's own target (WP-0089).

## Progress log

## Review

## Try it

## Handoff
