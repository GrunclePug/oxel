---
id: WP-0143
title: Make terrain-field wrappers unable to drop water hooks, and fix the shadow edge on submerged beds
milestone: M5
lane: water
status: done
depends_on: [WP-0142]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
A game that wraps `WorldField` in its own terrain field can't silently lose water behaviour. The hard shadow edge on river beds below sea level (Edge A) is gone in a game's scene, not only in a demo probe. This runs before anything that builds on shadows under water, such as W6's god rays and caustics.

## Context
- **Read first:**
  - WP-0142's Handoff and Review (R1-F1: Edge A was confirmed only with a synthetic probe, the fix softened a cascade edge, and a test expects shadow to fade past the overlap);
  - WP-0140's `--water-debug` modes;
  - SPEC 7.5 (shadows and sun cascades);
  - SPEC 7.11;
  - `crates/oxel-render/src/terrain.rs` (`TerrainField`);
  - `crates/oxel-app/src/terrain.rs` (`WorldField`).
- **API trap.** `TerrainField` gives default implementations for `ocean_domain`, `sea_look` and `water_geometry`, and `WorldField` overrides them. A game wraps `WorldField` in its own field, so it compiled against 0.147.0 and silently fell back to the defaults. Its frames were byte-identical to 0.146.0 until it forwarded `ocean_domain` by hand. The same thing happened with `water_geometry` and `sea_look` in W1.
  - **Required:** a wrapper must not be able to drop these by accident, now or when a later hook is added. Prefer a compile-time guarantee with no macros. Two options:
    - remove the defaults from every hook that `WorldField` overrides, so a wrapper must implement them;
    - give the trait a delegate hook, such as `fn base(&self) -> Option<&dyn TerrainField>`, which the defaults forward through.
  - Pick one, apply it to every `TerrainField` method `WorldField` overrides, and document the rule in SPEC and the trait docs.
  - The Handoff must list the migration for games.
- **Edge A, re-measured in the game on 0.147.0 with the forwarding in place** (RTX 4080, 2x, mean step on a 0 to 765 scale):
  - **What it looks like:** still a hard, straight, world-fixed line, not softened.

    | Mode | Step |
    |---|---|
    | `off` | 9.0 |
    | `no-shadows` | 1.5 |
    | `no-bed-colour` | 0.6 |
    | `no-transmission` | 1.3 |
    | `no-depth-absorption` | 31.7 |
    | `no-reflected-sky` | 26.2 |

  - **So:** WP-0142's shadow-coverage change doesn't reach the game's path, or doesn't address its cause.
  - **The game's scene, described generically:**
    - the bed is about 1.2 to 1.5 m below sea level;
    - the sun is at about 11:00 on a mid-latitude day, from behind-left of the camera;
    - the edge lies about 6 to 10 m from a third-person camera on a 3 m boom behind a 1.5 m pivot, looking down at about 0.52 rad;
    - terrain-generated river water with cool, low-scatter looks.
  - **Possible causes:**
    - the coverage change applying only to the demo's sun setup;
    - a cascade split or texel snap that lands on the bed;
    - the refracted bed sampling the shadow map at the refracted position against the opaque position;
    - a depth-bias jump between cascades for steep refracted rays.
- **Land shadows moved too.** WP-0142 extended the sun cascades' depth range below sea level. On lavapipe, 0.147.0 changed several of a game's forest and town frames in 1 to 3% of pixels, with channel steps up to about 120, mostly in tree canopies and foliage towards the horizon. Nothing looks broken, but the precision was redistributed.
  - Measure whether land shadow detail dropped on the near and mid cascades: texel density, acne and peter-panning. Use 0.146.0 for comparison, on the demo's forest, town and yard scenes.
  - Make the deeper range cost nothing visible above water, for example by extending only where terrain under water is actually in view, or by reclaiming the precision some other way.
- **Also from WP-0142's review:**
  - **R1-F1:** a test expects shadows to fade beyond the cascade overlap, which locks in a loss of shadow detail on the deep bed. Replace it with a test that shadow on the submerged bed is continuous, without fading out.
  - **R1-F3:** on a very flat beach the sea may now stop along a grid-cell line. Check it on a flat-beach fixture, and fix it if it shows.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
