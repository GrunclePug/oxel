---
id: WP-0120
title: Let games set how long a stepping turn takes, retarget it cleanly and know when it ends
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0113]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/tests/**, crates/oxel-anim/**, crates/oxel-core/src/anim_state.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game chooses how long a stepping turn in place takes. A turn re-aimed mid-way past its start heading does the right thing, and the game can tell exactly when a turn has finished or been cancelled. The demo's current behaviour is unchanged by default.

## Context
- **Requested 2026-11-16 by a game using the engine.** Its character turns on the spot before walking off a large heading change. At today's fixed duration a 180-degree turn takes 2 s, which reads as unresponsive. It wants about 0.3–0.5 s for 180 degrees, roughly 10–15 ticks per quarter turn.
- **Today's code** (`crates/oxel-physics/src/walker.rs`):
  - `request_turn` (around 249) starts a `TurnState` when the heading change is at least 45 degrees. It clamps `angle` to plus or minus 90 degrees from `from`.
  - `finish` (around 927-930) ends a turn at a fixed `t.tick >= 60`, so every quarter turn takes 1 s. A 180-degree turn is two quarters.
  - A `request_turn` during a turn only overwrites `turn.target`. The clamped `angle` stays, so reversing direction still completes toward the old heading.
  - `walker.turning` is `Option<TurnState>`.
- **1. Configurable duration:** add a per-walker turn duration in ticks per quarter turn, on `Gaits` or a walker tuning field (choose and justify). It defaults to 60, so the demo, its dumps and its goldens are unchanged.
  - The foot-plant phases, sole targets, stance lowering and the turn's clip timing scale with it, using the turn grounding from WP-0057, WP-0082 and WP-0105 and keeping its reserves.
  - The turn must still ease and plant correctly at short durations: test 10, 15, 30 and 60 ticks.
  - Saves keep the duration in effect. A save with no stored duration loads as 60.
- **2. Retargeting across the start:** define and implement what happens when `request_turn` is called mid-turn with a target on the other side of the start heading, so the player reverses. The choice is either retargeting the turn smoothly (recomputing `angle` from the current eased heading, with feet staying planted) or cancelling it cleanly and starting a new one. Pick one, document it in SPEC, and test it: no pop in feet or heading, and the final facing equals the newest target.
- **3. End signal:** confirm `walker.turning.is_some()` as the supported way for a game to know a turn is in progress, or add a small explicit query or step result if that is cleaner. Document it in SPEC. Test that it clears exactly on the tick the turn finishes or is cancelled.
- The demo keeps 60 ticks, and dumps and goldens stay byte-identical. Determinism rules apply.

## Deliverables
- Configurable turn duration, defined retarget behaviour, a documented end signal, tests, and SPEC text for the walker turn.

## Steps
- [ ] Add the turn duration setting with a default of 60, and scale the turn's phases, sole targets and timing by it. Keep saves compatible.
- [ ] Implement and test the retarget-across-the-start behaviour.
- [ ] Confirm or add the end-of-turn signal, and test it.
- [ ] Test 10/15/30/60-tick turns for easing, planted feet and exact final facing. Confirm the demo's dumps and goldens are byte-identical. Update SPEC and docs, and run format, lint and workspace tests.

## Acceptance criteria
1. A walker's turn duration is configurable, with a default of 60 ticks per quarter turn. Turns of 10, 15, 30 and 60 ticks per quarter ease without a pop, keep the planted feet within the existing turn grounding bounds and end exactly at the target heading (tests).
2. Retargeting past the start heading follows the documented rule, with no heading or foot pop, and ends at the newest target (test).
3. The game-facing signal for "turn in progress" is documented and clears exactly on the finish or cancel tick (test).
4. The demo's dumps and goldens are byte-identical, and older saves load. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Turning while walking (this WP covers turns in place); new turn animations.

## Progress log

## Review

## Try it

## Handoff
