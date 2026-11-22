---
id: WP-0145
title: Sun-shadow caster knockouts, and find what casts the straight shadow on a submerged bed
milestone: M5
lane: water
status: done
depends_on: [WP-0144]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
A game can find out which kind of geometry casts a given sun shadow, in its own scene. Use that to find and remove the straight-edged sun shadow that still lies across a river bed below sea level (Edge A). This runs before W6, whose god rays and caustics read the sun shadow under water.

## Context
- **Read first:**
  - WP-0142 and WP-0143 (their Handoffs and Reviews, and the `shadow-cascades` overlay);
  - WP-0140's `--water-debug` modes;
  - SPEC 7.5, which covers the sun cascades and the caster passes;
  - SPEC 7.11.
- **What a game measures on 0.149.0** (RTX 4080, 2x, mean step on a 0 to 765 scale):
  - **Steps by mode:**

    | Mode | Edge A step |
    |---|---|
    | `off` | 9.6 |
    | `no-shadows` | 1.5 |
    | `no-bed-colour` | 0.6 |
    | `no-transmission` | 1.3 |

  - **`shadow-cascades`:** there is no cascade change and no texel discontinuity along the edge. Both sides are in the same cascade, and the cascade blend crosses the frame elsewhere. So it isn't a cascade or bias seam.
  - **What's left:** something casts a straight-edged sun shadow onto the bed. Left of the line the bed is shadowed, and right of it the bed is lit. The line runs from the near shore to the far bank, roughly away from the camera, with the sun from behind-left.
- **The game's suspects, in order:**
  1. **Water geometry in the sun caster pass.** That covers the river ribbon, the extended draw domain, a skirt or a section end. Water shouldn't cast an opaque sun shadow onto its own bed; at most it attenuates light or casts caustics.
  2. **A terrain chunk edge, skirt or LOD seam** in the caster pass.
  3. **The fine map's lateral coverage bound** defaulting to shadowed outside it.
- **The demo hasn't reproduced this scene's shadow.** WP-0143's fixture shows a cascade-bias cause, which is now fixed. So the main deliverable is the tool that lets the game identify the caster, plus a fix for whatever audit of the caster passes finds.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
1. **New `--water-debug` modes**, render-only and off by default, documented with the others:
   - **A caster-category view** that tints each sun-shadowed receiver pixel by what occluded it: terrain, terrain skirt or LOD seam, water geometry, models, foliage or other. Record a category id in the shadow map, or render one map per category for the debug mode only.
   - **Caster knockouts**, one per category, each removing that category from every sun cascade's caster pass: `no-sun-casters-terrain`, `no-sun-casters-water`, `no-sun-casters-models` and `no-sun-casters-foliage`.
   - **A coverage overlay** that marks receivers outside the fine map's lateral bounds, and shows what the shader falls back to there.
2. **An audit of the sun caster passes:**
   - Does any water geometry (ribbon, extended domain, ocean, skirts) draw into them?
   - Do terrain skirts or chunk edges cast straight shadows?
   - What happens outside the lateral bounds?

   Fix anything wrong: water mustn't cast an opaque sun shadow on its own bed, and coverage mustn't default to shadowed. Add tests that fail on 0.149.0.
3. **Demo fixtures:** add one that exercises each new mode at 1x and 2x on a submerged river bed. If the audit finds a cause, add a fixture that reproduces it.

## Steps
- [x] Add the caster-category view, the knockouts and the coverage overlay, with tests that each mode changes only what it names.
- [x] Audit the caster passes, and fix what's wrong, with failing-before tests.
- [x] Look at the frames on both adapters, then run format, lint and workspace tests.

## Acceptance criteria
1. Every new mode works in all runners at 1x and 2x. They're off by default, change no dumps, and are documented (tests).
2. The audit's findings are in the Handoff. Each defect it finds is fixed, with a test that fails on 0.149.0.
3. Default rendering is unchanged unless a named fix changes it. Changed goldens are named and explained.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6.
- W3.