1. **The wrapper guarantee** for every `WorldField`-overridden hook, with a compile-time or test-time check that a forwarding wrapper behaves byte-identically to `WorldField`. Docs and a migration note in the Handoff.
2. **A `--water-debug` mode that tints the shadow cascade index** (and sun-shadow texel boundaries) on water and on the refracted bed, documented with the others.
3. **A demo fixture matching the game's generic Edge A scene,** at 1x and 2x, including a wrapped field. The cause found and fixed, with a test that fails on 0.147.0 and checks continuous shadow on the submerged bed.
4. **WP-0142 R1-F1's fading test replaced, and R1-F3 checked.**

## Steps
- [x] Choose and apply the wrapper guarantee, then migrate the demo and tests.
- [x] Add the cascade debug mode. Reproduce Edge A with a wrapped field and the game's geometry, then find and fix the cause.
- [x] Replace the fading test, and check the flat beach.
- [x] Look at every frame yourself, then run format, lint and workspace tests.

## Acceptance criteria
1. A wrapper of `WorldField` that forwards nothing either fails to compile, or forwards every water hook through a single delegate, so the defaults can't be silently used (test).
2. The Edge A fixture shows no shadow edge on the submerged bed at 1x or 2x. A test that fails on 0.147.0 checks it, and the cause is named.
3. Shadows on the submerged bed don't fade out beyond the cascade overlap (test).
4. Land shadow texel density on the near and mid cascades is at least 0.146.0's, with no new acne or peter-panning, measured on the demo's forest, town and yard scenes.
5. Changed goldens, dumps and spec text are named and explained.
6. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6 atmosphere.
- W3's look from above.

## Progress log
- 2026-11-22 00:41 [runner] round 1 started for builder code-hard
- 2026-11-22 00:46 [builder gpt-sol-high] Made every WorldField water hook required and migrated all in-tree fields. Built the independent river view with the unchanged 0.147.0 renderer. Capturing shadow knockouts at both sizes.
- 2026-11-22 00:53 [builder gpt-sol-high] Confirmed the previous cascade bias erases the near-contact shadow in the generated river fixture. Receiver-plane depth comparisons retain it across the overlap at 1x and 2x. Next are flat-beach, dry scene and workspace checks.
- 2026-11-22 00:58 [builder gpt-sol-high] Added the compile-fail wrapper test and checked byte-identical wrapped shore and river renders.
- 2026-11-22 00:58 [builder gpt-sol-high] The river-bed regression rejects the fading shadow. The flat beach matches an unbounded ocean in 1660 shoreline pixels over four phases; the shader compares the shore with base water height, so there was no cutoff to fix.
- 2026-11-22 01:03 [builder gpt-sol-high] Inspected 28 river captures on lavapipe and RTX 4080 at both sizes. Their dumps match byte for byte. Measured land comparisons against 0.146.0 and inspected the residual forest differences. WPO scoped verification passed; running full workspace tests.
- 2026-11-22 01:06 [builder gpt-sol-high] Full workspace run and focused golden run both received SIGTERM before finishing, without a reported test failure. The compile-fail doctest passed. Retrying both runs.
- 2026-11-22 01:12 [builder gpt-sol-high] Kept the receiver-plane filter on below-sea beds and preserved the existing water filter elsewhere. The calm-bend regression now passes at both scales, and the deep-bed shadow stays above 50 RGB-sum levels beyond the overlap.
- 2026-11-22 01:27 [builder gpt-sol-high] Final scoped verify passed. The focused tests passed for hook forwarding, the compile-fail example, the flat beach, the new river fixtures, all renderer water tests, the continuous water fixtures and the island replay goldens. The workspace run is still in the pre-existing stair-correction test.
- 2026-11-22 01:28 [builder gpt-sol-high] Scoped verification passed on the final source. Full make test was not completed: the first run received SIGTERM and the last run was stopped after reaching the pre-existing stair_correction_does_not_pop test on a superseded build. The work-package workspace gate remains outstanding.
- 2026-11-22 01:29 [runner] builder session ran on gpt-sol-high
- 2026-11-22 01:29 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-22 01:29 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-22 02:18 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-22 02:19 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-22 02:19 [runner] round 2 started for builder code-hard
- 2026-11-22 02:20 [builder gpt-sol-high] Restored the cliff golden, corrected the golden inventory and documented the receiver-specific shadow filters. Both blocking review findings are answered. Running the full workspace verification gate.
- 2026-11-22 02:22 [builder gpt-sol-high] WPO verification passed lint, formatting, build and scoped clippy. Its output did not include make test, so the full workspace suite is running separately.
- 2026-11-22 02:36 [builder gpt-sol-high] The restored cliff golden passed walk_shots_match_goldens in 107.30 s. The full workspace suite passed grounding, including stair_correction_does_not_pop, and is running the headless tests.
- 2026-11-22 03:00 [builder gpt-sol-high] The full workspace run passed the headless, island and stair integration suites. The restored cliff golden and all three focused WP regressions passed in the terrain suite.
- 2026-11-22 03:05 [builder gpt-sol-high] The first full make test passed all demo tests and exited 2 on the world shader hash in static_pipeline_is_unchanged. Re-pinned the world shader hash for the receiver-specific changes and kept the shadow shader and vertex size assertions. Checking the renderer test before rerunning the full suite.
- 2026-11-22 03:15 [builder gpt-sol-high] The updated renderer guard and the renderer, terrain and tool all-target suites passed separately. The final full make test rerun is in the grounding suite.
- 2026-11-22 03:53 [builder gpt-sol-high] The full make test TARGET_MAX=25 rerun exited 0 with all workspace targets and doctests. The raised target limit preserves cached artifacts. Running WPO verification on the final tree.
- 2026-11-22 03:55 [runner] builder session ran on gpt-sol-high
- 2026-11-22 03:55 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-22 03:55 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-22 04:01 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-22 04:01 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-22 02:18)
No open findings were in the ledger, so there are no rulings.

