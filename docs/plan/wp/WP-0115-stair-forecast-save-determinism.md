---
id: WP-0115
title: Keep stair forecasts exact across save and load when collision geometry moves
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0114]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/**, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/**, games/demo/src/stairs.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game that saves while collision geometry is moving (for example, a door mid-swing), loads, and continues produces exactly the same run as one that never saved, including the saved stair preparation state.

## Context
- Reported on 2026-11-16 by a game using the engine at 0.120.0. A walker is on a street while a door swings. The game saves at tick 1895, loads, and continues. The resumed run diverges from the uninterrupted one at tick 3378, and only in `StairHistory.bodies`, the speculative continued-input capsule forecasts (`crates/oxel-core/src/anim_state.rs` around 258, built in `crates/oxel-physics/src/walker.rs` around 1910-1940).
  - The first future feet sample differs in the last bits: X -64.11889300397888 against -64.11889300413895, and Z 3281.2104339156067 against 3281.210433917833.
  - With every forecast removed, the complete dumps are identical, and current contacts and entity state still match at the first failure.
- **Likely cause:** the cached suffix is reused when `epoch`, movement, capsule and the next body match. New forecast samples are then stepped with `Character::step` against the collision world. After a load, that world is rebuilt (for example, the door collider is placed at its saved pose rather than moved there tick by tick), and it differs from the live world in the last bits. Confirm this before fixing.
- **Acceptable outcomes (pick one with evidence):**
  1. The collision world rebuilt on load is bit-identical to the live one for the same saved state. For example, set collider poses the same way on both paths, or snap poses, so every query (including the forecast steps) returns the same results. Prefer this when feasible, because it also protects every other query.
  2. The forecast is not exact saved state. It is recomputed deterministically from saved exact inputs after load, the same way the live run computes it, so both runs produce identical forecasts and identical later behaviour. It is not dumped as exact state if it cannot be.

  Either way, rounding or stripping the forecast only in dumps to hide a difference is not acceptable. The game will not do that on its side either.
- The game's reproducer is its own code and not part of this repository. Build an independent engine test, described in Steps.
- Determinism rules apply: no `HashMap`, wall-clock time or std transcendental functions in simulation code.

## Deliverables
- The cause named with evidence; the fix; an engine test that saves during a collision change and continues exactly with stair forecasts.

## Steps
- [ ] Reproduce in an engine test: a walker on or near stairs, a collider that moves between ticks (a door-like body swinging), a save mid-motion, a load into a rebuilt world, and continuation. Compare the full dump, including `StairHistory`, against an uninterrupted run, and confirm the forecast diverges.
- [ ] Find where the rebuilt world differs from the live one, and choose outcome 1 or 2 with evidence.
- [ ] Implement it, and make the test pass for several save ticks, including mid-swing and just after the motion ends.
- [ ] Update SPEC (save and load and collision epoch) if the contract changes; run format, lint and workspace tests.

## Acceptance criteria
1. The engine test saves while a collider moves, loads into a rebuilt world, and continues with full dumps, including `StairHistory`, byte-identical to the uninterrupted run, for at least three save ticks.
2. Existing save-continuation, stairs and grounding tests pass unchanged, or any changed dump or golden is named and explained.
3. No forecast or other state is rounded or removed only in dumps to hide a difference.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing stair planning bounds or the grounding algorithm beyond what exact continuation needs.

## Progress log

## Review

## Try it

## Handoff
