---
id: WP-0078
title: Make the demo fight's retreat, detour and cost stand on their own
milestone: M4
lane: life
status: todo
depends_on: [WP-0060]
builder: code
reviewer: review
owns: [games/demo/**, crates/oxel-nav/tests/**, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
The demo's scripted fight shows each hostile behaviour from WP-0060 directly: the melee hostile retreats because of the player's own hits, chases around a real obstacle, and the Handoff states what 50 hostiles cost in an actual fight.

## Context
- Follows WP-0060 (hostile characters notice, chase, fight and flee), whose second review passed with three non-blocking findings. Read its merged code, Try it and Handoff first.
- **R1-F2, retreat by friendly fire (`games/demo/src/hostiles.rs:202`).** Archer arrows exclude only their own source, so they hit the melee hostile when it stands between the archer and the player. In the dumps, melee key 64 drops from 100 to 90 health between ticks 130 and 140 from the archer's tick-125 arrow; the player's swing takes it to 50. One player hit alone leaves 60, and `60 < 100 * 0.6` is false, so without the ally's arrow the melee never flees in this script, although Try it and the README say it retreats after being hit. Either skip other `Hostile` entities when applying arrow hits in the demo, or retune `melee.ron` or the script so the player's own hits cross the threshold; then re-pin the transitions.
- **R1-F3, no obstacle in the fight (`crates/oxel-nav/src/npc.rs:563`).** Chasing around an obstacle is shown only in a unit test with one capsule blocker; the recorded fight (`hostiles.input.ron`) spawns the melee 4 m from the player with nothing between them. Place the encounter so a wall or the cottage sits between the melee spawn and the player, so the recorded fight shows the detour.
- **R1-F5, the 50-hostile cost is a lower bound (`games/demo/src/hostiles.rs:288`).** `fifty_hostiles_think_cost` times 50 hostiles stacked at the origin with an always-clear sight check and no navigation, so it leaves out the world ray cast, the main per-check cost. Time 50 fighters in the demo village including `perceive` with `physics.ray_cast` and `move_to`, and report that figure (and the machine load while measuring) in the Handoff.

## Deliverables
- The fight retreats on the player's hits and detours around an obstacle, with re-pinned dumps and goldens; a realistic 50-hostile cost measurement; README and Try it updated if what they describe changes.

## Steps
- [ ] Retreat from the player's own hits; re-pin.
- [ ] Encounter placed behind an obstacle; re-pin.
- [ ] Realistic 50-hostile timing; Handoff.

## Acceptance criteria
1. In the recorded fight, the melee hostile flees after the player's hits alone (no ally arrow lands on it, shown in the dumps), and the transitions are pinned.
2. The recorded fight shows the melee chasing around a wall or building on the navmesh (dump positions show the detour).
3. The Handoff states the per-tick cost of 50 fighters in the village with ray-cast perception and navigation, how it was measured, and the load at the time.
4. Save and load mid-fight still continue bit for bit; goldens and dumps outside the fight are unchanged. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-demo hostile
make lint
make test
```

## Out of scope
- New hostile behaviours, factions or weapons; engine changes beyond what a finding needs.

## Progress log

## Review

## Try it

## Handoff
