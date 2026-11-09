---
id: WP-0015
title: Fade back to the previous clip without a snap
milestone: M2
lane: m2
status: todo
depends_on: [WP-0014]
builder: code
reviewer: review
owns: [crates/oxel-core/src/anim_state.rs, crates/oxel-anim/**, crates/oxel-render/tests/**, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
Switching an `AnimState` back to the clip it is still fading from reverses the fade from where it stands, keeping that clip's phase, so a gait that blips for a tick or two (run, idle, run) never shows a pose jump.

## Context
- `AnimState::play` (`crates/oxel-core/src/anim_state.rs`) moves `current` to `previous` and cuts any fade in progress short. `oxel_anim::fade_weight` measures the fade from `current.start`, so the fade and the clip's phase share one tick.
- Found in a game (same gait code as the demo's `step_player`, `games/demo/src/lib.rs`): Back held to tick 524, nothing at 525, Forward from 526. The snapshot at 526 shows run at full weight at its old phase; at 527 idle shows at full weight (the new run clip starts at weight 0 over `previous = idle`), then run fades in from phase 0. The player sees the body jump to idle for one frame and the run cycle restart.
- Wanted: when `play` is asked for the anim that `previous` holds while the fade still runs, the state swaps back, keeps that clip's start tick (its phase), and fades in from the weight it had, so the pose is continuous across the switch. Other switches keep today's behaviour. This likely means the fade gets its own start tick instead of reusing `current.start`, which changes `AnimState`'s fields and the dumps that carry it: the demo's dumps may change only in those fields, and the rendered goldens must not change unless a recorded run has such a blip (look at any that do).
- SPEC 5.15 "Animation state, not poses" describes the state; update it for the fade's own start and the reversal (the user approved this fix).

## Deliverables
- The reversal in `AnimState::play` and the matching weight in `oxel-anim`; unit tests in both crates.
- Dumps or goldens updated only where the new fields or a recorded blip change them; SPEC 5.15.

## Steps
- [ ] Give the fade its own start; reverse a fade back to `previous`.
- [ ] Unit tests; the demo's goldens; SPEC.

## Acceptance criteria
1. A unit test plays run, then idle at tick t, then run at t+1 (fade 8): the sampled pose at every tick from t-1 to t+9 differs from its neighbour by no more than one tick of the fade's step, and run keeps its original start tick.
2. Switching to a third clip mid-fade behaves as before (the older clip drops out), shown by a unit test.
3. Rendered goldens are unchanged except where a recorded run contains a blip, each looked at; dumps change only in the `AnimState` fields.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-anim
cargo test -p oxel-demo
```

## Out of scope
- Blend trees, more than two clips, per-gait fade lengths.

## Progress log

## Review

## Try it

## Handoff