FINDING R1-F1 BLOCKING games/demo/tests/golden/terrain-cliff.png
  Basis: Acceptance criterion 6, "`make lint`, `make test` and `make build` pass.", is not met. I ran `make lint` (exit 0), then `make test` (exit 2). `oxel-demo --test terrain` fails in `walk_shots_match_goldens`: "golden/terrain-cliff.png: 243 of 82944 pixels differ (allowed 0.100%)". The rendered `target/oxel-test-out/.../terrain-cliff/actual.png` matches the 0.146.0 golden (`af35a34:games/demo/tests/golden/terrain-cliff.png`) byte for byte. That golden is also unchanged in 0.147.0 (79294bc). The refreshed golden came from an intermediate build. The progress log already says the full workspace run never finished.
  Problem: The committed `terrain-cliff` golden doesn't match the final code. The final code doesn't change this frame at all, so the image should not have been refreshed.
  Fix: Restore `terrain-cliff.png` from 79294bc. Drop it from the Handoff's "Refreshed" list, then re-run `make test` through to the end.

FINDING R1-F2 BLOCKING SPEC.md:750
  Basis: The review rule in this prompt: "check every claim in changed docs against the code". The defect is in the code as it now stands. In `crates/oxel-render/src/shaders/world.wgsl:299-300`, dry receivers (`SUN_LAND`) get a hard 0/1 cascade choice with no lateral or down-light blend. Line 323 gives them no depth fade. Line 370 gives below-sea beds a 2 cm bias, not one scaled by texel size.
  Problem: The "Sun soft shadows" bullet (SPEC:750) still says, for every receiver, that the shader "blends visibility with the next covering cascade", "also blends from 92% to 116%", and "Visibility fades to unshadowed at the outer edges". It also says the bias is "a texel and a half … plus 2 cm". None of that holds any more for dry receivers, or for the bias on below-sea beds. It also contradicts the bullet this WP rewrote two lines above (SPEC:748: "Dry receivers use the first cascade whose lateral and down-light coordinates fit inside its filter margin").
  Fix: Rewrite SPEC:750 so the blend, fade and bias sentences name the receiver kinds they apply to, matching SPEC:748.

