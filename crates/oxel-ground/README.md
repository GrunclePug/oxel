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

## Dependencies and data

Depends on `oxel-soil` (soil/snow laws), `oxel-hydro` (shallow water, seepage, sediment, heat, spray drag), `oxel-vehicle` (pickup and what tyres need of a ground), `oxel-systems` (system graph, clock and `Ground`/`Contact` contract), `oxel-sky` (wind and weather), `oxel-sea` (waves and foam), `oxel-burn` (gas jets), `glam`, and `rayon`; tests and examples use `oxel-divide`. No external data files are bundled in this crate; empirical constants cite their published sources in comments.

## Tests and examples

- `cargo test -p oxel-ground` (unit and integration tests; `#[ignore]` marks slow or profiling runs)
- `cargo run --release -p oxel-ground --example tour -- divide` (also `drive_bench`, `throw_bench`, `imprint_map`, `sky_drive`)

## Known limits

- World state and the system graph cannot be serialized yet.
- Ground laws use fixed 9.81 m/s^2 gravity; wind is clamped to 50 m/s and 0.01 mm-0.5 m roughness; mesh addressing clamps beyond `|cell| <= 2^120`.
- Saturated mud under wheels stays on 0.14 m cells rather than 70 mm leaves; imprints are display-only and never feed back into forces.
