---
id: WP-0103
title: Slow the creature's idle sway back to a resting pace
milestone: M4
lane: creatures
status: todo
depends_on: [WP-0098]
builder: code
reviewer: review
owns: [crates/oxel-tool/src/anims.rs, crates/oxel-tool/tests/**, games/demo/assets/anim/**, docs/creatures.md, docs/creature-*.png]
delegate: none
mode: single
skills: []
---

## Goal
The creature's idle looks like a resting animal: a slow head and tail sway and slow breathing, while every crossfade still stays within its bound.

## Context
- Follows WP-0098 (creature gait polish), whose review passed with non-blocking findings. Read its merged code, Handoff and `docs/creatures.md`.
- **R1-F1, idle sway too fast (`crates/oxel-tool/src/anims.rs`, around 78).** The idle's head and tail now sway at 3 Hz, nine times faster than before WP-0098, so the creature looks like it twitches. The faster sway is what keeps the slow breathing fade inside the crossfade bound. Bring the sway back to a resting period (about 40 to 60 ticks) and keep every crossfade within WP-0098's bound (1.5 times the largest single-tick step, at 8 and 12 tick fades). Ways that keep the bound honest: ease the idle's motion amplitude toward the transition phases, or start crossfades into and out of idle at a low-velocity phase. Don't loosen the bound. If no resting sway can meet it, report the numbers and the trade-off.
- **R1-F3, tight margins (`anims.rs`, around 331).** Several checks only just pass: the smallest walk's slip at 0.1456 against 0.15 m/s, the run-to-run crossfade ratio 1.493 against 1.5, and the smallest trot's hind-leg reach margin of 1.66 mm. Record these as known tight points in `docs/creatures.md`, and widen any margin this WP's changes make tighter.
- Keep generation byte-identical across runs, human clips unchanged; regenerate the demo creature's clips and frame strips and look at the idle.

## Deliverables
- A resting idle within the crossfade bound, the tight points documented, regenerated clips and frame strips.

## Steps
- [ ] Idle sway at a resting period; crossfades within the bound.
- [ ] Tight points in `docs/creatures.md`.
- [ ] Regenerate, inspect, tests.

## Acceptance criteria
1. The idle's head and tail sway period is between 40 and 60 ticks, and every crossfade into and out of the idle stays within WP-0098's bound at 8 and 12 tick fades, at the smallest, demo and largest creature sizes.
2. `docs/creatures.md` lists the tight points with their margins.
3. Generation byte-identical across two runs; human clips unchanged; idle frame strip inspected. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- New gaits or behaviour.

## Progress log

## Review

## Try it

## Handoff
