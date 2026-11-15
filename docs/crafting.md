# Crafting

Recipes belong to the game. Put RON files in `assets/recipe/` and call
`oxel_asset::build::compile_with_recipes("assets", &item_names, &station_names)`
from its build script. Names must be lowercase identifiers; file order determines
the generated `assets::recipe::NAME` constants (`RecipeId`).

```ron
(
    inputs: [(item: "ore", count: 2)],
    outputs: [(item: "ingot", count: 1)],
    station: Some("forge"),
    duration: 120,
)
```

The build rejects unknown items or stations, empty quantities, zero counts,
duplicate inputs and outputs whose total quantities equal the inputs, with file,
line, column and field. `station` defaults to `None`; duration is in fixed ticks
and zero means instant. Repeated output items are allowed and added in file order.

`assets::recipes()` returns the validated definitions in ID order. Resolve each
with `oxel_core::crafting::Recipe::resolve(id, asset, lookup)`, where `lookup`
uses the same item table that supplied build names. Runtime resolution avoids a
second generated item ID mapping that could drift from game definitions.

`crafting::craft` stages input removal and output addition on an inventory copy,
then commits only when every output fits. It checks the station and item table
before mutating anything. It can apply any recipe immediately; games dispatch
zero-duration recipes here and timed recipes through `Crafting::start`.
`CraftLog::craft` also records the successful transaction. Produced stacks have
no per-stack data; consumed stacks preserve data when held for refunds.

`Crafting<D>` is a component with `Idle`, `Working` and `Refund` states. Starting
checks the station once and holds exact input stacks outside the pack. Call
`tick` once per simulation tick. Completion stages all outputs; if they no longer
fit, it returns `NoRoom`, commits no outputs and switches to a refund. `cancel`
also switches to a refund. Call `refund` to return whatever fits. Leftovers stay
in the component, with their data intact, until a later explicit retry succeeds.
Repeated cancellation and refund calls cannot duplicate items. A new craft is
rejected until work and refunds have finished. The recipe snapshot in progress
keeps duration and outputs stable across balance changes.

Use `crafting::register::<D>(&mut registry)` for saves and
`log.dump::<D>(sim, dump)` for the `Crafting` components and `crafting` event
resource. Save `CraftLog` through `GameState` if events must also survive a load;
clear it at the start of each tick, like `ItemLog`.

The demo's isolated hearth scenario is `games/demo/data/craft-script.ron`.
Its `Craft` command dispatches zero-duration recipes immediately and waits through
`Crafting::start` and the required ticks for timed recipes. A failed waited attempt
restores the original pack; `Start` exposes progress and refunds for explicit control.
`Craft` during active `Start` work rejects the script with its one-based step number.
It uses the existing demo items, a one-slot pack, and three independently
authored recipes. Its regression test checks missing inputs, insufficient space,
blocked timed completion, refunds, halfway progress and exact committed dumps
(checked again in a fresh process):

```
cargo test -p oxel-demo --no-default-features --test crafting -- --nocapture
```

The printed final dump has two tokens, idle crafting, an empty error list and one
completed boots-to-token event. This scenario has no renderer or window and adds
no state to the existing gallery or village runs.
`make golden` refreshes the committed crafting dumps through `OXEL_BLESS`.
