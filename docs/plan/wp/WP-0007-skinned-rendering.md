---
id: WP-0007
title: Render skinned bodies
milestone: M2
lane: m2
status: todo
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
- [ ] Add `Skinned` to the snapshot; give every existing `Instance` site `skinned: None`.
- [ ] Upload bodies and draw them skinned in the world and shadow passes.
- [ ] Sample poses at the render tick; pick levels by size.
- [ ] Render tests and goldens; look at every golden.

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

## Review

## Try it

## Handoff
