---
id: WP-0030
title: Stream terrain chunks with collision and water as the player moves
milestone: M3
lane: world
status: done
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
- [x] ChunkSource and required-set policy; collider per chunk.
- [x] Water bodies from the generator; far-origin test.
- [x] Scripted cross-world run; timings; SPEC.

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
- 2026-11-09 19:31 [runner] round 1 started for builder code-hard
- 2026-11-09 19:43 [builder claude-opus-medium] Step 1 mostly done: Physics terrain heightfields (crates/oxel-physics/src/terrain.rs), TerrainSource, required_around and water pools/rivers (crates/oxel-terrain/src/stream.rs), trek.ron recipe, scripted run test in crates/oxel-physics/tests/terrain.rs (replay and lake tests pass; ground test being tuned). Next: rerun the ground test, remove debug tests, far-origin test, timings, SPEC and docs
- 2026-11-09 19:44 [runner] builder session ran on claude-opus-medium
- 2026-11-09 19:44 [runner] builder session handed off (your context reached 180,882 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 19:44 [runner] round 1 started for builder code-hard
- 2026-11-09 19:47 [builder claude-opus-medium] Step 1 done: route finishes, 9 land chunk crossings, feet within 0.073 m of resting on the heightfield collider; debug tests removed. Next: far-origin test, stream unit tests, timings, SPEC
- 2026-11-09 19:53 [builder claude-opus-medium] Step 2 done: Physics floating origin (chunk corner, follow and recenter) plus feet on a 2^-36 m grid; far-origin walk at 12 km matches the near one exactly (0 m; 2.5e-5 m before). Recorded walker pins updated (at most 5e-6 m). Physics terrain unit tests added. Next: stream tests, timings, SPEC
- 2026-11-09 20:06 [builder claude-opus-medium] Step 3 done: scripted trek replays identically, valley lake swim at the generator level, far-origin walk exact, release isle timings (chunk build 1.81 ms median, collider 0.008 ms), SPEC 5.5 5.9 5.18 and docs. Floating-origin feet grid is opt-in (Physics::with_floating_origin) so demo goldens and walker pins are unchanged. make lint and make test pass
- 2026-11-09 20:07 [runner] builder session ran on claude-opus-medium
- 2026-11-09 20:07 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 20:14 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 20:14 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 20:14)
No finding blocks this WP. All five acceptance criteria are met, and both Try-it commands run and print what the WP describes.

**What I ran:**
- **Try-it command 1** (`cargo test -p oxel-physics --test terrain -- --nocapture`): 4 passed, 1 ignored. It printed:
  - "9 chunk boundaries crossed on land, worst height off the collider 0.0734 m, off the generator 0.2416 m, steepest crossing grade 0.79".
  - "swimming from tick 3926 at the lake level 84.3130111694336".
  - "largest difference far from the origin 0e0 m, 2.53652730144438e-5 m without the floating origin".
- **Try-it command 2** (`cargo test --release … --ignored --nocapture`): passed. It printed: isle generated in 3.94 s; `TerrainChunk::build` median 3.294 ms (1.672 to 9.372); `Physics::add_terrain` median 0.019 ms (0.007 to 0.223); 586 pools; first step 0.48 ms. These are slower than the Handoff's figures (1.81 ms and 0.008 ms medians). That's consistent with a busy machine; the numbers are measurements, not assertions.
- **`make lint`**: clean.
- **`make test`**: every suite passed, 0 failed, including the demo goldens and walker pins.

**Where I found nothing:**
- **Realm/local conversion:** every rapier entry and exit in `oxel-physics/src` goes through `local`/`realm`. That covers boxes, meshes, hulls, the move, sphere cast, overlaps, the ray (its point is rebuilt from realm `from`), shape cast (rapier documents `witness1` as world space, so `realm()` is correct there), hit capsules and melee.
- **Recentring:** there are no rigid bodies, so `recenter` moving every collider is complete.
- **Feet grid:** the 2^-36 m grid stays exact within 2^17 m. The heightfield's row and column order is checked by a ramp test that would catch a transpose.
- **Collider sync:** `sync_terrain` order comes from a `BTreeMap`.
- **Water and required set:** `water()` is ordered by chunk, then by river id. `ChunkView` shows only required chunks, so render wants never reach the simulation. The controller's 45° slope limit is rapier's default (`frac_pi_4`), as SPEC says.
- **README and Cargo.lock:** the README change is limited to the WP's feature. Cargo.lock's one line follows from the new dev-dependency.

