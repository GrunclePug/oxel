---
id: WP-0024
title: Displace near geometry so edges and corners have real shape
milestone: M3
lane: look
status: todo
depends_on: [WP-0023]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
Where a wall turns a corner, meets the floor or ends at a doorway, and on rocks and boulders, the outline is the stones' real shape, not a straight line: near surfaces are displaced geometry built from the material's height map, with parallax (WP-0023) for the finer detail.

## Context
- The user wants a wall to "actually have depth and shape". Parallax can't change a silhouette; at 384x216 the outlines of walls, pillars, doorways and rocks are a large part of what reads as shape.
- **Approach:** at model build time (oxel-asset's mesh builder, SPEC 9.5 / 10), faces whose material has a height map and depth are subdivided to a target edge length and moved along their normal by the height, sampled at the vertex's uv. Seams where faces meet (box edges, the floor line) must not crack: displace along averaged normals at shared edges, or fade displacement to the base surface at edges, and test it. Generate LOD levels with coarser subdivision (fewer triangles, smaller amplitude) and let SPEC 7.9's LOD selection switch them; parallax covers the rest. wgpu has no tessellation shaders, and a build-time mesh keeps it deterministic and testable; a GPU compute path can come later if memory demands it.
- Physics colliders stay the base shape (a capsule walking on cobbles should not catch on them); say so in SPEC 5.9.
- Shadows: casters use full detail (SPEC 7.5), so displaced stones cast displaced shadows.
- Triangle budget: SPEC 2 says 100k visible; measure the gallery and the prototype chamber and update the budget if the RTX 4080 easily allows more (it does: report).
- Rocks: SPEC 9.5's generated `Rock` shape gets a material-driven displacement too, or a noise displacement, so boulders aren't smooth blobs.

## Deliverables
- Build-time displacement and LODs; crack-free seams; SPEC 5.9, 7.9, 9.5 updated; before/after sheets of corners, doorways, floor lines and boulders; triangle counts and frame cost.

## Steps
- [ ] Subdivide and displace in the mesh builder; seam handling with tests.
- [ ] LOD levels; shadows; sheets; budgets.

## Acceptance criteria
1. A unit test builds a displaced box and finds no gaps along its edges (every edge's vertices shared or coincident).
2. Sheets in `docs/look/` show a wall corner, a doorway and a boulder before and after: the outline follows the stones (described in the Handoff).
3. Triangle counts per LOD and frame times (lavapipe, RTX 4080) are in the Handoff; the headless budget holds.
4. Dumps unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
```

## Out of scope
- Terrain displacement (terrain WPs), runtime tessellation.

## Progress log

## Review

## Try it

## Handoff
