---
id: WP-0036
title: Place settlement sites and route roads across generated terrain
milestone: M3
lane: world
status: todo
depends_on: [WP-0030]
builder: code-hard
reviewer: review
owns: [crates/oxel-terrain/**, docs/terrain.md, docs/terrain/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
A generated world has places for people: settlement sites chosen where real towns would grow (sheltered coast, river crossings, fertile valleys, mountain passes), flattened building pads, and roads and paths that connect them along believable routes (following valleys, switchbacking up slopes, bridging rivers), all from the recipe and seed, deterministic.

## Context
- WP-0025 and WP-0030 (read both Handoffs, `docs/terrain.md`, SPEC 5.19) generate and stream terrain with water. Open-world games put cities, towns, villages, farms and camps on it, joined by roads: the first game (an exploration RPG) needs a port city, towns and villages; a Wildlands-like or GTA-like wants the same with different density.
- **Sites:** a recipe section lists settlement kinds with counts and preferences (size, wanting coast or river, max slope, min spacing, height range); a scored placement (flatness over the footprint, water access, distance to others, region) picks sites deterministically. A recipe can also pin a site by hand (position and kind), which is how a game places its story towns. Each site gets a footprint polygon and a terrain blend: heights eased to a gently graded platform (not a flat disc: WP-0025's review showed that reads as pasted), with the blend written into the global grid before chunk sampling so collision and rendering agree.
- **Roads:** a road graph (e.g. a minimum spanning tree plus a few extra edges for loops, main roads between big sites, paths to small ones) routed by A* over a cost grid (slope penalty growing steeply above a grade, water crossings costly except at narrow points where a bridge is marked, cliffs forbidden), then smoothed into splines; road beds cut and filled into the terrain with banked shoulders; a road mask channel per chunk sample (road surface, verge) for materials; bridges as data (endpoints, deck height) for a later model step.
- **Outputs:** sites (kind, centre, footprint, platform height), road splines with widths and kinds, bridges, the masks; all available per chunk for streaming, and in the maps.
- **Look at it:** relief maps with roads and sites drawn over them in `docs/terrain/`, plus close-up height previews of a town platform and a switchback; judge them against real terrain (roads hug contours, no roads straight up slopes, towns not on cliffs).
- Determinism and seams as WP-0025: hashes, chunk edge equality, thread-count independence.

## Deliverables
- Site placement with hand pins; platform blending; road routing, smoothing, beds, masks, bridges; maps; docs and SPEC 5.19.

## Steps
- [ ] Recipe section and site scoring; platforms blended into the grid.
- [ ] Road graph, routing and smoothing; beds and masks; bridges.
- [ ] Maps and close-ups; determinism; docs.

## Acceptance criteria
1. Road grades: along every road, the slope never exceeds the recipe's maximum grade except on marked bridges (test samples every metre).
2. Every site is reachable from every other by road (graph test), and pinned sites are kept exactly where pinned.
3. Platforms: the slope inside each footprint is under its kind's limit, and the edge blend has no step higher than a walker's step height (test).
4. Byte-identical output across runs and thread counts; chunk edges match (tests).
5. Maps in `docs/terrain/` described in the Handoff; `cargo test -p oxel-terrain` and `make lint` pass.

## Verify
```
cargo test -p oxel-terrain
```

## Out of scope
- Buildings, road meshes and materials on screen, traffic, NPCs.

## Progress log

## Review

## Try it

## Handoff
