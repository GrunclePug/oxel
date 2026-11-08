---
id: WP-0007
title: Render skinned bodies
milestone: M2
lane: m2
status: done
depends_on: [WP-0006]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/determinism.rs, crates/oxel-render/**, crates/oxel-tool/src/preview.rs, crates/oxel-tool/src/hall.rs, crates/oxel-tool/examples/body_proto.rs, games/demo/src/lib.rs]
delegate: none
mode: single
skills: []
---

## Goal
The renderer draws skinned bodies (SPEC 5.15, M2 step 4): a snapshot instance can name a body and its animation state, and the renderer samples the pose with `oxel-anim`, skins the body on the GPU with smooth shading, casts its shadows, picks its detail level by size and interpolates its animation between snapshots, all through the existing pixel pipeline.

## Context
- SPEC 5.7 (snapshots, interpolation, `TELEPORTED`), 5.15 (state not poses; sampling in the renderer; three detail levels; first person comes later), 7.x (the passes: shadow, world, composite), 7.9 (mesh LOD by projected size with hysteresis; animation LOD bands are step 5, not this WP: sample every frame here).
- What exists: `oxel_asset::BodyData` (`body.rs`: per level positions, normals, joints, weights, triangles, a material per triangle; `inverse_bind` and `joints` by skeleton bone), `oxel_core::AnimState` (`anim_state.rs`), and `oxel-anim` (sample an `AnimState` at a fractional tick into a joint palette, f32 column-major).
- The snapshot needs to say which body to draw as well as how it moves: add `skinned: Option<Skinned>` to `Instance`, with `Skinned { body: BodyId, anim: AnimState }` (the SPEC's sketch calls it `anim`; its names may change, and the orchestrator syncs the sketch). `model` stays for static and rigid instances. Every place that builds an `Instance` is in `owns` and gets `skinned: None`.
- Interpolation: a skinned instance's position and rotation interpolate as today; its pose is sampled at the render tick (the previous snapshot's tick plus the frame's alpha), so motion is smooth between ticks. `TELEPORTED` still snaps.
- Bodies are smooth-shaded: their normals come from the export and are skinned with the vertices; the world shader already interpolates per-vertex normals. Static meshes' vertex format and shading must stay exactly as they are.
- The demo's body is `games/demo/assets/body/woman.glb` (12k / 6k / 3k triangles, 53 bones). Render tests can build it with `AssetSet::build_with` from the demo's files. Its animations come in step 6; tests here pose it with animations made in the test.

## Deliverables
- `Skinned` and `Instance.skinned` in oxel-core.
- Skinned bodies uploaded with their three levels; a joint palette per visible skinned instance per frame; GPU skinning in the world and shadow passes; level selection by projected size with the existing hysteresis.
- Render tests with goldens: the woman at rest; posed by a test animation (an arm raised, a knee bent) at two ticks; crossfading between two test clips; at three distances (showing the three levels); casting a shadow.

## Steps
- [x] Add `Skinned` to the snapshot; give every existing `Instance` site `skinned: None`.
- [x] Upload bodies and draw them skinned in the world and shadow passes.
- [x] Sample poses at the render tick; pick levels by size.
- [x] Render tests and goldens; look at every golden.

## Acceptance criteria
1. A snapshot with the woman at rest renders her standing correctly lit and shadowed; posed and crossfaded test animations move the right limbs the right way, as the goldens show.
2. The three distance goldens draw levels 0, 1 and 2 respectively, chosen by projected size with the existing hysteresis (a unit test pins the choice at the thresholds).
3. Between two snapshots, the pose is sampled at the render tick: a test with alpha 0.5 gives the pose halfway between the two ticks; `TELEPORTED` snaps position as before.
4. Every existing golden image and dump is unchanged; static meshes render bit-identically (same vertex format and shaders for them).
5. Two runs of each new render test produce identical images on lavapipe; `make lint` passes.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-core
cargo test -p oxel-tool
cargo build -p oxel-demo
```

## Out of scope
- Animation LOD bands (step 5); the demo's player as a body, its animations, previewing bodies (step 6); first-person arms and the viewmodel pass (step 7).
- Clothes, textures, hair.

## Progress log
- 2026-11-08 16:15 [runner] round 1 started for builder code-hard
- 2026-11-08 16:19 [builder claude-opus-medium] Skinned and Instance.skinned added; every Instance site gets skinned None; baseline demo tour shots captured in target/baseline-before; next: skinned upload and GPU skinning
- 2026-11-08 16:26 [builder claude-opus-medium] GPU skinning in world and shadow passes, body upload, pose sampling at Frame.sample_tick and body LOD selection are in and compile; tests/bodies.rs started, goldens not made yet; next: fix test facing and signs, finish tests, goldens, pins
- 2026-11-08 16:26 [runner] builder session ran on claude-opus-medium
- 2026-11-08 16:26 [runner] builder session handed off (your context reached 183,727 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-08 16:26 [runner] round 1 started for builder code-hard
- 2026-11-08 16:33 [builder claude-opus-medium] Steps 3 and 4 done: pose at render tick and LOD tests, eight body goldens made and viewed, demo tour byte identical to baseline, lint clean; running verify
- 2026-11-08 16:33 [builder claude-opus-medium] Goldens done
- 2026-11-08 16:34 [runner] builder session ran on claude-opus-medium
- 2026-11-08 16:34 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 16:36 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 16:36 [runner] review 1 requested changes: R1-F1
- 2026-11-08 16:36 [runner] round 2 started for builder code-hard
- 2026-11-08 16:36 [runner] continuing builder session 42e103a4-875b-4286-bc5e-735060797601 on claude-opus-medium (65,594 tokens of context)
- 2026-11-08 16:38 [builder claude-opus-medium] R1-F1 fixed; also R1-F2: body-shadow golden is now the SHADOW_ONLY frame, R1-F3: BODY_COLOR blue 0.144; other goldens unchanged
- 2026-11-08 16:40 [runner] builder session ran on claude-opus-medium
- 2026-11-08 16:40 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 16:41 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 16:41 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 16:36)
I found one blocking problem: the second command in the WP's `## Try it` section doesn't run. Everything else checks out.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0007-skinned-rendering.md:74
  Basis: a Try it command that fails: `cargo test -p oxel-render --lib body_lod_selection_at_thresholds static_pipeline_is_unchanged sample_tick` exits with `error: unexpected argument 'static_pipeline_is_unchanged' found` / `Usage: cargo test [OPTIONS] [TESTNAME] [-- [ARGS]...]`.
  Problem: `cargo test` takes only one test name before `--`, so the command runs no tests. With the names after `--` it works: `cargo test -p oxel-render --lib -- body_lod_selection_at_thresholds static_pipeline_is_unchanged sample_tick` passed 3 of 3 when I ran it.
  Fix: Put `--` before the three test names in the Try it command.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/tests/bodies.rs:263
  Basis: the test adds a golden that covers nothing new. Criterion 1 asks for a shadow golden.
  Problem: `body-shadow` renders the same snapshot as `body-raise-40`: tick 40, `RAISE_ID`, `CASTS_SHADOW`, `NEAR`. The two PNGs look identical. The shadow is really checked by the darker/lighter pixel counts in the test, and the extra golden only adds upkeep.
  Fix: Give `body-shadow` a scene of its own, such as the rest pose with the light lower or to the side, or a `SHADOW_ONLY` frame. Or drop it and rely on the pixel-count checks.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:179
  Basis: the comment says the constant is the linear value of `skin_2`, #b8876a, but the blue channel doesn't match.
  Problem: sRGB 0x6a (106) is about 0.1441 in linear terms, not 0.147. Red (0.479) and green (0.242) are correct. The palette snap hides the difference in the goldens, so this is cosmetic.
  Fix: Change blue to 0.144, or compute the value with `oxel_asset`'s `srgb_to_linear`.

What I checked and found correct:
- **Static path (criterion 4):** `world.wgsl` and `shadow.wgsl` are unchanged against c611d47. The static layouts use the same bindings as before, and `params.z` was 0 and is still 0 for models. `target/baseline-before` and `target/baseline-after` are identical (`git diff --no-index --stat` printed nothing). No existing golden changed (`git status` shows only new files).
- **Skinning:** the `GpuSkinVertex` offsets and its 60-byte size match the attribute offsets (0, 12, 24, 36, 44). `oxel_anim::palette` returns one matrix per skeleton bone, which matches how vertices index joints.
- **Shading and shadows:** `world_skin.wgsl` sets `out.flags` from `inst.params.x`, as `vs_main` does. Each body's shadow cache key includes its pose and is kept separate from model IDs by bit 63. The `fade` and `SHADOW_ONLY` handling matches the model path.
- **Render tick (criterion 3):** `sample_tick` gives the earlier tick plus alpha, and exactly the later tick at alpha 1. A teleport snaps the position.
- **Detail levels (criterion 2):** the unit test pins the 90 / 40 / 1 px thresholds and the 15% hysteresis.
- **Goldens:** I looked at them. In `raise-40` her left arm goes overhead and her right thigh lifts with the knee bent. The crossfade shows both arms and both legs halfway. The far golden is level 2, and the shadow falls away from the light, which is in front of her and to her right.
- **Handoff claims:** `AssetSet` really has no material data. `Cargo.lock` changes only because of the new `oxel-anim` dependency in `oxel-render/Cargo.toml`. README and spec files are unchanged.

ORCHESTRATOR: SPEC.md:251 still describes `Instance` with `pub anim: Option<AnimState>`. The code now uses `skinned: Option<Skinned { body, anim }>`, so the SPEC sketch needs updating, as the WP's Context says.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-08 16:41)
**Review 2 of WP-0007: passes.** The one blocking finding from review 1 is fixed, and I found nothing new that blocks.

RULING R1-F1 RESOLVED: The Try it command now puts `--` before the test names: `cargo test -p oxel-render --lib -- body_lod_selection_at_thresholds static_pipeline_is_unchanged sample_tick`. I ran it and all 3 tests passed (`frame::tests::sample_tick_is_the_render_tick`, `renderer::tests::static_pipeline_is_unchanged`, `renderer::tests::body_lod_selection_at_thresholds`). The first Try it command, `cargo test -p oxel-render --test bodies`, passed 6 of 6 when I ran it.

I found no new findings, blocking or otherwise. Here is what I checked:
- **Earlier non-blocking fixes:**
  - `BODY_COLOR` is now `[0.479, 0.242, 0.144]` (`crates/oxel-render/src/renderer.rs:179`), the linear value of #b8876a.
  - `body-shadow` now renders a `SHADOW_ONLY` frame. In the golden, only her shadow is on the floor and no body is drawn, so it no longer repeats `body-raise-40`.
  - The test checks `darker > 200` and `lighter == 0` against a floor-only render.
- **Instance sites:** I searched every `*.rs` file for `Instance {`. Every place that builds one (demo, oxel-tool, oxel-core tests, oxel-render source and tests) sets `skinned`, so the other crates' tests, which the Verify block doesn't build, will still compile. `anim_state.rs:54` is `AnimState`'s own `fade` field, not an `Instance`.
- **Body path compared with the model path** (`renderer.rs:677-767` against `769-830`):
  - Fully faded bodies (`fade >= 16`) and `SHADOW_ONLY` bodies are skipped the same way models are.
  - Bodies use the same culling below 1 px and the same projected-size formula.
  - `select_lod` with `lod_state` gives bodies the same hysteresis.
  - Shadows cast at full detail and use the same light-reach test.
  - The shadow signature adds the pose and a body ID with bit 63 set. A body is only posed when a pass draws it.
  - The model path has no frustum culling either, so leaving it out for bodies is consistent with what exists.
- **Render tick** (`frame.rs:58-67`): `sample_tick` is exactly `to` at alpha 1 and `from + (to - from) * alpha` otherwise, and alpha is clamped first. This matches criterion 3, and the test at alpha 0.5 compared against a half-speed clip at tick 21 checks it on the real GPU path.
- **Spec conformance:**
  - SPEC 7.4 and 7.9 (bounding sphere centred on its box, 15% hysteresis, levels at 90 / 40 / 1 px from the body file) match `pack_bodies` and `body_lod_selection_at_thresholds`.
  - SPEC 5.15 (state in the snapshot, sampled in the renderer, one palette per character, four weights) matches.
  - Animation LOD bands are correctly left to step 5.
- **Lint:** `make lint` is clean.
- **Static path and goldens:** `git status` shows only new golden files and no modified ones, so criterion 4's claim of unchanged goldens holds. `static_pipeline_is_unchanged` passes.

ORCHESTRATOR: `SPEC.md:251` still sketches `Instance` with `pub anim: Option<AnimState>`. The code now has `skinned: Option<Skinned { body, anim }>`, so the sketch needs syncing, as the WP's Context says.

VERDICT: PASS

## Try it
```
cargo test -p oxel-render --test bodies
cargo test -p oxel-render --lib -- body_lod_selection_at_thresholds static_pipeline_is_unchanged sample_tick
```
Then open the goldens in `crates/oxel-render/tests/golden/body-*.png`: `body-rest` (A-pose, lit and shadowed), `body-raise-20` and `body-raise-40` (her left arm rising overhead, right thigh lifting with the knee bent back), `body-crossfade` (halfway between that and its mirror: both arms half up, both knees half bent), `body-near`, `body-mid`, `body-far` (levels 0, 1, 2) and `body-shadow`.

## Handoff
- Done: `Skinned { body, anim }` and `Instance.skinned`; bodies are uploaded with all three levels in their own vertex format (`GpuSkinVertex`). Each visible skinned instance gets a joint palette per frame, posed with `oxel-anim` at `Frame::sample_tick`. GPU skinning runs in the world pass and the shadow pass (`skin.wgsl` + `world_skin.wgsl` / `shadow_skin.wgsl`, concatenated after the unchanged `world.wgsl` / `shadow.wgsl`). Levels are picked by projected size through the existing `select_lod` hysteresis, and `Renderer::lod_level` reports the level drawn.
- Criterion 1: `woman_at_rest`, `woman_posed_at_two_ticks`, `woman_crossfading`, `woman_casts_a_shadow` (goldens viewed; the shadow test also checks that only darkening appears, and that `SHADOW_ONLY` still casts).
- Criterion 2: `woman_at_three_distances` asserts levels 0/1/2 at 2.6, 6 and 12 m; `renderer::tests::body_lod_selection_at_thresholds` pins 90/40/1 px and the 15% hysteresis.
- Criterion 3: `pose_is_sampled_at_the_render_tick` (ticks 10 to 11 at alpha 0.5 equals a half-speed clip seen exactly at tick 21, and differs from both ticks); `frame::tests::sample_tick_is_the_render_tick` and `skinned_instances_interpolate_and_snap` (TELEPORTED snaps).
- Criterion 4: `make golden` changed no existing golden (git status shows only new files). The demo tour (`--shots 0,120,200,349,400,539,600 --dumps 600`, tour.input.ron) rendered with the code from before this WP into target/baseline-before, and with this WP into target/baseline-after: `git diff --no-index` reports no difference in any PNG, state-000600.ron or run.txt. `static_pipeline_is_unchanged` pins the hashes of world.wgsl and shadow.wgsl as they were before this WP (git diff shows them untouched) and the 76-byte static vertex.
- Criterion 5: each golden test renders twice in fresh renderers and asserts the images are equal; `make lint` is clean.
- Gap: `AssetSet` carries no material data, so a body's per-triangle `MaterialId` can't be resolved yet; bodies draw in one constant skin tone (`BODY_COLOR`). Resolving it needs oxel-asset to expose materials (not owned here; textures and clothes are out of scope).
- Note: the bounding sphere comes from the rest pose, so a raised arm can reach past it; this only affects the size cull and shadow reach.
