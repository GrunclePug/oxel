---
id: WP-0101
title: Harvest resource nodes that respawn on the game's clock
milestone: M4
lane: skills
status: todo
depends_on: [WP-0100]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/gather.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/gather*, crates/oxel-asset/src/gather.rs, crates/oxel-asset/src/craft.rs, crates/oxel-asset/src/build.rs, crates/oxel-asset/src/lib.rs, crates/oxel-asset/tests/gather*, crates/oxel-terrain/src/scatter.rs, crates/oxel-terrain/src/lib.rs, crates/oxel-terrain/tests/scatter*, games/demo/src/gather.rs, games/demo/src/crafting.rs, games/demo/src/lib.rs, games/demo/build.rs, games/demo/assets/gather/**, games/demo/data/gather*, games/demo/tests/gather*, games/demo/tests/crafting*, SPEC.md, README.md, docs/gathering.md, docs/crafting.md]
delegate: none
mode: single
skills: []
---

## Goal
A game places harvestable things in its world (a berry bush, a herb patch, a tree to chop) that a character harvests within range over a set time, getting a seeded yield into her inventory, and that respawn after a number of game hours. Their state saves, loads and replays exactly, and a helper scatters them across generated terrain.

## Context
- Follows WP-0100 (crafting) in the same lane; harvested items feed recipes. SPEC 5.18 (items; `ItemLog::pick_up` records what went in), 5.14 (a game's clock: the demo's `VillageClock` advanced by `day_minutes`), 5.5 and 7.x (generated terrain, biomes, foliage placement in `oxel-terrain`), 4 (saves, dumps, seeded RNG: no `rand`, seeds exposed).
- **Kind assets:** RON files under `assets/gather/` naming a node kind: its yield table (item names with weights and count ranges, checked against the game's items at build), interaction range, harvest duration in ticks, how many harvests before it's depleted, and respawn time in game hours. Typed IDs as for other assets.
- **The component:** a `ResourceNode` with its kind, remaining harvests, depleted-at time and its own seed. Harvesting: a character within range starts it; it completes after the duration unless she moves out of range or cancels; the yield is drawn deterministically from the node's seed and its harvest count (no global RNG state), and goes into her inventory through `ItemLog::pick_up` (what doesn't fit is handed back for the game to drop or refuse; define it). Respawn is measured on a cumulative game time the game passes in (total game hours since the start, never wrapping; the demo's `VillageClock` hour wraps at 24 and pauses outside the village, so it can't be subtracted directly; add or derive a cumulative counter). Define what a backward jump does (no respawn regression) and what time away from a node's chunk does (it respawns by the cumulative time when next loaded).
- **Saved state:** save the active harvester, progress, harvest counter and depletion; nodes whose chunks are unloaded keep their state in a store keyed by their stable key, so depletion survives streaming. Define partial delivery: when the yield doesn't all fit, either refuse the harvest without consuming the node or deliver what fits and hand back the rest (choose; the node's consumption and the `ItemLog` events change together, atomically).
- **Scatter:** a helper in `oxel-terrain` that places node instances for a chunk from the simulation-owned terrain data (biomes, heights, slopes, water), independently of which foliage the renderer has resident, with a seeded, stable order. Stable keys come from the kind and the global cell coordinates, and each cell belongs to exactly one chunk (define the boundary rule) (same seed and chunk give the same nodes), with a density per kind per biome supplied by the game, avoiding water and steep slopes. Nodes carry stable keys so their state saves across chunk streaming.
- **WP-0100's other review findings (non-blocking there, done here):** R1-F1, the generated asset code always includes `recipes()`, so a game with no recipes needs `ron` as a direct dependency: generate it only when `assets/recipe` exists (and do the same for this WP's gather kinds). R1-F2, recipe loading doesn't skip editor temp files (a hidden `.name.ron`) as other asset kinds do, and stops at the first bad file: skip them and report every problem. R1-F3, add tests for empty input or output lists, a badly named recipe file and a recipe with a syntax error. R1-F4, the demo crafts a 4-tick recipe with `Craft`, which ignores duration and finishes instantly, contradicting `docs/crafting.md`: use the timed `Crafting` path in the demo (or make `craft` refuse recipes with a duration; choose and say why) and fix the doc. Own `crates/oxel-asset/src/craft.rs`, `games/demo/src/crafting.rs` and `docs/crafting.md` for this.
- **Also pin WP-0100's crafting scenario dumps** as committed files at a few ticks (exact, fresh process too), like the other demo scenarios: WP-0100's review found that scenario checks only substrings and an in-process comparison. Add `games/demo/tests/crafting*` and its dump fixtures to this WP's work.
- **Demo:** a few nodes of two kinds near the village, harvested in a scripted scenario (its own pins), including depletion and a respawn after the clock advances.
- SPEC wording (a new 5.18 subsection or 5.x): decide with Sol at the time, under the owner's standing instruction.

## Deliverables
- Kind assets, the component and harvesting, respawn on the game clock, the terrain scatter helper, saves and dumps, the demo scenario, SPEC text.

## Steps
- [ ] Kind assets and checks; the component; harvesting with range, duration and cancel.
- [ ] Seeded yield; respawn on the game clock; saves and dumps.
- [ ] Scatter helper; demo scenario; SPEC.

## Acceptance criteria
1. Build-check tests reject unknown items, zero or overflowing weights, inverted count ranges and non-finite tuning, naming file, line, column and field. Harvest tests: in range completes after the duration with the seeded yield; out of range or cancelled yields nothing; a full inventory hands back what didn't fit as defined; depletion and respawn follow the game hours.
2. Same seed and node give the same yields in every run and after a save and load mid-harvest (dumps equal).
3. Scatter gives identical nodes for the same seed and chunk whatever the load order, none in water or on slopes over the limit; node state survives a chunk unloading and reloading.
4. Existing scenarios, goldens and dumps unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Tools or skill levels gating harvests (the game's), visual regrowth.

## Progress log

## Review

## Try it

## Handoff
