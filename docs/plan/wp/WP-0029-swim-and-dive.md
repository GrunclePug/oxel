---
id: WP-0029
title: Let the walker swim at the surface and dive under water
milestone: M4
lane: play
status: todo
depends_on: [WP-0027]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/**, crates/oxel-core/src/water.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**]
delegate: none
mode: single
skills: []
---

## Goal
Characters move through water as well as on land: wading slows them, deep water makes them float and swim at the surface, and a dive input takes them under, where they swim freely in three dimensions, with buoyancy, drag and a breath meter, all deterministic and in the dump.

## Context
- Oxel's first game wants full swimming and diving (open water, lakes, rivers, a drowned city under a bay, in the spirit of Subnautica); later games want boats and swimming too. This WP is the movement and water-volume logic only; water rendering and the terrain's water bodies come in later WPs.
- **Water in the simulation:** `oxel_core::water` (or physics, say which): water bodies as data the simulation can query deterministically: a flat-surface volume (a lake or the sea: surface height plus an area, an axis-aligned box or a polygon in xz) and a river segment (a surface height that varies along it and a current velocity). Query: `depth_at(point)` and `current_at(point)`. Terrain WPs will fill these from the generator (WP-0025 outputs lake and river surfaces); here tests place them by hand. Waves are visual only: the simulation's surface is flat (or the river's slope), so it stays cheap and deterministic.
- **Walker modes** (`crates/oxel-physics/src/walker.rs`): `Walking` → `Wading` (water above the knees: speed scaled down) → `Swimming` (water above the chest: the capsule floats with its head out, horizontal swim speeds per gait, no jumping, current pushes) → `Diving` (dive input from the surface, or looking down and moving forward: 3D movement along the camera's look direction, ascend and descend inputs, neutral buoyancy, drag, sinking slowly when idle is a tuning value). Climbing out onto a ledge or shore works when the shore is low enough (the autostep or a small exit rule). Transitions have hysteresis so bobbing at the threshold doesn't flicker modes.
- **Breath:** a meter that drains while the head is under water and refills at the surface; at zero, damage over time through WP-0027's `Damages` (read its Handoff). Numbers are the game's tuning: the engine has defaults and fields.
- **Animation hooks:** the walker exposes its mode and swim speed so games pick clips (tread, swim stroke, dive); the gait enum or a new mode field, said in the SPEC.
- **API:** additive, so games that don't use water build unchanged (the demo and the first game call `Walker::step`; check `games/demo` and `../barrow` still compile; the post-merge hook checks barrow). A new input for ascend / descend goes through the existing action input (5.4) as values the game maps.
- **Camera:** the third-person boom and first-person eye must work under water (no new collision), nothing more here.

## Deliverables
- Water bodies and queries; wading, swimming, diving modes with hysteresis; buoyancy, drag, currents; breath and drowning damage; dump fields; SPEC 5.9 and a water section; tests.

## Steps
- [ ] Water bodies and queries with tests.
- [ ] Walker modes and transitions, movement under water, shore exit.
- [ ] Breath and damage; dumps; SPEC.

## Acceptance criteria
1. Scripted physics tests: walking into a lake goes walking → wading → swimming; the head stays above the surface while swimming; a dive input goes under; ascend returns to swimming at the surface; walking out onto a shallow shore returns to walking.
2. Holding position in a river current drifts downstream at the current's speed minus swim effort, as computed by hand.
3. Breath drains under water and refills at the surface; at zero, damage events appear in the dump in order.
4. Two runs give identical dumps; games that don't use water build and pass unchanged.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-physics
cargo test -p oxel-core
```

## Out of scope
- Water rendering, underwater visuals, boats, buoyant props, terrain water bodies, swim animations.

## Progress log

## Review

## Try it

## Handoff
