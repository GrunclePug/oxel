---
id: WP-0032
title: Build navigation meshes and find paths for characters
milestone: M4
lane: nav
status: done
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-nav/**, docs/nav.md, docs/nav/**]
delegate: none
mode: single
skills: []
---

## Goal
A new crate, `oxel-nav`, builds a navigation mesh from a level's walkable geometry, for a character of a given radius, height, step and slope, and answers path queries along it, deterministically. Townspeople, creatures and enemies use it to walk around buildings, up stairs and slopes, and through doorways, and not into walls or water they can't cross.

## Context
- SPEC 13's M4 outline: "NPC AI and navmesh". Every planned game needs it: the first, an open-world RPG, has townspeople on schedules, creatures and bandits; later games have pedestrians and enemies. This WP is the navmesh and path queries only; behaviour, schedules and steering against other characters come later.
- **Input:** triangle soup in world space (f64 positions converted relative to a tile origin), as the game's colliders already have it (models' collision meshes, `oxel-physics`'s trimeshes, and later the terrain chunks' heights from `oxel-terrain`, read WP-0025's Handoff and `docs/terrain.md`). Keep the crate independent of physics and render: it takes triangles and area marks (walkable, water, a game-defined cost class), and returns a mesh.
- **Method:** the established Recast approach: voxelize into a heightfield of spans at a cell size (e.g. 0.2 to 0.3 m) and height (0.1 m), filter walkable spans (slope, step height, clearance for the character height, erode by radius), build regions (watershed or monotone), trace contours, build convex polygons, and a detail mesh for height accuracy. Tiled: the world is 64 m chunks (SPEC 4), so navmesh tiles align with chunks, are built per tile, and connect across tile edges; a tile rebuilds alone when its geometry changes. Off-mesh links (a ladder, a jump-down) as data, used by queries.
- **Queries:** nearest point on the mesh, A* over polygons with a deterministic tie-break (by polygon ID), a string-pulled path (funnel), raycast along the mesh, and random reachable points from a seeded RNG (for wandering).
- **Determinism:** same input gives the same mesh bytes on every machine (no `HashMap`, sorted traversal, f32/f64 arithmetic only, no transcendental std calls: use `libm` via `oxel_core::math`); a test hashes a built tile against a committed constant.
- **Look at it:** write top-down images of built meshes over their input geometry for a test level (rooms, a doorway, stairs, a ramp too steep to walk, a pillar, a pool), into `docs/nav/`, and judge them; describe them in the Handoff. Document the parameters in `docs/nav.md`. A SPEC section comes when a game first uses it.
- Speed: build time of a 64 m tile of town-like geometry, and of a 64 m terrain tile, in release; path query time for a 300 m path; in the Handoff.

## Deliverables
- `crates/oxel-nav`: voxelization, filtering, regions, contours, polygons, detail mesh, tiles and their connections, off-mesh links, queries; tests; `docs/nav.md`, `docs/nav/*.png`.

## Steps
- [x] Heightfield, filters and regions on a test level.
- [x] Contours, polygons, detail mesh, tiles and links.
- [x] Queries; images; determinism hash; timings.

## Acceptance criteria
1. On the test level, a path from one room to another goes through the doorway, climbs the stairs, avoids the too-steep ramp and the pool, and keeps the agent's radius from walls (tests check waypoints against the geometry).
2. A path across a tile edge is continuous; rebuilding one tile leaves its neighbours' bytes unchanged and still connected.
3. Built tiles hash to a committed constant across runs; random reachable points from the same seed are the same.
4. `docs/nav/` images and timings are in the Handoff.
5. `cargo clippy` with the workspace lints and `cargo test -p oxel-nav` pass.

## Verify
```
cargo test -p oxel-nav
```

## Out of scope
- Character behaviour, schedules, crowd avoidance, dynamic obstacles (doors opening), using it in a game.

## Progress log
- 2026-11-09 19:31 [runner] round 1 started for builder code-hard
- 2026-11-09 19:54 [builder claude-opus-medium] oxel-nav crate written end to end (heightfield, filters, compact, erode, monotone regions, contours, polymesh, detail, tiles, NavMesh, queries); compiles; first level path test fails because the doorway closes at 0.25 m cells; next switch default cell to 0.2 m with f64 cell boundaries, then the remaining tests, images, hash, timings
- 2026-11-09 19:55 [runner] builder session ran on claude-opus-medium
- 2026-11-09 19:55 [runner] builder session handed off (your context reached 180,232 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 19:55 [runner] round 1 started for builder code-hard
- 2026-11-09 20:05 [builder claude-opus-medium] All three steps done: cell 0.2 with f64 cell boundaries, closed-solid fill, criteria tests (9 pass), pinned hash, docs/nav images, timings, docs/nav.md, README; running verify
- 2026-11-09 20:05 [builder claude-opus-medium] steps 2 and 3 complete
- 2026-11-09 20:05 [builder claude-opus-medium] queries images hash timings complete
- 2026-11-09 20:05 [runner] builder session ran on claude-opus-medium
- 2026-11-09 20:05 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 20:13 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 20:13 [runner] review 1 requested changes: R1-F1
- 2026-11-09 20:13 [runner] round 2 started for builder code-hard
- 2026-11-09 20:13 [runner] continuing builder session 176337a0-40a9-4eec-8f55-62016c345912 on claude-opus-medium (130,717 tokens of context)
- 2026-11-09 20:14 [builder claude-opus-medium] Round 2: R1-F1 fixed by renaming agent fields; non-blocking F2 to F6 addressed: random_point_around doc and test, rebuild-near-edge, water-edge erosion and small-region notes in docs/nav.md, links prefer dry ground; tests 9 pass, hash unchanged
- 2026-11-09 20:14 [runner] builder session ran on claude-opus-medium
- 2026-11-09 20:14 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 20:15 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 20:15 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 20:13)
I found one blocking finding and five non-blocking ones. The code itself holds up: I found no reproducible defect on the real code path.

**What I checked**
- `cargo test -p oxel-nav`: 9 passed, 1 ignored.
- `cargo clippy -p oxel-nav --all-targets --locked -- -D warnings`: clean.
- Both Try it commands exist: `cargo test --release -p oxel-nav -- --ignored --list` lists `evidence::evidence`.
- The level path's waypoints, printed with `--nocapture`: through the door at z ≈ 63.15, along the stairs at z = 78.4, and onto the platform. The least clearance to the walls and pillar is 0.500 m.
- I looked at `level.png`, `level-rebuilt.png`, `town.png` and `terrain.png`. They match the Handoff.
- I compared the heightfield, filter, erosion, monotone region, contour, polygon-merge, A*, funnel and raycast code against Recast and Detour, and found no deviations that cause harm.
- Determinism: no hash-ordered collections, std transcendental calls or clock reads in the build or query code. The `Instant` use in the evidence test carries an `#[expect]`.
- `Cargo.lock` only adds `oxel-nav` with the dependencies its `Cargo.toml` names. The README adds only a feature bullet and a Navigation section.

**Not checked**
- Formatting: `cargo fmt --check` is not on the allowed command list.
- The timings: re-running the evidence test would rewrite the tracked PNGs.

FINDING R1-F1 BLOCKING crates/oxel-nav/src/lib.rs:140
  Basis: Project rule, CLAUDE.md "What Oxel is for": "The README, SPEC.md, code, comments and commits never mention agents or AI ("NPC AI" as a game system is fine)." The rule exempts only "NPC AI", not "agent". The word appears nowhere else in the repository outside wpo's files.
  Problem: The public `Config` fields are named `agent_radius`, `agent_height` and `agent_climb` (lib.rs:140-144, used in lib.rs:167-169, 201-202, 236-250, mesh.rs:82-83 and tests.rs). The comment at query.rs:549 says "agent's height", the error message at lib.rs:202 says "agent radius, height and climb", and docs/nav.md:68-70 documents the fields under those names.
  Fix: Rename the fields to `radius`, `height` and `climb` (or `character_*`), and say "character" in the comment, the error message and docs/nav.md. The field doc comments already say "Character radius".

FINDING R1-F2 NON-BLOCKING crates/oxel-nav/src/query.rs:660
  Basis: A documented claim that the code does not honour, and a test that asserts a property the function does not guarantee.
  Problem: The doc comment says `random_point_around` returns a point "without leaving a circle of `radius`". The code only limits which polygons are entered; the drawn point can lie anywhere in the chosen polygon. In `docs/nav/terrain.png` (radius 40 m, 8 px/m), the right-hand path ends at about px (511, 78), while the start is at about px (426, 432). That is about 45 m from the start. `tests.rs:346-351` asserts every point is within 30 m. This holds only because the test level's polygons are small; a level with large polygons near the edge of the circle would fail it.
  Fix: Either clip or redraw points that fall outside the circle, or document Detour's semantics (the visited polygons are limited, not the point) and drop the within-radius assertion.

FINDING R1-F3 NON-BLOCKING docs/nav.md:28
  Basis: Following this usage guidance would leave stale tiles.
  Problem: The docs say that when geometry in one chunk changes, you rebuild that tile alone. But each tile also voxelizes `border_cells` (about 1 m) of its neighbours' geometry (`geom.rs:86`). A change within about 1 m of a tile edge therefore also changes the neighbour's input. Example: a crate at x 64.2 to 65.0 is inside tile (1, z), but it erodes tile (0, z) near x = 64. If only (1, z) is rebuilt, (0, z) keeps walkable polygons that pass closer than the radius to the crate. The test's crate sits 4 m from any edge, so it never exercises this.
  Fix: Document that every tile whose area plus border the change reaches must be rebuilt. Optionally add a helper that lists those tiles for a changed box (as `Geometry::tiles` already does with padding).

FINDING R1-F4 NON-BLOCKING crates/oxel-nav/src/compact.rs:132
  Basis: Path quality next to water, which is part of criterion 1's scenario.
  Problem: Erosion only shrinks the walkable area away from unwalkable spans. The pool surface (0.3 m below the floor, within one step) is walkable water, so the floor is not eroded at its edge. With `Filter::walking()`, the level path turns at (59.80, 74.00), 0.2 m from the pool's corner at (60, 74), so a 0.4 m character's body hangs over the water. The test only checks that segments don't cross the pool shrunk by 0.05 m. This matches Recast's behaviour and the criterion's "avoids the pool" is met, but the docs don't mention it.
  Fix: Document that area borders are not eroded, or offer an option to erode walkable area against water for filters that exclude it.

FINDING R1-F5 NON-BLOCKING crates/oxel-nav/src/mesh.rs:219
  Basis: Off-mesh links can attach to an area the path filter later rejects.
  Problem: `resolve_links` attaches link ends with `Filter::all()`, so an end near a pool's edge can snap to a water polygon. A* then drops that step under `Filter::walking()` (query.rs:425), and the link is silently unusable for walkers even though floor lies within its radius.
  Fix: Prefer non-water polygons when attaching (for example, try `Filter::walking()` first and fall back to `Filter::all()`), or store both candidates.

FINDING R1-F6 NON-BLOCKING docs/nav.md:99
  Basis: The doc overstates what is dropped.
  Problem: The docs say "Regions smaller than `min_region_cells` are dropped." `filter_small` (compact.rs:348) drops only connected groups that also don't touch the tile border. A small island that straddles a tile edge is kept.
  Fix: Add "unless they reach the tile's border" to the docs and to `Config::min_region_cells`.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-09 20:15)
RULING R1-F1 RESOLVED: The fields are now `radius`, `height` and `climb` (`crates/oxel-nav/src/lib.rs:140-144`), and `docs/nav.md:73-75` lists them under those names. I searched `crates/oxel-nav/`, `docs/nav.md` and the README diff case-insensitively for `agent` and for `AI` as a whole word. Nothing matched except local variable names `ai` in `contour.rs`, which are not the word the rule means.

**What I checked this round**
- `cargo test -p oxel-nav`: 9 passed, 1 ignored (`evidence`).
- `cargo clippy -p oxel-nav --all-targets --locked -- -D warnings`: clean.
- **Round-2 changes:**
  - `random_point_around` (`query.rs:660-718`): its doc now gives Detour's meaning of the radius. The test (`tests.rs:346-354`) now asserts the property the code guarantees: the point's polygon comes within the radius, not the point.
  - `resolve_links` (`mesh.rs:217-243`): tries `Filter::walking()` first, then falls back to `Filter::all()`.
  - `docs/nav.md`: the notes on rebuilding near an edge (28-35), erosion at water edges (102-105) and small regions (77, 108-110) match `geom.rs:54-68`, `compact.rs` and `filter_small`.
- **Doc claims:**
  - "`libm` for the one cosine" is true. The only transcendental call is `oxel_core::libm::cosf` at `heightfield.rs:59`. The `sqrt` calls are correctly rounded and deterministic.
  - "`Geometry::tiles` ... lists the tiles to rebuild" holds: it pads by `border_cells`. Triangles that `tile_input` takes in its one extra cell fall outside the heightfield and are clipped away.
- **README:** only a feature bullet and a Navigation section about this crate, with the same command as Try it.
- **Cargo.lock:** only adds the `oxel-nav` entry. Its dependencies match `crates/oxel-nav/Cargo.toml`: `oxel-core`, `log` and `thiserror`, plus the dev-dependencies `oxel-terrain` and `png`.
- **Try it:** both commands exist. The `evidence` test is there and is ignored by default.
- **Not checked:** I did not run the evidence test, because it rewrites the tracked PNGs, so the timings are not re-measured. I did not run `cargo fmt --check` either; it is not on the allowed command list.

**Nothing found** in the determinism of the round-2 code: the link maps are `BTreeMap`, and A* and the random search break ties by `PolyRef`.

FINDING R2-F1 NON-BLOCKING crates/oxel-nav/src/tests.rs:338
  Basis: This is debugging code left in a test. It doesn't affect correctness, but it adds noise to the test file.
  Problem: When a corridor is incomplete, the test prints the polygon's `neis` and vertices with `eprintln!` just before the `assert!` on line 345 fails. The assert message already says which point was unreachable.
  Fix: Delete the `if !path.corridor.complete { ... }` block, or move its details into the assert message.

FINDING R2-F2 NON-BLOCKING crates/oxel-nav/Cargo.toml:16
  Basis: A consistency point. Every other dependency here uses `.workspace = true`.
  Problem: `oxel-terrain = { path = "../oxel-terrain" }` gives a path, while `oxel-core` uses the workspace entry.
  Fix: Use `oxel-terrain.workspace = true` if the root `[workspace.dependencies]` has an entry for it, or add one.

VERDICT: PASS

## Try it

```
cargo test -p oxel-nav
cargo test --release -p oxel-nav -- --ignored --nocapture evidence
```

The first runs the criteria tests (9 pass). The second rewrites `docs/nav/*.png` and prints build and query timings. Open `docs/nav/level.png`: the yellow path runs from the west room round the pillar, through the doorway, round the blue pool and up the stairs strip to the platform. The red ramp has no green mesh. `docs/nav/town.png` shows a path through the streets across four tiles (magenta lines).

## Handoff

**What was built.** `crates/oxel-nav` is a Recast-style tiled navmesh with Detour-style queries. The pipeline is heightfield, filters, compact, chamfer erosion, monotone regions, contours, convex polygons (up to 6 vertices) and a detail mesh. A `NavMesh` holds tiles and stores the cross-tile connections beside them, never inside them, so a neighbour's bytes never change when a tile is rebuilt. It also handles off-mesh links. The queries are nearest point, A* with a tie-break on `PolyRef`, the funnel, `path`, `raycast`, `random_point` and `random_point_around`. Parameters and method are in `docs/nav.md`, with a README section and a feature bullet.

**Decisions within the WP's freedom:**
- The default cell is 0.2 m. At 0.25 m, the test level's 1.4 m doorway eroded shut with a 0.4 m radius.
- Cell boundaries are computed in f64 as `tile_size / tile_cells`, so they land exactly on tile edges.
- Closed solids are filled: a downward-facing surface makes the column solid up to the next surface. Without this, plain Recast treated the inside of the closed platform box as walkable floor, and random points landed there. `docs/nav.md` notes that input should be closed or upward-only.
- Contours keep the vertices on tile borders, so portal edges match across tiles.

**Criteria and their tests** (all in `crates/oxel-nav/src/tests.rs`, `cargo test -p oxel-nav`: 9 passed, 1 ignored):
1. `level_path_uses_doorway_and_stairs_and_keeps_clear`:
   - The path crosses the dividing wall once, inside the door less the radius and under the lintel.
   - A segment crosses the stairs, and none crosses the ramp or the pool.
   - Least clearance to the walls and pillar is 0.500 m, against a 0.4 m radius.
   - Every waypoint is within 0.25 m of the ground (waypoints sit about 0.1 m above it: one voxel height).
   - Supporting tests: `raycast_stops_at_walls` and `nearest_avoids_water_ramp_and_walls` (water only with `Filter::all`, no mesh on the ramp or inside the closed platform).
2. Tile edges and rebuilds:
   - `path_across_tile_edge_is_continuous`: straight 2-waypoint paths over open floor span both tiles, the raycast along them is unblocked, consecutive corridor polygons are adjacent, and a diagonal path round the pool crosses the tile corner.
   - `rebuilding_one_tile_keeps_neighbours`: a crate is added in tile (1,1) and only that tile is rebuilt. Its bytes change, the neighbours' bytes stay the same, it equals a fresh build of the whole level, paths to every neighbour are still complete and keep 0.4 m from the crate, and the old mesh walked straight through the crate's spot.
3. Determinism:
   - `tiles_hash_to_pinned_constant`: two builds match byte for byte, and the combined hash of the four tiles equals the pinned 0x996a5f3da94e0176.
   - `random_points_are_seeded_and_reachable`: the same seed gives the same 40 points and another seed gives different ones. Every point lies on its polygon, uses an allowed area and has a complete path from START; the radius-limited points stay within 30 m.
   - `off_mesh_link_is_used`: a ladder gives `LinkStart(42)` and `LinkEnd(42)` waypoints and works in reverse. The path is under 20 m with the ladder against over 30 m without it, and excluding `Area::GAME` drops the link.
   - `config_validation`: six bad configs fail both `validate` and `build_tile`.
4. Images, from the ignored `evidence` test in `src/evidence.rs` (I looked at each one):
   - `level.png`: the doorway, the pillar outline, the pool as cyan water polygons, the stairs strip and the platform are meshed. The red ramp is not, and tile portal edges are magenta at x=64 and z=64.
   - `level-rebuilt.png`: the crate hole appears in tile (1,1) only. One path goes round the crate and one takes the ladder at x 83.4 to 84.6.
   - `town.png` (320 m) and `town-tile.png` (tile (2,2)): rooms connect through their doorways. Flat roofs also mesh as unreachable islands, which shows as lighter overlapping polygons inside the houses; that is a correct walkable surface, just unreachable.
   - `terrain.png`: small-world chunk (-10,16) with a river meshed as water and dry banks on either side. Its polygons are long fans, as expected from Recast on gentle terrain.

   Timings (release, this machine):

   | What | Time |
   |------|------|
   | Town tile (1630 input triangles, 477 polygons) | 24 to 30 ms |
   | Terrain tile, 1 m samples (10378 input triangles, 300 polygons) | 48 to 51 ms |
   | Whole 25-tile town | 0.61 to 0.68 s |
   | Town path, 311 m straight / 367 m walked, 74 polygons | 0.78 to 0.89 ms |
5. `cargo clippy -p oxel-nav --all-targets --locked -- -D warnings` is clean.

**Notes for later.**
- No SPEC section yet: that comes when a game first uses this.
- Off-mesh links are re-attached on every tile change, which is linear in the number of links.
- `oxel-terrain` is a dev-dependency only, for the evidence test.