FINDING R1-F3 NON-BLOCKING docs/plan/wp/WP-0143-terrain-field-forwarding-and-bed-shadow-edge.md:180
  Basis: Criterion 5 ("Changed goldens … named and explained") depends on the Handoff's golden notes being accurate.
  Problem: `island-1200` is listed as "Refreshed … for dry shadow edge coverage", but it is byte-identical to its 0.146.0 golden, so it was restored, not refreshed. The `terrain-cliff` difference (see R1-F1) was in the shoreline water strip (rows 207–216), not on dry land.
  Fix: Move `island-1200` to the "Restored the 0.146.0" list and remove `terrain-cliff`.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/terrain.rs:534
  Basis: The Edge A fix may not reach every below-sea river bed.
  Problem: The bed classifier uses an exact float test, `water != level`. A river or lake whose surface sits exactly at sea level gets the sea-floor `SUN_WATER` filter, which keeps the down-light cascade transition. So do river cells next to the sea: the generator stores them as `WaterKind::Sea` with level `sea` (`crates/oxel-terrain/src/chunk.rs:760`). The edge could therefore survive at river mouths. Separately, a field with no sea classifies every submerged vertex as "below-sea bed", which SPEC:748 doesn't describe.
  Fix: Classify by `WaterKind`, or by an ocean-domain lookup, instead of by height equality. State the no-sea case in SPEC 7.5.

FINDING R1-F5 NON-BLOCKING games/demo/tests/terrain.rs:296
  Basis: Test gap behind the WP Goal, "gone in a game's scene, not only in a demo probe".
  Problem: The test only fails on 0.147.0 because of an added shadow-only sheet 9 cm above the bed. The Handoff doesn't show the plain `river-bed-shadow` fixture having a visible edge on 0.147.0, and it says "The original game scene still needs its own comparison to confirm the same cause". The fixture also flattens the bed within 13 m of the measured area. So the 2 cm bed bias is never tested against terrain drawn coarser than the receiver: shadow-map levels 1–3 in cascades 1–3, on a concave bed. The refreshed `water-below-sea-bend-768x432` golden shows no acne, which I checked by eye.
  Fix: Add a check on a non-flat below-sea bed (for example `below-sea-bend`) that compares off and no-shadows across the cascade 1 and 2 boundaries.

ORCHESTRATOR: The fix for Edge A still has to be confirmed in the game's own scene, as the Handoff admits. Track that as a follow-up before W6 builds on it.

ORCHESTRATOR: The "later hooks must be required" guarantee is a rule in the docs (trait docs and SPEC 7.11), not a check the compiler enforces. That fits criterion 1 for today's three hooks. A future hook that keeps a default and is overridden in `WorldField` would slip through again unless review catches it.

These checked out with nothing to report:
- `WorldField` overrides exactly `ocean_domain`, `sea_look` and `water_geometry`, and all three are now required.
- The compile-fail doctest is in place, and the forwarding-wrapper test checks frames byte for byte.
- Dry receivers use the same cascade selection, bias and filter as 0.146.0.
- The receiver-plane correction in `sun_stored` is mathematically correct.
- `shadow-cascades` is wired through `MODES`, the README, `docs/look/water.md` and the knockout test.
- Nothing in the pipeline blends or reads ambient alpha, so repurposing it is safe.
- Both Try-it commands exist and produce the documented outputs. Their captures show a continuous bed shadow and a working cascade overlay.
- The simulation is untouched, so determinism and dumps are unaffected.
- Every other golden test passed in my run.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-22 04:01)
Both review 1 blocking findings are fixed, and I found nothing new that blocks the WP. The verdict is PASS.

**What I ran:**
- `cargo test -p oxel-render --lib static_pipeline_is_unchanged` passed.
- `cargo test -p oxel-demo --test terrain -- walk_shots_match_goldens river_bed_shadow` ran 3 tests. All passed in 88.34 s, including the restored `terrain-cliff` golden.
- I compared every changed golden's blob with 0.146.0 (af35a34) and 0.147.0 (79294bc), and checked file modification times against the builder's last full `make test` run.

RULING R1-F1 RESOLVED: `games/demo/tests/golden/terrain-cliff.png` is byte-identical to 79294bc and af35a34, and git no longer shows it as changed. `walk_shots_match_goldens` passes in my run. No source file changed after 03:04, which is before the builder's full `make test` that exited 0 at 03:53. The Handoff's golden list is now right: `hostiles-020`, `island-1200`, `joined-trim`, `npc-door`, `npc-work` and `village-015` are byte-identical to 0.146.0. `foliage-*`, `water-below-sea-bend-*` and `water-bend-downstream-calm-384x216` differ from both earlier versions, so they really were refreshed.

