---
id: WP-0100
title: Craft items from validated recipes, all or nothing
milestone: M4
lane: skills
status: done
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
- [x] Recipe asset format, build checks, typed IDs.
- [x] All-or-nothing `craft`; timed crafting with cancel and refund.
- [x] Saves, dumps, demo scenario, SPEC.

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
- 2026-11-14 20:14 [runner] round 1 started for builder code-hard
- 2026-11-14 20:18 [builder gpt-sol-high] Recipe schema validates named quantities and stations with source locations and generates typed recipe IDs. Atomic and timed transaction code is in place with retained refunds; testing runtime next.
- 2026-11-14 20:19 [builder gpt-sol-high] Atomic crafting and timed state with retained partial refunds implemented. Added transactional failure tests and exact halfway continuation through the save registry. Demo hearth script and documentation added; running focused tests before verification.
- 2026-11-14 20:20 [builder gpt-sol-high] Demo hearth replay and initial runtime tests passed, including existing pinned inventory replay. Expanded halfway test to use real save registry and corrected reference cloning; full verification will compile and exercise that expansion. Documentation and Try it are ready.
- 2026-11-14 20:21 [builder gpt-sol-high] First verification stopped on duplicate_mod from reusing the private story location module. Kept recipe location parsing within its owned source file and clarified specification wording for inventory transactions versus timed state. Re-running verification.
- 2026-11-14 20:21 [builder gpt-sol-high] Verification exposed two additional style lints: test-module placement and a derivable Default implementation. Corrected both and added an explicit generated recipe ID pin.
- 2026-11-14 20:22 [builder gpt-sol-high] WPO verify passed and set status review. make lint, formatting and dependent clippy checks passed. Focused runtime tests: 4 passed, asset recipe validation: 1 passed, demo hearth replay: 1 passed, existing pinned item replay: 1 passed. Full make test was not reported by verify. No commit or version bump made.
- 2026-11-14 20:23 [runner] builder session ran on gpt-sol-high
- 2026-11-14 20:23 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 20:23 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 20:50 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 20:50 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-14 20:50)
The ledger had no open findings, so there are no rulings.

I ran these:
- **Try it**, all three commands: they pass. The demo test passes 1/1, the core crafting tests 4/4, and the asset `craft` lib test 1/1. The printed final dump shows two tokens, `Crafting: Idle`, `errors: []` and the boots-to-token event, as the WP says.
- **`make test`**: exit 0, 76 `test result: ok` lines and no failures. That covers AC4's "existing scenarios, goldens and dumps are unchanged". The builder had noted that verify didn't report the full test run; this one did.
- **Docs**: every claim in docs/crafting.md, the new SPEC 5.18 bullets and the README line matches the code.

Each acceptance criterion holds:
- **AC1**: every invalid kind the WP Context lists is tested with its file, line, column and field. That is unknown input, output and station; zero input and output counts; a duplicate input; and outputs equal to inputs.
- **AC2**: there is a success case, and the missing-input, no-room, too-heavy (2 slots, weight cap 4, output weighs 5) and wrong-station cases each compare `ron::to_string` before and after. A test also covers a later output failing and rolling back an earlier one.
- **AC3**: a craft saved halfway goes through the real save registry (`save::write` and `restore`) and continues the same as the unsaved run. Cancelling and blocked completion both refund the exact stacks, `data: Some(42)` included, once there is room.
- **AC4**: two runs of the demo give identical dumps, the scenario is kept out of the existing runs, and `make test` passes.

I found no determinism problems: there is no HashMap, wall clock or float transcendental, and all maps are BTreeMaps.

FINDING R1-F1 NON-BLOCKING crates/oxel-asset/src/build.rs:73
  Basis: it costs any game that includes the generated `assets.rs`. Every such game now needs `ron` as a direct dependency even if it has no recipes, because `recipes()` is always generated and calls `ron::from_str`. Before this change, a game that called `compile` without story assets didn't need `ron`. The demo has `ron`, so nothing in the tree breaks.
  Problem: `pub fn recipes()` (and `pub mod recipe`) are generated even when `assets/recipe` doesn't exist.
  Fix: generate `recipes()` only when `root.join("recipe")` exists, the way `story()` is generated only when story assets exist.

FINDING R1-F2 NON-BLOCKING crates/oxel-asset/src/craft.rs:84
  Basis: it is inconsistent with the other asset kinds and could fail a build for no reason. `collect` skips names that `ignored()` matches (a leading `.`, `~`, `.swp`), but `craft::load` doesn't. An editor's hidden `.boots.ron` file in `assets/recipe/` would fail the build with "/name: expected lowercase identifier". Recipe errors also stop at the first bad file, while `compile` says it reports every problem.
  Fix: filter paths with `ignored()` the same way `collect` does, and collect all recipe errors before returning.

FINDING R1-F3 NON-BLOCKING crates/oxel-asset/src/craft.rs:270
  Basis: these are rejection paths that `parse` and `load` implement but no test covers. The SPEC 5.18 text the WP adds lists "empty quantity lists" among the build errors, but no test pins their location. I read the code and an empty list should report `/inputs` at the `[` (line 2, column 10 in the test's `GOOD` recipe); a test would confirm it. The bad-file-name check (`/name`) and the syntax-error path (`/recipe`) are untested too. The kinds AC1 refers to through the Context are all tested, so this doesn't block.
  Fix: add `inputs: []` and `outputs: []` cases to the table, plus a `load` test with a badly named file.

FINDING R1-F4 NON-BLOCKING games/demo/data/craft-script.ron:3
  Basis: the demo contradicts its own docs. docs/crafting.md says "games dispatch zero-duration recipes here and timed recipes through `Crafting::start`". The no-room case runs `Craft("token_boots")`, a 4-tick recipe, so it finishes instantly. `craft` never checks `duration`, so any caller can skip the timer.
  Fix: either give the no-room check its own instant hearth recipe, or say in the docs and SPEC that `craft` ignores `duration` on purpose.

ORCHESTRATOR: the WP's Handoff calls the demo scenario's dumps pinned, but the test only checks substrings plus a comparison between two runs in the same process. Only a few values (outcomes, counts) are pinned, not whole dumps. If the owner wants the demo's dumps pinned as files like the other scenarios, that's a criteria change.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-demo --no-default-features --test crafting -- --nocapture
cargo test -p oxel-core --test crafting
cargo test -p oxel-asset craft --lib
```

The hearth script prints a final dump containing two tokens, idle crafting,
no errors and the completed boots-to-token event. Assertions pin missing-input,
no-room and blocked-completion outcomes, halfway elapsed ticks, and output counts.
Core tests cover byte-identical failures, exact save continuation and retained
partial refunds. Asset tests pin the file, line, column and field of invalid recipes.

## Handoff

Recipe names resolve through the existing game item table at runtime; build
validation uses the same declarations. Blocked completion aborts to an explicit
pending refund; outputs never partially commit. Cancellation also retains exact
input stack data, and explicit retries return whatever fits without duplication.
The demo scenario is isolated from the gallery and village so existing saves,
render paths and their golden/dump pins receive no additional state. No version
bump or commit was made; WPO owns both. See docs/crafting.md for the API contract.
