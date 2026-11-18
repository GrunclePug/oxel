---
id: WP-0123
title: Scale remainder and past-endpoint turn pairs to their arc
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0122]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A stepping turn's time is proportional to the angle it still has to turn, wherever the aim changes. Remainder pairs and same-direction aims past a pair's end take time in proportion to their arc, so time no longer jumps around a pair boundary.

## Context
- From WP-0122's review 3 (R3-F1, 2026-11-18, `crates/oxel-physics/src/walker.rs` around 438). Read WP-0122's Review and Handoff and SPEC "Turning in place" first.
- **Today:** WP-0122 arc-scales retargets inside a pair, with a floor of `MIN_RETARGET_TICKS`. But same-direction aims at or past the pair's endpoint, and the remainder pairs after a capped retarget, use the full captured duration. So at 60 ticks per quarter:
  - a 130-degree turn re-aimed to 131 degrees takes 61, 60 or 119 ticks, depending on the tick;
  - a 130-degree turn re-aimed to 0 degrees takes 59, 60 or 120 ticks, and just after the boundary a 0.67-degree remainder costs a full 60-tick pair.
- **Decided (coordinator, 2026-11-18, under the owner's standing rule):**
  - Make every pair's duration proportional to the arc it covers: a quarter turn takes `turn_ticks`, and less takes less, with the existing floor. This applies to remainder pairs and to chained pairs created by same-direction aims past the endpoint.
  - Change SPEC's chaining rule to match.
  - Full quarter-turn pairs keep `turn_ticks` exactly, so the demo's default turns and their pinned dumps should be unchanged. Check them; if a final remainder pair in the demo's turning script shortens, name the changed dumps and update the pinned hashes in `games/demo/tests/headless.rs` with the reason.
- **Also fix:** WP-0120 review R1-F2, the `as` cast at `walker.rs` around 200 (`(... ).round() as u32`). Use a checked conversion, or an `#[expect]` with a reason, per the Rust conventions.
- **Unchanged:** WP-0120's, WP-0121's and WP-0122's guarantees: planted feet, easing, no pops, ending at the newest aim, `Walker::is_turning()` semantics and same-tick order independence.

## Deliverables
- Arc-proportional timing for every pair, SPEC chaining text, the checked cast, and tests.

## Steps
- [ ] Arc-scale remainder pairs and past-endpoint chained pairs with the existing floor, and replace the `as` cast.
- [ ] Test the R3-F1 examples before, at and after the boundary at 10, 15 and 60 ticks per quarter: total ticks are monotonic in the requested angle, with no jump at the boundary, and each turn ends exactly at the aim.
- [ ] Update SPEC "Turning in place"; check or update the pinned turn hashes with a reason; run format, lint and workspace tests.

## Acceptance criteria
1. At 60 ticks per quarter, 130→131 degrees and 130→0 degrees take the same number of ticks (within the floor) whichever tick the aim changes on, and a 0.67-degree remainder takes about the floor, not a full pair (tests).
2. Full quarter-turn pairs still take exactly `turn_ticks`. The walker ends exactly at the aim, with no heading or foot pop (tests).
3. The `as` cast is replaced or justified. Pinned turn dumps are unchanged, or any change is named and explained.
4. `make lint` and `make test` pass.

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
