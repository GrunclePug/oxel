# Fishing

Games create `oxel_core::fishing::CatchTable` from `(ItemId, weight)` pairs and
their `ItemTable`. Empty, zero-total, overflowing and unknown-item tables fail.
Each entry represents one item. The game supplies the fish, balance and input.

Call `FishingLine::cast` with a character key, character position, an above-target
point, resident water, an index-to-stable-`BodyId` mapping, timing, table and seed.
The probe chooses the highest surface below the target, including equality;
dry, unidentified or out-of-range targets return `None`. Use a new game seed per
cast. Mapping IDs from persistent world data keeps streams independent of resident
body ordering. Pass different bite wait ranges for different bodies or kinds.

Advance `tick` once per simulation tick with character position and reaction input.
It increments elapsed time before applying input. If the bite is tick 7 and the
window is 3, reactions at ticks 7, 8 and 9 succeed; 6 and 10 fail. Successful
reactions select a catch and begin reeling. Delivery happens after the reeling
duration; retain or drop the returned leftover stack. Cancellation or movement
beyond the configured distance ends the cast without a catch, including reeling.

Register `FishingLine` with `fishing::register`, dump it with `fishing::dump`, and
save the inventory and item log through the normal game state. The component
retains all cast tuning and random state. Extract `line.bobber()` into the
snapshot in stable character order and send the same water via `Snapshot::water`.
Completed lines return no geometry. Rendering consumes the current tick's geometry.

The demo's independently authored sea jetty scenario uses two fish items, a
one-slot pack and recorded commands in `games/demo/data/fishing-script.ron`.
Run from the repository root:

```
cargo test -p oxel-core --test fishing
cargo test -p oxel-demo --test fishing
```

The second command checks the script dump and software-rendered bobber golden
at `games/demo/tests/golden/fishing-bobber.png`.
