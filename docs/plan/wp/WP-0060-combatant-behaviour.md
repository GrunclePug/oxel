---
id: WP-0060
title: Give hostile characters behaviour: notice, chase, fight and flee
milestone: M4
lane: life
status: todo
depends_on: [WP-0048, WP-0049, WP-0059, WP-0067]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/**, crates/oxel-core/tests/**, crates/oxel-nav/**, crates/oxel-physics/src/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game can make a creature or a bandit that notices the player by sight and sound, chases her along the navmesh, attacks in melee or at range with the existing swing and projectile blocks, backs off or flees when hurt, gives up and returns home when it loses her, and does all of it deterministically. Every game with enemies uses these building blocks; what a given creature does with them is the game's.

## Context
- Merged blocks: hit capsules, hit queries, health, damage and swings (SPEC 5.16), navigation meshes and paths (WP-0032, `oxel-nav`), NPCs with schedules, navigation and gaits (WP-0048, which this depends on: reuse its movement and gait selection rather than a second path follower), projectiles and the draw helper (WP-0059).
- **Perception.** A `Senses` component: a sight cone (range, half angle) checked with ray casts against the world for line of sight, a hearing radius for noises the game emits (a noise event with a position and loudness), and memory of the last known position with a time it fades after. Checks run on a fixed cadence per character, staggered by key so the cost spreads across ticks; the result is the same on every run.
- **Behaviour.** A small state machine the game configures, not a scripting system: idle or on its schedule, alert (turn toward a noise, investigate the last known position), chase, attack (choose melee or ranged from distance and what it carries, with cooldowns), retreat or flee below a health fraction, give up after losing the target for a while and return home. Parameters are data (a RON asset per behaviour kind, validated at build time with source locations like other assets). Transitions are deterministic, use the seeded RNG streams where they need chance, and are logged in dumps.
- **Fairness and cost.** Attackers take turns: a per-target limit on simultaneous melee attackers is a parameter. A character's think step must be cheap; state the cost of 50 hostiles in a scripted fight in the Handoff.
- **Saves and dumps.** Senses, memory and behaviour state save and load exactly (5.20).
- **Demo.** One melee creature and one archer in the demo, scripted fights against the player (who stands, runs away, fights back), with goldens.

## Deliverables
- Senses and noise events, the behaviour state machine and its asset format, saves, dumps.
- Unit tests, demo hostiles, scripts and goldens, SPEC (a new section next to 5.16) and README updates.

## Steps
- [ ] Senses: sight with line of sight, hearing, memory; staggered cadence.
- [ ] Behaviour state machine and its asset; movement through WP-0048's path following; attacks through swings and projectiles.
- [ ] Saves and dumps.
- [ ] Demo hostiles, scripts and goldens; look at every shot.
- [ ] SPEC and README.

## Acceptance criteria
1. Unit tests: sight sees a target in the cone with clear line of sight and not behind a wall or outside the cone; hearing reacts to a loud enough noise in range; memory fades after the stated time.
2. A scripted fight: the creature notices the player, chases along the navmesh around an obstacle, attacks, retreats when hurt below its threshold, and gives up and goes home when she escapes past its range (a headless test checks each transition at its tick).
3. Two runs and a fresh process give identical dumps; a save mid-fight loads and replays identically.
4. The per-target attacker limit holds with three attackers (tested).
5. The Handoff states the measured think cost for 50 hostiles. Existing goldens and pinned dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Factions and reputation, group tactics beyond the attacker limit, stealth systems, any game's creatures.

## Progress log

## Review

## Try it

## Handoff
