---
id: WP-0098
title: Stop the creature's feet skidding and its gaits crouching
milestone: M4
lane: creatures
status: todo
depends_on: [WP-0093]
builder: code-hard
reviewer: review
owns: [crates/oxel-tool/src/anims.rs, crates/oxel-tool/tests/**, games/demo/assets/anim/**, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
The generated creature gaits look right: feet don't skid as they land and lift, the walk and trot keep the creature's standing height, and the crossfade test is tight enough to catch a pop.

## Context
- Follows WP-0093 (creature idle, walk, run and lunge clips from `oxel anims`). Its review passed with three non-blocking findings, fixed here. Read its merged code, `docs/creatures.md` and the frame strips first.
- **R1-F1, foot slip at touchdown and toe-off.** On the ticks around each touchdown and toe-off, the foot is within 3 mm of the ground but moves at up to about 135% of stance speed in the walk and 129% in the trot; the slip test skips those ticks. Shape the swing curve so its end velocities match the stance velocity (for example a curve with matching end tangents), and include the transition ticks in the test.
- **R1-F2, the crossfade bound.** The 0.18 m per tick bound is about 3.5 times the clips' largest single-tick step, so it can't catch a pop, and it's measured over a 12-tick fade while the demo fades over 8. Derive the bound from the clips' own largest step (for example 1.5 times it), and measure at the demo's 8-tick fade as well as 12.
- **R1-F3, crouching gaits.** The walk and trot lower the pelvis by 8 to 9 cm below the idle pose, so the creature looks crouched. Keep the pelvis height within a stated small band of the idle pose (a few centimetres of natural bob), at every supported creature size.
- Keep everything else from WP-0093: deterministic byte-identical generation, loops, nonzero stance intervals, human clips unchanged. Regenerate the demo creature's clips and frame strips and look at them.

## Deliverables
- Corrected gait generation, tighter tests, regenerated demo clips and frame strips.

## Steps
- [ ] Swing curves with matching end velocities; slip test over all ticks including transitions.
- [ ] Crossfade bound from the clips' largest step, at 8 and 12 tick fades.
- [ ] Pelvis height band; regenerate and inspect.

## Acceptance criteria
1. Every planted foot, including the ticks around touchdown and toe-off, moves within 15% of the cycle's speed (all four feet, smallest, demo and largest sizes).
2. Crossfades between all clip pairs at 8 and 12 tick fades stay within 1.5 times the largest single-tick bone step of the clips involved.
3. Walk and trot pelvis height stays within the stated band of the idle pose at every supported size.
4. Generation is byte-identical across two runs; human clips unchanged; regenerated frame strips inspected. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Creature foot planting on slopes; new gaits.

## Progress log

## Review

## Try it

## Handoff
