# Gathering

Put resource kinds under `assets/gather/`. The ordinary asset build entry points
validate them against the supplied item names and generate `assets::gather::NAME`
IDs plus `assets::gather_kinds()`. Accessors are emitted only when the directory
exists, as for recipes. Files are sorted; hidden editor files are ignored and
errors across files are reported together with file, line, column and field.

```ron
(yields: [(item: "berry", weight: 1, min: 1, max: 3)],
 range: 2.0, duration: 60, harvests: 2, respawn_hours: 6.0)
```

One weighted entry is chosen per harvest; counts include both endpoints. Weights
must be positive and sum within u32, count ranges must be positive and ordered,
and range and respawn hours must be finite and positive. Duration zero completes
on the first tick. Item names resolve through the game table at completion.

`oxel_core::gather::ResourceNode` owns its tuning snapshot, position, seed,
lifetime harvest counter, remaining charges, depletion time and active character
with elapsed ticks. Call `start`, then `refresh(total_hours)` and `tick` each fixed
tick. Range is measured between the supplied character point and node position.
Leaving range or `cancel` discards progress without yielding or consuming a charge.
Only the active character can advance or cancel her work.

Completion uses only the node seed and lifetime counter. `ItemLog::pick_up`
records what fits; the returned remainder belongs to the game and must be dropped
or otherwise retained. Even a completely full pack consumes a charge. An invalid
runtime item leaves the node, inventory and log unchanged. There is one selected
stack, so delivery and charge consumption have no fallible operation between them.

Pass cumulative hours since game start, including time while a chunk is absent.
Each node retains the largest finite time observed; backward jumps cannot undo
regrowth or move the depletion clock backward. On depletion it records that
high-water mark. At the respawn deadline all charges return, without resetting
the lifetime counter. Invalid clock values are ignored. Persist `NodeStore` as
game resource state and keep entries on chunk unload; `load` reuses saved state
and catches up the clock. Its dump includes unloaded nodes in key order.
`gather::register` supports component saves and `gather::dump` component dumps.

`oxel_terrain::scatter::scatter` samples the simulation's immutable `World`, never
renderer foliage. Supply kind IDs, probabilities by biome and a minimum upward
normal component. Its fixed 8 m lattice assigns cells to floor-divided 64 m chunks
(including negatives), with jitter inside each cell. Keys are kind plus global
cell coordinates. Output is sorted by kind, z then x, with water and steep slopes
rejected. Use the placement key and seed to construct a resource node. Kind IDs
must stay stable when changing a released game's catalog.

The isolated demo scenario places berry and herb kinds beside the village,
feeding existing token recipes without adding items to the shared catalog.
Its cumulative `GatherClock` uses the village day-length formula, advances away
from the village and never wraps at 24. This keeps existing village dumps intact.
The script includes depletion, mid-work save/load, time away and regrowth.

```
cargo test -p oxel-demo --no-default-features --test gather -- --nocapture
```

Committed exact dumps at three operations are checked again in a fresh process.
`make golden` refreshes these pins through `OXEL_BLESS`. Asset diagnostics use
paths relative to the asset root. Invalid runtime yield tuning or an unresolved
yield item reports `ItemError::InvalidGather`.
