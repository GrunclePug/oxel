---
id: WP-0065
title: Let games send their exact water bodies and water looks to the renderer
milestone: M4
lane: app
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-app/**, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/water.rs, crates/oxel-core/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game on `oxel_app` can draw its water exactly: the pools and flowing rivers its simulation streams in reach the renderer in headless and windowed runs (and through replay and save/load), stay in step as chunks stream in and out, and can each carry their own look (colour, absorption, foam), so a cold grey-green sea, a brown peaty river and a dark still lake are possible in one world.

## Context
- WP-0042 (merged, 0.63.0) gave the renderer `Renderer::set_water(&Water)` for exact pool polygons and sloped river ribbons with current; without it, the renderer draws the terrain's sampled water, which has no current. But the game runner gives a game no way to call it. A game found this (2026-11-12):
  - `crates/oxel-app/src/lib.rs`: `Client` has asset, look, terrain, UI and sound hooks, but none for water or the renderer.
  - `crates/oxel-app/src/terrain.rs`: `TerrainFn` returns a `Terrain` once, before the simulation starts; `TerrainField` carries sampled water heights only.
  - Neither `headless.rs` nor `window.rs` calls `Renderer::set_water`; both own their renderer privately.
  - The snapshot (`crates/oxel-core/src/snapshot.rs`) has no water field.
  - A game already rebuilds its simulation `Water` from resident chunks each time residency changes.
- **The interface.** Pick one and say why in the Handoff. The likely fit is a snapshot channel: the snapshot carries the current water bodies (or a version number plus the bodies when they change, so a stable world doesn't copy them every frame), and both runners pass them to `set_water` when they change, including clearing when the set becomes empty. It must work the same in `play`, `replay` and `headless`, and after a load (the render section, SPEC 8.8, must reproduce the same frames).
- **Per-body looks.** Today absorption and foam thresholds are shader constants (`crates/oxel-render/src/shaders/terrain.wgsl`). Add a `WaterLook` (scatter or base colour, absorption per channel or a depth-to-colour, foam threshold and strength; whatever the shader needs) with defaults equal to today's constants, attachable per body (an optional look id or inline value on `Pool` and `River`, or a table the game registers). Defaults must leave every existing golden byte-identical. Looks are game data: no game's colours in the engine beyond the default.
- **Demo.** The demo's island uses the channel so its rivers flow; give its sea and one river different looks; goldens.
- SPEC 5.17 "Rendering", 5.7 (snapshot), 5.10 (client) and 7.11 updates.

## Deliverables
- The water channel through the snapshot (or the chosen interface), used by both runners, with replay and load covered.
- `WaterLook` with defaults, per body, in the shader.
- Tests, demo goldens, SPEC updates.

## Steps
- [ ] Choose and build the channel; wire headless and windowed runners, replay and load.
- [ ] `WaterLook` per body with today's defaults.
- [ ] Demo: flowing rivers, two looks; goldens; look at every shot.
- [ ] SPEC and README.

## Acceptance criteria
1. A headless test streams a world where a river enters and leaves residency: the bodies the renderer holds match the simulation's resident `Water` at every tick (count, endpoints, slope, current), and become empty when no water is resident.
2. A save taken beside a flowing river loads into the same frames as the straight run (byte-identical PNGs).
3. With no looks set, every existing golden and pinned dump is byte-identical. A test shows two bodies with different looks render differently.
4. The demo's island goldens show a flowing river and two looks; the Handoff says you looked at each.
5. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Waves from wind (WP-0043 weather may add them), boats, any game's water colours.

## Progress log

## Review

## Try it

## Handoff
