---
id: WP-0065
title: Let games send their exact water bodies and water looks to the renderer
milestone: M4
lane: app
status: done
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-app/**, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/water.rs, crates/oxel-core/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game on `oxel_app` can draw its water exactly: the pools and flowing rivers its simulation streams in reach the renderer in headless and windowed runs (and through replay and save/load), stay in step as chunks stream in and out, and can each carry their own look (colour, absorption, foam), so a cold grey-green sea, a brown peaty river and a dark still lake are possible in one world.

## Context
- WP-0042 (merged, 0.63.0) gave the renderer `Renderer::set_water(&Water)` for exact pool polygons and sloped river ribbons with current; without it, the renderer draws the terrain's sampled water, which has no current. But the game runner gives a game no way to call it. A game found this (2026-11-12):
  - `crates/oxel-app/src/lib.rs`: `Client` has asset, look, terrain, UI and sound hooks, but none for water or the renderer.
  - `crates/oxel-app/src/terrain.rs`: `TerrainFn` returns a `Terrain` once, before the simulation starts; `TerrainField` carries sampled water heights only.
  - Neither `headless.rs` nor `window.rs` calls `Renderer::set_water`; both own their renderer privately.
  - The snapshot (`crates/oxel-core/src/snapshot.rs`) has no water field.
  - A game already rebuilds its simulation `Water` from resident chunks each time residency changes.
- **The interface.** Pick one and say why in the Handoff. The likely fit is a snapshot channel: the snapshot carries the current water bodies (or a version number plus the bodies when they change, so a stable world doesn't copy them every frame), and both runners pass them to `set_water` when they change, including clearing when the set becomes empty. It must work the same in `play`, `replay` and `headless`, and after a load (the render section, SPEC 8.8, must reproduce the same frames).
- **Per-body looks.** Today absorption and foam thresholds are shader constants (`crates/oxel-render/src/shaders/terrain.wgsl`). Add a `WaterLook` (scatter or base colour, absorption per channel or a depth-to-colour, foam threshold and strength; whatever the shader needs) with defaults equal to today's constants, attachable per body (an optional look id or inline value on `Pool` and `River`, or a table the game registers). Defaults must leave every existing golden byte-identical. Looks are game data: no game's colours in the engine beyond the default.
- **Demo.** The demo's island uses the channel so its rivers flow; give its sea and one river different looks; goldens.
- SPEC 5.17 "Rendering", 5.7 (snapshot), 5.10 (client) and 7.11 updates.

## Deliverables
- The water channel through the snapshot (or the chosen interface), used by both runners, with replay and load covered.
- `WaterLook` with defaults, per body, in the shader.
- Tests, demo goldens, SPEC updates.

## Steps
- [x] Choose and build the channel; wire headless and windowed runners, replay and load.
- [x] `WaterLook` per body with today's defaults.
- [x] Demo: flowing rivers, two looks; goldens; look at every shot.
- [x] SPEC and README.

## Acceptance criteria
1. A headless test streams a world where a river enters and leaves residency: the bodies the renderer holds match the simulation's resident `Water` at every tick (count, endpoints, slope, current), and become empty when no water is resident.
2. A save taken beside a flowing river loads into the same frames as the straight run (byte-identical PNGs).
3. With no looks set, every existing golden and pinned dump is byte-identical. A test shows two bodies with different looks render differently.
4. The demo's island goldens show a flowing river and two looks; the Handoff says you looked at each.
5. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Waves from wind (WP-0043 weather may add them), boats, any game's water colours.

## Progress log
- 2026-11-12 20:56 [runner] round 1 started for builder code-hard
- 2026-11-12 20:59 [builder gpt-sol-high] Implemented shared snapshot water and per-body optical table; explicit empty water disables sampled geometry and submersion. Existing water fixtures pass before and after shader changes. Next: residency and save/load tests plus demo evidence.
- 2026-11-12 21:01 [builder gpt-sol-high] Residency test passes through river entry and removal; replay pixels and save/load PNG bytes match. Four pre-existing water goldens match exactly with default looks. Added explicit two-body look test and documented the snapshot interface.
- 2026-11-12 21:02 [builder gpt-sol-high] Generated and visually inspected exact-water sea, river, and river-flow goldens. River frames differ with current advection; gameplay uses the same palette. SPEC and README updated. Existing island walk goldens are being regenerated for the new exact-water channel.
- 2026-11-12 21:03 [builder gpt-sol-high] Release build passed. Concurrent make build sweep removed the debug demo executable during island golden generation; second child launch failed with ENOENT. Rerunning generation sequentially before verification.
- 2026-11-12 21:07 [builder gpt-sol-high] Sequential water golden generation passed, including both island runs and replay. Visually inspected all three new exact-water shots and six updated island shots; pinned dump unchanged. Try it and Handoff completed; release build passed. Running final verification.
- 2026-11-12 21:26 [builder gpt-sol-high] Full make test passed: workspace all-target tests and documentation tests, including every golden and pinned dump, new water residency/replay/save tests and water rotation stability. Release build and WPO lint/format/Clippy passed. Evidence recorded; final gate follows.
- 2026-11-12 21:27 [runner] builder session ran on gpt-sol-high
- 2026-11-12 21:27 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 21:27 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 21:30 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 21:30 [runner] review 1 requested changes: R1-F1
- 2026-11-12 21:30 [runner] round 2 started for builder code-hard
- 2026-11-12 21:32 [builder gpt-sol-high] Fixed distant water fallback for nonempty snapshots and retained the apron. Added distant sea pixel comparison and demo river palette comparison; regenerating goldens next.
- 2026-11-12 21:38 [builder gpt-sol-high] Round 2 goldens and visual inspection passed; release build passed. R1-F1 answered fixed, R1-F3 and R1-F4 also addressed. Running final WPO verification.
- 2026-11-12 22:03 [builder gpt-sol-high] Round 2 full make test passed across all workspace targets and documentation tests. All water, island, default golden, pinned dump and stability checks passed. Handoff includes build, visual inspection, review fixes and remaining nonblocking followups.
- 2026-11-12 22:04 [runner] builder session ran on gpt-sol-high
- 2026-11-12 22:04 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 22:04 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 22:11 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 22:11 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-12 21:30)
RULING: the ledger has no open findings, so there is nothing earlier to rule on.

FINDING R1-F1 BLOCKING crates/oxel-render/src/renderer.rs:2320
  Basis: a defect reproduced on the real code path and the real data. The island goldens this WP commits come from the real headless island run (`make -C games/demo water-goldens`, which runs `cargo test -p oxel-demo --test island`). I compared them with the goldens at 2f5b87b (extracted with `git show 2f5b87b:games/demo/tests/golden/island-NNNN.png`). The sea now ends in a straight edge where the resident chunks stop, and dry brown seabed runs from there to the horizon. At 2f5b87b the sea reached the horizon. This shows in `island-0000.png` and `island-0240.png`, and in the new `exact-water-sea.png`. The code also contradicts this WP's own SPEC 5.7 text: "`Some` with no bodies explicitly removes all water, including sampled water, the apron and sampled submersion". The README says the same ("`Some` with no bodies clears water"). Both limit the removal to an empty set, but the code removes it for any `Some`.
  Problem: a non-empty `Some(scene)` skips every patch's sampled water squares (line 2320, `if exact.is_some() || ... { break; }`) and drops the sea apron (line 2332, which draws the apron only when `exact` is `None`). The island only streams 3x3 chunks, so with this change every island frame loses all water beyond about 96 m, including the horizon sea. That breaks the "world to the horizon" look the README describes.
  Fix: when `Some` holds bodies, keep drawing the apron. Skip sampled squares only in patches that the exact bodies' resident chunks cover, and draw the sampled water elsewhere. Clear everything only for an empty set. Then regenerate the island and exact-water goldens.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:406
  Basis: the WP's Goal says each body can carry "their own look (colour, absorption, foam)". The underwater composite still uses the fixed `vec3<f32>(0.48, 0.095, 0.045)` extinction.
  Problem: a camera under a body with its own look gets the default blue-green underwater extinction. Diving into the island's brown river shows the sea's tint underwater. Only the look from above the surface follows the body.
  Fix: pass the absorption (and scatter) of the body containing the eye in `WaterFrame` and use it in the composite. Bodies without a look keep the defaults.

FINDING R1-F3 NON-BLOCKING games/demo/tests/golden/exact-water-river.png
  Basis: criterion 4 asks for goldens that show "a flowing river and two looks".
  Problem: in `exact-water-river.png` and `-flow.png` the river is a shallow, almost transparent strip mostly covered by whitish foam. The brown river look is hard to see. Compared with the sea shot, the two looks are only weakly shown. The test checks that the flow frame differs from the first frame, but nothing checks that the river look differs from the default.
  Fix: frame a deeper stretch of the river, or render the river with its default look next to the island look and assert the pixels differ.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/terrain.rs:541
  Basis: the defaults now exist in two places (also at line 616), so they can drift apart.
  Problem: the sampled and apron vertices hard-code `foam: [0.3, 0.8]`, but take `scatter` and `absorption` from `WaterLook::default()`. If the default foam depth or strength changes, sampled water would keep the old foam while exact bodies get the new one. `WATER_DEEP` in `terrain.wgsl:33` is now unused.
  Fix: build the foam pair from `WaterLook::default()`'s `foam_depth` and `foam_strength`, and drop the unused WGSL constant.

FINDING R1-F5 NON-BLOCKING crates/oxel-app/tests/water.rs:123
  Basis: the WP asks that water "work the same in `play`, `replay` and `headless`, and after a load".
  Problem: the test drives `SimRunner`, `Session::replay`, `Renderer::render` and `save::with_render` directly. It never goes through `oxel_app`'s headless runner with `--save-at` and `--load`. It passes (I ran `cargo test -p oxel-app --test water`: 1 passed), and both runners do call the same `render` (`headless.rs:172,177`, `window.rs:505`). Still, no test exercises the runner's own load path with water.
  Fix: optionally add a headless `--save-at` / `--load` run beside a river and compare the PNG bytes.

Where I found nothing:
- **Default looks:** the shader math with the defaults is identical to the old constants (smoothstep bounds, foam × 0.8, extinction, `WATER_DEEP`), and the four renderer water fixtures pass an exact-pixel check.
- **Dumps:** the pinned island dump is unchanged.
- **Snapshot handling:** `Snapshot::clear` resets `water`. Interpolation takes water from `curr`, and the crawler's `steady` keeps it.
- **Island setup:** the island calls `follow` in `new` and `tick` before `extract`. It has no saves, so it needs no load path.
- **Determinism:** the simulation never reads the render-side water.
- **Try it:** every command exists. `oxel-demo` is the package name, `play --island` is accepted by `games/demo/src/main.rs`, and the three test targets are real.
- **Islands 0540, 0780, 1200:** they look correct apart from the cut-off distant sea in R1-F1.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-12 22:11)
RULING R1-F1 RESOLVED: Non-empty `Some` scenes now skip sampled squares only where `replaces_patch` (`crates/oxel-render/src/water.rs:11`) finds a body's 64 m column, and the apron is dropped only for an empty set (`renderer.rs:2331-2335`). This matches the SPEC 5.7 text and the README. I set the regenerated `island-0000.png` and `island-0240.png` beside the 2f5b87b versions: the sea reaches the horizon again, and enlarged crops of the water band show no seam where the island's look meets the default-look sampled sea. I also re-ran the real island walk (`target/release/oxel-demo headless --island --adapter auto --script games/demo/tests/scripts/island.input.ron --shot-every 20 --dump-every 20`, 61 shots) and found no straight edge, exposed seabed or hole in any frame. The new distant-sea check in `exact_water_shots_match_goldens` passes.

FINDING R2-F1 NON-BLOCKING crates/oxel-render/src/water.rs:11
  Basis: I did not reproduce this on the real island walk, but it is the same kind of defect R1-F1 fixed. Sampled water outside the resident chunks can still vanish. I modelled `terrain::select` exactly (BASE_NODE 32, RANGE 2.5, TOP_LEVEL 7) with the eye at (63.9, 63.9), at a chunk corner. Level-2 node (2, -1, -1), spanning [-128, 0)², is selected as a parent with mask 0b1. That means it draws its own [-128, -64)² quadrant, which lies outside the 3x3 residency. The node also overlaps resident chunk [-64, 0)².
  Problem: `replaces_patch` tests the whole patch against body bounds and ignores the quadrant mask and residency. If any body lies in chunk (-1, -1), the parent's water is skipped, and the sampled sea in the non-resident quadrant is lost. That leaves a 64 x 64 m dry hole about 180 m out. Rivers can do the same: `stream::water` adds whole river pieces, so a piece crossing into a non-resident chunk widens the box by a column. The same happens in a window while `select_available` uses a parent as a fallback. The distant-sea test only checks pixels beyond 512 m, so it would miss this.
  Fix: decide replacement per quadrant or per 64 m column of resident chunks (for example, skip only patches that lie wholly inside covered columns, and clip coarser ones), and test a corner-of-chunk eye.

FINDING R2-F2 NON-BLOCKING crates/oxel-render/src/renderer.rs:2255
  Basis: This is a gap between the docs and the code. SPEC 5.7 says only "`Some` with no bodies explicitly removes all water, including … sampled submersion". It says non-empty bodies leave other sampled patches in place.
  Problem: `underwater > 0.0 || exact.is_some()` turns off the sampled-terrain submersion fallback for every `Some`, including non-empty sets. An eye below sampled water that survives outside the bodies' columns (a free or cinematic camera beyond residency) renders as above water while the water surface is drawn over it. The island's camera always stays inside residency, so the demo never shows this.
  Fix: use `exact.is_some_and(|s| s.water.bodies.is_empty())` there, or state the current behaviour in SPEC 5.7.

Where I found nothing:
- **Try it:** all four commands exist. I ran the three tests: `oxel-app --test water` (1 passed), `oxel-render --test water` (4 passed), and `oxel-demo --test terrain exact_water_shots_match_goldens` (1 passed). The `exact_water_only_replaces_occupied_columns` unit test also passes.
- **Goldens:** I looked at all three exact-water goldens and all six island goldens. Sea and river looks differ, and the river frame changes with the current. The sampled-path `terrain-*` goldens are unchanged.
- **R1-F4:** sampled and apron foam now come from `WaterLook::default()`, and `WATER_DEEP` is gone.
- **Determinism:** the island builds its `WaterScene` from simulation water only when residency changes. The simulation never reads it, and the pinned dump is unchanged.
- **README:** the changes are limited to the new snapshot channel and the `water-goldens` target.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-app --test water
cargo test -p oxel-render --test water
cargo test -p oxel-demo --test terrain exact_water_shots_match_goldens
make run ARGS="play --island"
```

The tests check residency entry/removal, replay, save/load PNG identity,
unchanged default optics, distinct per-body looks and flowing demo water.
In play, swim from the beach into grey-green water; rivers have a brown
palette and their surface pattern follows the current. Reference images:
`games/demo/tests/golden/exact-water-{sea,river,river-flow}.png`.

## Handoff

Round 2 fixes R1-F1: non-empty exact water now replaces sampled patches only
where they intersect body bounds rounded out to 64 m columns, retaining other
sampled patches and the distant sea apron. Explicit empty snapshots still clear
all water. A negative-coordinate coverage unit test passes. The real demo sea
fixture now compares distant pixels (over 512 m) against sampled water, selecting
pixels that differ from dry terrain; the exact-water result must match those
sampled sea pixels byte for byte. This test passed during golden regeneration.

Also addressed R1-F3 with a comparison proving the demo river palette changes
its rendered pixels, and R1-F4 by deriving sampled/apron foam from WaterLook
defaults and removing the unused shader constant. R1-F2 and R1-F5 remain
non-blocking follow-ups: underwater composite optics still use the original
constants, and save/load water coverage still drives the shared render/session
boundary rather than invoking the headless CLI.

Round 2 evidence: `make -C games/demo water-goldens` passed (one exact-water
fixture test, then two island tests in 267.57 s). Visually inspected all three
exact-water shots and all six regenerated island shots after completion;
0000 and 0240 now show sea extending to the horizon, with no straight resident
edge exposing distant seabed. The pinned simulation dump has no diff.
The release build passed in 31.03 s. Round 2 WPO verification passed,
including `make lint`, formatting and workspace Clippy with warnings denied.
The full round 2 `make test` then passed: all workspace targets and documentation
tests, including default water exact pixels, residency/replay/save PNG identity,
the new distant sea and river palette checks, island goldens and pinned dumps,
water rotation stability, and the full tool pixel-stability and preview suites.

The channel is `Snapshot::water: Option<Arc<WaterScene>>`. A complete shared
value avoids body copies on stable frames and avoids version-counter
collisions after load. The renderer consumes it in its shared `render`
entry point, already called by headless, play and replay, so runners cannot
forget a water update. `None` preserves existing terrain/direct-registration
behaviour; `Some(empty)` clears exact bodies, sampled squares, the sea apron
and sampled camera submersion. Water is selected from the current tick and
is not interpolated. No extra render save state is required: the game
rebuilds its snapshot after loading the saved simulation and resident chunks.

`WaterScene::looks` is an optical table indexed in body order, allowing
unchanged simulation body types and existing terrain/save data. Missing
entries use the original shader constants. The game owns its palette.
The island shares its value until resident bodies change, and both gameplay
and the new demo fixtures use the same pool/river palette.

Evidence: the unmodified renderer water fixture test passed before shader
edits. Afterward, all four committed water fixtures (lake, river, underwater,
coast) pass an additional exact-pixel assertion, beyond golden tolerance.
The streaming test compares all water body fields at every tick across
entry/removal, compares replay images, and compares encoded PNG bytes from
the saved river tick onward, with the render section round-tripped through
the save. A two-body test changes only one body's look and observes visible
pixel changes. An explicit-empty demo check distinguishes cleared water
from terrain sampling and its apron.

Visually inspected each new exact-water golden: sea, river, river-flow,
and all six updated island walk shots: 0000, 0240, 0420, 0540, 0780, 1200.
The river frames show the pattern moving with current. Existing island
walk screenshots are intentionally updated for exact water and its palette;
simulation behaviour and pinned dumps remain unchanged. No version change,
commit or reviewer was started, per the unattended builder contract.

`make build` passed. The first overlapping golden regeneration failed when
the build sweep removed the debug executable before its second launch;
rerunning `make -C games/demo water-goldens` sequentially passed (new
fixtures: 1 test; island walk and replay: 2 tests, 166.96 s). The island
dump has no diff. WPO verification passed with workspace lint, formatting
and Clippy checks and set status to review. Its output did not report
`make test`, so that command was also run explicitly: all workspace targets
and documentation tests passed, including every golden and pinned dump,
the new residency/replay/save test, and all four renderer water tests.