## Progress log
- 2026-11-22 08:57 [runner] round 1 started for builder code-hard
- 2026-11-22 09:09 [builder gpt-sol-high] The caster and coverage overlays and four knockouts are wired through the shared renderer. The submerged fixture passes palette, geometry, cache, and knockout isolation checks at both scales on lavapipe. Capturing both adapters next.
- 2026-11-22 09:11 [builder gpt-sol-high] The caster audit found no opaque water submissions or dark coverage fallback. Terrain skirts do enter the sun passes and now have a distinct category. The available fixture does not reproduce Edge A. Recorded the audit in Handoff.
- 2026-11-22 09:13 [builder gpt-sol-high] Reviewed all 28 frames on lavapipe and RTX 4080 and checked matching dumps for all three runners. Existing river bed goldens are byte identical to fresh default captures. Starting the verification gate.
- 2026-11-22 09:15 [builder gpt-sol-high] Inspected both adapters at both scales. Formatting, lint, workspace tests, release build and ownership checks passed.
- 2026-11-22 09:15 [builder gpt-sol-high] Correction to the preceding entry. The builder verification gate passed format, lint, release build and ownership. The configured workspace test is deferred by the gate, so I am running make test separately.
- 2026-11-22 10:09 [builder gpt-sol-high] The separate make test run exited 0. Workspace targets and doctests passed, including the 21-mode dump regression and the new submerged river fixture. The package remains in review.
- 2026-11-22 10:09 [runner] builder session ran on gpt-sol-high
- 2026-11-22 10:09 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-22 10:09 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-22 10:16 [runner] reviewer session ran on claude-opus-high
- 2026-11-22 10:16 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-22 10:16)
RULING: none; the ledger has no open findings.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/terrain.rs:1031
  Basis: test gap. In the caster view, terrain skirts go through a new path: `QUADRANT_SURFACE_INDICES` splits each quadrant, the skirts are drawn as instance 1, and `shadow_terrain.wgsl` turns that into category `1u + index`. No test covers that path. The demo fixture shows no magenta pixels, and the test only asserts terrain, model, foliage and light colours. If the split constant were wrong, or a backend dropped `first_instance`, skirts would be labelled as terrain, or surface triangles as skirts, and nothing would fail. That is the very category the WP's suspect #2 needs.
  Problem: nothing checks that the split covers the same triangles as `quadrant_ranges(mask)`, or that skirt pixels come out in the skirt colour.
  Fix: add a unit test that `shadow_mesh(.., true)` produces the same multiset of indices as `shadow_mesh(.., false)` for each mask. Optionally, add one fixture assertion that a sky-exposed skirt shows `[skirt colour]`.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/renderer.rs:815
  Basis: the knockout can't detect what its name promises. `NoSunCastersWater` changes no caster list and no signature, so `image == normal` and `cascade_redraws == 0` in `sun_caster_diagnostics_keep_river_geometry_and_point_shadows` hold by construction. Suppose water geometry did enter a sun pass, for example a game drawing its water as a static model instance with `CASTS_SHADOW`. This mode would leave it in place, but README:319 says it omits water from the sun cascades. The real evidence for the audit is the `dry` check at the end of the test, not the knockout.
  Problem: the mode works as documented only because no water category exists. The README and docs line already add that built-in water casts no shadows, so a reader isn't misled about current behaviour. The test asserts a tautology, though.
  Fix: say in water.md that the mode is a placeholder until a water caster category exists. Alternatively, make the test's water assertion rest on the `dry` comparison only.

Where I found nothing:
- **Depth packing:** the +512 offset and the low three mantissa bits give at most about 0.49 mm of error. It always rounds toward the light, so it can only add a hair of shadowing, far below the bias. All six readers of the sun maps go through `sun_stored`. Every ordinary `sun_visibility` call that would read a packed map while `sun-casters` is on either gets its output overwritten (`fs_terrain`, `shade_world`) or sits after the new early return (terrain.wgsl:1176 and :1208).
- **Cache invalidation:** `categories` goes into `c.signature`, which feeds both `cascade_signatures` hashes, so changing mode redraws the static and skinned layers. The terrain and model knockouts change the cascade signature too. The test's "left stale shadows" checks confirm this.
- **Struct layouts:** `GpuFace` (categories at byte 80, stride 256) and `GpuFrame.sun_debug` match their WGSL structs. `world.wgsl` is the only shader with a `Frame` struct.
- **Mode constants:** `SUN_CASTERS = 15` and `SUN_COVERAGE = 16` match the `#[repr(u32)]` enum order.
- **Caster flags:** foliage `VISUAL` instances never cast, so labelling non-`SHADOW` instances as models is correct. Skinned bodies get category 4 and are dropped by the models knockout.
- **Default rendering:** with `categories == 0`, `shadow_depth` and `sun_filter` give the same alpha as before. The empty-range terrain draws are skipped, and the `sun_caster_enabled` check added to the skinned loop doesn't change default behaviour, because skinned bodies never carry `foliage::SHADOW`.
- **Demo:** `TerrainField::foliage` is empty by default, so the override only affects the new fixture. `Fixed<40>` is `FRAMES[40]`, which is `river-sun-casters`.
- **Try it:** the Makefile writes to `$(WATER_INLAND_OUT)/$adapter/$res/$frame/$mode`, which matches the stated path. The test command exists.

