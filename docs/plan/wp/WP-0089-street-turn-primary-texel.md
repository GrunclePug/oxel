---
id: WP-0089
title: Hold near ground to the rotation target when turning at standing height
milestone: M3
lane: world
status: todo
depends_on: [WP-0071]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-tool/src/**, games/demo/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Turning in place at standing height on a settlement street over generated terrain stays within SPEC 8.6's sunlit outdoor rotation targets (at most 1.6% crawl and 0.25% shimmer, no crawl between re-anchors), as the valley and ridge turns already do after WP-0071.

## Context
- Split from WP-0071 (distant terrain shimmer) on 2026-11-14, decided with Sol. Read WP-0071's merged code, Context (both decisions), Handoff and its round-4 diagnosis and evidence first.
- **The turn:** the Haven street, camera at standing height, a 120-frame turn, with WP-0071's original camera, settings and metric. With WP-0071's contract correction it measured 3.172% crawl / 1.220% shimmer; WP-0071's experimental containing-triangle lookup (not landed: +1.9 ms RTX, +14.6 ms lavapipe; see WP-0091) only reached 3.115% / 1.136%. Build on the landed contract correction, never on the experimental lookup.
- **What the diagnosis found:** all 107,608 shimmering pixels are terrain under 1 km, at re-anchors. Lookup misses (220), patch crossings (222), changed geometric normals (223) and changed albedos (194) don't explain it; turning SSAO off still fails (2.84% / 0.80%); sun shadows contribute nothing. 75,447 shimmering pixels have no primary-key match among the metric's four samples: after a re-anchor the canvas pixel resolves to a different primary texel. That points at primary-texel selection for near ground seen at a grazing angle from standing height (visibility and minification: which texel a canvas pixel's centre lands on, the dominant projection, the whole mip level), separately from composite-centre and SSAO errors (88,221 pixels with a composite-centre error above 1 mm). The missing keys support this line of investigation; they don't prove the cause.
- Investigate those two separately with short, reversible probes; pick the mitigation the evidence supports. SPEC 8.6's targets stay; no colour history (8.8); rendering never feeds back.
- If the evidence shows the target can't be met without a change to SPEC 7.6, 7.11 or 8.6, report the measurements and the smallest change that would meet it, and stop.

## Deliverables
- The street turn within the targets, the cause named with evidence, and SPEC text for any rule that changes.

## Steps
- [ ] Reproduce WP-0071's street diagnosis on the merged tree.
- [ ] Separate primary-texel selection from composite-centre/SSAO effects; find the cause.
- [ ] Fix; measure the street, valley and ridge turns.

## Acceptance criteria
1. The street turn meets at most 1.6% crawl and 0.25% shimmer, with zero crawl between re-anchors.
2. Valley and ridge keep WP-0071's landed results and pinned near-ground ratios (valley 116,045 / 71,938,626, ridge 15,748 / 10,691,078) or better.
3. Near-ground shots before and after are in the Handoff and were inspected; every changed golden is named with why.
4. Frame time on the terrain walk rises by no more than 1 ms (quiet machine, in a coordinator-reserved window). Dumps unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Colour history or temporal filtering; foliage and water shimmer.

## Progress log

## Review

## Try it

## Handoff
