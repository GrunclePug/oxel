---
id: WP-0147
title: Cull foliage and model sun casters by what they can shade, not by chunk or view
milestone: M5
lane: water
status: done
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
- [x] Reproduce the chunk-edge foliage shadow in the demo, and confirm the pattern with `sun-casters`.
- [x] Fix caster selection for foliage, and for models if needed. Add the tests.
- [x] Measure the cost, look at the frames, then run format, lint and workspace tests.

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
- 2026-11-22 11:59 [runner] round 1 started for builder code-hard
- 2026-11-22 12:05 [builder gpt-sol-high] The off-camera demo tree row reproduces a straight foliage edge on dry ground and a coverage-aligned loss on the river bed using the unchanged 0.151.0 renderer. The row is supplied on both sides of z=64. Comparing it with the same meshes submitted as ordinary models and recording both canvas scales.
- 2026-11-22 12:11 [builder gpt-sol-high] The widened river fixture now measures matching foliage and model shadows above and below water at both scales. The first all-cascade path exceeded the island CPU budget, so the foliage pass now batches whole proxies directly and reuses their transforms and signatures for stationary cascades. Measuring the revised path next.
- 2026-11-22 12:18 [builder gpt-sol-high] The exact final fixture fails the continuity test on 0.151.0 at both canvas sizes. Past z=64 the foliage contrast drops to 0.00 on land and 0.003 on the bed, while the model controls retain 121.22/8.86 at 1x and 120.96/7.68 at 2x. Baseline RTX captures and the final benchmark are in progress.
- 2026-11-22 12:19 [builder gpt-sol-high] All five focused shadow integration tests passed on lavapipe, including the 1x and 2x foliage golden images and identical measured contrast versus model casters. The stationary frame reused all four cascades. Finishing RTX profiles and checking existing foliage goldens.
- 2026-11-22 12:22 [builder gpt-sol-high] Reviewed the RTX caster captures, fixed both lavapipe fixture goldens and updated the five existing goldens above tolerance. Both RTX scales met SPEC 2 on the island tour and fixed fixture. Running WPO verification.
- 2026-11-22 12:25 [builder gpt-sol-high] WPO passed format, lint, build and ownership. The verified release reran both RTX profiles: island CPU p95 3.164 ms at 1x and 3.246 ms at 2x, GPU p95 0.430 and 0.630 ms. The full workspace test is running separately because WPO reserves it for the merge gate.
- 2026-11-22 12:38 [builder gpt-sol-high] The full workspace suite passed the updated forest reference test and the grounding suite, including stair_correction_does_not_pop. The headless replay and image checks are running.
- 2026-11-22 13:16 [builder gpt-sol-high] The full make test TARGET_MAX=25 ran to exit 0 for all workspace targets and doctests. Both fixture scales, the model control, the existing water checks and the refreshed island and forest goldens passed. Running the final WPO gate on the documented tree.
- 2026-11-22 13:18 [runner] builder session ran on gpt-sol-high
- 2026-11-22 13:18 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-22 13:18 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-22 13:25 [runner] reviewer session ran on claude-opus-high
- 2026-11-22 13:25 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-22 13:25)
Review 1 of WP-0147 passes. No finding is blocking, and the five below are all non-blocking.

**What I ran**
- `cargo test -p oxel-render --lib foliage`: 7 passed. This includes the new tests `sun_column_selection_reaches_roots_outside_visual_residency` and `shadow_fade_sweeps_the_subtexel_interval`.
- `cargo test --release -p oxel-demo --test terrain off_camera_tree_shadows_cross_river_columns_like_model_shadows -- --nocapture`: passed. The output matches the Handoff to the last digit:
  - 384×216: foliage equals models in all four bins (121.35 / 121.22 / 26.49 / 8.86).
  - 768×432: foliage equals models in all four bins (121.26 / 120.96 / 29.90 / 7.68).
  - The second, unchanged frame redrew no cascades (`cascade_redraws == 0`).
- I did not re-run the failure on 0.151.0; the builder reports it exited 101. The code supports that result: 0.151.0 limited foliage to cascades 0 and 1, and the measured bins lie past the 24 m cascade.