Commands I ran:
- The Try it test command (`cargo test -p oxel-demo --test terrain sun_caster_diagnostics_keep_river_geometry_and_point_shadows`) passed: 1 passed in 21.49s. At 384x216 it changed 2512, 2122 and 2594 water pixels for the terrain, model and foliage knockouts, and 0 for water.
- I captured `off`, `sun-casters`, `sun-coverage` and `no-sun-casters-terrain` at 384x216 on lavapipe with `target/release/oxel-demo headless`. All four dumps hash to `b84fbfa2…fe84`, matching the Handoff. The caster view shows orange terrain, red models and green foliage. The coverage view shows the cyan, green, purple and amber cascades with grey beyond them.
- About half of the orange far-bank pixels in the caster view differ between `off` and the terrain knockout. That points to real terrain shadow (the caster view also counts penumbra taps), not acne from the depth packing.

VERDICT: PASS

## Try it

```sh
make -C games/demo water-inland-captures TARGET_MAX=60 WATER_INLAND_FRAMES=river-sun-casters WATER_INLAND_OUT=../../target/water/sun-casters
cargo test -p oxel-demo --test terrain sun_caster_diagnostics_keep_river_geometry_and_point_shadows -- --nocapture
```

In `target/water/sun-casters/<adapter>/<resolution>/river-sun-casters/`,
compare the three coloured shadows on the bed in `sun-casters` with the
matching terrain, model and foliage knockouts. The water knockout matches
`off`. In `sun-coverage`, the dim region is inside the fine map's physical
square. Outside it, green, purple and amber identify coarser maps, and grey
shows full light. The same modes and legend apply in a game's own scene.

## Handoff

- The renderer's built-in exact river and lake ribbons, expanded water
  domains, sampled patch water, ocean apron and near-water coverage never
  enter the opaque sun draws. The sun draws take static meshes (including
  foliage proxies), posed model slices and ground patch triangles. Removing
  water from the fixture's submission removes water coverage and preserves
  the sun and point shadow caches.
- The ground patch index list includes the four vertical skirts of each
  quadrant. The diagnostic gives those indices their own category. The
  fixed-level sun mesh has no separate stitching geometry. While streaming,
  parent fallback can put different levels next to each other. A sky-exposed
  skirt can cast a straight shadow, but the audit and the submerged fixtures
  did not reproduce Edge A or establish a defective skirt shadow.
- Outside the fine map, the receiver uses the next covering cascade. Submerged
  terrain blends over 84–92% of the lateral radius, leaving room for the
  filter taps inside the texture even before the physical XY border.
  Beyond all maps visibility is one. The fixture shows the coarser fallback
  colours and full light through the river. The audit found no water caster
  or lateral fallback defect to repair. Edge A in the game remains unverified.
- The caster view packs the category into the existing depth colour only in
  that mode. Raster depth still chooses the nearest caster at full precision.
  The filter and cascade blend weight the category colours, and the water
  pass reads the colour of the opaque receiver at the actual refraction
  offset. Default depth storage and the selection of point-light casters
  are unchanged. No golden images were replaced.
- Reviewed all 28 canvas captures on lavapipe and the RTX 4080 at both scales.
  The water knockout matched `off` byte for byte in all four comparisons.
  All capture dumps matched
  `b84fbfa291fb5683d9348303ddfd9cca821696e578e0fd3b4b4333067c59fe84`.
  Each of the six new modes and the default ran in play and replay at both
  scales in an isolated headless compositor, with byte-identical dumps
  within each runner and resolution.
- Fresh default renders of the existing `river-bed-shadow` fixture matched
  the committed pre-change software goldens byte for byte at both scales.
  The SHA-256 values are
  `7344a6554bd3e7f2ca10667a009bbcee65aecbe4b1c61cca6a81325121aaa93a`
  and `72c79f0c9b1776b4b6275e6383e479b22511373d03d0c162e06e94892bba7a5c`.
