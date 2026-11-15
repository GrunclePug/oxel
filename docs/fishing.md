# Fishing

Games create `oxel_core::fishing::CatchTable` from `(ItemId, weight)` pairs and
their `ItemTable`. Empty, zero-total, overflowing and unknown-item tables fail.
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
save the inventory and item log through the normal game state. The component
retains all cast tuning and random state. Extract `line.bobber()` into the
snapshot in stable character order and send the same water via `Snapshot::water`.
Completed lines return no geometry. Rendering matches bobbers by character key
and interpolates both endpoints between snapshots. The line uses overlapping
pixel-sized segments, sized from camera distance and native canvas resolution.
Save decoding validates timing, weight totals and phase invariants; malformed
casts return a load error.

The demo's independently authored sea jetty scenario uses two fish items, a
one-slot pack and recorded commands in `games/demo/data/fishing-script.ron`.
Run from the repository root:

```
cargo test -p oxel-core --test fishing
cargo test -p oxel-demo --test fishing
```

The second command checks the script dump and software-rendered bobber golden
at `games/demo/tests/golden/fishing-bobber.png`.
The demo SaveLoad command uses the engine save writer and restorer, and dump
headers carry the scenario tick. A 25-frame turn with the line out measured
0.4641% crawl and 0.0858% shimmer on lavapipe; its projected line region
(endpoint bounds plus four pixels) measured 0.6376% and 0.0931%, respectively
(SPEC 8.6 limits: 1.6% and 0.16%). Isolated first- and third-person goldens
measure line width independently of the background and check continuity.
Each segment is sized from its own camera depth. Lines are clipped at the
world near plane (0.05 m), with at most 16,384 cubes plus one bobber per line.
Half-pixel spacing normally overlaps; a minimum step spanning the entire clipped
line within the cap prevents offscreen portions from consuming unbounded work.
`Bobber::cast_serial` uses the saved cast seed: games must supply a distinct seed
for successive casts by the same character. Interpolation requires both character
and cast identity to match, including cancellation, recasting and ticking before
the next snapshot. The width test uses the demo player camera and its camera
toggle, observing the same world-space line in both modes.
