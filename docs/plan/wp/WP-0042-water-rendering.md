---
id: WP-0042
title: Render water surfaces, caustics and underwater atmosphere
milestone: M3
lane: world
status: done
depends_on: [WP-0041]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, SPEC.md, README.md, docs/look/**, docs/look.md, docs/stability.md, games/demo/tests/golden/island-0000.png, games/demo/tests/golden/island-0240.png, games/demo/tests/golden/island-0420.png, games/demo/tests/golden/island-0540.png, games/demo/tests/golden/island-0780.png, games/demo/tests/golden/terrain-beach.png, games/demo/tests/golden/terrain-beach-sea.png, games/demo/tests/golden/terrain-ridge.png, games/demo/tests/golden/terrain-ridge-dusk.png, games/demo/tests/golden/terrain-cliff.png, games/demo/tests/golden/terrain-overview.png]
delegate: none
mode: single
skills: []
---

## Goal
Render natural water surfaces (ocean, lakes, rivers) with physically based depth extinction, refraction, sky and sun reflection, shoreline foam, and caustics; and implement an underwater view with depth light falloff and closing fog.

## Context
- Builds on WP-0025 (water body generation), WP-0030 (streaming water bodies), WP-0029 (swimming and diving mechanics), and WP-0037 (terrain rendering).
- WP-0037 rendered flat placeholder water surfaces. This WP delivers the complete, physically based water rendering.
- **Surface rendering**:
  - Water surfaces are generated from `WaterBody` data (`Pool` rectangles for lakes/sea, sloped segments for `River`s, SPEC 5.17).
  - Depth absorption: Shading calculates water depth from the distance between the water surface and the scene depth (`canvas_depth`). Light absorbs exponentially with depth: red wavelengths absorb rapidly, leaving natural emerald, cyan, and deep blue hues.
  - Reflections: Fresnel reflection blending water absorption with sky radiance from `sky_view` (WP-0026) and directional sun specular highlights.
  - Shoreline foam: Contact foam generated where water depth < 0.3 m against terrain, animated with procedural noise.
  - Caustics: Directional light projected onto underwater surfaces in shallow water (< 5 m), evaluated at texel centers.
  - River flow: Flow direction and velocity from `River::speed` drives UV animation along river ribbons.
- **Underwater view** (WP-0029 diving):
  - When the camera is submerged (`Swimmer::eyes_under`), switch to the underwater post-process pass:
  - Ambient light and directional sunlight diminish rapidly with camera depth.
  - Fog distance closes in (`start: 0.0`, `end` capped to 15-30 m based on water clarity).
  - The water surface viewed from below displays total internal reflection past the critical angle (Snell's window).
- **Pixel stability**: Evaluated at texel centers where applicable; reflections, foam, and caustics do not swim or crawl under camera rotation (SPEC 8.6 targets hold).

**Re-evaluation note (2026-11-12).** Round 1 exposed an ownership gap: replacing the opaque placeholder water changes existing demo references, while criteria 6 and 7 require those golden tests and the workspace suite to pass. The recorded verification passed lint, renderer tests, formatting and release build, but the demo suite failed on five island PNGs; the handoff also records six terrain PNG mismatches. The sampled island-0540 and terrain-overview actual/expected captures show water transmission revealing the submerged figure and seabed, and shallow coastal colour and foam. This supports a targeted reference refresh, not a capability escalation. No other WP is in progress on the added paths; later weather and island-budget work depends on this WP.

Ownership now includes exactly those eleven existing PNGs, plus `README.md` for the water-rendering paragraph required by the project's documentation rule. Inspect every changed reference against its expected image and diff, explain the water-related changes in the Handoff, and fix any rendering defect before accepting its output. Reuse the existing lavapipe captures while their inputs are unchanged; regenerate affected captures if code or scene inputs change. Keep scene inputs, deterministic dumps, comparison tolerances, SPEC 8.6 targets and every acceptance criterion unchanged. Demo source edits and other golden files remain outside this extension.

## Deliverables
- Water surface render pass in `oxel-render`.
- Depth absorption, Fresnel reflection, shoreline foam, and river current UV scrolling.
- Shallow water caustics projection pass.
- Underwater view mode (fog closure, depth extinction, Snell's window).
- Headless golden tests of lakes, rivers, ocean coast, and underwater diving.
- SPEC 5.17 and 7 updates.

## Steps
- [x] Implement water surface geometry generation from `WaterBody` pools and river segments.
- [x] Implement water surface shader: depth difference, absorption tint, Fresnel sky reflection.
- [x] Add shoreline foam and river flow direction mapping.
- [x] Implement shallow water caustics pass.
- [x] Implement underwater view rendering (fog closure, light attenuation, internal reflection).
- [x] Add demo water test scene and headless golden images; verify stability.
- [x] Inspect the eleven existing demo golden actual/expected captures and diffs; refresh only the owned references whose changes are explained by the water rendering, and document each in the Handoff.
- [x] Run `cargo test -p oxel-demo --test island` and `cargo test -p oxel-demo --test terrain walk_shots_match_goldens` without blessing to check the refreshed references.
- [x] Complete the unchanged Verify block through WPO verification; update the Handoff with the final results and ownership-blocker resolution.

## Acceptance criteria
1. Deep water fades smoothly from shallow translucency to deep opaque blue/green based on terrain depth.
2. River surfaces scroll along their centerlines according to river velocity.
3. Shorelines display stable foam bands where terrain intersects water.
4. Diving below the water surface drops visibility distance and attenuates light with depth.
5. Water reflections and foam satisfy SPEC 8.6 rotation stability targets.
6. Headless golden tests pass on lavapipe.
7. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-render
cargo test -p oxel-demo
make test
make build
```

## Out of scope
- Dynamic simulation waves / FFT ocean waves (simulation water is flat/sloped; surface waves are normal-map driven).
- Floating dynamic physics props (boats, floating barrels).

## Progress log
- 2026-11-12 17:27 [runner] round 1 started for builder code-hard
- 2026-11-12 17:34 [builder gpt-sol-high] Implemented exact pool and river meshes, opaque scene preservation, transmission, Fresnel, foam, river advection and underwater composite. First software fixtures render and repeat exactly. Rotation test exposed 0.3188 percent shimmer; adding distance-based procedural filtering before final evidence.
- 2026-11-12 17:37 [builder gpt-sol-high] Completed transmission, Fresnel sky and sun reflection, shoreline foam, current advection, shallow directional caustics and submerged extinction with Snell window. Sunlit slow-yaw test measures 0.4478 percent crawl and 0.1944 percent shimmer; all frames within one anchor have zero crawl. Depth RGB at 0.5, 2, 8 m is [165,167,154], [137,161,151], [72,141,143].
- 2026-11-12 17:42 [builder gpt-sol-high] Added current-driven procedural normals and 0.3 m shoreline foam with world texel centres and distance filtering.
- 2026-11-12 17:42 [builder gpt-sol-high] Added sun-projected shallow caustics in transmitted bottom light and the underwater composite. Preserved opaque normals now reconstruct the bottom plane at the snapped surface ray.
- 2026-11-12 17:42 [builder gpt-sol-high] Added camera-depth extinction, 30 to 15 m visibility closure, two-sided surface and total internal reflection outside the critical angle. Fixed terrain fallback to request the required two samples per side.
- 2026-11-12 17:43 [builder gpt-sol-high] Added and inspected four software golden scenes, meaningful depth and current checks, concave geometry tests and the standard 900-frame rotation guard. Combined rotation is 0.8297 percent crawl and 0.1790 percent shimmer. Updated SPEC, README, water documentation and stability evidence. Starting final WPO verification.
- 2026-11-12 17:44 [builder gpt-sol-high] Existing terrain golden comparison fails for six expected water changes: beach 1974, beach-sea 2030, ridge 7827, ridge-dusk 10575, cliff 354 and overview 29671 pixels of 82944. Updating games/demo/tests/golden/terrain-*.png is outside this builder owns contract. Need ownership approval to refresh these references; leaving them untouched while final verification completes.
- 2026-11-12 17:56 [builder gpt-sol-high] WP-0042 blocked by ownership after final verify: make lint, full oxel-render tests, release build, formatting and workspace Clippy pass. Demo tests fail on five island goldens; standalone terrain check fails on six terrain goldens. May owns expand to games/demo/tests/golden/island-{0000,0240,0420,0540,0780}.png and terrain-{beach,beach-sea,ridge,ridge-dusk,cliff,overview}.png so the eleven changed water references can be refreshed? These files remain untouched. Complete evidence and Try it are in the WP handoff.
- 2026-11-12 17:57 [runner] builder session ran on gpt-sol-high
- 2026-11-12 17:57 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-12 17:57 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-12 18:00 [runner] settled a evaluator session that outlived its runner (gpt-sol-xhigh): ok
- 2026-11-12 18:00 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-12 18:02 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-12 18:02 [runner] re-evaluation decided continue
- 2026-11-12 18:02 [runner] round 2 started for builder code-hard
- 2026-11-12 18:03 [builder gpt-sol-high] Inspected all eleven expected, actual and diff captures; water changes are justified and the owned PNG references now reuse the saved lavapipe captures. No rendering or scene inputs changed. Running unblessed island and terrain comparisons next.
- 2026-11-12 18:08 [builder gpt-sol-high] Unblessed island comparison passed: 2 tests, 0 failures, 293.86 seconds, including repeatability and replay dump equivalence. Terrain walk comparison is running.
- 2026-11-12 18:10 [builder gpt-sol-high] Unblessed terrain walk comparison passed: 1 test, 0 failures, 89.60 seconds. All eleven refreshed references are verified and the ownership blocker is resolved. Handoff includes each visual comparison. Starting the unchanged full WPO verification.
- 2026-11-12 18:23 [builder gpt-sol-high] Final WPO verify passed and set status to review. Runner reported make lint, renderer tests, demo tests, release build, formatting check and workspace Clippy passing. Verify block is unchanged; runner printed no separate make test result. Both scoped unblessed comparisons and git diff --check passed. Handoff documents every refreshed PNG and resolves the ownership blocker.
- 2026-11-12 18:23 [runner] builder session ran on gpt-sol-high
- 2026-11-12 18:23 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 18:23 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 18:23 [runner] no route for the reviewer (review): no route left for 'review'. Failed here: none. Unavailable: agy-opus-5.5-high: agy 3p-weekly 93% >= 85%; claude-opus-high: cooldown until 2026-11-12 18:25 (session_error: The native task reached 'completed', but the reviewer ended its turn while waiting on a background headless run, before any review was finished. The WP file's '## Review' section is still empty and no verdict was recorded.); round not counted; status review; run stopped
- 2026-11-12 18:27 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-12 18:27 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 18:27 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 18:33 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 18:33 [runner] review 1 requested changes: R1-F1
- 2026-11-12 18:33 [runner] round 3 started for builder code-hard
- 2026-11-12 18:35 [builder claude-opus-medium] Round 3: foam now lit as diffuse white layer with sky irradiance plus shadowed direct sun (terrain.wgsl FOAM_ALBEDO). Refreshed water-lake and water-coast goldens after inspection. Next: re-render island and terrain demo goldens.
- 2026-11-12 18:41 [builder claude-opus-medium] R1-F1 fixed and answered; refreshed and inspected water-lake, water-coast and nine demo goldens; handoff and docs/look/water.md updated. Running final verify.
- 2026-11-12 18:58 [runner] builder session ran on claude-opus-medium
- 2026-11-12 18:58 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 18:58 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-12 19:04 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-12 19:04 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-12 18:02)
The existing WP revision resolves the ownership blocker. Sampled captures support the expected water changes.

The next builder should inspect all eleven references, refresh justified changes, then run the scoped comparisons and full WPO verification. Criteria and tolerances remain unchanged.

`git diff --check` passed. No files changed or tests rerun in this evaluation.

DECISION: continue

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-12 18:33)
I found one blocking problem in the WP-0042 water change: shoreline foam gets no sunlight, so it shows up as dark blue-grey patches. Everything else I checked holds up.

I ran `cargo test -p oxel-render --test water -- --nocapture depth_absorbs water_goldens`. Both tests passed, and the depth readings match the handoff: [165,167,154], [137,161,151], [72,141,143]. I did not re-run the 900-frame rotation test. I compared all 11 refreshed demo goldens against the previous ones (`HEAD`) and looked at the 4 new water goldens.

No earlier findings in the ledger needed a ruling.

FINDING R1-F1 BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:541
  Basis: a defect reproduced on the real code path and data. Foam is lit only by sky light: `direct = mix(direct, e_sky * 0.75, foam * 0.8)`, and the sun term at :552 adds only GGX specular, so foam gets no direct sun. In the committed lavapipe goldens produced by `cargo test -p oxel-render --test water` and the demo island test, foam comes out darker than the sunlit sand it sits on:
    - `crates/oxel-render/tests/golden/water-lake.png`: the most common foam colour is (102,110,121); the unfoamed shelf seen through 5 cm of water is (158,155,144).
    - `water-coast.png`: dry sand is (170,162,146).
    - `games/demo/tests/golden/island-0240.png`: shoreline foam at (200,159) is (81,94,114); sand at (200,175) is (125,112,95).
  This weakens criterion 3, "Shorelines display stable foam bands where terrain intersects water": the bands read as dark slate stains along the waterline rather than white foam. It also conflicts with the project's settled look of "physically based light".
  Problem: foam acts as a diffuse white surface but gets no direct sunlight or sun shadowing. Under full sun it is darker than both the beach and the water next to it.
  Fix: shade foam as a lit diffuse surface: `foam_albedo * (e_sky + sun_color * max(dot(up, ld), 0) * vis / PI)`. Then re-inspect and refresh the affected goldens.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:466
  Basis: a visible regression in a refreshed golden that the handoff says was inspected ("No rendering defect was identified"). In `games/demo/tests/golden/terrain-beach-sea.png`, row 90 (the horizon) is now about 11–12 levels darker across 375 of 384 columns, for example (161,168,169)→(148,159,165) at x=5. Rows 89 and 91 are unchanged, so this is a new 1-pixel dark seam at the horizon.
  Problem: the likely cause is the normal now built from screen derivatives, `normalize(cross(dpdx, dpdy))`, which is unreliable on apron or patch water 10–1000 km away. It changes the Fresnel term and the dark-body mix right at the horizon. The previous constant up-normal did not do this.
  Fix: take the surface normal from the geometry (+Y for pools and terrain water, the slope normal for rivers, passed as a vertex attribute) instead of from derivatives, or fall back to +Y when the derivatives become degenerate.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:2303
  Basis: `set_water`'s contract invites streamed use ("Call again when resident bodies change"), and SPEC 5.17 says games stream lake, sea and river water for only the 3 x 3 chunks around the character.
  Problem: if any body is set, every sampled terrain water patch is skipped and only the sea apron outside the world's edge stays. A game following the documented pattern would lose all distant lakes and sea inside the world, showing dry seabed. A river ribbon would also leave wedge-shaped gaps at its bends. No caller exists yet.
  Fix: skip sampled water only inside the areas the bodies cover (or only in resident chunks), or document that `set_water` must hold every visible body.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:499
  Basis: the WP asks that effects "do not swim or crawl under camera rotation".
  Problem: the refraction offset applies the world-space `n.xz` directly as a screen-pixel offset, so its direction on screen stays fixed while the camera turns. Its size is about 1 px today and the measured rotation stability passes, but it is not physically placed and would get worse with stronger normals.
  Fix: project the refracted ray (or a world-space offset) to the screen through `clip_from_rel`.

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:413
  Basis: test gap against criterion 5 and SPEC 8.6.
  Problem: the underwater caustics in the composite use a fixed 16 texels/m grid with no distance-based level or footprint filtering, unlike the surface pass. The rotation test measures only the above-water lake, so submerged views are never stability-tested. The terrain-field submersion fallback (renderer.rs:2246), which crashed once during this WP, also has no direct test.
  Fix: apply the distance-based level to the composite caustics, and add an underwater yaw path plus a fallback-submersion case to `tests/water.rs`.

FINDING R1-F6 NON-BLOCKING crates/oxel-render/src/renderer.rs:2194
  Basis: frame-time budgets (the island tour budget WP depends on this one).
  Problem: the early depth fill under water was removed (the old comment: "so the hidden seabed does no material work"), so every seabed texel under the sea now gets full material shading, plus 4 full-canvas copies every frame. The handoff gives no frame-time measurement.
  Fix: record terrain-walk frame times before and after in the handoff or in `docs/performance.md`.

Also checked with no problem found:
- The `## Try it` command exists and passes.
- README and SPEC changes stay within this WP's scope.
- The Rust–WGSL `WaterFrame` layout matches; the `WaterVertex` attributes and stride are consistent.
- The ear clipping's winding and area are correct for both orientations.
- The critical angle is right (cos 48.6° = 0.6614).
- Underwater visibility closes from 30 to 15 m with 95% extinction, as the docs claim.
- Nothing feeds back into the simulation, and animation runs on `sample_tick`, not wall time.
- No resize path could leave the copy textures a different size from the canvas.
- Demo goldens were refreshed locally in earlier WPs too (WP-0037, WP-0052), so this refresh follows existing practice.

VERDICT: CHANGES_REQUESTED
### Review 2, round 3 (gpt-sol-xhigh for review, 2026-11-12 19:04)
RULING R1-F1 RESOLVED: `terrain.wgsl:552` now adds diffuse sunlight to foam with cascade shadowing. The lake, coast and demo images show bright foam bands, and the water golden test passes.

FINDING R2-F1 NON-BLOCKING docs/stability.md:401
  Basis: `cargo test -p oxel-render --test water water_rotation_stability -- --nocapture` passes but produces different measurements from the published table.
  Problem: The table retains measurements from before the foam fix. Current crawl/shimmer values are slow 0.2254%/0.0454%, medium 1.9462%/0.3756%, combined 0.7885%/0.1534%. The combined result still satisfies criterion 5.
  Fix: Update the table and final handoff measurements to the current results.

No new problems found in resource layouts, geometry generation, simulation determinism, README scope or the Try it command. Inspected all four water goldens and compared all eleven demo references against the base images. Earlier non-blocking findings R1-F2 through R1-F6 remain as recorded.

Independent checks: all three water tests passed; depth readings match the handoff; `git diff --check` passed. Relied on the runner’s completed full verification. No files edited.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-render --test water -- --nocapture
```

Look at `crates/oxel-render/tests/golden/water-lake.png`,
`water-river.png`, `water-coast.png` and `water-underwater.png` for the
sunlit shelf, river ribbon, coast and submerged Snell window. The test
also checks depth absorption, current advection, idle repeatability and
the standard 900-frame slow/medium rotation paths.

## Handoff

Implemented the water pass after opaque geometry, preserving HDR light,
normals and ray distance. Pool polygons use ear clipping, river ribbons
carry slope and horizontal current. The shader includes Beer-Lambert
absorption, point-sampled refraction with foreground rejection, Fresnel sky
and sun reflection, shallow contact foam and sun-projected caustics.
Underwater replaces air fog with depth light extinction and 30 to 15 m
visibility, and uses a two-sided surface with total internal reflection.

Exact bodies are supplied by `Renderer::set_water`. They replace sampled
terrain water, retaining the sea apron. Without explicit bodies, terrain
continues to draw sampled water and detects camera submersion from the
field. Its sampled format has no current channel; flowing rivers require
the explicit bodies. No app or game sources are owned here, so the four
independently authored water scenes live in renderer integration tests.
Caustic projection is integrated in transmission and the underwater
composite. Underwater reflection samples the preserved visible scene;
offscreen geometry is not traced. See `docs/look/water.md`.

Software evidence: at bottom depths 0.5, 2 and 8 m, central RGB values are
[165,167,154], [137,161,151], [72,141,143]. The standard 600-frame slow and
300-frame medium yaw paths measure combined 0.8297% crawl and 0.1790%
shimmer over 58,433,272 comparisons, satisfying the outdoor combined-path
guards. Medium alone is 2.0564% / 0.4426%; slow is 0.2330% / 0.0507%.
Every pair within one anchor has zero crawl. Four new software goldens
have been inspected. Geometry unit tests cover slopes, currents, winding
and a concave polygon with a hand-calculated area.

An initial workspace test found that terrain fields require at least two
samples per side; the submersion fallback now requests a 2x2 block.
An initial lint found two constant `chunks_exact` uses, now changed to
`as_chunks`. Final validation is recorded in the Progress log.

The round-one ownership blocker is resolved by the re-evaluation extending
ownership to eleven existing demo PNG references. Round two inspected every
expected/actual/diff triplet and copied the saved lavapipe actuals into exactly
those references. Rendering and scene inputs have not changed, so captures
were reused. Each saved expected image was checked against its original
reference before replacement. All changes follow the water coverage; land,
sky and above-water figures retain their appearance. No rendering defect
was identified in these comparisons.

| Reference | Changed pixels / 82944 | Inspected water change |
|-----------|------------------------|------------------------|
| `island-0000.png` | 2215 | Narrow shoreline gains shallow transmission and contact detail. |
| `island-0240.png` | 8215 | Water immediately beyond the beach gains depth colour and surface detail. |
| `island-0420.png` | 27362 | Translucent shallows expose the submerged legs, shadow and seabed, with reflection toward the horizon. |
| `island-0540.png` | 33089 | Submerged torso and legs become visible through blue-green water over the textured bottom. |
| `island-0780.png` | 23590 | Shore-facing water reveals the bottom and submerged figure, with shallow foam and reflection. |
| `terrain-beach.png` | 1974 | Bay water gains a narrow shallow coastal gradient. |
| `terrain-beach-sea.png` | 2030 | Beach edge gains transmission and foam where the sea meets sand. |
| `terrain-ridge.png` | 7827 | Visible deep sea gains blue absorption and sky reflection. |
| `terrain-ridge-dusk.png` | 10575 | Sea reflection follows the dusk sky, with shallow colour along the coast. |
| `terrain-cliff.png` | 354 | Small water strip at the foot of the cliff gains pale contact foam. |
| `terrain-overview.png` | 29671 | Ocean depth shading surrounds a cyan shallow coastal band and foam; small inland wet areas use the same pass. |

Round-one WPO verification failed on `cargo test -p oxel-demo` at the island
golden comparison. It passed `make lint`, `cargo test -p oxel-render`,
`make build`, `cargo fmt --all --check` and workspace Clippy with warnings
denied. Demo unit tests, animations, buildings, carried light, foliage,
all eight headless playback tests and island replay equivalence passed.
The earlier `make test` failed on the now-fixed one-sample terrain query.
Round-two unblessed scoped comparisons passed: `cargo test -p oxel-demo
--test island` (2 passed, 0 failed, 293.86 s) and `cargo test -p oxel-demo
--test terrain walk_shots_match_goldens` (1 passed, 0 failed, 89.60 s).
Round-two WPO verification passed and set status to `review`. Its final
output reported passes for `make lint`, `cargo test -p oxel-render`,
`cargo test -p oxel-demo`, `make build`, `cargo fmt --all --check` and
workspace Clippy with warnings denied. The Verify block remains unchanged,
including `make test`; the runner did not print a separate `make test`
result. `git diff --check` also passed after verification.
No version bump, commit or reviewer session was made.

Round three fixes R1-F1. Foam was lit by sky light only, so under full sun it
came out as dark slate. `fs_water` in `terrain.wgsl` now shades it as a white
diffuse layer (`FOAM_ALBEDO` 0.75) under sky irradiance plus direct sun on the
horizontal surface, with the same cascade shadow as the glint. That changed
some goldens. In `water-lake` (13199 / 121312 pixels) the foamed 5 cm shelf
goes from blue-grey checks to sunlit white. In `water-coast` (4794) the
shoreline band turns white. River and underwater did not change. Demo
references re-rendered unblessed on lavapipe:
island-0000 281, island-0240 1759, island-0420 431, island-0540 580,
island-0780 3116, terrain-beach 413, terrain-beach-sea 810, terrain-cliff 103,
terrain-overview 187 changed pixels of 82944. terrain-ridge and ridge-dusk
did not change. I inspected each actual, expected and diff triplet. In each
one, the only change is the foam band along the waterline, which goes from
dark to white surf. In island-0780 the wading figure's hips sit in water
shallower than 0.3 m, so the contact foam around them now reads white too.
Before this change that foam was dark. I copied the actuals into the
references. The non-blocking findings R1-F2 to R1-F6 are not addressed in this
round.
