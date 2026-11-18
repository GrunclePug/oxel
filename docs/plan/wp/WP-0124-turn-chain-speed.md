---
id: WP-0124
title: Carry turning speed across a chained turn pair
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0123]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A stepping turn over 90 degrees keeps turning smoothly where one step pair hands over to the next, with no slowdown or surge at the boundary.

## Context
- From WP-0123's review (R1-F1 and R1-F2, 2026-11-18). Read WP-0123's Review and Handoff first.
- **R1-F1 (fix):** since WP-0123, a same-direction chained pair created in `finish()` (`crates/oxel-physics/src/walker.rs` around 1178) uses its own arc-scaled timing and starts its eased curve from rest.
  - On a default 60-tick, 130-degree turn, the first pair turns linearly at 1.5 degrees per tick. The 40-degree remainder over 27 ticks then starts at about 0.16 degrees per tick and peaks at about 2.2 degrees per tick.
  - The body nearly stops at the boundary, then turns faster than the quarter-turn rate. It's a visible hitch, though not a pop.
  - Same-direction retargets already carry speed (`heading_tangent` in `retarget`). The fix is to seed the chained pair's `heading_tangent` from `facing - completed.heading_at(completed.duration - 1)`, the way `retarget` does.
- **R1-F2 (optional):** a reversal of 90.16 degrees leaves a 0.16-degree remainder that pays the 4-tick floor, so it takes 64 ticks instead of about 60. Fold a final remainder below `TURN_AIM_DEADBAND` into the preceding pair if that is simple; otherwise leave it documented.
- **Unchanged:** WP-0120 to WP-0123's guarantees (planted feet, ending at the newest aim, arc-scaled timing, `is_turning()`, same-tick order independence) and the pinned demo turn dumps, unless a change is named and explained.

## Deliverables
- Speed-continuous chained pairs, a test that bounds heading-speed change across chained boundaries, and the optional remainder fold.

## Steps
- [ ] Seed chained same-direction pairs with the completed pair's heading speed.
- [ ] Add a test bounding the per-tick heading-speed change across chained boundaries for 130- and 170-degree turns at 10, 15 and 60 ticks per quarter.
- [ ] Optionally fold sub-deadband final remainders. Check the pinned dumps, then run format, lint and workspace tests.

## Acceptance criteria
1. Across a chained same-direction boundary, the per-tick heading-speed change stays within a stated bound well below the old near-stop (test), and the turn still ends exactly at the aim.
2. Pinned demo turn dumps are unchanged, or any change is named and explained.
3. `make lint` and `make test` pass.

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
