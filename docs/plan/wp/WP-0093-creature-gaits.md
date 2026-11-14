---
id: WP-0093
title: Generate a creature's idle, walk, run and lunge clips
milestone: M4
lane: creatures
status: todo
depends_on: [WP-0092]
builder: code-hard
reviewer: review
owns: [crates/oxel-tool/src/anims.rs, crates/oxel-tool/src/lib.rs, crates/oxel-tool/src/main.rs, crates/oxel-tool/tests/**, games/demo/assets/anim/**, Makefile, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
`oxel anims` generates a four-legged creature's gait cycles (idle, walk, run) and an attack lunge as text animations at game-set speeds, deterministic like the human gait cycles, so any game's creature moves without hand-made clips.

## Context
- Follows WP-0092 (creature bodies and the quadruped rig). SPEC 10 "Gait cycles" and `crates/oxel-tool/src/anims.rs` generate the human walk, run and sprint cycles from MPFB's leg bones at given speeds (`make anims`, `--speeds`), deterministic (`libm`, fixed decimals), each cycle looping with its planted foot moving within 15% of its speed.
- **Creature gaits:** a walk (a four-beat lateral sequence), a run (a trot or gallop; pick one and say why), an idle (breathing, small head and tail motion) and an attack lunge (a forward spring with the head and jaw, returning to stance), for the quadruped rig at speeds the game sets. Planted feet hold the same 15% bound on each of four feet. The clips are text animations in the existing format; the existing crossfades apply.
- **The CLI today** (`AnimsArgs`) requires exactly three speeds (walk, run, sprint) and writes fixed names (`idle.ron`, `walk.ron`, `run.ron`, `sprint.ron`). Dispatch on the body's rig kind: a quadruped takes two speeds (walk, run), rejects a speed its legs can't reach with a clear error, and writes creature-prefixed names (for example `<body>_idle.ron`, `<body>_walk.ron`, `<body>_run.ron`, `<body>_lunge.ron`) so a game's human and creature clips never collide. The lunge is non-looping, with its strike frame recorded so WP-0095 can time damage from it.
- **Bounds to define (none exist yet):** a crossfade continuity bound (the largest bone move between consecutive ticks over each pair's crossfade, at a stated fade length and sampled phases), and a measured, nonzero stance interval for every foot in each cycle. Test across the supported creature sizes (WP-0092's range), not only the demo's.
- Keep the human generation byte-identical (`make anims` output unchanged).
- The demo's creature gets its clips, previewed as frame strips (WP-0011's tool) and looked at.
- SPEC 10 wording: decide with Sol at the time, under the owner's standing instruction.

## Deliverables
- Creature gait generation in `oxel anims`, the demo creature's clips, frame strips, tests, SPEC 10 text.

## Steps
- [ ] Gait generator for the quadruped rig: idle, walk, run, lunge at given speeds.
- [ ] Foot-slip and loop tests; frame strips inspected.
- [ ] Demo clips; SPEC and docs.

## Acceptance criteria
1. Generating the demo creature's clips twice gives byte-identical files; every cycle loops exactly, and each planted foot moves within 15% of the cycle's speed (a test measures all four feet).
2. The lunge (non-looping) returns to the stance pose it started from and records its strike frame; crossfades between all clips stay within the defined continuity bound, and every foot has a nonzero stance interval in each cycle, at the smallest, demo and largest supported creature sizes.
3. Human clips are byte-identical to before.
4. Frame strips of every creature clip are in `docs/` and were inspected. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Leg IK and foot planting on slopes for creatures (later, after WP-0057's human version); walking and behaviour (WP-0094).

## Progress log

## Review

## Try it

## Handoff
