# oxel-ground

Deformable soil, snow, and water terrain with contact mechanics, thrown debris, display imprints, and an observer clipmap mesh, independent of any renderer.

## What it computes

Ground lives on a body-fixed `i128` grid (`CELL = 9/64 m`, ~0.14 m) in 16x16 tiles, refined to 70 mm leaves where loads act (down to 9 mm in closed boxes) and delta-archived when dormant. Coordinates are SI, right-handed, Y-up, +Z forward. Each tick couples granular slides (gravel, sand, dirt, mud over bedrock or asphalt), snowpack compaction/slides/melt, shallow-water flow and Dupuit groundwater seepage, rigid/vehicle/blade contact, airborne clods/spray/dust/powder haze, and display-only tread and body imprints.

Steps are tested from 15 to 240 Hz. `LONGEST_TICK` is `1/15 s` (longer steps split into `1/60 s` ticks); water, soil slides, snow slides, and the built-in pickup rigid solver (240 Hz) substep internally.

## Putting it under your game

Start with these types:

- `Geology`, `Column`, `Heightmap`: define undisturbed ground (any `Fn([f64; 2]) -> Column` implements `Geology`).
- `Domain`: build with `new_empty`, `new_box`, or `new_with_pickup`; step with `step_empty`, `step_with` (your own contacts via `Ground::apply`), `step_among` (`Guest`), or `step` (reference pickup); edit with `brush`; add weather with `set_weather` or `set_sky`; attach custom systems via `graph_mut`.
- `Location`: exact `i128` cell plus metric offset, avoiding float drift across large worlds.
- `TerrainSample` (`Domain::sample`): height, water, normals, soil/snow stocks, moisture, flow, compaction, and rut.
- `Mesh` (`Domain::mesh`, split `Domain::look` + `Mesh::draw`, or threaded `Stream`): incremental clipmap `Vertex`/index buffers and `changed` ranges for a renderer, alongside `Domain::imprints` and `Domain::particles`.

Minimal open-world setup (from `src/geology.rs`):

```rust
use oxel_ground::{Column, Domain, Location};
let mut world = Domain::new_empty(|[x, _z]: [f64; 2]| Column {
    height: 0.5 * (x * 0.2).sin(),
    soil: [0., 0.6, 0., 0.],
    ..Column::default()
});
world.step_empty(1. / 60., Location::ZERO);
assert!(world.sample(Location::new(3., 0., 0.)).height > 0.);
```

## Vehicles

Use `Domain::step_regions` to advance independent regions on the same worker pool.
Within one domain, a guest can implement `Guest::vehicle` to lend a `Vehicle`
and its `VehicleControls` after translating it to the supplied origin. Reserve
wheels 0 through 3 for the pickup and give each guest its own range starting
at `Vehicle::first`. Return that number from `Guest::first_wheel` even when
parked. Within each consecutive group of numbered guests, `step_among` plans
supports and applies loads, water displacement and thrown material in wheel
order. Guests without a number keep their place and separate the groups.
Workers look up distinct neighbourhoods in parallel. Within each vehicle
step they prepare the wheel footprints together. Each load checks the live
ground again and redraws its footprint if an earlier load changed the cell
size. The wheels always press the ground in contact order.

## Saving a world

Use `Domain::checkpoint()` between ticks to move a simulation to another process.
Create the same site, walls, pickup build and graph systems there, then call
`restore(&bytes)`. The versioned record contains the full solver cells and
residuals, clocks, fluxes, weather forcing, reference pickup, contact history,
particles, imprints and sleeping terrain. Restore checks the shared
`oxel_systems::state` envelope and checksum before decoding. The reference
pickup uses the same `oxel_vehicle::state` codec as a server rig. Only load records from a trusted producer with the same build.
Save each external driver's state yourself. A live sky, retained sky stations
or a sea boundary owned by a closure currently prevents a checkpoint.
Release graph read guards before saving.

The server's predictor saves changed road sheets with `SheetBands::between`.
It pages that row and its displaced mineral stock alongside the clock,
pickups, boat, walker and loose bodies. Read every row at the chosen commit,
regenerate the same sheet geometry, then use `SheetBands::apply`. A new
brush can refine a sheet, so the reference must cover the same contact grid.
Run `cargo run --locked --profile play -p oxel-server -- --restart` to check
the cut and the next 120 ticks in a second process.

## Which cells run

The default simulation centre asks for these square rings, measured between
the centres of 2.25 m tiles. Each row includes its boundary.

| Row | Half-width on X and Z | Step in cells | Sample spacing |
| --- | ---: | ---: | ---: |
| Fine | 6.75 m | 1 | 0.140625 m |
| Half | 11.25 m | 2 | 0.28125 m |
| Quarter | 15.75 m | 4 | 0.5625 m |
| Eighth | 20.25 m | 8 | 1.125 m |

