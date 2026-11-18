---
id: WP-0122
title: Keep chained turns going on a boundary re-aim and scale short re-aims to their arc
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0121]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A stepping turn re-aimed on any tick ends at the newest aim, whatever tick the aim changed on. A short re-aim takes time in proportion to the arc it covers, not a full step pair.

## Context
- Non-blocking findings from WP-0121's review (2026-11-18), all in `crates/oxel-physics/src/walker.rs`. Read WP-0121's Review and Handoff and SPEC "Turning in place" first.
- **R1-F1 (fix):** between chained pairs, after `finish` sets `tick == duration` with the target not yet reached, a new aim less than 45 degrees from the current heading sets `turn.target = self.facing` and drops the continuation.
  - Example: a 0→130-degree turn whose aim moves to 131 degrees on exactly the tick pair 1 ends at 90 degrees stops at 90 degrees, 41 degrees short. The same request one tick earlier or later reaches 131 degrees.
  - The demo's Turn key (`games/demo/src/lib.rs` around 1454) can trigger it.
  - The fix: when a continuation is pending at the boundary, treat an aim ahead in the chain's direction like the mid-pair rules. Clear only for an aim at, or behind, the current heading.
- **R1-F4 (fix):** a retarget inside the remaining arc always takes the full `turn.duration`. At 60 ticks, 45→60 degrees takes 60 more ticks, and the default pair's heading velocity drops from about 1.5 degrees per tick to zero at the retarget.
  - Scale the retarget pair's ticks by the arc it covers (relative to a quarter turn), with a sensible floor, and keep heading and feet continuous.
  - Short, responsive turns are what a game using the engine asked for.
- **R1-F3 (fix):** mid-pair, an aim within 1e-10 rad of the current heading clears the turn, but one 0.01 degrees away starts a full two-step pair with full swing lift. Treat aims below a small angle (state it) as the current heading. Alternatively, let a tiny retarget finish only the swing foot's half.
- **R1-F2 (settle):** two `request_turn` calls in the same tick give order-dependent results. A small reversal followed by another aim can freeze the walker, while that aim alone would turn it. For a pending retarget that replaced an in-progress pair, evaluate the latest aim with the mid-pair rules and clear only when it matches the current heading, so the result depends only on the latest aim. Update SPEC, and the test that currently pins the order-dependent behaviour.
- **Unchanged:** the demo's default turns and pinned turn dumps (`games/demo/tests/headless.rs`, `grounding_turns_repeat_in_fresh_processes`), unless a change is named and explained. WP-0120's and WP-0121's guarantees stay: planted feet, easing, `turn_ticks` scaling and `Walker::is_turning()`.

## Deliverables
- Boundary re-aims that keep chaining, arc-scaled re-aim duration, tiny-aim suppression, order-independent same-tick requests, tests and SPEC text.

## Steps
- [ ] Implement R1-F1, R1-F4, R1-F3 and R1-F2 as described in Context.
- [ ] Test each case at 10, 15 and 60 ticks per quarter turn: re-aim on the boundary tick, short re-aim timing and heading velocity continuity, a 0.01-degree aim, and two same-tick request orders.
- [ ] Update SPEC "Turning in place"; confirm the pinned turn dumps; run format, lint and workspace tests.

## Acceptance criteria
1. The R1-F1 example ends at 131 degrees whichever tick the aim changes on (test).
2. A 45→60-degree re-aim at 60 ticks per quarter takes about a sixth of a pair, not a full pair, with no heading-velocity jump beyond the stated bound (test).
3. A 0.01-degree aim starts no step pair; two same-tick requests give the same result as the last one alone (tests).
4. The pinned default turn dumps are unchanged, or any change is named and explained. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Turning while walking; new animations.

## Progress log

## Review

## Try it

## Handoff
