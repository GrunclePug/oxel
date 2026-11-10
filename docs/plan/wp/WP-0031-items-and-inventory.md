---
id: WP-0031
title: Add items, inventories and equipment slots
milestone: M4
lane: play
status: done
depends_on: [WP-0029]
builder: code
reviewer: review
owns: [crates/oxel-core/src/items.rs, crates/oxel-core/src/items/**, crates/oxel-core/src/lib.rs, crates/oxel-core/src/dump.rs, crates/oxel-core/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
Games can give characters and containers inventories of items: stacks with counts, weight and slot limits, moving and splitting stacks, equipment slots with rules about what fits, and pick-up and drop events, all deterministic and in the dump.

## Context
- Oxel's first game is an exploration RPG with gathering, crafting, trade and equipment; later games (a GTA-like, a Wildlands-like) have weapons and loadouts. The engine provides the containers and rules; each game defines its own items.
- **Item definitions are the game's:** a game passes an item table (ID newtype, max stack, weight, which equipment slots accept it, and a game-defined kind it can match on), built from its own data; the engine never names an item. A later WP may move definitions into a validated asset format; keep the table a plain struct the asset layer could fill.
- **Inventory:** ordered slots (fixed count or unbounded, with an optional weight limit), stacks merge up to max stack, add returns what didn't fit, remove by ID and count, move and split between inventories, sort by a stable key. **Equipment:** named slots (the game declares them, e.g. head, body, main hand) with an accept rule from the item table; equipping swaps with the inventory atomically or fails with a reason. Item instances that need state (durability, a unique ID) are an optional per-stack data field the game defines (serde-able, for WP-0028's saves).
- No `HashMap` (determinism); ordered `Vec` or `BTreeMap`. Every operation is a pure function of the state and inputs; errors are an enum.
- Dump: inventories and equipment of entities appear in the dump in key order.

## Deliverables
- `oxel_core::items`: item table, inventory, equipment, operations and errors; dump fields; SPEC section; table-driven tests.

## Steps
- [x] Item table and inventory with stacking, limits, move and split.
- [x] Equipment slots and swap; dump; SPEC.

## Acceptance criteria
1. Table-driven tests cover: adding beyond a stack size, beyond the slot count and beyond the weight limit (what fits goes in, the rest is returned), removing more than present, moving and splitting stacks, sorting stability.
2. Equipping an item into a slot that doesn't accept it fails with a reason and leaves both sides unchanged; equipping into an occupied slot swaps atomically.
3. Dumps include inventories and equipment, and a scripted test replays identically.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
```

## Out of scope
- UI, item models on the body, loot tables, crafting recipes, trading prices.

## Progress log
- 2026-11-09 19:18 [runner] round 1 started for builder code
- 2026-11-09 19:23 [builder claude-opus-low] items module, equipment, log, dump, SPEC 5.18 and tests done; next verify
- 2026-11-09 19:23 [builder claude-opus-low] step 2 done
- 2026-11-09 19:24 [runner] builder session ran on claude-opus-low
- 2026-11-09 19:24 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 19:30 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 19:30 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 19:30)
No ledger findings were open, and this review raises no blocking ones. `make lint` is clean and `make test` passed. The Try it command, `cargo test -p oxel-core items -- --nocapture`, runs the 14 `items::tests` unit tests plus `scripted_items_replay_identically`, all passing, exactly as the Handoff says.

FINDING R1-F1 NON-BLOCKING crates/oxel-core/src/items.rs:386-393
  Basis: wrong result for an ordinary inventory action, and SPEC 5.18 says `move_within` "moves a slot onto another (into an empty slot, merging into a matching stack, or swapping)". I found this by reading the code; I didn't reproduce it with a command, because that needs a scratch test file and this review doesn't edit files.
  Problem: moving a stack onto a matching stack that is already full (slot 0 holds 20 of 20 arrows, then `move_within(t, 1, 0)`) gives `put = 0`. The code then calls `take_raw(from, 0)`, which returns `Err(ZeroCount)` ("count is 0"). Nothing in the inventory changes, but the caller gets an error the doc comment doesn't list, for a move that isn't invalid. No test covers merging onto a full stack.
  Fix: when `put == 0`, swap the two slots or return `Ok(())` without moving anything (and say which in the doc and SPEC). Add a table case for it.

FINDING R1-F2 NON-BLOCKING crates/oxel-core/src/items.rs:559-566
  Basis: test gap on criterion 2's swap path.
  Problem: when the inventory slot being equipped from doesn't empty (a stackable equippable item), the old item goes back through `next.add`. No test covers that branch, and none covers a successful `unequip`. Only the "old item takes the emptied slot" branch and the two `NoRoom` failures are tested.
  Fix: add a case with an item whose `max_stack` is above 1 and accepted by a slot, plus a successful unequip round trip.

FINDING R1-F3 NON-BLOCKING crates/oxel-core/tests/items.rs:52-70
  Basis: the scripted replay exercises less than it seems to.
  Problem: at tick 4 the 70 coins fill all three slots, so `log.pick_up(... knife)` returns `Ok(Some(knife))` and the knife is silently thrown away. From then on the equip branch (ticks 6 and 10) does nothing, so the scripted run never equips into an occupied slot. Errors from `move_to` and `drop_from` are also discarded with `let _`. The "main hand" check on the last dump always passes, because the slot name is printed even when the slot is empty.
  Fix: give the hero more slots, or pick the knife up before the coins, so later ticks swap knives. Assert that `pick_up` returned `None`, and pin a later equipment line.

FINDING R1-F4 NON-BLOCKING crates/oxel-core/src/items.rs:195-202
  Basis: robustness, low priority.
  Problem: `count` adds up the stacks as `u32`. An unbounded inventory with many large stacks of one item can push the sum past `u32::MAX`, which panics in debug builds (and wraps in release, after which `remove` misjudges `NotEnough`). This only happens with extreme values.
  Fix: add up in `u64`, or use `checked_add`/`saturating_add` and decide what an overflow means.

Areas where I found nothing wrong:
- **Weight limits and stacking:** the weight-limited `add` arithmetic, and merging with stack data, are correct.
- **Failed moves:** `move_to` restores what didn't fit, and an error leaves both inventories unchanged.
- **Split and sort:** `split` handles fixed and unbounded inventories correctly. `sort` uses `sort_by_cached_key`, which is stable, and fixed inventories keep their empty slots last.
- **Atomic equip:** `equip` and `unequip` work on a clone, so a failure changes nothing.
- **Dump:** registration order and key order are correct, and match `Dump::component` and `Dump::resource` in `dump.rs`.
- **Determinism:** no `HashMap`, floats or wall-clock time.
- **Docs and exports:** every public item has doc comments, and `lib.rs` re-exports the new types.
- **SPEC:** placing 5.18 before 5.14 follows the file's existing order (5.15 to 5.17 already sit there). The 5.11 bullet matches the code, and M4 already lists "items and inventory".
- **Acceptance criteria:** the unit tests cover criteria 1 and 2, `tests/items.rs` covers criterion 3, and criterion 4 is met.

ORCHESTRATOR: README.md's Features list names other engine systems (for example "Swimming and diving") but has no entry for items, inventories and equipment. README.md isn't in this WP's owns, so a later WP, or a change to the owns, should add one feature bullet.

VERDICT: PASS

## Try it
```
cargo test -p oxel-core items -- --nocapture
```
Look for 14 unit tests in `items::tests` and `scripted_items_replay_identically` passing. Nothing renders: the module has no UI and the demo does not use it yet.

## Handoff
- `crates/oxel-core/src/items.rs`: `ItemTable`/`ItemDef`/`ItemId`, `Stack` with optional game data, `Inventory` (fixed or unbounded, weight limit; add, remove, take, move_to, move_within, split, sort), `Equipment` (named slots, atomic equip swap and unequip), `ItemLog` (pick-up and drop events, `dump`). Errors are `ItemError`. Exported from `oxel_core`.
- Weights are whole numbers (u32 per item, u64 totals), so there is no float rounding. Equip moves one item; equipped items do not count toward inventory weight.
- Criteria: 1 `add_fills_what_fits_and_returns_the_rest`, `remove_by_id_and_count`, `moving_between_inventories`, `moving_within_and_splitting`, `sorting_is_stable`; 2 `equipping_checks_the_accept_rule`, `equipping_into_an_occupied_slot_swaps`, `swap_that_cannot_fit_back_changes_nothing`; 3 `tests/items.rs` (dumps compared across two runs, one equipment line pinned).
- SPEC: new section 5.18 and one bullet in 5.11.
- Ran: `cargo test -p oxel-core items` (14 + 1 pass), `cargo clippy -p oxel-core --all-targets -- -D warnings` (clean).