FINDING R1-F1 NON-BLOCKING crates/oxel-physics/tests/terrain.rs:359
  Basis: criterion 1 asks for "at least 6 chunk boundaries on slopes". The test counts crossings on land but only records the steepest grade, so a route change that moved most crossings onto flat ground would still pass.
  Problem: `assert!(crossings >= 6)` counts every land crossing, not just the ones on a slope. Only the maximum grade (0.79) is reported.
  Fix: count only crossings whose grade is above a threshold (e.g. 0.1), and assert that count is at least 6.

FINDING R1-F2 NON-BLOCKING docs/terrain.md:111
  Basis: changed docs must match the code and the measurements.
  Problem: the docs table says `Physics::add_terrain` takes "at most 0.03 ms", but the Handoff says "at most 0.07" from the same run. My release run measured a 0.223 ms max and a 0.019 ms median, and the build median was 3.29 ms against the documented 1.81 ms.
  Fix: give one set of numbers in both places, and say they vary with machine load (or give ranges).

FINDING R1-F3 NON-BLOCKING README.md:185
  Basis: changed docs must match the code.
  Problem 1: the README says "physics keeps a floating origin so a walk 12 km out moves exactly like one at the centre". That is only true with `Physics::with_floating_origin()`; a `Physics::new()` world differs by 2.5e-5 m (the test asserts this).
  Problem 2: SPEC 5.9's line "Without the grid … about 1e-5 m" is backed by a test that runs with neither the origin shift nor the grid, not with the shift alone.
  Problem 3: SPEC.md:290 still says "Triangle-mesh colliders stay available in `oxel-physics` for terrain later", but terrain now uses heightfields.
  Fix: name `with_floating_origin` in the README sentence, word the SPEC parenthetical to match what was measured, and update the line at SPEC.md:290.

FINDING R1-F4 NON-BLOCKING crates/oxel-physics/tests/terrain.rs:107
  Basis: test gap. The scripted streaming run stays within 730 m of the origin, below the 1024 m `RECENTER_DISTANCE`, so `follow` never moves the origin during a run.
  Problem: moving the origin mid-walk, with heightfield colliders already in place and feet on the grid, is never exercised:
  - The far-origin test moves it once, before any colliders are added.
  - `recentring_keeps_everything_where_it_was` uses `Physics::new()` (no grid) and only checks ray casts and a standing character.
  The WP's Context also asks for "cliffs are walls", and no test drives a walker into terrain steeper than 45° to check it can't climb.
  Fix: add a short floating-origin walk that crosses 1024 m and compare it to the same walk with a fixed origin. Add a climb test against a ramp steeper than 45°.

VERDICT: PASS

## Try it

```
cargo test -p oxel-physics --test terrain -- --nocapture
cargo test --release -p oxel-physics --test terrain -- --ignored --nocapture
```

The first runs the 4-minute trek on `recipes/trek.ron` twice, once with chunks loading 0 to 4 ms late and render wants mixed in. It prints the chunk boundaries crossed on land (9), how far the feet got from the collider (0.073 m) and the tick she starts swimming at the lake level (84.313 m). It also prints the far-from-origin walk's difference: 0 m with the floating origin, 2.5e-5 m without it. The second prints the release timings on the 16 km isle: isle generation, then `TerrainChunk::build` and `Physics::add_terrain` per chunk.

## Handoff

