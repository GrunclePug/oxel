---
id: WP-0095
title: Let a creature get hit, lunge and fight as a hostile
milestone: M4
lane: creatures
status: todo
depends_on: [WP-0094]
builder: code-hard
reviewer: review
owns: [crates/oxel-asset/src/anim.rs, crates/oxel-asset/src/build.rs, crates/oxel-asset/tests/**, crates/oxel-tool/src/anims.rs, crates/oxel-physics/src/hit.rs, crates/oxel-physics/src/melee.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/tests/**, crates/oxel-core/src/hostile.rs, crates/oxel-core/src/combat.rs, crates/oxel-core/src/save.rs, crates/oxel-core/src/dump.rs, crates/oxel-core/tests/**, crates/oxel-nav/src/npc.rs, crates/oxel-nav/src/door.rs, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A creature is hit across its whole long body, attacks with its lunge through the same damage path a human hostile's swing uses, behaves as a hostile (notice, chase, fight, flee), and saves and dumps like any character. The demo shows one in its own scenario.

## Context
- Follows WP-0094 (creature walking and navigation). SPEC 5.16 (hit capsules, health, melee: `Swing`, `Damages`, hit queries with a `HitFilter`), 5.16.1 (hostile behaviour, hostile `Kind`, `npc::move_to`), 4 (saves and dumps).
- **Hit shapes:** hit storage holds one upright collider per entity today. A creature needs several (for example head and body). Store multiple shapes per entity deterministically (stable order), exclude all of them when the creature itself casts (self-exclusion), remove all of them with the entity, and keep one hit per swing per target however many of its shapes a swing touches. Tests for each.
- **The lunge:** the attack uses WP-0093's lunge clip: its reach, timing and damage window come from the clip's recorded strike frame and game-set stats, never from posed bones (the simulation never reads render state). Any forward displacement during the lunge is a simulation motion with its own collision, not the clip's root motion.
- **Animation events (decided with Sol, 2026-11-14).** WP-0093 records the lunge's strike tick only in a RON comment and `oxel_tool::anims::CREATURE_STRIKE_TICK`; `AnimData` (`crates/oxel-asset/src/anim.rs`) has no field for it. Add optional named events to the animation format, `events: [(tick, "strike")]`: validated at build (tick within the clip, names unique per tick; define how events behave at the endpoints and across a loop), exposed on `AnimData` and through the generated typed IDs, written by `oxel anims` for the lunge (exactly one `strike` event on a combat lunge), and documented in SPEC 9.6. The field is omitted when empty, so every existing clip, dump and golden stays byte-identical (test it). Gameplay times the damage window from this immutable asset data, never from posed bones.
- **Behaviour:** the existing hostile behaviour drives the creature; species stats (health, damage, reach, speeds, flee threshold) stay in the game.
- **Saves and dumps:** walker, animation, behaviour, hit and attack state save and continue exactly, including mid-lunge.
- **Demo:** a separate scenario (its own script, pins and goldens) where a creature notices the player, chases, lunges and hurts her, and flees when hurt. Existing scenarios stay unchanged.
- SPEC wording: decide with Sol at the time, under the owner's standing instruction.

**From WP-0094's review (2026-11-16, coordinator).** WP-0094 gave creatures `Walker::envelope` shapes. Its reviewer left these for this WP, which is the first to drive creatures through those paths. Fix each one here and test it:
- **Doors on envelopes:** `oxel-nav`'s resident door stepping (`crates/oxel-nav/src/door.rs` around 273 and 795, `npc::step_with_doors`) still passes capsules to `step_door`, although SPEC says mixed `Walker::envelope` snapshots feed `step_door_envelopes`. Move it to envelopes.
- **R1-F1, capsule assumptions:**
  - `local_clear_from` (`crates/oxel-nav/src/npc.rs` around 921) skips the physics sweep entirely for wide creatures.
  - `overlaps_capsule` builds a sphere that reaches below the feet.

  Make both correct for creature envelopes before creatures use them in combat or door stepping.
- **R1-F2:** the agent-radius test (`npc.rs` around 1186) can't fail on the agent radius it's named for, because body collision already keeps it clear. Make it able to fail.
- **R1-F3:** `yard_wolf()` (`games/demo/src/creatures.rs` around 11) rebuilds the whole asset set on every spawn. Build it once.
- **R1-F4:** a save can carry a negative or NaN creature size past validation, which could panic later, and `Capsule` (`crates/oxel-physics/src/lib.rs` around 69) has the same gap. Reject such values when loading, with a clear error, and test it.

## Deliverables
- Multiple hit shapes per entity, the creature lunge attack, hostile behaviour for creatures, saves and dumps, the demo scenario, SPEC text.

## Steps
- [ ] Multiple hit shapes with self-exclusion, removal and one hit per swing.
- [ ] The lunge attack from clip timing and game stats; hostile behaviour.
- [ ] Saves, dumps, demo scenario, SPEC.

## Acceptance criteria
1. Tests: a swing or arrow hits the creature's head and body shapes; its own lunge never hits itself; one lunge damages a target at most once; removing the creature removes every shape.
2. In the demo scenario it notices, chases, lunges (damaging the player through the existing path) and flees when hurt; positions pinned at several ticks; a golden of the lunge, inspected.
3. Saves while chasing, mid-lunge and while fleeing continue identically (dumps equal); dumps are identical across runs and in a fresh process.
4. Existing scenarios, pins, goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Packs, herding or species behaviour (the game's); creature foot planting.

## Progress log

## Review

## Try it

## Handoff
