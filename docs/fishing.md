# Fishing

Games create `oxel_lifeskill::fishing::CatchTable` from `(ItemId, weight)` pairs and
their item `Catalog`. Empty, zero-total, overflowing and unknown-item tables fail.
Each entry represents one item. The game supplies the fish, balance and input.

Call `FishingLine::cast` with a character key, character position, an above-target
point, resident water, an index-to-stable-`WaterBodyId` mapping, timing, table and seed.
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
save the inventory and change log through the normal game state. The component
retains all cast tuning and random state. Save decoding validates timing,
weight totals and phase invariants. Malformed casts return a load error.

For the default models, call `FishingModels::add_to(&mut assets)` once before
uploading the game's assets. Keep the returned IDs for extraction. Games can
also construct `FishingModels` directly with their own IDs.

```rust
if let Some(bobber) = line.bobber() {
    snapshot.lines.extend(models.geometry(bobber));
}
```

Send the same water via `Snapshot::water`. Extract casts in stable character
order. The endpoint model switches from red to yellow on a bite. Completed
casts emit no geometry. The renderer interpolates both endpoints and draws
overlapping pixel-sized segments at the native canvas resolution.

Give every cast by a character a distinct seed. `Bobber::cast_serial` uses that
seed so interpolation can distinguish a new cast from the preceding one.

The [jetty script](../games/demo/data/fishing-script.ron) uses two fish items
and a one-slot pack. `make test-demo` runs the script. `make test-modules` also
checks the [fishing rules](../crates/oxel-lifeskill/tests/skills/fishing.rs). `make test-full` checks that a new cast draws without interpolating from the previous line.
