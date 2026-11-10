---
id: WP-0033
title: Fix the inventory's edge cases found in review
milestone: M4
lane: play
status: todo
depends_on: [WP-0031]
builder: code
reviewer: review
owns: [crates/oxel-core/src/items.rs, crates/oxel-core/tests/items.rs, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
The inventory from WP-0031 behaves correctly at its edges, and its tests exercise the paths they claim to.

## Context
- WP-0031's review (read its `## Review`, findings R1-F1 to R1-F4) passed it with four non-blocking findings; fix all four:
  - F1: `move_within` onto a full matching stack returns `Err(ZeroCount)`; swap the two stacks instead (a player dragging arrows onto a full arrow stack expects a swap or nothing, not an error) and say so in the doc and SPEC 5.18; table case.
  - F2: no test for equipping a stackable equippable item (the old item goes back via `add`), nor a successful `unequip` round trip; add them.
  - F3: the scripted replay (`tests/items.rs`) throws the knife away at tick 4 and never swaps equipment; fix the script so it equips into an occupied slot, assert `pick_up` results, stop discarding errors with `let _`, and pin a later equipment line in the dump.
  - F4: `count` sums `u32` and can overflow; sum in `u64` (or saturate) and state what an overflow means.

## Deliverables
- The four fixes with tests; SPEC 5.18 updated for the move rule.

## Steps
- [ ] Fix F1 and F4 with tests.
- [ ] Tests for F2; rework the scripted replay for F3.

## Acceptance criteria
1. A table case moves a stack onto a full matching stack and the two swap.
2. Tests cover a stackable equip and an unequip round trip.
3. The scripted replay equips into an occupied slot, asserts each pick-up's result and pins an equipment line from a late dump.
4. `count` cannot overflow (test with stacks summing above `u32::MAX`, or a documented saturation).
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
```

## Out of scope
- New inventory features.

## Progress log

## Review

## Try it

## Handoff
