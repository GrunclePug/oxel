---
id: WP-0031
title: Add items, inventories and equipment slots
milestone: M4
lane: play
status: todo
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
- [ ] Item table and inventory with stacking, limits, move and split.
- [ ] Equipment slots and swap; dump; SPEC.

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

## Review

## Try it

## Handoff
