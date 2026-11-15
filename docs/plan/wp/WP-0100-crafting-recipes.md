---
id: WP-0100
title: Craft items from validated recipes, all or nothing
milestone: M4
lane: skills
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/crafting.rs, crates/oxel-core/src/items.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/crafting*, crates/oxel-asset/src/craft.rs, crates/oxel-asset/src/build.rs, crates/oxel-asset/src/lib.rs, crates/oxel-asset/tests/craft*, games/demo/src/crafting.rs, games/demo/src/lib.rs, games/demo/build.rs, games/demo/assets/recipe/**, games/demo/data/craft*, games/demo/tests/crafting*, SPEC.md, README.md, docs/crafting.md]
delegate: none
mode: single
skills: []
---

## Goal
A game defines crafting recipes as validated text assets and crafts them over an `Inventory` deterministically and all or nothing, instantly or over time, with progress that saves, loads and dumps. Recipes, items and balance stay in the game.

## Context
- SPEC 5.18 (items, inventories and equipment: the engine never names an item; every operation is a pure function that changes nothing when it fails, returning an `ItemError`), 5.14 (the story assets' build checks: item names from the game's item table via `build::compile_with_items`, errors naming file, line, column and field), 4 (saves and dumps). Requested by a game for its "life skills" step (gathering, fishing, cooking with a UI).
- **Recipe assets:** RON files under `assets/recipe/`, each with inputs (item name, count), outputs (item name, count), an optional station kind (a game-defined name such as `hearth`, `campfire`, `workbench`) and a duration in ticks (0 for instant). Checked when the game builds, against the game's item names (the same mechanism as story items) and its station kinds: unknown items or stations, zero counts, duplicate inputs, and outputs equal to inputs are errors with file, line, column and field. Typed recipe IDs are generated like other assets.
- **Build API:** `build::compile_with_items` today takes item names and validates only story assets. Add a recipe compile step that takes the game's item names (resolving names to `ItemId`s through the game's table at runtime, or generating the mapping; choose and say why) and the game's station catalog, with the same error reporting. `games/demo/build.rs` is also touched by WP-0095 (animation events) and WP-0088; merge whichever lands second carefully.
- **`craft`:** a pure, all-or-nothing operation over an `Inventory` (and the `ItemTable`): it fails without changing anything when an input is missing, the outputs don't fit (slots or weight, counting the inputs removed), or the station requirement isn't met (the game says which station, if any, the crafter stands at). On success it removes the inputs and adds the outputs in a fixed order. `Inventory::add` can partly succeed, so stage the whole transaction on a copy (or check capacity exactly first) and commit it with its events only when it fully succeeds. Keep per-stack data `D` through removal and refund. If a station failure needs its own `ItemError` variant, add it in `items.rs`.
- **Timed crafts:** a `Crafting` component holds a recipe in progress, its elapsed ticks and the inputs it took. Taking the inputs at the start means a refund can fail if the pack has filled up meanwhile: hold the taken inputs (with their per-stack data) in the component as a saved pending refund, so completion that no longer fits, and cancellation, never lose or duplicate items: what doesn't fit stays pending until there's room (or is handed back to the game to drop; define it). Test blocked completion and blocked cancellation for loss and duplication. It saves and loads exactly and appears in dumps. Events record what was crafted, like `ItemLog`.
- **Demo:** a hearth station and two or three recipes in a small scenario (its own script and pins), with a craft that fails for want of an input and one that fails for want of room.
- SPEC 5.18 wording: decide with Sol at the time, under the owner's standing instruction.

## Deliverables
- Recipe assets with build checks and typed IDs; `craft`; the timed `Crafting` component with saves and dumps; the demo scenario; SPEC text.

## Steps
- [ ] Recipe asset format, build checks, typed IDs.
- [ ] All-or-nothing `craft`; timed crafting with cancel and refund.
- [ ] Saves, dumps, demo scenario, SPEC.

## Acceptance criteria
1. Build-check tests: each invalid recipe kind fails with the file, line, column and field named.
2. `craft` tests: success; missing input, no room, too heavy and wrong station each fail with the inventory byte-identical before and after.
3. A timed craft saved halfway continues identically after a load; cancelling refunds the inputs exactly.
4. The demo scenario's dumps are identical across runs; existing scenarios, goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Crafting UI layouts (the game's), skill levels or quality tiers, any game's recipes.

## Progress log

## Review

## Try it

## Handoff
