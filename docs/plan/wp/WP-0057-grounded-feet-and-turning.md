---
id: WP-0057
title: Plant characters' feet on slopes and steps, and turn them in place
milestone: M4
lane: bodies
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-anim/**, crates/oxel-core/src/anim_state.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, crates/oxel-tool/src/**, games/demo/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A character standing or walking on a slope, a road's camber or a stair keeps each foot on the ground it stands on, with the pelvis lowered so the lower leg reaches, instead of one foot floating and the other sinking. A character that turns on the spot steps round instead of sliding its feet. Every game with skinned walkers gets this.

## Context
- SPEC 5.15 (animation state in the simulation, sampling in the renderer) and 10 "Gait cycles": the baked walk, run and sprint cycles plant feet on a flat plane. Nothing adapts them to the ground at runtime, so on barrow's Reach and the demo's island her feet float or sink on slopes and steps.
- **Where the correction lives.** The pose is sampled in the renderer from the snapshot, so the result depends on the snapshot only (determinism, goldens). Keep that: the simulation computes per-character ground contact data each tick (for example, for each foot, the ground height and normal under where the clip plants it, from the walker's ground probes or `Physics` ray casts against the world) and puts it in the snapshot's `Instance.skinned`; the renderer applies two-bone leg IK (thigh, calf, foot) and a pelvis offset from it after sampling and blending, then aligns the foot to the ground normal within a limit. Pick the exact split and data, and say why in the Handoff. The data must be small, serialized only when present, so existing snapshots, dumps and goldens of flat scenes stay byte-identical.
- **Smoothing.** The correction must not pop: the pelvis offset and foot targets ease over a few ticks (in the simulation, deterministically), and a foot in its swing phase blends out of the correction. Lifting a foot over a step edge must not make the knee snap.
- **Turning in place.** When the heading changes faster than a threshold while the walker is not moving (or barely), play a turn (stepping) instead of rotating the idle pose rigidly. Either generate turn clips with `oxel anims` (a left and right quarter-turn step, as text animations like the gait cycles) or drive steps procedurally; pick the simpler that looks right and say why.
- **First person.** The viewmodel arms are unaffected; the legs aren't drawn in first person.
- **Demo.** Show it: the demo's island has slopes and the hall has stairs. Add a scripted walk across a slope, up the hall's stairs and a turn on the spot, with goldens.
- Rig: MPFB game-engine bones (SPEC 10). Bodies from 1.4 to 2.1 m must work.

## Deliverables
- Ground contact data in the simulation and snapshot; runtime leg IK, pelvis offset and foot alignment in the renderer.
- Turn-in-place clips or procedural steps, chosen from the walker's state.
- Unit tests for the IK solve; a demo script and goldens; SPEC 5.15 and 10 updates; README if usage changes.

## Steps
- [ ] Decide the simulation/renderer split and the snapshot data; keep flat scenes byte-identical.
- [ ] Ground contact in the simulation, eased; leg IK, pelvis and foot alignment in the renderer.
- [ ] Turning in place.
- [ ] Demo script and goldens across a slope, stairs and a turn; look at every shot.
- [ ] SPEC and docs.

## Acceptance criteria
1. Unit tests: the two-bone solve reaches a target within 1 mm when reachable, keeps the knee in the leg's plane and bends it forward, and clamps (straight leg toward the target) when out of reach; the pelvis offset lowers the body by exactly what the lower foot needs, up to a stated limit.
2. On a 20° slope and on stairs within the controller's step height, standing and walking, each planted foot's sole stays within 3 cm of the ground (a headless test measures the posed foot bones against the ground under them over a scripted walk).
3. Over the scripted walk no posed bone moves more than a stated amount between consecutive ticks (no pops), including at a step edge and when a foot lifts.
4. Turning on the spot by 90° or more plays a turn, and the feet don't slide more than 5 cm while planted (a test shows it).
5. Every existing golden and pinned dump of flat ground is byte-identical; any changed golden is named in the Handoff with why, and was inspected.
6. Run and replay are deterministic (dumps identical across two runs and a fresh process). `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Jumping and climbing (WP-0058), hand IK, look-at for the head, ragdolls.
- Any game's content.

## Progress log

## Review

## Try it

## Handoff
