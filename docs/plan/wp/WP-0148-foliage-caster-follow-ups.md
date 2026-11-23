---
id: WP-0148
title: Foliage sun casters: shadow-only residency (Edge A still in a game), seam test, wide plants, spec text, rebuild cost, distant shadows
milestone: M5
lane: water
status: done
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
- [x] Reproduce F1, F2 and F5 with tests, and fix them.
- [x] Correct the spec and comment (F3).
- [x] Make cascade rebuilds incremental (F4) and measure.
- [x] Look at the frames, then run format, lint and workspace tests.

## Acceptance criteria
1. Foliage shadows have equal strength across column joins, including for wide plants, and when the casting column is outside draw residency. Tests that fail on 0.152.0 check this, and the residency overlay exists.
2. No full-strength shadow from plants beyond their draw distance. Their shadows fade with the plants, and the 50 to 150 m ground-luminance band matches 0.151.0 within tolerance in forest-edge and road scenes. A test that fails on 0.152.0 checks this.
3. The island tour's CPU p95 is back near 2.8 ms, and a column change rebuilds only the cascades it touches (measured).
4. SPEC 7.5 and the code comments match the behaviour.
5. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint TARGET_MAX=25
make test
make build TARGET_MAX=25
```

## Out of scope
- W6 and W3.
- Foliage look.

## Progress log
- 2026-11-22 16:19 [runner] round 1 started for builder code-hard
- 2026-11-22 16:24 [builder gpt-sol-high] Reproduced the distant dark band on 0.152.0: forest 68.828 vs 117.190 and road 71.323 vs 117.542 display luma. The draw ring already covers valid columns at 10 to 60 m.
- 2026-11-22 16:30 [builder gpt-sol-high] Confirmed the dry-bank join assertion fails on the 0.151.0 renderer at both sizes and measured 117.190 and 117.542 for the pinned 0.151.0 references. Added a separate oversized-crown river fixture beyond the draw ring.
- 2026-11-22 16:36 [builder gpt-sol-high] The shadow-only wide canopy fixture reproduces a hard edge on the 0.152.0 renderer: dry bank loss 80.81 before the join, 1.07 after. The updated renderer measured 80.81 and 80.77 and restored both pinned distant references.
- 2026-11-22 16:36 [builder gpt-sol-high] Corrected SPEC 7.5 and caster_columns to describe the fixed light-space volume in both directions and documented the diagnostic palette.
- 2026-11-22 16:39 [builder gpt-sol-high] The rebuilt renderer passed both seam-ratio checks and both distant-ground references. Inspected the changed original river golden and refreshed its two sizes after extending the diagnostic tree ranges to keep the tested shadow on both sides of the bank.
- 2026-11-22 16:41 [builder gpt-sol-high] Initial RTX run showed about 0.05 to 0.06 ms less GPU p95, while CPU p95 was 4.137 and 4.010 ms in the loaded run. Split the per-cascade spatial selection and transform cache from per-eye fade updates, then started a release rebuild.
- 2026-11-22 16:47 [builder gpt-sol-high] Geometry reuse lowered the paired CPU p95 to 3.704 ms at 1x and 3.329 ms at 2x from 4.465 and 4.462 ms on the busy machine. Added reuse of fixed fade uploads within each snapped cell. Verified the RTX overlay visually and started the full verification gate.
- 2026-11-22 16:53 [builder gpt-sol-high] Recorded the paired final RTX tour: CPU p95 2.456 to 1.416 ms at 1x and 2.503 to 1.544 ms at 2x. GPU p95 0.632 to 0.529 and 1.639 to 0.817 ms. Inspected the final overlay and verified its oversized-proxy warning.
- 2026-11-22 16:54 [builder gpt-sol-high] Final binaries passed nine scoped foliage/cache unit tests and four terrain integration tests, including both scales of the river goldens. The full workspace gate is still running.
- 2026-11-22 17:00 [builder gpt-sol-high] The re-pinned world shader guard passes. All six island frames match their existing goldens within tolerance in the release lavapipe replay, and the final dump matches byte for byte.
- 2026-11-22 17:10 [builder gpt-sol-high] Workspace verification advanced through grounding and the other headless integration tests. The water-debug simulation dump comparison has reached its 2x runs.
- 2026-11-22 17:23 [builder gpt-sol-high] The workspace run passed the headless debug comparisons and the island replay. It has advanced through the recording suite to the stairs integration tests.
- 2026-11-22 17:31 [builder gpt-sol-high] The stairs integration suite passed and the workspace run is now in terrain integration.
- 2026-11-22 17:41 [builder gpt-sol-high] The full terrain integration suite passed, including the unchanged island references and the refreshed river fixture. The workspace run has advanced to the renderer integration tests.
- 2026-11-22 17:53 [builder gpt-sol-high] The full make test TARGET_MAX=25 run passed all workspace targets and doctests. Lint, release build, and scoped Clippy also passed. Formatted the one world-shader hash assertion flagged by the gate and restored the standard merge-gate test command.
- 2026-11-22 17:55 [runner] builder session ran on gpt-sol-high
- 2026-11-22 17:55 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-22 17:55 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-22 18:00 [runner] reviewer session ran on claude-opus-high
- 2026-11-22 18:00 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-22 18:00)
No blocking findings: WP-0148 passes review 1. My own run on lavapipe reproduced every number the builder logged. Neither the WP nor the ledger has an earlier finding open, so there are no rulings.

What I ran:
- `cargo test --release -p oxel-render --lib foliage`: 9 passed, including `foliage_column_change_only_rebuilds_the_cascades_it_reaches` and `sun_proxies_share_the_per_plant_distance_fade`.
- `cargo test --release -p oxel-demo --test terrain -- foliage off_camera_tree_shadows --nocapture`: 4 passed.
  - Wide canopy shadow loss is 80.81 and 80.77 on either side of z = 64.
  - The distant ground band reads 117.190 (forest) and 117.542 (road), the same as the pinned 0.151.0 values.
  - The dry bank reads 121.35 / 121.22 at 1x and 121.26 / 120.96 at 2x.
- The raw profiles in `target/wp-0148/tour-fixed-fades/{before,after}/*/profile.txt` match `docs/performance.md`: CPU p95 2.456 → 1.416 and 2.503 → 1.544 ms, GPU p95 0.632 → 0.529 and 1.639 → 0.817 ms, GPU shadows 0.259 → 0.145 and 0.301 → 0.146 ms.

Checked against the code:
- **Cascade snapping:** `sun::cascade` rounds each light-space coordinate down, so the eye is always within √3 texels of the cascade centre. The `eye_pad` of 2 texels used for the fixed-fade and range exclusions in `SunFoliage::rebuild` is therefore enough.
- **Fade steps:** `proxy_fade` puts its step bounds where `transition` rounds, `stable_move` tracks movement since the last update, and each fade is part of its batch's signature.
- **SPEC 7.5 and the `caster_columns` comment:** both match `REACH` and `RECEIVER_REACH` (400 m each) and the code.
- **Overlay:** the column indexing and bit packing in `debug_columns` match `world.wgsl`, category 5 is foliage, and the frame buffer is sized from `size_of::<GpuFrame>()`.
- **Demo wiring:** `Fixed<42>` is index 42 in `FRAMES`, and `main.rs` passes `water_frames::client(&shot)`, so the wide fixture's assets load. The wide frame is left out of the golden sets, so it needs no golden.
- **Try it:** all four commands exist. The Makefile handles `WATER_INLAND_FRAMES` and the new mode, and writes to `target/water/below-sea/<adapter>/<res>/<frame>/<mode>`.
- **Determinism and scope:** no `HashMap`, wall-clock time or std transcendentals were added; the new state is render-only. README, version and `Cargo.lock` are within the rules.

I could not check the claims that the new tests fail on 0.152.0. That needs a second checkout, which this session may not create. What I can check holds: by the code, 0.152.0 picked foliage casters with the bare 32 m margin and no worker lead. That leaves the root column x = −9 outside the 80 m cascade's footprint, which fits the logged 80.81 → 1.07.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/foliage.rs:650
  Basis: NON-BLOCKING. The goal is to never draw shadows for trees that aren't drawn. Drawn plants also have to sit in the ±7-column draw ring (`residents(draw)`), but sun proxies are limited only by `p.range`. So a plant with a range above about 448 m, rooted outside the ring, casts a full-strength shadow without being drawn. The wide fixture relies on this (range 800, column x = −9). No plant in the repository has such a range.
  Problem: shadows from undrawn trees are still possible once a plant's range is longer than the draw ring.
  Fix: limit the shadow fade range to the distance the draw ring guarantees, or document that plant ranges must stay within it.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/foliage.rs:561
  Basis: NON-BLOCKING; this is a gap in determinism across load paths. `Cache::margin` only ever grows, and only from proxies that have already loaded. Two runs that reach the same eye by different paths can therefore end up with different margins, different resident columns, and different shadows from a second oversized proxy. SPEC 7.5 does describe the warning and the growth, so this is behaviour the spec accepts.
  Problem: shadow coverage of oversized proxies depends on what was streamed earlier, not only on the eye.
  Fix: have the field declare the true radius (warn and treat a larger proxy as a field bug), or note in SPEC that the growth is history-dependent.

FINDING R1-F3 NON-BLOCKING games/demo/tests/terrain.rs:821
  Basis: NON-BLOCKING; a test gap. The new strength check across z = 64 covers only the dry bank. On the wet bed, shadow loss falls from 26.49 to 8.86 at 1x and from 29.90 to 7.68 at 2x across the join. Model shadows fall the same way, so it is the scene itself, not a residency seam. But the wet side is guarded only by comparison with the model shadows.
  Problem: a seam that hit foliage and model shadows alike on the wet bed would pass.
  Fix: also assert continuity on the wet bed, against a band that has the same depth on both sides of the join.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/renderer.rs:444
  Basis: NON-BLOCKING; the Rust guidelines ask for a comment pointing to the matching WGSL struct. The doc on `sun_debug` still says only "x: water diagnostic mode", but y and z now carry the overlay's offset to the eye's column. The new `foliage_columns` field has no comment at all.
  Problem: stale and missing field docs on a uniform struct kept in sync with `world.wgsl` by hand.
  Fix: document y/z as the f32 bits of the eye's offset in its column, and point `foliage_columns` at `debug_columns` and `world.wgsl`.

FINDING R1-F5 NON-BLOCKING docs/performance.md:2441
  Basis: NON-BLOCKING; how much the record can be trusted. At 2x the GPU world pass halved (p95 1.143 → 0.571 ms), but this change barely touches the world pass. Both runs were on a machine busy with other work. The before figures (CPU 2.456 ms) are also below the 0.152.0 value of 3.16 ms the WP quotes, so the comparison is noisy. Criterion 3 holds either way.
  Problem: the before → after gains likely include load noise, which the table doesn't flag.
  Fix: say the GPU world-pass change is noise, or re-pair on an idle machine when the RTX 4080 is next free.

ORCHESTRATOR: Edge A in the game is still not diagnosed. The builder found that 0.152.0 already kept shadow columns resident around the sun footprint, and that the game's trees at 10 to 60 m fall inside the draw ring. The WP's "likely cause" is therefore disproved. The new fixture reproduces a different omission: an oversized proxy beyond the root margin, which the margin growth for wide plants (the WP's R1-F2) fixes. The game needs a capture in `foliage-columns` mode on this build to find Edge A's actual cause. That should be a follow-up WP in the game's repository.

VERDICT: PASS

## Try it

Run from the main checkout.

```sh
make -C games/demo water-inland-captures WATER_INLAND_FRAMES='river-foliage-shadow river-wide-foliage-shadow' TARGET_MAX=25
cargo test --release -p oxel-demo --test terrain foliage -- --nocapture
cargo test --release -p oxel-demo --test terrain off_camera_tree_shadows_cross_river_columns_like_model_shadows -- --nocapture
cargo test -p oxel-render --lib foliage_column_change_only_rebuilds_the_cascades_it_reaches
```

Under `target/water/below-sea`, open `river-wide-foliage-shadow` in
`foliage-columns` mode. Green marks foliage shadows on the blue resident
bank. It continues across the z = 64 m column line. The tests report the
loss on both sides of the join and the luma of the 50–150 m ground band.

## Handoff

- The 0.152.0 render path already requested the sun footprint and had a
  seven-column draw ring each way. The reported 10–60 m game trees fall
  within that ring under the declared field contract. The new fixture
  reproduces a distinct omission with an oversized proxy outside the draw
  ring and inside the light-space reach. The original game still needs a
  capture with the residency overlay to establish whether it has the same
  cause.
- In the wide fixture, the 0.152.0 renderer produced 80.81 and 1.07
  RGB-sum levels of shadow loss on the dry bank across z = 64 m. With the
  fix the measurements are 80.81 and 80.77. The tolerance is 5%.
- In the ordinary tree fixture, the 0.151.0 renderer failed the new
  dry-bank continuity assertion with 121.35 to 0.00 at 1x and 121.26 to
  0.00 at 2x.
- The distant ground luma on the 0.151.0 renderer was 117.190 at the
  forest edge and 117.542 on the road. The 0.152.0 renderer failed the
  test with 68.828 and 71.323. The updated renderer matches both pinned
  values to three decimals. The allowed difference is 1 display level.
- A new column in the test's 300 m footprint rebuilt one of four
  cascade caster batches. On the [paired RTX 4080 tour](../../performance.md#foliage-sun-caster-follow-ups-wp-0148),
  CPU p95 reached 1.416 ms at 1x and 1.544 ms at 2x. GPU p95
  reached 0.529 ms and 0.817 ms.
- Inspected the RTX residency overlay and caster view, and the refreshed
  river goldens on lavapipe. The ordinary river fixture gives its trees a
  longer draw range so their shadows remain strong in the test bands. A
  few of the farther trees are visible at the edge of that fixture.
- All six existing island frames stayed within tolerance in the release
  lavapipe replay. The largest difference was 61 of 82,944 pixels. The
  final simulation dump matched byte for byte.
