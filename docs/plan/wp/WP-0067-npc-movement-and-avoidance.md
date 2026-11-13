---
id: WP-0067
title: Move NPCs along their routes in the engine, and step around the player
milestone: M4
lane: life
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/npc.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, crates/oxel-nav/**, crates/oxel-physics/src/**, crates/oxel-physics/tests/**, games/demo/src/npc.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game gets working NPCs from the engine: given a schedule and anchors, its residents walk their routes with the right gait, pass through open doors, and step around a player or another resident standing in their way, then carry on to where they were going. All of it is deterministic and saves exactly. Today a game has to copy the demo's controller to get any of this.

## Context
- WP-0048 (merged, 0.62.0) added `Schedule` and `Npc` (`crates/oxel-core/src/npc.rs`: schedule lookup, validation, saved routine state), navigation queries and door links. The code that actually moves a resident (follows waypoints, chooses a gait and clip, reacts to the player, plays footsteps) is in the demo game, `games/demo/src/npc.rs`. A game found (2026-11-12) that it can't reuse it, and that the reaction only stops and faces the player: nothing steps around her.
- **Move the controller into the engine.** A reusable NPC step (in `oxel-core` with `oxel-physics` and `oxel-nav`, or wherever the crate graph allows; say where and why) that takes the NPC's walker, schedule state, the navmesh and the game's tuning (gait speeds, arrival radius, reaction radius and what to do on noticing the player) and advances it a tick: plan or re-plan a path to the current destination, follow it, pick gait and clip, and report footstep events. The demo switches to it and keeps its behaviour and goldens (or names each changed golden with why).
- **Avoidance.** When the next stretch of path is blocked by a character capsule (the player or another NPC), steer around it within the walkable area: a deterministic local avoidance (for example sampling a few lateral offsets against the navmesh and capsules, or re-planning with the blocker as a temporary obstacle), never through walls or closed doors, and resume the route. If there is no way round (a doorway she stands in), wait, and after a timeout take a game-set fallback (wait longer, or turn back). Facing the player on noticing her stays as an option.
- **Saves.** Avoidance state is part of the saved NPC state; a save mid-avoidance continues identically.
- This is the path follower WP-0060 (hostile behaviour) should reuse; WP-0060 now depends on it.

## Deliverables
- The engine NPC step with path following, gaits, footsteps, reactions and avoidance; the demo on it.
- Tests, SPEC (the NPC section next to 5.22), README if usage changes.

## Steps
- [ ] Move the controller into the engine with a game-facing tuning struct; switch the demo; keep its goldens.
- [ ] Add avoidance with wall, door and doorway handling.
- [ ] Saves, tests, SPEC.

## Acceptance criteria
1. The demo's residents behave as before on the engine step: the existing WP-0048 tests and goldens pass, or each changed golden is named with why and was inspected.
2. A resident walking down a 4 m wide street passes a stationary player standing in her path, keeps a stated minimum distance from the player's capsule, and reaches her destination (a test checks distance at every tick and arrival).
3. Avoidance never takes a resident through a wall or a closed door; in a doorway the player blocks, she waits and then takes the fallback (tests show both).
4. Two residents walking toward each other in the street pass without overlapping capsules.
5. A save taken mid-avoidance continues identically for 1200 ticks. Runs are identical across two runs and a fresh process.
6. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Crowds beyond a handful, combat behaviour (WP-0060), dialogue (WP-0049), any game's residents.

## Progress log

## Review

## Try it

## Handoff
