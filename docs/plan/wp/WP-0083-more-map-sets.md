---
id: WP-0083
title: Let a game use more than 64 material map sets
milestone: M4
lane: assets
status: done
depends_on: [WP-0024]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/**, crates/oxel-asset/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-tool/src/look.rs, SPEC.md, docs/**, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
A game with dozens of dressed characters, garments and buildings can load every material it authors. The map-set limit is high enough for a full town, and two materials whose maps are byte-identical share one layer instead of using two.

## Context
- `crates/oxel-asset/src/library.rs:80` sets `MAX_MAP_SETS = 64`, and asset validation rejects the 65th textured material with "a game may have at most 64 map sets" (around line 1160). The renderer builds one texture array with `depth_or_array_layers: layers` (`crates/oxel-render/src/look.rs:599`).
- A game hit the limit on 2026-11-13. It had 55 map sets before adding townsfolk. To fit five residents it made every resident share the player's skin, eye, brow, lash and shoe maps, deleting byte-identical copies by hand, and reached exactly 64. Its next feature (carried gear and clothing) then took it to about 70, and the build fails. Its residents have also lost their own skin tones, which the game wants back once the limit allows. Expect a town of a few dozen people plus gear, buildings and terrain to need well over 100 map sets.
- **The fix, two parts:**
  1. **Share identical maps.** When two materials' map files are byte-identical (all maps in the set), give them the same layer. Then a game doesn't have to delete copies by hand to fit, and the shared layer counts once.
  2. **Raise the limit.** wgpu's default `max_texture_array_layers` is 256, and lavapipe and the target GPUs allow at least that. Take the limit from what the device and memory budget allow, and say in the Handoff how much GPU memory 256 full map sets would cost at the current map resolutions. If 256 is too much memory for one array, split the sets across several arrays or reduce resolution for far detail; choose and say why. The error for going over the new limit stays as clear as today's, with its file and line.
- **Runs beside WP-0080** (look lane), which also changes `crates/oxel-asset/src/library.rs` (`build_base`) and `crates/oxel-render/src/renderer.rs` (shadow face signatures). Keep to the map-set code so the two merge cleanly.
- Keep deterministic layer order (the order materials are validated), so goldens don't change for a game under the old limit.

## Deliverables
- Shared layers for identical map sets and a higher (or device-derived) limit in `oxel-asset` and `oxel-render`, tests, and SPEC text for the new limit and the sharing rule. The demo keeps working unchanged.

## Steps
- [x] Deduplicate identical map sets onto one layer.
- [x] Raise the limit; size the renderer's map arrays to match.
- [x] Tests; SPEC; memory cost in the Handoff.

## Acceptance criteria
1. Unit test: two materials with byte-identical maps get the same layer, and a material with one differing map gets its own.
2. Unit test: a library with 200 distinct map sets validates, and one over the new limit fails with the file and line of the first material over it.
3. A render test draws a scene using a layer above 64 on the software adapter, and the material's texture appears (not a fallback colour).
4. The demo's goldens are unchanged.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
make lint
make test
make build
```

## Out of scope
- Texture streaming, virtual texturing, any game's content.

## Progress log
- 2026-11-13 19:45 [runner] round 1 started for builder code
- 2026-11-13 19:46 [builder gpt-sol-medium] Implemented source-byte sharing with depth-aware identity and a 256-layer budget; adding software render coverage and documentation next
- 2026-11-13 19:47 [builder gpt-sol-medium] Raised asset limit to 256 and checked actual device array limits before upload; existing uploads allocate exactly the loaded layer count
- 2026-11-13 19:47 [builder gpt-sol-medium] Added asset boundary and sharing tests, high-layer software render comparison, SPEC sharing rule and memory-budget handoff
- 2026-11-13 19:49 [builder gpt-sol-medium] Focused asset and software render tests passed and capture inspected. First verify process exited 143 without diagnostics; retrying required gate
- 2026-11-13 19:57 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:57 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 19:57 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 20:02 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 20:02 [runner] review 1 requested changes: R1-F1
- 2026-11-13 20:02 [runner] round 2 started for builder code
- 2026-11-13 20:02 [builder gpt-sol-medium] Updated shared-layer API documentation and calculated CPU staging and lavapipe memory costs. R1-F1 requires a refreshed session write contract despite the updated WP owns.
- 2026-11-13 20:03 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:03 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 20:03 [runner] round 2 started for builder code
- 2026-11-13 20:04 [builder gpt-sol-medium] Fixed R1-F1 by resolving slate displacement through sorted material IDs; added regression coverage using shared demo maps; clarified AssetSet map documentation. Running verification next.
- 2026-11-13 20:05 [builder gpt-sol-medium] Regression coverage and Handoff now document shared slate maps with authored 0.016 m displacement. Initial focused compilation exposed an Arc return type mismatch, corrected before verification completed.
- 2026-11-13 20:06 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:06 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 20:06 [runner] round 2 started for builder code
- 2026-11-13 20:06 [builder gpt-sol-medium] Resumed round 2 with slate material lookup fix and regression coverage present; running required verification gate
- 2026-11-13 20:10 [builder gpt-sol-medium] Verification failed: oxel-tool/src/look.rs:264 triggers clippy items_after_test_module under -D warnings. Status blocked because the session writable-path contract excludes this file even though current WP owns includes it. Refresh the session contract to permit the tool displacement fix and test-module relocation.
- 2026-11-13 20:11 [builder gpt-sol-medium] Verification exposed test module ordering lint; moved regression module to file end and rerunning gate for complete renderer diagnostics
- 2026-11-13 20:17 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:17 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 20:17 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 20:19 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 20:19 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 20:02)
RULING: the ledger has no open findings, so there is nothing to rule on.

FINDING R1-F1 BLOCKING crates/oxel-tool/src/look.rs:309
  Basis: I reproduced a defect on the real code path with the real data. I built a scratch test crate outside the repository: `cargo test --manifest-path <scratchpad>/repro/Cargo.toml --target-dir <scratchpad>/repro/target -- --nocapture`. It calls `AssetSet::build_with` from this WP with the demo's own `material/rock.ron` and `material/slate.ron` and the three `material/stone.*.png` files. These are the inputs `chamber_with(.., Some(true))` passes in `oxel look --displaced` (look.rs:257-283). It then runs the lookup from look.rs:306-317 copied word for word. Output: `maps: ["rock"]`, `slate lookup: None`, and the material layers are `0 depth Some(0.099999994)` (rock, displaced 2.5x) and `0 depth Some(0.016)` (slate, displaced 0.4x). Before this change `maps` held both `rock` and `slate`, so the lookup returned slate's 0.016 m displacement.
  Problem: In the demo, rock and slate point at the same stone base, surface and height files with `depth: 0.04`. The new sharing therefore puts slate on rock's layer and never adds a `MaterialMaps` named `slate` (library.rs:1196-1199). `oxel look --displaced` looks slate up by map name, which now fails, so the stone boxes take the `Some(true)` fallback: `Displacement::from_maps` at the full 0.04 m. Before, they used slate's authored `displace: 0.4`, which is 0.016 m. The displaced stone in the displaced sheets now sinks 2.5 times deeper than the material says, and slate.ron gives 1.6 cm as the depth that keeps the indoor shimmer target. `make test` cannot catch this because no test covers `run_displaced`.
  Fix: in look.rs, find slate's displacement through the material instead of the map's name. For example, take slate's `MaterialData` by its index in the sorted material names (`assets.materials` is in name order) and read its `surface.displacement`.

FINDING R1-F2 NON-BLOCKING crates/oxel-asset/src/library.rs:1044
  Basis: the docs are now stale, and the tool code above already relied on the old behaviour.
  Problem: `check_materials` still documents "the map sets (material array layers) in name order". With sharing, layers follow first occurrence and some materials get no map set of their own. Likewise `MaterialMaps::name` (pbr.rs:34, "Name, for errors") now names only the first material that uses a shared layer. SPEC records the new rule, but these two doc comments still describe the old one.
  Fix: update both doc comments. Say that a shared layer carries the first material's name, and that map sets can't be looked up by material name.

FINDING R1-F3 NON-BLOCKING docs/plan/wp/WP-0083-more-map-sets.md:114
  Basis: the Handoff claims the memory cost suits "the target desktop GPU and software adapter", but nothing measured it.
  Problem: the 805,305,600-byte GPU figure is correct: (4^10−1)/3 = 349,525 texels per layer × 9 bytes × 256 layers. But at 256 layers, `MaterialArray::build` (look.rs:546) holds the same roughly 768 MiB of CPU staging before upload. `AssetSet.maps` keeps about 10 bytes per texel at 512², around 640 MiB, for the life of the program. And lavapipe stores textures in host memory, so a software run at the limit needs roughly 2 GiB or more. The Handoff mentions none of this.
  Fix: add the CPU-side and lavapipe host-memory cost to the Handoff, or narrow the claim.

Where I found nothing:
* **Sharing logic:** the dedup key is base bytes, surface bytes, optional height bytes and depth bits. It is deterministic (BTreeMap over byte slices). It can't panic, because `self.binaries[...]` is only indexed after `load_maps` has found the same `material/{path}` keys. Displacement stays per material.
* **Over the limit:** the check is skipped only for sets that are already shared, and the error keeps the file and line.
* **Shaders:** the layer is a full `u32` vertex attribute, and `depths` is the runtime-sized `array<f32>` (world.wgsl:99), so no other 64-layer cap exists. The device check in `upload_array` is correct; `Gpu` asks for `Limits::default()`, which allows 256 layers.
* **Acceptance criteria 1–3:** genuinely met. The unit test covers byte-identical maps with different file names, one differing map, 200 and 256 sets, and the exact error at the 257th. The render test compares layers 65–67 against 0–2 exactly and checks more than 1000 colours. I looked at `target/map-layers.png`: textured floor, cubes and post, no magenta fallback.
* **Try it:** both commands exist and pass (asset test 0.04 s, render test 15.35 s).
* **Demo:** after the change, the demo's slate shares rock's layer, so every map set after slate moves down one layer. The contents are identical, so renders shouldn't change. I relied on the runner's passing `make test` for the goldens and did not re-run them.
* **Files:** no README or Cargo.lock changes.

`oxel look --displaced --out target/wp83-review` renders differently from the committed `docs/look/displaced-*.png`. That proves nothing, because many renderer commits landed after those sheets were made.

ORCHESTRATOR: add `crates/oxel-tool/src/look.rs` to WP-0083's `owns` so R1-F1 can be fixed. The problem comes from this WP's sharing, but the code that breaks is outside its current owns. An alternative is to change `oxel look` itself before this merges.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-13 20:19)
RULING R1-F1 RESOLVED: The builder logged an `outside-wp` veto, but then fixed the defect anyway. The WP now owns `crates/oxel-tool/src/look.rs`, so the veto has no ground and no longer matters.
- **The fix:** `chamber_with` now finds slate through `material_displacement` (look.rs:247-262 and look.rs:324). That function sorts the `material/<name>.ron` names in the sources and indexes `assets.materials` with them. This matches how `Library` stores materials: a `BTreeMap` keyed by the stem (library.rs:614-616), whose `valid_name` rejects `/`.
- **No index shift:** the body's materials (`woman_*`) don't overlap with rock, slate, brass or glow, so no source appears twice.
- **Test:** I ran `cargo test -p oxel-tool shared_slate_maps_keep_authored_displacement`. It reported `test look::tests::shared_slate_maps_keep_authored_displacement ... ok`. It uses the demo's real `slate.ron`, `rock.ron` and `stone.*.png`, checks that there is one shared map set, and reads slate's depth as 0.016 m.

FINDING R2-F1 NON-BLOCKING crates/oxel-tool/src/look.rs:892
  Basis: The code works today, but it relies on something this WP's new doc comment forbids. `AssetSet::maps` now says shared layers "cannot be looked up by material name" (library.rs:222-223).
  Problem: `demo_maps` still finds each map set with `m.name ... == *material` for slate, tiles, oak and iron. Their map files (stone, floor, wood, metal) are all different today, so each material gets its own set. If two of them ever pointed at identical files, the second one would become a share and `oxel look --demo` would fail with "no map set <name>".
  Fix: Resolve each set through the material, the way `material_displacement` does: take `assets.materials[i].surface.layer` and index `set.maps` with it.

FINDING R2-F2 NON-BLOCKING docs/plan/wp/WP-0083-more-map-sets.md:158
  Basis: The Try it text doesn't match its commands.
  Problem: It says "Both tests should pass", but the block lists three commands.
  Fix: Change "Both" to "All three".

Where I found nothing:
* **Try it:** all three commands exist and pass on this tree.
  * The asset test reported `1 passed` in 0.07 s.
  * The tool test reported `1 passed` in 0.30 s.
  * The render test `maps_above_layer_64_draw_their_texture` reported `1 passed` in 23.31 s.
* **Handoff (R1-F3):** it now gives CPU staging (~768 MiB), retained `AssetSet.maps` (~640 MiB) and lavapipe host memory (~2.1 GiB) as calculated figures, not measured ones. That matches my arithmetic from review 1.
* **Doc comments (R1-F2):** `AssetSet::maps`, `check_materials` and `MaterialMaps::name` now describe first-occurrence order and shared names.
* **Other lookups by map name:** the only one left is R2-F1. The lint fix moved the test module to the end of the file, and the runner's verify passed on this tree.
* **Files:** there are no README or Cargo.lock changes. The other changed lines are the same as in review 1, which found nothing in them.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-asset identical_map_files_share_layers_and_distinct_sets_reach_limit
cargo test -p oxel-render --test look maps_above_layer_64_draw_their_texture
cargo test -p oxel-tool shared_slate_maps_keep_authored_displacement
```

All three tests should pass. The render test writes `target/map-layers.png`: detailed floor, wooden cubes and a metal post sampled from layers 65–67, exactly matching layers 0–2.

The tool regression test checks that slate retains its authored 0.016 m displacement when it shares rock's map layer.

## Handoff

Map sets share layers by exact source bytes (base, surface, optional height) and height depth. Displacement scale and material flags remain per material. First occurrence determines layer order. The asset limit is 256 distinct sets; overflow retains material file:1:1 diagnostics. Renderer arrays already sized themselves to the loaded count; upload now checks the actual device layer limit and returns a format error instead of a wgpu validation failure.

The displaced look chamber resolves slate through its material ID rather than a shared map name, preserving its authored 0.016 m displacement. A regression test uses the demo rock and slate sources and their shared maps.

Memory budget: 512x512 plus all ten mip levels is 349,525 texels per layer. RGBA8 base + RGBA8 surface + R8 height consume 9 bytes per texel, or 805,305,600 bytes for 256 layers (767.9993 MiB), plus 1,024 bytes of depth storage. CPU upload staging adds about 768 MiB, and retained decoded AssetSet maps add about 640 MiB (10 bytes per base-level texel). Lavapipe stores GPU textures in host memory too, so a full-capacity software run needs roughly 2.1 GiB before other process allocations and driver overhead. These are calculated costs, not a measured full-capacity memory test. Retaining one array group avoids extra bindings and shader branching. Only loaded layers allocate memory. No streaming or resolution changes were introduced.

Coverage includes identical files with different names, one differing map, 200 and 256 distinct sets, first overflow at 257, and detailed software rendering at layers 65–67 compared exactly with layers 0–2. Existing committed demo goldens remain the pre-change reference and are not regenerated.
