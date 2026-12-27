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
Within one domain, pass guests to `step_among` in a stable order. A guest can
implement `Guest::vehicle` to lend a `Vehicle` and its `VehicleControls` after
translating it to the supplied origin. Reserve wheels 0 through 3 for the
pickup and give each guest a distinct range of four with `Vehicle::first`.
Workers search for wheel support and prepare prints together. Vehicles apply
loads, displace water and throw material in guest order.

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

For persistent terrain, enable the `store` feature and call
`open_store(path, world, seed, generator)` before the first tick. Increment the generator revision whenever the authored site
changes. The lab selects a separate file per map, starting place and seed
under `oxel-lab/worlds/<map>/<site>/<seed>.redb` in the configuration directory.
In F2, open **ground** and enable **world kept in the store**. It starts off.
Experiments keep their own measured initial conditions.
An edit already made in the running world wins over that tile on disk.

- Each retiring tile enters a bounded writer queue. A returning player sees
  the latest pending version even while an older commit is being written.
  A cold revisit can read synchronously. A full queue makes retirement wait.
  The queue holds 16 jobs, the read cache holds eight tiles and the database
  page cache has a 4 MiB budget. The lookup filter occupies 512 KiB.
  If the disk fails, writes stop and pending edits stay in memory. This
  exceptional path can grow until the game handles the error.
- `flush_store()` also saves the tiles still under the player and waits for
  durable publication. Use it at a save point to handle I/O errors. Drop
  makes the same attempt on orderly exit. A crash can lose uncommitted edits.
- `close_store()` brings the sleeping terrain into memory. It keeps the file.
  A checkpoint includes every sleeping tile and resumes without the original
  file, retaining exact retirement. Close any attached store before restore.

Each tile has flat address `[tile_x, tile_z, 0]` at level 0. Each
`GroundQuantity` uses replace semantics. Samples at steps 16, 8, 4, 2 and 1
follow the nested order of `oxel_chunks::Layout`. Each changed value carries
its one-byte index and eight little-endian bytes. Missing samples come from
the generator. The tile header in quantity 0 holds its revision, weather,
fine relief and balance. Loading recomputes that balance from the reconstructed
cells. This checks tile amounts, including sediment, independently of the
checkpoint checksum.

## Dependencies and data

Depends on optional `oxel-chunks` (world commits and tile layout), `postcard` and `serde` (checkpoint records), `oxel-soil` (soil/snow laws), `oxel-hydro` (shallow water, seepage, sediment, heat, spray drag), `oxel-vehicle` (pickup and what tyres need of a ground), `oxel-systems` (system graph, clock and `Ground`/`Contact` contract), `oxel-sky` (wind and weather), `oxel-sea` (waves and foam), `oxel-burn` (gas jets), `glam`, and `rayon`; tests and examples use `oxel-divide`. No external data files are bundled in this crate; empirical constants cite their published sources in comments.

## Tests and examples

- `cargo test --profile play -p oxel-ground --features store --test ground_store -- --ignored --test-threads=1 --nocapture` runs the same route with both archives. For process memory comparisons run each test separately. A pickup makes four ruts first. A vehicle-free simulation centre then travels 5 km each way at 300 m/s, cutting a mark every 10 m on the way out. The timings cover the moving simulation ticks. They exclude the brush, turnaround, restart and rendering. The disk run checks every mark again after reopening.
- `cargo test -p oxel-ground` (unit and integration tests; `#[ignore]` marks slow or profiling runs)
- `cargo run --release -p oxel-ground --example tour -- divide` (also `drive_bench`, `throw_bench`, `imprint_map`, `sky_drive`)

## Known limits

- Ground laws use fixed 9.81 m/s^2 gravity; wind is clamped to 50 m/s and 0.01 mm-0.5 m roughness; mesh addressing clamps beyond `|cell| <= 2^120`.
- Saturated mud under wheels stays on 0.14 m cells rather than 70 mm leaves; imprints are display-only and never feed back into forces.