RULING R1-F2 RESOLVED: I checked the rewritten SPEC:750 sentence by sentence against `world.wgsl:295-410`, and every sentence matches:
- **Dry receivers:** a hard choice within 92% of the radius, laterally and down-light. Coverage outside that is unshadowed (`sun_cascade_sample`'s `SUN_LAND` branch). There is no depth fade (`select(0.0, …, receiver_kind != SUN_LAND)`).
- **Water receivers and submerged beds:** a lateral blend from 84% to 92% of the radius.
- **Down-light blend:** from 92% to 116%, only for `SUN_WATER` and only where a coarser cascade exists (`i + 1u < CASCADES`).
- **Fades:** a 16 m fade at the depth reach, and a fade across the outermost lateral blend (`mix(fine_visibility, 1.0, blend)`).
- **Search and penumbra radius clamps:** as written in the spec.
- **Bias:** `select(texel * 1.5, 0.02, wet) / facing + 0.02`, with the texel-centre correction only for `SUN_BED`.

The dry path also matches 0.146.0's `sun_shadow` selection and bias (af35a34 `world.wgsl:292-319`). SPEC:748 and SPEC 7.11's classifier sentence agree with `terrain.rs:526-539`, including the no-sea case.

FINDING R2-F1 NON-BLOCKING crates/oxel-render/src/shaders/world.wgsl:773
  Basis: This one is about the WP Goal, "The hard shadow edge on river beds below sea level (Edge A) is gone in a game's scene". Models standing on or lying in a below-sea bed are part of that scene.
  Problem: `shade_world` always calls `sun_shadow` (`SUN_LAND`) for every model and instance, and writes ambient alpha 0. That gives submerged models the dry filter: a hard 0/1 cascade switch at 92% of the radius and a bias that grows with texel size. Rocks, logs or a wading figure's legs below the waterline still get the 0.147.0-style hard edge. That edge is world-fixed at about 7.4 m in the near cascade, while the terrain bed around them is now continuous. SPEC 7.5 covers dry receivers, water surfaces and terrain beds, but never says which filter a submerged model uses.
  Fix: State in SPEC 7.5 that models always use the dry filter. Alternatively, pick the bed filter for model fragments below the local water height, and track that as a follow-up alongside the game-scene confirmation.

FINDING R2-F2 NON-BLOCKING crates/oxel-render/src/terrain.rs:991
  Basis: This affects whether the bed fix reaches the waterline. Receiver classes are interpolated per vertex and per morph target.
  Problem: A direct dry-to-below-sea-bed edge goes from 0 to 255 across one quad. A morph target built from `midpoint(0, 255)` gives 127. Either way the fragment passes through `terrain_shadow_weights`' pure `SUN_WATER` band (0.475 to 0.65). Below-sea banks, and every shore in a field with no sea, therefore get a strip one quad wide of the ordinary water filter, with its down-light cascade transition, right at the waterline. I didn't see this in the fixture's frames. It is a structural gap, not a reproduced defect.
  Fix: Interpolate dry to bed directly when neither neighbour is sea-floor water, for example by using two separate weights instead of one ordered scalar. Otherwise, document the band.

ORCHESTRATOR: Review 1's two notes still stand:
- The Edge A fix still needs a comparison in the game's own scene.
- "Later hooks must be required" is a rule in the docs, not something the compiler enforces.

These checked out with nothing to report:
- **Ambient alpha:** only `world.wgsl:810` (0.0) and `terrain.wgsl:431` (`wet`) write it, and only the `shadow-cascades` debug path reads it (`terrain.wgsl:1088`).
- **Bed plane normal:** it comes from `dpdxFine` and `dpdyFine` of the unsnapped `in.local`, so it doesn't collapse to zero inside a texel.
- **Vertex packing:** `weights[10]` is packed into `w2.z` and comes through as `out.w2.w`. The vertex size is unchanged and still asserted.
- **Wiring:** `river-bed-shadow` is `FRAMES[35]` and goes through `Fixed<35>`. `--water-frame` validates against `FRAMES`.
- **Try it:** the Makefile target and `WATER_INLAND_FRAMES` exist, and the test filters match real tests.
- **Fixture direction:** the fixture's sun really is behind and to the left of the camera.
- **Docs:** the README mode table and `docs/look/water.md` match `WaterDebug::MODES`.
- **Determinism:** the simulation is untouched.

VERDICT: PASS

## Try it

```sh
make -C games/demo water-inland-captures WATER_INLAND_FRAMES=river-bed-shadow TARGET_MAX=60
cargo test -p oxel-demo --test terrain -- --nocapture river_bed_shadow_survives flat_beach_coverage_matches forwarding_world_field
```

Compare `off`, `no-shadows` and `shadow-cascades` in
`target/water/below-sea/<adapter>/<resolution>/river-bed-shadow/`. The
diagnostic uses dark grid lines on the transmitted bed and bright ones on
the water surface. The regression prints the retained shadow contribution on
both sides of the first cascade overlap at both resolutions.

## Handoff

- **Game migration.** Add explicit `ocean_domain`, `sea_look` and
  `water_geometry` implementations to every custom `TerrainField`.
  Wrappers should forward them to the inner field along with `bounds`,
  `sea_level` and `sample`, except for deliberate overrides. Standalone
  fields can use `None`, `WaterLook::default()` and `None`, respectively.
  A compile-fail doctest covers the old partial wrapper, and rendered shore
  and river frames match byte for byte through a forwarding wrapper.
- **Submerged bed.** The 0.147.0 slope bias grew with shadow texel width,
  masking nearby blockers in the second cascade. Down-light distance
  additionally forced a cascade transition even within the fine map's
  lateral bounds. Below-sea inland beds now keep the fine map across
  the full projected depth range. They compare depth on the receiver plane
  at the actual shadow texel centre and use a fixed bias in metres. The
  terrain classifier comes from the field's sampled water heights and sea
  datum. The existing filter still shades the water surface, sea floor and
  inland beds above sea level. This keeps the calm bend's vertical step below its 5.5
  levels limit at both scales (2.56 and 3.34). The
  `shadow-cascades` overlay follows the actual refracted opaque sample and
  its receiver classification.
- **Evidence.** The independent demo uses a generated river ribbon, a
  wrapped terrain field, a 1.35 m below-sea bed, an 11:00 sky and a 3 m camera
  boom pitched down 0.52 rad. The regression adds a uniform near-contact
  occluder to isolate cascade bias. On lavapipe at 1x, the 0.147.0 shader
  measured `[67.67, 67.45, 45.83, 14.47, 0.76, 0.00]` mean RGB-sum levels
  across the six lateral bands, so the new test rejected it. The fix measured
  `[67.87, 68.10, 59.99, 57.15, 52.06, 50.04]` at 1x and
  `[67.68, 67.81, 59.63, 56.93, 50.91, 50.48]` at 2x. The original
  game scene still needs its own comparison to confirm the same cause.
  Reviewed 28 captures across lavapipe and the RTX 4080, both scales and
  seven diagnostic settings. Their state dumps were byte-identical. The
  colour and depth knockouts retain the far surface bands, which are also
  present with shadows off. The regular renders show no split-shaped
  shadow edge on the visible river bed.
- **Flat beach.** A 1.5% beach slope on a 4 m ocean grid matched unrestricted
  coverage at all 1,660 shoreline water pixels across four sampled phases.
  The existing height guard compares terrain to the undisplaced sea
  level, so crests cannot overrun the dry grid boundary in this fixture.
  Keeping the ordinary filter on the sea floor also removed a dark band
  found in the island start frame during visual review. Only two pixels
  in that frame differ from the original.
- **Land.** Restoring the 0.146.0 receiver selection for dry terrain and
  models preserves the 512² lateral maps at 32 and 10.67 texels/m in the
  near and mid cascades. Against a fresh 0.146.0 lavapipe run, current town
  (ticks 15 and 145) and yard (194 and 230) captures and dumps compare
  byte-identically. Forest near and mid differ in 17 and 2 pixels by more
  than 8 levels per channel, down from 493 and 155 in the 0.147.0 goldens.
  The residual pixels trace existing cast-shadow edges. The inspected
  land frames show no new acne or detached contact shadows.
- **Goldens and spec.** Added both `water-river-bed-shadow` images and
  refreshed the `water-below-sea-bend` images for the new bed filter.
  Refreshed `foliage-near` and `foliage-mid` for dry shadow edge coverage
  and `water-bend-downstream-calm-384x216` for changed shadow pixels at the
  river bend. Restored the 0.146.0 `hostiles-020`, `island-1200`,
  `joined-trim`, `npc-door`, `npc-work` and `village-015` images.
  SPEC 7.5 records the receiver selection and bias. SPEC 7.11 records
  the required hooks and the terrain receiver classification.
  No simulation dumps changed.
