---
id: WP-0059
title: Fly projectiles and fire ranged attacks
milestone: M4
lane: play
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/**, crates/oxel-core/src/combat.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game can fire a projectile, such as an arrow, a thrown spear or a bolt: it flies on a ballistic arc at the fixed tick, hits the world or a character deterministically, deals its damage through `Damages`, and either sticks where it hit or drops. A bow's draw (how long it was held) sets the launch speed. Every game that fights at range uses this.

## Context
- SPEC 5.16, hits, health and melee: hit capsules, `ray_cast`/`shape_cast` with `HitFilter`, `Damages` and its ordering, swings. Projectiles are the ranged counterpart: "swords, arrows and creatures now, and guns later through the same ray casts".
- **Projectile.** A component: position, velocity, gravity scale, drag, a radius (0 for a ray), an optional source to leave out of hits, a lifetime, and a damage payload the game defines (an amount at least, and an opaque game tag). Each tick it moves along its arc as a swept cast (ray or sphere) from where it was to where it is, so a fast projectile never tunnels through a thin wall or a capsule. On a hit it records an event (target, point, normal, the projectile's speed and direction) and the game decides what follows; the default is to push the damage and stop, sticking to the world (a `Stuck` state with its position and orientation, so an arrow stays in a wall and is drawn there) or despawning on a character. Several projectiles hitting in one tick resolve in key order, so results are the same on every run.
- **Draw and release.** A small helper for held weapons: a `Draw` that counts ticks held up to a full draw, gives a launch speed curve between a minimum and a maximum, and can be cancelled. Aim comes from the camera rig (5.13) or a heading and pitch; the helper returns the launch direction and position from a hand or eye offset the game gives.
- **Snapshot.** Projectiles in flight and stuck ones appear as instances of the game's model, oriented along their velocity (or as they stuck), so the renderer needs nothing new. Check that and say so.
- **Saves and dumps.** Projectiles register with the save registry (5.20) and appear in dumps.
- **Demo.** A bow-like test weapon in the demo (any simple model), a scripted shot into a wall where it sticks, and one into a target dummy with health, with goldens.

## Deliverables
- The projectile component and its system, hit events, sticking; the draw helper.
- Saves, dumps, unit tests, a demo script and goldens, SPEC 5.16 and README updates.

## Steps
- [ ] Projectile flight as swept casts; hit events; damage; sticking and despawning.
- [ ] Draw and release helper.
- [ ] Saves and dumps.
- [ ] Demo weapon, script and goldens; look at every shot.
- [ ] SPEC and README.

## Acceptance criteria
1. Unit tests: a projectile fired level at a known speed with gravity lands within 1 cm of the analytic arc at fixed ticks; one fast enough to cross a 5 cm wall in one tick still hits it; one fired from inside its source's capsule does not hit its source.
2. Two projectiles hitting the same target in one tick apply damage in a stated, tested order; identical runs give identical dumps.
3. A stuck arrow stays where and how it hit across ticks and through a save and load; a save mid-flight loads and replays to identical dumps.
4. The draw helper gives the minimum speed on a tap, the maximum at full draw, and a monotone curve between (tested).
5. The demo's shots render against goldens and the Handoff says you looked at each. Existing goldens and pinned dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Hostile behaviour (WP-0060), weapon stats, ammunition in inventories (the game uses items, 5.18), trails or effects.
- Any game's content.

## Progress log

## Review

## Try it

## Handoff
