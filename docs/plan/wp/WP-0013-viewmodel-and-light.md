---
id: WP-0013
title: Draw first-person arms and a carried light
milestone: M2
lane: m2
status: todo
depends_on: [WP-0012]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, crates/oxel-asset/src/body.rs, games/demo/**, docs/demo.png, SPEC.md, README.md]
delegate: none
mode: single
skills: []
---

## Goal
In first person the player sees her own arms holding a light that lights the world (M2 step 7, SPEC 7.7 and 5.15), drawn by the viewmodel pass with the camera's own field of view, deterministic and pixel-stable while turning.

## Context
- SPEC 7.7 (viewmodel pass: clears depth, draws camera-attached instances with the true camera orientation and its own FOV, mapped through the inverse display transform so it sits on the canvas's pixel grid; same lights and toon bands). SPEC 5.13 (first person: the body is `SHADOW_ONLY` and the viewmodel is drawn instead). SPEC 5.15 ("First person: the viewmodel pass draws the same body's arms, posed by the same sampler").
- `Snapshot.viewmodel: Vec<Instance>` exists but nothing draws it yet (`crates/oxel-render/src/frame.rs` only copies it). Skinned rendering and the joint palette are WP-0007's; animation LOD WP-0008's.
- The arms: draw the player's own body in the viewmodel pass, keeping only triangles whose vertices are mostly weighted to the arm chains (`clavicle_*`, `upperarm_*`, `lowerarm_*`, `hand_*` and the fingers), an index subset computed once per body at load. They are posed by the same `AnimState` as the body plus a first-person hold pose for the light hand.
- The carried light: the simulation owns lights, and the hand's pose exists only in the renderer, so the light's position is computed in the simulation, deterministically: in first person at a fixed offset from the eye (right, forward, below: where the right hand holds it), in third person at the body's right hand height and side. A small lamp model is drawn at the same place: in the viewmodel in first person, as a world instance in third person. Its warm light lights the world and casts shadows like any point light.
- The demo carries the light from the start of its tour; goldens and `docs/demo.png` (tour frame 539, 3x) change and must be looked at. The crawl gate (`make crawl-tour`, SPEC 8.6) must still hold with arms and light in view: turning in first person is the case the anchored canvas exists for.
- Update SPEC 7.7 / 5.15 where the arms and the carried light's placement need wording; this is the design the user approved.

## Deliverables
- The viewmodel pass with its own FOV, the arms subset of a body, the hold pose, and the carried light with its lamp model, in the engine; the demo using them.
- Render tests with goldens: first-person arms and lamp at rest and walking, the light lighting a wall, and turning (two consecutive frames); updated tour goldens and `docs/demo.png`; the crawl report's numbers in the Handoff.

## Steps
- [ ] Draw `Snapshot.viewmodel` in its own pass with its own FOV on the canvas grid.
- [ ] Build each body's arm subset; pose the arms and the light hand.
- [ ] Place the carried light in the simulation and draw its lamp; wire the demo.
- [ ] Goldens, tour, `docs/demo.png`, `make crawl-tour`.

## Acceptance criteria
1. In first person the player's arms and the lamp are drawn in front of the camera with their own FOV, never clipped by walls (depth cleared), and the lamp's light lights the world and casts shadows; render goldens show it.
2. The carried light's position is part of the simulation's dump and is identical across runs; in third person it moves with the body.
3. `make crawl-tour` meets the SPEC 8.6 targets with arms and light in view; the numbers are in the Handoff.
4. Every existing golden that does not show the carried light is unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
make crawl-tour
```

## Out of scope
- Picking up or dropping the light, other held items, hit queries and melee (steps 8 and 9).

## Progress log

## Review

## Try it

## Handoff
