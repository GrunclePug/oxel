---
id: WP-0046
title: Add doors and interior spaces with separate environments
milestone: M4
lane: life
status: todo
depends_on: [WP-0032, WP-0045]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/door.rs, crates/oxel-core/src/interior.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, crates/oxel-physics/**, crates/oxel-nav/**, crates/oxel-render/**, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Provide door entities that open and close (affecting collision, navmesh connectivity, and saves) and interior spaces (cells or streamed rooms) entered through doors, featuring distinct localized lighting, fog, and environmental parameters.

## Context
- Builds on WP-0028/0045 (saving), WP-0032 (`oxel-nav` navmeshes), and rendering passes.
- **Doors**:
  - `Door` component: `state` (`Closed`, `Opening`, `Open`, `Closing`), `hinge` (axis and angle), `swing_speed`, `auto_close` timer.
  - Physics: Door has a kinematic collider that swings with the door angle; closed door blocks characters; open door allows passage.
  - Navmesh integration: Doors act as dynamic off-mesh connections or enabled/disabled navmesh links (from WP-0032). When closed, link is blocked; when open, link is traversable for NPC pathfinding.
  - Interaction: Action button (E) triggers toggle when player is within interaction range.
  - Determinism & Saves: Door angle and state are fully serialized in saves and dumps.
- **Interiors**:
  - Interior spaces: A building interior can be a seamless streamed volume within the chunk or an isolated realm/cell entered via a load/transition volume.
  - Localized environment: An interior space specifies an `EnvironmentOverride`: indoor ambient lighting, indoor fog (`start`, `end`, `color`), disabling exterior sky/sun lighting (`Environment.sky = None`), and custom exposure scale.
  - Smooth transition: As the player crosses the doorway threshold, environment parameters smoothly interpolate over a short threshold distance or fade transition.

## Deliverables
- `Door` component, kinematic physics swinging, and interaction in `oxel-core` and `oxel-physics`.
- Dynamic navmesh connection toggling in `oxel-nav`.
- `InteriorSpace` component and environmental transition system.
- Demo scene with a building, operable front door, and distinct interior lighting.
- Deterministic state dump and headless screenshot tests.
- SPEC updates.

## Steps
- [ ] Implement `Door` component, kinematic hinge rotation, and interaction logic.
- [ ] Connect door open/closed state to `oxel-nav` dynamic path connectivity.
- [ ] Implement `Interior` volume triggers with environment overrides (ambient, fog, sky exclusion).
- [ ] Add door and interior state to serialization registry (save/load) and dumps.
- [ ] Build demo house with door and interior; verify with automated tests.

## Acceptance criteria
1. Interacting with a door smoothly swings it between open and closed positions.
2. A closed door halts player movement and prevents navmesh paths from traversing the doorway; an open door allows pathfinding and walking through.
3. Entering an interior space switches lighting from outdoor sun/sky to indoor ambient and localized point lights without visual artifacts.
4. Saving while a door is halfway open restores the exact door angle and state upon loading.
5. Dumps record door state and interior occupancy; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-physics
cargo test -p oxel-nav
cargo test -p oxel-demo
```

## Out of scope
- Locked doors requiring keys/lockpicking (game-specific logic, built on top of door state).

## Progress log

## Review

## Try it

## Handoff
