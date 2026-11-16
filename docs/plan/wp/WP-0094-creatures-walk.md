---
id: WP-0094
title: Let a creature walk, turn and navigate with a shape that fits a long body
milestone: M4
lane: creatures
status: todo
depends_on: [WP-0092, WP-0093, WP-0058, WP-0082, WP-0090, WP-0113]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/tests/**, crates/oxel-core/src/npc.rs, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/**, crates/oxel-nav/src/npc.rs, crates/oxel-nav/src/tile.rs, crates/oxel-nav/src/lib.rs, crates/oxel-nav/tests/**, games/demo/src/**, games/demo/tests/**, games/demo/data/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A four-legged creature body (WP-0092) with its clips (WP-0093) walks, runs, turns in place and follows a route across slopes and small steps without its long body passing through walls, doors or other characters.

## Context
- Follows WP-0092 and WP-0093. It changes `crates/oxel-physics/src/walker.rs`, which WP-0057, WP-0058 and WP-0082 rework, and resident navigation in `crates/oxel-nav/src/npc.rs`, which WP-0090 changes, so it waits for all of them. SPEC 5.9 (the capsule character controller), 5.13 (walkers and gaits), 5.14 (navigation, agent radius and height, avoidance, doors), 5.15 (animation state).
- **The shape (the core decision):** today's walker is one upright capsule sized for a person. A creature is 0.6-1.0 m at the shoulder and 0.8-2.5 m long in full body extent, head and tail included (WP-0092's approved ranges); cover that whole range, not only the demo's creature. A capsule only as wide as the body lets the head and tail pass through walls, so the shape's clearance must cover the whole body for movement, the arc a long body sweeps when it turns, navigation (agent radius), character avoidance and door swings. Measure the options before choosing: for example a horizontal capsule along the body (if rapier's `KinematicCharacterController` handles it on slopes and steps), a compound of fore and hind upright capsules moved as one, or an upright capsule covering the body's length with turning limited where it doesn't fit. Choose by fit, step-up and slope behaviour and per-tick cost; say why in the Handoff.
- **Navigation:** per-kind agent radius and height. Either bake a navmesh per agent kind or use the most conservative agent; pick and say why. `npc::move_to` drives the creature like a resident or hostile.
- **Animation:** the walker's gait state selects the creature's clips (WP-0093) by speed; turning in place uses its walk, not the human turn steps.
- Determinism and saves: the creature's walker state saves and continues exactly; same seed and inputs give identical dumps.
- SPEC wording: decide with Sol at the time, under the owner's standing instruction.

## Deliverables
- The creature's collision shape and controller, per-kind navigation agents, gait selection, tests, SPEC text.

## Steps
- [ ] Measure the shape options; choose.
- [ ] Walking, running, turning, slopes and steps; navigation agent; gait selection.
- [ ] Tests and SPEC.

## Acceptance criteria
1. Measurable cases, each a test with the chosen shape: no part of the creature's rest-pose bounds enters a wall while walking along it, turning in place beside it, or turning in a 2 m corridor; it climbs a 20 degree slope and steps up 15 cm (state the step limit it supports); it passes through an open doorway and is stopped by a closed one; two creatures and a person avoid each other.
2. It follows a navmesh route around obstacles to a target and arrives, with an agent radius that keeps its body clear of the obstacles (a test checks clearance along the path).
3. A save while walking or turning continues identically; dumps are identical across runs.
4. Existing scenarios, pins, goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Hits, the lunge attack and hostile behaviour (WP-0095); foot planting on slopes for creatures.

## Progress log

## Review

## Try it

## Handoff
