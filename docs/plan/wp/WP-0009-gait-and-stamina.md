---
id: WP-0009
title: Give the walker walk, run and a stamina-gated sprint
milestone: M2
lane: m2
status: todo
depends_on: [WP-0008]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/src/lib.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
The engine's walker moves at three gaits, walk, run and sprint, with sprint gated by stamina under the user's rules, so every game gets the same sprint feel and the demo's player can show walk, run and sprint animations (M2 step 6).

## Context
- The walker is `oxel_physics::Walker` with its input `Stride` (`crates/oxel-physics/src/walker.rs`, SPEC 5.13 "Walker"). Today `Walker::step` takes one `speed`.
- The user's rules for sprint:
  - Holding Shift sprints; tapping Shift turns sprint on, and it stays on until the player stops moving (no walk input) or runs out of stamina.
  - Stamina drains while sprinting and regenerates otherwise. When it hits 0, sprinting stops and cannot start again until stamina is back to at least 70.
  - If sprint is on (tapped or held) when stamina reaches 70 again, sprinting resumes by itself.
  - Holding Ctrl walks. Running is the default.
- Numbers (tunable, carried in a gait settings struct the game passes, not constants buried in the walker): walk 1.6 m/s, run 3.5 m/s, sprint 6.0 m/s; stamina 0 to 100, draining 12.5 per second while sprinting (about 8 s from full), regenerating 8.33 per second otherwise (about 12 s from empty), 70 to restart after exhaustion. Everything advances per fixed tick, deterministically.
- The walker reports its gait each tick (idle, walk, run, sprint), so games can pick animations and show stamina. WP-0010 uses it to animate the demo's player; this WP adds only the movement, the stamina and the report.
- The demo (`games/demo/src/lib.rs`) binds Shift to sprint and Ctrl to walk; its tour script holds Forward without either, so its paths stay the same, but its dumps gain the walker's new fields: rewrite the dump goldens and check that only those fields changed.
- barrow also builds a `Stride` and dumps its walker; it is a separate repository and breaks on the new fields. The orchestrator fixes it after the merge (the post-merge hook will report it).
- SPEC 5.13's Walker bullet is in owns: describe gaits and stamina there.

## Deliverables
- Gait and stamina in `Walker` and `Stride` (sprint pressed and held, walk held), driven by a gait settings struct; the gait reported each tick.
- The demo's bindings and its updated dump goldens.
- SPEC 5.13 describes gaits and stamina.
- Unit tests, table-driven where they fit.

## Steps
- [ ] Add gaits, stamina and the sprint toggle to the walker.
- [ ] Bind Shift and Ctrl in the demo; rewrite and check its dump goldens.
- [ ] Update SPEC 5.13; tests.

## Acceptance criteria
1. Unit tests pin each rule over ticks: hold Shift sprints and releasing returns to run; a tap keeps sprint on until movement stops; stopping movement turns it off; stamina drains at the set rate while sprinting and regenerates otherwise; at 0 sprinting stops and cannot restart below 70; with sprint still on, it resumes at 70 by itself; Ctrl walks; speeds match the settings.
2. The walker reports idle, walk, run or sprint each tick, and stamina appears in the dump.
3. The demo's tour walks the same path as before (positions, eye and camera angles in its dump are unchanged); only the walker's new fields differ in the dump goldens, and every screenshot golden is unchanged.
4. Two runs give identical dumps; `make lint` passes.

## Verify
```
cargo test -p oxel-physics
cargo test -p oxel-demo
```

## Out of scope
- Animations, the player's body, a stamina bar on screen.
- barrow's update (the orchestrator does it after the merge).

## Progress log

## Review

## Try it

## Handoff
