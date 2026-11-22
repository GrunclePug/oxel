---
id: WP-0147
title: Cull foliage and model sun casters by what they can shade, not by chunk or view
milestone: M5
lane: water
status: todo
depends_on: [WP-0145]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Sun shadows from foliage and models never end on a straight, world-fixed line. The set of casters in each sun cascade covers everything that can shade the visible receivers. Shadows thin smoothly with distance and are never cut along chunk lines. This removes Edge A, the long-standing straight edge on a game's submerged river bed. It runs before W6.

## Context
- **Read first:**
  - WP-0145's Handoff (the caster audit and the `sun-casters` and `sun-coverage` modes);
  - WP-0143;
  - SPEC 7.5 (sun cascades and caster passes) and SPEC 7.11;
  - the foliage streaming (`TerrainField::foliage(cx, cz)`, per terrain chunk; plants are drawn whole within 48 m and fade out by 64 m);
  - the code that picks which foliage and models draw into each sun cascade.
- **What a game measured on 0.151.0** (RTX 4080, 2x, edge step on a 0 to 765 scale):

  | Mode | Edge A |
  |---|---|
  | `off` | 9.6 |
  | `no-sun-casters-foliage` | 1.5 (the same as `no-shadows`) |
  | `no-sun-casters-terrain` | 9.6 |
  | `no-sun-casters-models` | 9.6 |

  - **`sun-casters`:** a large foliage shadow covers the refracted bed on the left. It is almost a rectangle, with a hard, straight right edge exactly on Edge A, and a straight top edge too. Its own step is 113. Foliage shadows elsewhere in the frame have normal canopy outlines.
  - **`sun-coverage`:** the river and bed are in one coverage band, so it isn't a coverage edge.
  - **Where the shadow comes from:** trees on the left bank, outside the frame.
- **Likely cause.** Foliage casters are culled or kept resident per chunk, or by the camera frustum or draw distance, instead of by what can shade the visible receivers. Trees in one chunk cast, and trees in the neighbouring chunk don't. So the shadow ends on a straight chunk boundary projected along the sun. The draw-distance fade may also be applied to casters per chunk. Confirm or replace this by measurement with `sun-casters` and per-chunk diagnostics.
- **What's required.**
  - Caster selection for foliage, and for models if they share the issue, uses the light-space extent of the visible receivers in each cascade, extended towards the sun by the caster height that can reach them.
  - Distance fading may thin shadows smoothly, but must never cut them along chunk or column lines.
  - Keep the per-face caster caching and the cost within SPEC 2's provisional budget on the RTX 4080.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - Look and cost are judged on the RTX 4080.
  - The demo is authored independently.

## Deliverables
1. **A demo fixture.** Put trees outside the view on one bank, casting across a river onto its bed, with a chunk boundary inside the shadow, and also on dry ground. At 1x and 2x, with lavapipe goldens and RTX 4080 captures. Show the straight edge on 0.151.0 with `sun-casters`.
2. **The cause named and fixed,** with a test that fails on 0.151.0. The foliage shadow must be continuous across chunk boundaries, with no straight edge.
3. **The same check for model casters.** Fix them too if they share the cause.
4. **RTX 4080 cost at 1x and 2x,** recorded in `docs/performance.md` if it changes.
5. **SPEC 7.5 updated** with the caster selection rule.

## Steps
- [ ] Reproduce the chunk-edge foliage shadow in the demo, and confirm the pattern with `sun-casters`.
- [ ] Fix caster selection for foliage, and for models if needed. Add the tests.
- [ ] Measure the cost, look at the frames, then run format, lint and workspace tests.

## Acceptance criteria
1. Foliage sun shadows are continuous across chunk boundaries at 1x and 2x, with no straight edge on land or on a submerged bed. A test that fails on 0.151.0 checks this.
2. Model casters are checked the same way.
3. Cost stays within SPEC 2's provisional budget. Changed goldens are named and explained.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6.
- Foliage look changes.

## Progress log

## Review

## Try it

## Handoff
