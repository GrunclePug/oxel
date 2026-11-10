---
id: WP-0052
title: Play on generated terrain in a window and headless
milestone: M3
lane: world
status: todo
depends_on: [WP-0040]
builder: code-hard
reviewer: review
owns: [crates/oxel-app/**, crates/oxel-render/src/terrain.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/src/lib.rs, games/demo/**, SPEC.md, docs/terrain.md, README.md, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
A game can be played on a generated world: the simulation streams terrain chunks with collision and water, and the windowed client and the headless runner both draw that same world through the renderer's terrain path, with patches built off the render thread. The demo gets a playable island to prove it.

## Context
- The pieces exist, but no game uses them together:
  - `oxel_terrain::TerrainSource` (WP-0030, `crates/oxel-terrain/src/stream.rs`) is a `ChunkSource` over a generated `World`, with `required_around` and per-chunk water.
  - `oxel_app::WorldField` and `Renderer::set_terrain` (WP-0037) draw a `World` to the horizon.
  - WP-0040 builds terrain patches on worker threads.
  - WP-0026 provides the sun, sky and time of day.
- But no windowed path calls `Renderer::set_terrain` (WP-0040 review 2), and the demo's terrain is a fixed set of shots (`games/demo/src/walk.rs`). `oxel_app::Client` has no way to give the renderer a game's world.
- Add a generic way for a game to declare its terrain to the runner, so the windowed client and the headless runner both call `set_terrain` once the world is ready. Keep the simulation's world and the renderer's world the same `Arc<World>`; don't generate it twice. For example, an optional terrain hook on `Client` or `Game` that returns the world, or the runner reading it from the game's `TerrainSource`. Choose, say why in the Handoff, and update SPEC 5.19 and 7.11.
- Generation of a 16 km world takes several seconds. In a window, show the sky (or a plain loading frame) until the world is ready, without blocking the event loop. Headless, wait for it. The global grid cache (`World::load_or_generate`) goes under `$XDG_CACHE_HOME/<game>/terrain`.
- The demo: add a playable mode on its island (`crates/oxel-terrain/recipes/small.ron`), for example `oxel-demo play --island`. She walks, swims and climbs the slopes it allows, and the clock moves the sun. Keep the gallery as the default and every existing golden unchanged.
- WP-0040 added `make flight` but couldn't list it in the README (outside its owns). Add it to the README's Development list: `make flight   # terrain flight benchmark, both patch-building modes, GPU and lavapipe (docs/performance.md)`.
- barrow (a game in another repository) is waiting on exactly this to put its own land on screen. Keep the API generic and document it in `docs/terrain.md` with a minimal example.

## Deliverables
- The terrain hook in `oxel-app`, the loading behaviour, the demo's island mode with a scripted walkthrough (dump and screenshot goldens), and the SPEC and docs updates.

## Steps
- [ ] Design the hook; wire the windowed client and the headless runner.
- [ ] Add the demo's island mode, with a scripted walk across a slope, into water and out.
- [ ] Goldens, docs, SPEC.

## Acceptance criteria
1. A headless scripted walk on the demo's island replays to identical dumps and shots across runs. The shots show streamed terrain drawn by the terrain renderer under the sun, with her shadow. Describe them in the Handoff.
2. The same script, run in a window by `replay`, reaches the same final dump (SPEC's windowed-replay rule). The window keeps handling events while the world generates (show how, in a test or measured).
3. The simulation and the renderer share one `Arc<World>`, shown in a test or by code reference in the Handoff.
4. `docs/terrain.md` has a minimal example for a game. Every existing golden passes, and `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-app
cargo test -p oxel-demo
```

## Out of scope
- Foliage, waves and weather (WP-0041 to WP-0043), and towns.

## Progress log

## Review

## Try it

## Handoff
