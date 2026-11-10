---
id: WP-0027
title: Add hit queries, health and timed melee swings
milestone: M2
lane: play
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [SPEC.md, crates/oxel-physics/**, crates/oxel-core/src/lib.rs, crates/oxel-core/src/combat.rs, crates/oxel-core/src/combat/**, crates/oxel-core/src/dump.rs, crates/oxel-core/tests/**, crates/oxel-physics/tests/**]
delegate: none
mode: single
skills: []
---

## Goal
Games get the building blocks for fighting: capsules on characters that ray and shape casts can hit, returning which entity was hit and where; a health component with damage events; and a melee swing that sweeps a shape along a timed arc during its active frames and hits each target at most once, all deterministic and in the dump.

## Context
- SPEC 13, M2 steps 8 and 9 ("Hit queries: capsules on characters, ray and shape casts returning entity keys"; "Health and melee building blocks: a health component, damage events, a timed melee shape cast"). Read SPEC 5.2 (ECS), 5.9 (physics), 5.11 (dumps), 5.15 (characters) and `crates/oxel-physics/src/{lib,walker}.rs`.
- These are generic: the first game uses them for swords, arrows and creatures; later games (shooters, a GTA-like) use the same ray casts for guns. Keep game rules (damage numbers, weapons, factions) out: the engine provides the queries, the component, the event list and the swing timing.
- **Hit shapes:** a capsule per character from its body (radius and height from the walker or the body's bounds), a separate collision group from world geometry and from the walker's own body, so casts can ask for "world", "characters" or both, and a caster can exclude itself. Ray cast returns the nearest hit (entity key, point, normal, distance) or all hits sorted by distance with ties broken by key. Shape casts (sphere, capsule) likewise.
- **Health:** `Health { current, max }`, damage events collected during a tick and applied in a fixed order (sorted by target key, then source key, then a sequence number) at a defined point in the tick, a `died` event when it reaches zero. Events are in the dump.
- **Melee:** a swing has start-up, active and recovery durations in ticks and an arc (start and end directions in the attacker's frame, reach, shape radius); during active ticks it casts from the previous blade position to the current one so fast swings don't skip targets; each target is hit at most once per swing. Test with hand-placed targets: hit, miss behind a wall, two targets, one tick active.
- Determinism: rapier queries with `enhanced-determinism`; no `HashMap`; sorted outputs.

## Deliverables
- Hit capsules and queries in `oxel-physics`; `Health`, damage and death events, and melee swings in `oxel-core` (or physics where they need queries); dump fields; SPEC 5.9 / 5.11 / a new 5.x combat section updated; tests.

## Steps
- [ ] Capsules and collision groups; ray and shape casts with tests.
- [ ] Health and ordered damage events in the dump.
- [ ] Melee swing timing and sweeps with tests.

## Acceptance criteria
1. Ray and shape cast tests: hit the nearest character, ignore the caster, stop at a wall in front, sort multiple hits deterministically.
2. A melee test: a swing hits a target in its arc once during active ticks, misses one behind a wall and one outside the arc, and hits two targets in one swing.
3. Health and damage tests, including two hits in one tick applied in key order and a death event.
4. Dumps include health and the tick's damage events, and a scripted test replays identically across runs.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-physics
cargo test -p oxel-core
```

## Out of scope
- An enemy, animations for attacks, ranged projectiles with travel time, hit reactions, ragdolls (later WPs). SPEC.md edits other than the sections named.

## Progress log

## Review

## Try it

## Handoff
