---
id: WP-0125
title: Keep fast chained turns smooth after the pair boundary
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0124]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
At fast turn settings (10 and 15 ticks per quarter), a chained stepping turn's heading speed changes smoothly over the first ticks after a pair boundary, not just on the boundary tick.

## Context
- From WP-0124's review (R1-F1, R1-F2, 2026-11-18, `crates/oxel-physics/src/walker.rs` around 229-236). Read WP-0124's Review and Handoff first.
- **R1-F1 (fix):** WP-0124 fixed the default 60-tick hitch, so the largest speed change on a 130-degree turn fell from 1.34 to 0.21 degrees per tick. At fast rates, though, the linear tail starts at the second sample, so the motion deferred from the first tick all lands on the second. The surge moves one tick later and grows. Largest tick-to-tick speed change, before WP-0124 → now:
  - 10 ticks per quarter, 130 degrees: 7.5 → 10.98 degrees per tick (the first pair peaks at 4.32);
  - 15 ticks per quarter, 130 degrees: 3.50 → 5.03;
  - 15 ticks per quarter, 170 degrees: 2.40 → 3.04;
  - 10 ticks per quarter, 170 degrees: 4.61 → 5.05.

  Fast turns are what a game using the engine plans to use, so this matters. The fix: spread the deferred motion over the pair, for example with a blend weight that fades across the pair instead of a linear tail starting at tick 1. Keep the blended heading monotone.
- **R1-F2 (test or document):** when the incoming speed is over about three times the remainder pair's average speed, the tangent caps at 3 and the boundary speed still drops. For example, a default 92-degree turn goes from 1.5 to about 1.16 degrees per tick. That drop is unavoidable; add a capped test case with a looser stated bound, and note the limit in SPEC or docs.
- **Unchanged:** the default 60-tick behaviour WP-0124 fixed, the pinned demo turn dumps, and WP-0120 to WP-0124's guarantees, unless a change is named and explained.

## Deliverables
- Smooth fast chained turns, a multi-tick speed-change test, a capped-case test, and docs.

## Steps
- [ ] Extend the boundary test to bound the largest speed change over the first several ticks of the chained pair at 10, 15 and 60 ticks per quarter, for 130 and 170 degrees. Confirm it fails on today's code at 10 and 15.
- [ ] Spread the deferred motion so the bound holds while staying monotone; add the capped case with its looser bound.
- [ ] Check the pinned dumps, update SPEC and docs, and run format, lint and workspace tests.

## Acceptance criteria
1. At 10 and 15 ticks per quarter, 130- and 170-degree turns keep the largest tick-to-tick heading-speed change in the chained pair no larger than the largest change inside the first pair, or a stated, justified bound (test), and the turn ends exactly at the aim.
2. The default 60-tick boundary stays at least as smooth as WP-0124 left it, and the capped case is tested and documented.
3. Pinned demo turn dumps are unchanged, or any change is named and explained. `make lint` and `make test` pass.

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
