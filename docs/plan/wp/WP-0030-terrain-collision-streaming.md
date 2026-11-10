---
id: WP-0030
title: Stream terrain chunks with collision and water as the player moves
milestone: M3
lane: world
status: todo
depends_on: [WP-0025, WP-0029]
builder: code-hard
reviewer: review
owns: [crates/oxel-terrain/**, crates/oxel-physics/**, crates/oxel-core/src/chunk.rs, crates/oxel-core/src/water.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, SPEC.md, docs/terrain.md, docs/terrain/**]
delegate: none
mode: single
skills: []
---

## Goal
A character can walk, run, swim and dive across a whole generated world: terrain chunks around her are generated on demand, become heightfield colliders and water bodies as she approaches and are dropped behind her, deterministically, with no seams to trip on at chunk edges.

## Context
- WP-0025 (read its Handoff and `docs/terrain.md`) generates the world and samples 64 m chunks (heights, normals, masks, lakes, rivers, sea). WP-0029 (read its Handoff) added water bodies and swimming (`oxel_core::water`). SPEC 5.5 streaming: `ChunkSource`, `Chunks::require` (blocks; the simulation's set) and `want` (render-only), and the determinism rule: "a tick doesn't run until every chunk it requires is resident". SPEC 5.5 also says "Procedural sources for terrain come later": this is it.
- **Terrain source:** a `ChunkSource` that samples terrain chunks from a generated `World` (generation can run on the loader thread; per-chunk sampling must be fast: measure). The simulation requires the chunks within a collision radius of each active character (e.g. the 3x3 or 5x5 around them), and the source's output must be identical whatever order chunks load in.
- **Collision:** each resident chunk becomes a rapier heightfield collider (or a trimesh if heightfields can't match exactly; say), in the WORLD group (WP-0027's groups), added and removed as chunks come and go, in a deterministic order (by chunk coordinate). Edges must be continuous: a capsule sliding along a chunk boundary never catches or falls through. Steep slopes: the walker's max slope applies; cliffs are walls.
- **Water:** lakes, river segments and the sea from the generator become `Water` bodies for resident chunks (WP-0029's `WaterBody`); the walker swims in the generated lake and the sea.
- **Floating origin:** positions are f64 (SPEC 4); the physics world must stay precise many kilometres from the origin: test a walk at (12000, h, 12000) against one near the origin for identical relative motion. If rapier's f64 build makes this automatic, show it with the test.
- **Determinism:** a scripted 2-minute run across several chunk boundaries, into a lake and back out, replays to identical dumps; required chunks never depend on load timing.
- Tests use a small recipe (e.g. 2 km world) so they're fast; a release-mode measurement on the 16 km recipe for chunk sampling time and collider build time goes in the Handoff.

## Deliverables
- Terrain `ChunkSource`; heightfield colliders added and removed deterministically; generated water bodies; far-from-origin precision; SPEC 5.5, 5.9 and a terrain section; tests.

## Steps
- [ ] ChunkSource and required-set policy; collider per chunk.
- [ ] Water bodies from the generator; far-origin test.
- [ ] Scripted cross-world run; timings; SPEC.

## Acceptance criteria
1. A scripted walker run crossing at least 6 chunk boundaries on slopes stays on the ground (no fall-through, no snag: the vertical position always within a small tolerance of the terrain height under it) and replays to identical dumps across two runs.
2. Walking into a generated lake switches to swimming at the generator's lake surface height.
3. The far-from-origin test gives the same relative motion (to 1e-9 m) as near the origin.
4. Chunk sampling and collider build times (release, 16 km recipe) in the Handoff.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-terrain
cargo test -p oxel-physics
cargo test -p oxel-core
```

## Out of scope
- Rendering terrain (next WP), foliage, roads, placing towns.

## Progress log

## Review

## Try it

## Handoff
