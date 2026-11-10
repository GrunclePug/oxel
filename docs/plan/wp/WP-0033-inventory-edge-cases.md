---
id: WP-0033
title: Fix the inventory's edge cases found in review
milestone: M4
lane: play
status: done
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
- [x] Fix F1 and F4 with tests.
- [x] Tests for F2; rework the scripted replay for F3.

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
- 2026-11-09 19:39 [runner] round 1 started for builder code
- 2026-11-09 19:40 [builder claude-opus-low] F1 to F4 fixed with tests, SPEC 5.18 updated; running verify
- 2026-11-09 19:40 [builder claude-opus-low] F2 tests and F3 replay rework done
- 2026-11-09 19:41 [runner] builder session ran on claude-opus-low
- 2026-11-09 19:41 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 19:50 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 19:50 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 19:50)
No open findings in the ledger, and nothing to rule on.

I checked each of the four fixes against the code and by running commands:

- **F1** (`crates/oxel-core/src/items.rs:390`): the merge arm now needs `dst.count < def.max_stack`; otherwise the two stacks swap. A non-zero `put` is now guaranteed, so the old `take_raw(from, 0)` → `ZeroCount` path can no longer be reached. The table case at `items.rs:1077-1085` starts from arrows 15 and 20 (full) and ends with 20 and 15, so the swap shows in the result. The doc comment (`items.rs:368-374`, whose error list no longer needs `ZeroCount`) and SPEC 5.18 (`SPEC.md:415`) both match the code. Criterion 1 is met.
- **F4** (`items.rs:194-203`): `fold(0u32, saturating_add)` with the meaning documented ("at least that many"). The caller `remove` (`items.rs:289`) stays correct when the count saturates: any `want ≤ u32::MAX` passes the check, and the real stacks are then drained. The test at `items.rs:1286` uses u32::MAX + 5. Criterion 4 is met.
- **F2** (`items.rs:1295-1326`): with the stackable javelin, the slot doesn't empty, so the sword goes back through `add` into the first empty slot, and unequipping merges the javelin back into its stack. `equip_then_unequip_round_trips` compares the whole inventory and equipment to how they started. Criterion 2 is met.
- **F3** (`crates/oxel-core/tests/items.rs`): I traced the script by hand. Coins in the pack are 20, 10, 10, 30, 20, 20, 40, 30, 30, 30, so they never fill all three slots. Weight peaks at 340 of 400 at tick 8. The hand holds knife 0 from tick 2, knife 4 from tick 6 and knife 8 from tick 10, so ticks 6 and 10 equip into an occupied slot. Every `pick_up`, `move_to` and `drop_from` result is asserted, no `let _` is left, and the last dump pins `data: Some(8)` in the main hand. Criterion 3 is met.

What I ran:
- `cargo test -p oxel-core items`: 17 unit tests plus `scripted_items_replay_identically`, all passed.
- `make lint`: clean.
- `make test`: a full run, with 0 lines matching `FAILED`, a non-zero `failed` count, or `^error`. Criterion 5 is met.
- `git status`: only `SPEC.md`, the two item files and the WP file changed. All four are owned by the WP; `README.md` and `Cargo.lock` are untouched.

The Try it command `cargo test -p oxel-core items` exists and runs the inventory tests. I found no determinism problems: no hash containers, no clock, no float maths. I also found nothing wrong in the Handoff's claims.

FINDING R1-F1 NON-BLOCKING crates/oxel-core/tests/items.rs:120-123
  Basis: the test is weaker than its comment. The comment says knives 0 and 4 "went back to the pack", but the check searches for the stack text anywhere in the whole dump.
  Problem: `last.contains("Some((item: (3), count: 1, data: Some(0)))")` would also pass if that knife turned up in the chest's inventory or in the `items` log rather than the hero's pack. That can't happen with today's script, since the chest only ever holds coins and the tick-11 log only records a coin drop. It would only matter if the script changes later.
  Fix: pin the hero's full `"Inventory"` line from the last dump (coins 30, knife 0, knife 4 in slot order), so the check also covers slot placement and the sort.

VERDICT: PASS

## Try it
Nothing to try by hand: the inventory is library code with no demo surface yet; `cargo test -p oxel-core items` exercises it.

## Handoff
- F1: `move_within` onto a full matching stack now swaps (table case "onto a full matching stack swaps"); doc and SPEC 5.18 say so.
- F4: `count` saturates at `u32::MAX` ("at least that many"), documented in the doc and SPEC; `count_saturates_instead_of_overflowing` uses stacks of u32::MAX + 5 (the old `.sum()` panics there in debug).
- F2: `equipping_from_a_stack_adds_the_old_item_back` (stackable javelin, old sword returned via `add`, then unequip merges back) and `equip_then_unequip_round_trips`.
- F3: the replay picks up 20 coins and a knife each round (both asserted `Ok(None)`), asserts the move and drop results, equips the newest knife into an occupied hand at ticks 6 and 10, and pins the last dump: knife 8 in the main hand, knives 0 and 4 in the pack.