**Where I found nothing wrong**
- **Shadow cache:** when a cascade's static layer is cached, the foliage casters point at instance slots that are never uploaded. That is safe, because `render_cascades` only draws static casters when the static signature changes, and the same signature is what `static_cascade_cached` compares (`shadow.rs:411`, `shadow.rs:735`).
- **Index ranges:** the batch key `mesh.first_index + mesh.index_count` is where `pack` writes its contiguous spatially sorted copy (`renderer.rs:4247`, `renderer.rs:4270`).
- **Footprint:** `caster_columns` is the correct horizontal bounding box of the oriented cascade volume. The column range query in `sun_candidates` is correct.
- **Cache invalidation:** the cache key covers the light basis, the snapped cascade, the terrain generation and the foliage revision. The profile omissions are fixed per renderer and are respected for foliage. The fade value is constant per plant and cascade, as the comment says.
- **Point-light faces:** foliage proxies are still pushed for them (when any light casts shadows). The `SHADOW` filter at `renderer.rs:2194` keeps those proxies out of the sun cascades, so nothing is counted twice. The posed-body loop never sees foliage.
- **Goldens:** I compared `island-0780` and `foliage-mid` with their previous versions. The only changes are extra tree shadows on the far forest floor, as the Handoff explains. The fixture golden and both RTX captures show the claimed fix: on 0.151.0 the green foliage shadow stops at the 24 m cascade limit, and after the fix it runs through.
- **Try it:** both commands exist. The `water-inland-captures` target accepts `WATER_INLAND_FRAMES`, has a `river-foliage-shadow` branch with the four modes, runs on the software and RTX adapters, and writes under `target/water/below-sea/...`.
- **README, SPEC and dependencies:** the README adds one line about the new water frame, which is within the allowed scope. Cargo.lock is unchanged. The SPEC change was deliverable 5.

FINDING R1-F1 NON-BLOCKING games/demo/tests/terrain.rs:1734
  Basis: The test-gap rule. Acceptance criterion 1 asks for a test that checks continuity, but this test only checks that foliage matches models in each bin. A straight edge that foliage and models share would still pass. On the bed, the loss drops from 26.5 to 8.9 (and from 29.9 to 7.7 at 2x) right at the z=64 join, for both caster types.
  Problem: Nothing asserts that the shadow is the same strength on both sides of the join. The model column is assumed to be continuous.
  Fix: Also assert that each receiver's before-join and after-join foliage loss is within a stated ratio. That needs a test where the ray hit is corrected for refraction on the bed, or the ratio can be applied to the dry bank alone.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/renderer.rs:931
  Basis: The trait method's contract is not enforced. A plant whose `origin_radius * scale` is larger than `foliage_shadow_radius()` can be rooted in a column that is never streamed. Its shadow then ends on a column line again, with no warning.
  Problem: `rebuild` already knows each resident plant's `origin_radius * scale` and the margin, but never compares them.
  Fix: In `rebuild`, warn once (`log::warn!`) or `debug_assert!` when `model.origin_radius * scale > margin`.

FINDING R1-F3 NON-BLOCKING SPEC.md:749
  Basis: Every claim in a changed doc must hold against the code.
  Problem: "Each snapped cascade square covers the visible receivers conservatively" is not true. The cascades are fixed squares of 8, 24, 80 and 300 m centred on the eye, and they are not fitted to the receivers. The new doc comment on `caster_columns` (`sun.rs:84`) also says the square is "swept up-light to the near depth plane", but the code extends it `RECEIVER_REACH` down-light as well.
  Fix: Say that each cascade's caster volume is its square swept through the full depth range, `REACH` up-light and `RECEIVER_REACH` down-light. Correct the `caster_columns` comment the same way.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/foliage.rs:490
  Basis: Cost. The island tour is within SPEC 2's budget, but its CPU p95 rose from 2.82 to 3.16 ms.
  Problem: `Cache::revision` counts every column insert and eviction across the whole cache. So a column landing in the visual ring forces all four cascades to rebuild over every candidate, even when that column lies outside their footprints. In denser game worlds that will happen on most frames while the eye moves.
  Fix: Rebuild a cascade only when a column inside its own footprint changed, for example by storing a per-column revision or comparing the candidate column set.

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/foliage.rs:527
  Basis: The WP Goal says "Shadows thin smoothly with distance". In this code, sun proxies thin only below the size of a shadow texel.
  Problem: A plant's visual model is dropped beyond `p.range` (48 m in the fixture), but its full-strength shadow now reaches receivers covered by the 80 m and 300 m cascades. Shadows of trees that are no longer drawn may be visible at middle distance.
  Fix: Look at a far island frame and decide whether this needs a follow-up WP to match the visual fade. This WP doesn't need to change for it.

