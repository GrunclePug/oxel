---
id: WP-0129
title: Fix the speckled lake underside and the checkered lake shallows
milestone: M5
lane: water
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Remove two artifacts that are new since 0.137.0 (WP-0128) by fixing their causes, not by masking them. This is a small follow-up to the water workstream's W1, run before W2.

## Context
- Read WP-0128's Handoff and Review, `docs/look/water.md`, SPEC 7.11 and the water section of SPEC 5.17 first.
- **(a) Lake underside.** A camera under a lake, looking up at the surface, now sees per-pixel speckle and noise. Blocky checker squares of the lakebed show through.
  - Before 0.137.0 the view from below was flat but clean. Something in WP-0128 probably causes this, for example the surface now extending under the banks, the terrain-owned water, its depth or attribute handling, or the contact foam.
  - Find the cause and fix it there. The full look from below (Snell's window, total internal reflection, the waterline split) is W5. If part of (a) really belongs to W5, fix only the regression now and say exactly what is left for W5.
- **(b) Lake shallows.** In the demo's lake-shore frame, the shallow band shows a visible checker pattern; see `make -C games/demo water-captures`, `lake-shore`, at both resolutions. Find out what the checker is (contact foam on the texel lattice, a lakebed texture, a depth or attribute quantisation, or something else) and fix its cause. The shallows must stay quantised to the texel lattice and stable on the anchored canvas, but must not show a regular checker.
- **Policy.** Lavapipe is for correctness (goldens, dumps, replays). Look and cost are judged on the RTX 4080 (SPEC 2): 4.0 ms CPU and 8.0 ms GPU per frame at p95 at 2x, presenting at 2560x1440, provisional.
  - The NVIDIA driver may not match until the owner reboots. If the RTX 4080 can't be used, use the WP-0128 workaround documented in `docs/performance.md`, or say in the Handoff which captures still need the GPU.
  - The demo is authored independently of any game.

## Deliverables
- Root-cause fixes for (a) and (b), with the cause of each stated in the Handoff.
- A fixed demo frame under the lake looking up at the surface, and one looking along the lakebed, each at 1x (384x216) and 2x (768x432):
  - lavapipe goldens;
  - RTX 4080 captures through `make -C games/demo water-captures`.
- Updated lake-shore goldens and captures.

## Steps
- [ ] Reproduce (a) and (b) at 1x and 2x, and find each cause. Compare against 0.136.0 where it helps.
- [ ] Fix both at the cause. Add the underwater frames, and tests that would catch each artifact coming back, for example per-pixel variance under the surface and a periodicity check on the shallows.
- [ ] Look at every frame yourself. Run format, lint and workspace tests.

## Acceptance criteria
1. Under the lake, looking up, there is no per-pixel speckle and no lakebed checker at 1x or 2x. A test bounds the noise, and the cause is named.
2. The lake shallows show no regular checker at 1x or 2x. A test detects the old pattern, and the cause is named.
3. Changed goldens and dumps are named and explained, and stability and crawl tests pass.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- The full look from below (W5).
- Waves (W2).
- Light and colour (W3).
- Shore and crest foam (W4).

## Progress log

## Review

## Try it

## Handoff
