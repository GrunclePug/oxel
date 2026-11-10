---
id: WP-0032
title: Build navigation meshes and find paths for characters
milestone: M4
lane: nav
status: todo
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
- [ ] Heightfield, filters and regions on a test level.
- [ ] Contours, polygons, detail mesh, tiles and links.
- [ ] Queries; images; determinism hash; timings.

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

## Review

## Try it

## Handoff