Use `Domain::set_resolution` to replace the rows live. Each has separate
`x` and `z` half-widths up to 36 m and separate `above` and `below`
distances from the observer to the authored tile elevation. The default
10,000 m on either vertical slider removes that restriction. The finest
matching row wins. Switch `adaptive` off for full resolution throughout
the union of the rows. Outside it demand can still come from other
centres, contacts, recent edits and moving matter. A camera alone
has no say in transfer rates. Closed boxes keep their authored pitch.

`Domain::set_resolution_zones` takes up to 64 local tables. In chart zero
a half-open box or closed sphere selects tiles by their centres at authored
height. The last matching zone wins. A pin holds the entire selected area
fine without a nearby player. Pinned search windows together may cover at
most 1,024 tiles. Invalid settings leave the live table intact. A change
replans the solver with its existing fine residuals and face exchanges.
Portable checkpoints v5 and v6 include the tables and centre heights.
A v3 checkpoint restores the default rings.

The lab applies the game, world and scene layers of `oxel-systems` per field.
See [script paths and the Lake pad](../../games/lab/REPLAY.md) and
[resolution tests](tests/resolution.rs).

## Quiet snow

Under steady heating, a distant pack can leave the flow graph while all
its melt stays inside it. Each fine column has a time to reach zero and a
time to release water. As ice melts, both its depth and the space that
holds liquid shrink. The earliest release or compaction deadline across
the sheet wakes the tile ahead of time. A contact, edit, incoming face or
change of weather settles the old interval before it changes the pack.

Call `Domain::set_sampling_seed` with the world seed. A round draws each
tile once, favouring older, closer and wetter packs with more heat to
exchange. There are 1,024 draws per simulated second and room for 2,048
tiles. Extra tiles keep their normal solver support. A sample integrates
the elapsed heat and books the same transfer out of ice and into liquid.
Fine reads include the time since the last draw. `Domain::sampling` reports
the work, elapsed intervals and capacity for the last step.

Portable checkpoint v6 keeps the seed, draw order, pending heat and last
visit times. A durable slot instead receives the updated columns at the
save barrier. It uses the same ground bands as before.

## Keeping ground

Enable the `store` feature and call `open_store(path, world, seed, generator)`
before the first tick for a strict open. For a local save use
`open_slot(path, world, seed, generator, limit_bytes)`. It returns the
path of any incompatible world preserved on opening. Increment the generator
revision whenever the authored site changes. An edit already made in the
running world wins over that tile on disk.

The [lab](../../games/lab/README.md) opens a slot for each map by default.
Each file has a 2 GB starting limit. Use `set_store_limit` to change it and
`store_error` to surface failures from either worker. Only local slots prune
intermediate roots under pressure. They retain the generator and current
terrain. A host decides which roots its readers still need.

- A move to another tile submits the latest edits even before they
  retire. Retirement captures retiring sheets and live changes together.
  Unchanged live sheets keep their previous revision. A leaf also follows
  changes to the neighbours that set its slope. The tick shares its fine
  columns and captures the surrounding ring. The writer reconstructs the
  smooth surface and encodes the difference. Each batch includes
  the other side of a transfer even when the neighbouring
  sheet is still active. If a dirty tile is awaiting its old detail, the
  retiring sheets stay readable in memory until the whole set can go to
  the writer. One signal wakes it. A full signal queue already promises a wake, so a later edit
  only replaces that sheet in the pending table. While a root is being
  written the latest pending version wins. An old acknowledgement can
  release only the revision it covered. A local slot groups automatic
  writes that start less than a second apart. An explicit flush or
  orderly exit bypasses the wait. After a slot is accepted, the writer
  checks for an uncollected root 64 revisions behind the head. In a file
  of 128 MiB or more it looks back just two revisions on arrival. That
  catches repeated visits that each write only at close. After a save,
  with time left before the next, it can reclaim history again after
  32 MiB of new objects. If the next change could fill a quarter of the
  slot, it makes room sooner. On exit the writer combines pending edits with
  the last live sheets and skips collection when twice the projected
  size still fits. A server keeps its own cadence.
- Open reads the step-8 prefix for each changed tile. The full sheets
  on the active rings and eight recent sheets are separate.
  `open_slot_until` can interrupt a startup scan or the reads for that
  first view before attaching the slot. A later stop leaves writes alone.
  The database page cache has a 4 MiB budget. Local slots use a quarter of their
  opening size limit, bounded to 4–256 MiB. The writer keeps up to
  96 MiB of generated values for comparison across successive edits.
  A quantity that has the same bits throughout a tile occupies one word.
  Values that vary keep their full precision in column order.
  The overview index grows with the changed area. A writer falling
  behind also needs one entry per distinct outstanding tile.