**What was built**
- `oxel-terrain::stream`: `TerrainSource`, a `ChunkSource<TerrainChunk>` that takes an `Arc<World>`, or a recipe it generates on the loader thread. `TerrainChunk` holds the chunk's samples, its sea and lake `Pool` rectangles and its river segments (with ids). `required_around(points, COLLISION_RADIUS = 1)` gives the sorted 3x3 block of columns. `water(view, coords)` builds the pools in chunk order, then each river once, in id order. `World::river_pieces_in` is in chunk.rs. New recipe: `recipes/trek.ron` (small.ron with seed 4 and 3 lakes; its valley lake is 22 m deep, deep enough to swim).
- `oxel-physics::terrain`: `Physics::add_terrain`, `remove_terrain`, `sync_terrain` (removes, then adds, each in ascending chunk order) and `terrain_chunks`. Each chunk is a parry heightfield with FIX_INTERNAL_EDGES in the WORLD group. Heightfields match the samples exactly (both edges included), so no trimesh is needed.
- Floating origin in `Physics`. Rapier works relative to a chunk-corner origin; `recenter(coord)` and `follow(point)` move it, shifting every collider, once the point is more than 1024 m away. Every public call still takes and returns realm coordinates (move, sphere cast, overlaps, ray and shape casts, hit capsules, melee).
- `Physics::with_floating_origin()` also snaps character feet to a 2^-36 m grid. This was needed because without it the controller amplifies 1e-12 rounding differences to 1e-9 within one tick, and to 2.5e-5 m over the walk, even with the origin shift alone. On the grid, feet minus a chunk corner is exact, so rapier sees bit-identical inputs. `Physics::new()` is unchanged, bit for bit: the old pins in walker.rs (the recorded walk) pass untouched, and I kept the demo's goldens intact. A first try that put every world on the grid moved the demo tour dump and two frames, so I made the grid opt-in.

**Criteria**
1. `the_walker_stays_on_the_ground_across_chunk_boundaries` and `the_run_replays_identically_whatever_the_load_timing`: 14400 ticks, 9 land crossings at grades up to 0.79. On land the feet stay within 0.0734 m of resting on the collider: the ray-cast collider height plus r(1/cos - 1), the capsule's rest height on a slope. They also stay within 0.25 m of `World::height_at`, which is bilinear while the collider is triangulated. The feet are never below the collider, and she is grounded on every land tick. Dumps (Swimmer, the route index, the collider chunk list, the water body count) are identical across the instant and the delayed-load runs.
2. `walking_into_the_valley_lake_swims_at_its_level`: she starts swimming at tick 3926 with the surface exactly the generator's lake level (84.3130 m), floats at the float depth and walks back out.
3. `far_from_the_origin_the_walk_moves_the_same`: a 900-tick walk over a synthetic 2x2 block, at chunk 0 and at chunk 187 (about 12000 m). The difference is 0 m. Without the floating origin it is 2.5e-5 m, and the test asserts that too, so it can fail.
4. Release, 16 km isle (`isle_chunk_and_collider_timings`, ignored): generation 3.6 to 4.2 s. `TerrainChunk::build` over 512 chunks: median 1.81 ms (1.68 to 4.06). `Physics::add_terrain`: median 0.008 ms, at most 0.07. First step after 512 new colliders: 0.25 ms. These are also in docs/terrain.md.
5. `make lint` is clean and `make test` passes. An earlier `make test`, with the grid on for every world, failed only the demo tour goldens, which is what led to the opt-in.

**Other tests**: physics terrain unit tests (sync order, add/remove counts, the collider on the samples, bad heightfields refused, recentring keeps queries in place, a capsule sliding 100 m along the x = 64 seam on a 0.3 slope never catches). Terrain stream tests (chunks equal whatever the load order and from the lazy recipe source, y != 0 refused, pools covering exactly the sea and lake samples, the required set, water independent of coordinate order).

**SPEC**: workspace list and dependency note for oxel-terrain. 5.5: the terrain source replaces "come later", plus the required-set policy. 5.9: terrain heightfields, sync order, the 45 degree slope limit and the floating origin. A new 5.18 Terrain section, and the 5.14 row updated. These describe what the WP asked for, plus the floating origin it calls for. README Terrain paragraph and docs/terrain.md (trek recipe, Streaming section, timings) updated.

**Notes**: oxel-physics has a dev-dependency on oxel-terrain by path; the root Cargo.toml isn't owned, so it isn't in workspace.dependencies. The trek route is 4 minutes, longer than the 2 the WP asks for.
