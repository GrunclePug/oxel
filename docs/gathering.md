# Gathering

Put resource kinds under `assets/gather/`. Call
`oxel_lifeskill::build::compile("assets", &items, &stations)` once for both
gathering and crafting. Use an empty station slice if there are no stations.
The generated `lifeskill.rs` provides `assets::gather::NAME` IDs and
`assets::gather_kinds()` when included in the game's assets module. Accessors are emitted only when the directory
exists, as for recipes. Files are sorted; hidden editor files are ignored and
errors across files are reported together with file, line, column and field.

```ron
(yields: [(item: "berry", weight: 1, min: 1, max: 3)],
 range: 2.0, duration: 60, harvests: 2, respawn_hours: 6.0)
```

One weighted entry is chosen per harvest; counts include both endpoints. Weights
must be positive and sum within u32, count ranges must be positive and ordered,
and range and respawn hours must be finite and positive. Duration zero completes
on the first tick. Item names resolve through the game's catalog at completion.

`oxel_lifeskill::gather::ResourceNode` owns its tuning snapshot, position, seed,
lifetime harvest counter, remaining charges, depletion time and active character
with elapsed ticks. Call `start`, then `refresh(total_hours)` and `tick` each fixed
tick. Range is measured between the supplied character point and node position.
Leaving range or `cancel` discards progress without yielding or consuming a charge.
Only the active character can advance or cancel her work.

Completion uses only the node seed and lifetime counter. The `ChangeLog`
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

`oxel_landscape::scatter::scatter` samples the simulation's immutable `World`, never
renderer foliage. Use `Rule<oxel_lifeskill::gather::KindId>` to get placements keyed by
`NodeKey`. Supply probabilities by biome and a minimum upward
normal component. Its fixed 8 m lattice assigns cells to floor-divided 64 m chunks
(including negatives), with jitter inside each cell. Keys are kind plus global
cell coordinates. Output is sorted by kind, z then x, with water and steep slopes
rejected. Use the placement key and seed to construct a resource node. Kind IDs
must stay stable when changing a released game's catalog.

The [demo script](../games/demo/data/gather-script.ron) gathers berries and herbs
for crafting. Its cumulative `GatherClock` keeps advancing while the player is
away. `make test-demo` runs the script. `make test-modules` also checks
[depletion, saving during work and regrowth](../crates/oxel-lifeskill/tests/skills/gather.rs).
Invalid runtime yield tuning or an unresolved item returns `SkillError::InvalidGather`.