- As the driver changes tiles the reader looks ahead by 30 moves, up
  to 72 tiles along either axis. At most 32 speculative sheets occupy
  the 64-slot request queue. A turn can discard those requests. When a
  tile returns cold the solver uses its four wide cells. A reader
  fetches fine columns beside the tick. A tick takes ready replies, keeping
  changes made on the wide cells while it waited. A replacement from
  the server overrides that entire cell. Other local changes move onto
  the restored fine pattern. Clean requests outside
  the active window expire. `loading()` reports foreground disk operations,
  hand-off time, full activation time, requests, ready sheets and merges.
  Activation includes site generation, solver resolution changes and
  planning. Hand-off covers the store-specific preparation and delivery.
- `flush_store()` completes outstanding reads, includes the active edits
  under the player in one batch and waits for durable publication. Use it
  at a save point to handle I/O errors. Drop makes the same attempt on
  orderly exit. A crash can lose uncommitted edits. A disk failure stops
  publication and leaves pending edits in memory.
- `close_store()` brings sleeping terrain into memory. It keeps the file.
  A portable checkpoint includes the sleeping tiles. If a read is still
  pending, finish it with `flush_store()` before checkpointing. Close an
  attached store before restore.

Each tile has flat address `[tile_x, tile_z, 0]` at level 0. Each
`GroundQuantity` uses replace semantics. Samples at steps 16, 8, 4, 2 and 1
follow the nested order of `oxel_chunks::Layout`. Each changed value carries
its one-byte index and eight little-endian bytes. Missing samples come from
the generator. `WorldStore::read_prefix(root, address, 8)` opens just
steps 16 and 8. Their four samples supply the actual material, rut,
temperature and contact values. Quantity `0x4700 + GROUND_ROW_VERSION` at step 8 holds a stock
account for each quarter in cubic metres plus the time and weather
record. Its new number distinguishes the header from the earlier one
that included tyre stocks. Old local slots move aside before any tile
is decoded. A cold solver divides those volumes by the quarter's area.
The signed volume of surface change lets the distant mesh integrate
holes between lattice points over each vertex's footprint. Step 1 holds
fine reliefs and, for fully refined boxes, the author's fine cells.
The wide cells exist only in the runtime cache.

Additive quantities 128 through 132 hold signed changes in nanolitres
for water in all its ground phases, gravel, sand, dirt and mud. Each
suspended mineral counts once. The atlas measures the live, retiring and
deferred inventory before assembling the write set. It rejects a missing
sheet or a changed amount. Encoding counts the fine columns again against
their own generator.
The tree checks the net change against the transfer from the live
solver in the same transaction. An internal transfer between two
saved neighbours needs no supply. This checks the boundary between
live and saved ground. The simulation remains responsible for checking
external sources such as rain and excavation against its own diagnostics.

## Dependencies and data

Depends on optional `oxel-chunks` (world commits and tile layout), `postcard` and `serde` (checkpoint records), `oxel-soil` (soil/snow laws), `oxel-hydro` (shallow water, seepage, sediment, heat, spray drag), `oxel-vehicle` (pickup and what tyres need of a ground), `oxel-systems` (system graph, clock and `Ground`/`Contact` contract), `oxel-sky` (wind and weather), `oxel_hydro::sea` (waves and foam), `oxel_vehicle::burn` (gas jets), `glam`, and `rayon`; tests and examples use `oxel_ground::divide`. No external data files are bundled in this crate; empirical constants cite their published sources in comments.

## Tests and examples

- `cargo test --profile play -p oxel-ground --features store --test ground_store -- --exact excavated_ground_changes_a_distant_mesh_after_restart --nocapture` checks the emitted triangles at a fixed eye 2 km away. It measures an off-grid brush stroke and a 56 m crater while live and after reopening.
- `cargo test --profile play -p oxel-ground --features store --test ground_store -- --ignored --test-threads=1 --nocapture` measures two minutes of walking with and without cuts, then the long route with both archives. For process memory comparisons run each test separately. A pickup makes four ruts first. A vehicle-free simulation centre then travels 5 km each way at 300 m/s, cutting a mark every 10 m on the way out. The timings cover the moving simulation ticks. They exclude the brush, turnaround, restart and rendering. The disk run checks every mark again after reopening.
- `cargo test -p oxel-ground` (unit and integration tests; `#[ignore]` marks slow or profiling runs)
- `cargo run --release -p oxel-ground --example tour -- divide` (also `drive_bench`, `throw_bench`, `imprint_map`, `sky_drive`)

## Known limits

- Ground laws use fixed 9.81 m/s^2 gravity; wind is clamped to 50 m/s and 0.01 mm-0.5 m roughness; mesh addressing clamps beyond `|cell| <= 2^120`.
- Saturated mud under wheels stays on 0.14 m cells rather than 70 mm leaves; imprints are display-only and never feed back into forces.
