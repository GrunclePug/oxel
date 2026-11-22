---
id: WP-0148
title: Foliage sun casters: shadow-only residency (Edge A still in a game), seam test, wide plants, spec text, rebuild cost, distant shadows
milestone: M5
lane: water
status: todo
depends_on: [WP-0147]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-app/**, crates/oxel-terrain/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Close WP-0147's review findings, so foliage sun shadows are continuous, correctly described, cheap to update while the eye moves, and never drawn for trees that aren't drawn.

## Context
- **Read first:** WP-0147's Handoff and Review, and SPEC 7.5.
- **Edge A is unchanged in a game on 0.152.0, and comes first.** RTX 4080, 2x, same frame:

  | Mode | Step |
  |---|---|
  | `off` | 9.6 |
  | `no-sun-casters-foliage` | 1.5 |
  | `sun-casters` | 113.1 |

  - **What it shows:** `sun-casters` still shows the foliage shadow ending on the same straight vertical edge, byte for byte as on 0.151.0.
  - **Ruled out:** the game forwards every required hook and keeps the 32 m default `foliage_shadow_radius`, and its trees are well inside it.
  - **Likely cause:** `Foliage::sun_candidates()` iterates only **resident** foliage columns. Residency is decided around the eye or the drawn plants (48 to 64 m; see `near_eye` in `append`). So the casting trees' column isn't loaded, and the cut is a residency boundary, not a culling one. WP-0147's demo fixture probably had the casting column resident anyway.
  - **The game's setup:** it supplies foliage per 64 m column through `TerrainField::foliage(cx, cz)`. The casting trees are about 10 to 60 m away on the far side of the river, and the sun is from behind-left.
  - **Required:**
    - Foliage residency for shadows covers every column the receivers' light-space extent reaches in each cascade, towards the sun. This is shadow-only residency, separate from draw residency.
    - Add a `--water-debug` mode, for example `foliage-columns`, that tints resident foliage columns and the shadow-candidate coverage on receivers.
    - Add a demo fixture where the casting column lies outside draw residency but inside the receivers' light-space reach. It must show the straight edge on 0.152.0.
- **R1-F1.** The new test only checks that foliage shadows match model shadows, so a straight edge they share would still pass. Assert that the shadow has the same strength on both sides of a column join, for example z = 64, and show the assertion failing on 0.151.0.
- **R1-F2.** A plant wider than `foliage_shadow_radius()` can still lose its shadow at a column line, with no warning. Either size the radius from the widest plant, or warn and test.
- **R1-F3.** The new SPEC 7.5 text and the `caster_columns` comment describe the cascade coverage wrongly. Make both match the code.
- **R1-F4.** Any column change anywhere rebuilds all four cascades. The island tour's CPU p95 went from 2.82 to 3.16 ms. That is still within SPEC 2's 4.0 ms, but denser worlds would exceed it while the eye moves. Rebuild only the cascades whose coverage the changed columns touch, and measure it on the RTX 4080.
- **R1-F5 (must-fix, a visible regression in a game on 0.152.0).** Trees stop being drawn beyond 48 m, but their full-strength shadows now reach the 80 m and 300 m cascades.
  - **In the game:** 12 golden sets moved, and land frames changed in 8 to 13% of pixels. The middle distance and horizon strip (a far road, the ground between far tree lines, a meadow beyond about 40 to 50 m) now read as one flat, dark, shadowed band, where 0.151.0 had sunlit ground with scattered shadows. It shows in first- and third-person walkthroughs along a road and in forest views.
  - **Required:** shadows from plants that aren't drawn fade with the same distance fade as the plants, smoothly and not per chunk. Distant ground keeps soft, partial tree shadowing consistent with the drawn tree density there, and is never darker than the visible canopy explains.
  - **Test:** in a demo forest-edge scene and a road scene, the mean ground luminance over a 50 to 150 m band matches 0.151.0 within a small stated tolerance, wherever no trees are drawn there. It must fail on 0.152.0.
- **Policy.** Lavapipe is for correctness: goldens, dumps and replays. Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget). The demo is authored independently.

## Deliverables
- **Fixes:** R1-F1 to R1-F5, each with a test or measurement. Where one changes behaviour, its test must fail on the current code.
- **Records:** RTX 4080 CPU and GPU costs at 1x and 2x on the island tour, recorded in `docs/performance.md`.

## Steps
- [ ] Reproduce F1, F2 and F5 with tests, and fix them.
- [ ] Correct the spec and comment (F3).
- [ ] Make cascade rebuilds incremental (F4) and measure.
- [ ] Look at the frames, then run format, lint and workspace tests.

## Acceptance criteria
1. Foliage shadows have equal strength across column joins, including for wide plants, and when the casting column is outside draw residency. Tests that fail on 0.152.0 check this, and the residency overlay exists.
2. No full-strength shadow from plants beyond their draw distance. Their shadows fade with the plants, and the 50 to 150 m ground-luminance band matches 0.151.0 within tolerance in forest-edge and road scenes. A test that fails on 0.152.0 checks this.
3. The island tour's CPU p95 is back near 2.8 ms, and a column change rebuilds only the cascades it touches (measured).
4. SPEC 7.5 and the code comments match the behaviour.
5. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6 and W3.
- Foliage look.

## Progress log

## Review

## Try it

## Handoff