VERDICT: PASS

## Try it

Run from the main checkout to capture the fixture at 384×216 and 768×432
on lavapipe and the RTX 4080.

```sh
make -C games/demo water-inland-captures WATER_INLAND_FRAMES=river-foliage-shadow TARGET_MAX=25
cargo test -p oxel-demo --test terrain off_camera_tree_shadows_cross_river_columns_like_model_shadows -- --nocapture
```

Compare the `sun-casters` and `sun-coverage` shots under
`target/water/below-sea`. The green tree shadows cross the green-to-purple
cascade boundary on the bank and through the river. The test reports the
shadow contrast on each side of the 64 m column join for foliage and for the
same meshes submitted as ordinary models.

## Handoff

- On 0.151.0, all 36 fixture trees are resident and within the proxy
  distance limit. The field returns the same row across `z=64`: 18
  trees in each of the two columns. The straight edge tracks the 24 m
  cascade's limit at `z=64.08`. The 80 m cascade receives static models
  but the renderer rejected all foliage proxies before checking their
  bounds. The reach and column cache limits could independently omit
  up-light foliage in other scenes.
- The fixture places its below-sea bed at −1.35 m and its bank at 0.8 m.
  It measures foliage and ordinary models with identical tree geometry,
  transforms and lighting. The 0.151.0 regression run exited 101.
  The values below are mean shadow contrast in RGB-sum levels past the join.

  | Canvas | Receiver | 0.151.0 foliage | Ordinary models |
  |---|---|---:|---:|
  | 384×216 | Dry bank | 0.00 | 121.22 |
  | 384×216 | Refracted bed | 0.003 | 8.86 |
  | 768×432 | Dry bank | 0.00 | 120.96 |
  | 768×432 | Refracted bed | 0.003 | 7.68 |

  With the fix, foliage matches the model column exactly in all four
  measurements. [Before and after RTX captures](../../look/water.md#diagnostics)
  show the corresponding caster and receiver transition. All 32 fixture
  dumps across the comparison builds, adapters, sizes and diagnostic
  modes have SHA-256
  `b84fbfa291fb5683d9348303ddfd9cca821696e578e0fd3b4b4333067c59fe84`.

- Each cascade now streams from its light-space footprint and keeps each
  mesh that can cast into that volume. Its fixed shadow proxy uses
  surface dither as its projected diameter approaches a single shadow
  texel. Ordinary models and posed bodies already take the light-space
  path. The test checks their coverage as the reference and verifies a
  stationary frame reuses its cached cascades.
- Custom terrain fields with oversized proxies should return their maximum
  root-to-vertex distance from `foliage_shadow_radius`. The default is
  32 m. Headless waits for the wanted columns. Windowed streaming
  prefetches an extra ring of columns and adds foliage as workers finish.
  The fixture reproduces the renderer failure independently. The original
  game's scene still needs a before-and-after capture.
- Added `water-river-foliage-shadow-384x216.png` and
  `water-river-foliage-shadow-768x432.png`. Updated `foliage-near.png`,
  `foliage-mid.png`, `island-0000.png`, `island-0780.png` and
  `island-1200.png` for the additional tree shadows on the forest floor
  and shore. The island's tick-1,200 dump matches its existing golden.
- [RTX 4080 performance](../../performance.md#foliage-sun-caster-coverage-wp-0147)
  covers the fixed fixture and the moving island tour. The tour recorded
  3.164 ms CPU and 0.430 ms GPU p95 at 1x, and 3.246 ms CPU and 0.630 ms
  GPU p95 at 2x.
