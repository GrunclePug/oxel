---
id: WP-0048
title: Add NPCs with daily schedules, navigation and gaits
milestone: M4
lane: life
status: todo
depends_on: [WP-0047]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/npc.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Create autonomous non-player characters (NPCs) that follow daily schedules tied to simulation time, navigate along navmesh paths using the physics walker and gait animations, idle at designated activities, and maintain deterministic state across saves.

## Context
- Builds on WP-0009 (gaits and stamina), WP-0012 (`oxel anims` gait cycles), WP-0032 (`oxel-nav`), WP-0035 (skinned bodies), WP-0046 (doors/interiors), and WP-0047 (modular buildings).
- SPEC 13 M4 outline: "NPC AI and navmesh".
- **Schedules**:
  - Daily routine defined in RON: time-of-day slots (hour 0-24, matching `Sky` simulation clock from 5.7).
  - Activities: `TravelTo(destination)`, `Work(activity_anchor)`, `Sleep(bed_entity)`, `Wander(radius)`.
  - At scheduled hours, NPC initiates navigation to the target location.
- **Navigation & Movement**:
  - Requests paths from `oxel-nav` (WP-0032) to target destinations.
  - Follows paths using `Walker` (5.13): steers toward waypoints, switches gait (walk or run if late), avoids walking into walls or closed doors (WP-0046).
  - Animation: `AnimState` crossfades between walk/run cycles and idle/action poses.
- **Reactions & Awareness**:
  - Simple state machine: `Idle`, `Navigating`, `Interacting`, `Alarmed` (stops and looks at player if approached).
  - Simple spatial awareness: sight cone (facing + distance check), reacts to player proximity by facing the player.
- **Determinism & Saves**:
  - Schedule progress, current path index, destination, and reaction state are serialized in saves and dumps.
  - Replaying an input script with active NPCs yields byte-identical state dumps.

## Deliverables
- `Npc` and `Schedule` components in `oxel-core`.
- Steering controller executing `oxel-nav` paths via `Walker`.
- Schedule evaluation system synced with the simulation clock.
- NPC state serialization in `save` registry and dumps.
- Demo town with scheduled NPCs walking between buildings and work spots.
- Headless golden and determinism tests.
- SPEC 5.14 and 13 updates.

## Steps
- [ ] Implement `Schedule` data structure and time-based activity evaluation.
- [ ] Implement path-following steering controller driving `Walker` along `oxel-nav` paths.
- [ ] Hook path following into gait selection and animation crossfading.
- [ ] Implement NPC idle behaviors and player awareness facing reactions.
- [ ] Register NPC components in save and dump systems.
- [ ] Build demo schedule test scene and verify replay determinism.

## Acceptance criteria
1. NPCs transition activities at designated simulation hours, walking along navmesh paths to their target destinations.
2. Movement uses the walker capsule and plays footstep-synced walk and run animations.
3. NPCs smoothly navigate through doorways and around building corners without getting stuck.
4. Saving during an NPC's walk and loading continues the walk seamlessly along the same path.
5. Dumps record NPC positions and schedule states identically across runs.
6. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-nav
cargo test -p oxel-demo
```

## Out of scope
- Complex squad combat tactics or flocking boids.
- Branching dialogue (handled in WP-0049).

## Progress log

## Review

## Try it

## Handoff
