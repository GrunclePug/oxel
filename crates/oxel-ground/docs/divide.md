# oxel-ground

Divide, a surveyed mountain valley in the Oregon Cascades with a hand-measured creek ford and five authored test scenarios, supplying initial ground (`oxel_ground::Geology`) for `oxel_ground::Domain`.

## What it computes

For any 128-bit cell coordinate, the crate constructs initial elevation, four-fraction soil depth (gravel, sand, dirt, mud), compaction, moisture, pore water, open water, snow depth/SWE/bond/grain, asphalt, and bedrock hardness/joints independently of solver resolution or camera position.

- `Scenario::ProvingGround`: interpolates a 5-level USGS 3DEP bare-earth DEM pyramid (1, 4, 16, 64, 256 m pitch) with Catmull-Rom tensor cubic interpolation and smooth radial crossfades (85.5% to 98.5% of each level's radius), transitioning to non-repeating procedural relief beyond ~64.6 km. Within 278 m of the ford, bilinearly sampled 1 m hillslope fields (D8 HAND drainage height, multi-scale relative position, Winstral upwind shelter angle, direct-beam solar ratio) and a panel-integrated wetted creek cross-section set local relief, soil sorting, and the wind and shade that shape the seasonal snowpack.
- `MudBog`, `SandcastleCoast`, `QuarryDig`, `Rollover`, `DamBreak`: blend authored test landforms over a procedural 12-channel surface (`Surface`), with a tidal `Inlet` on `SandcastleCoast`.

This crate provides static initial ground conditions rather than a time-stepping solver; its integration tests step `oxel_ground::Domain` at 60 Hz (`1. / 60.`).

The lab starts near the end of spring. The survey is placed in the climate of the Colorado Rockies. `season` supplies its date, normal temperature, biome and seasonal snow. [The data notes](../data/divide/README.md) distinguish the survey from assumptions about snowfall, shelter and melt.

## Starting points

- `open(scenario, seed) -> Domain`: creates a `oxel_ground::Domain` on `Divide` with the reference pickup at the scenario spawn.
- `Divide` (`Divide::new`, `Divide::in_air`): implements `oxel_ground::Geology` with configurable starting air temperature (default `-2 °C`).
- `Scenario`: `ProvingGround`, `MudBog`, `SandcastleCoast`, `QuarryDig`, `Rollover`, `DamBreak`.
- `Surface` (`Surface::new`, `Surface::at`, `Surface::grid`) and `Sample`: procedural 12-channel `#[repr(C)]` surface sampler used by the synthetic scenarios.

```rust
use oxel_ground::Controls;
use oxel_ground::divide::{open, Scenario};
let mut world = open(Scenario::ProvingGround, 42);
world.step(1. / 60., Controls::default());
```

## Dependencies and tests

Depends on `oxel-ground` (`CELL`, `Column`, `Domain`, `Geology`, `GroundCell`, `Inlet`, `Location`) and `oxel-soil` (`Layer`, `grading`).

```sh
cargo test -p oxel-ground
cargo test -p oxel-ground --test divide_landform --test divide_sites --test divide_surface
```

## Data sources and limits

See [data/LICENSE.md](../data/divide/LICENSE.md) for data provenance and licences (USGS 3DEP public-domain DEMs and CC BY 4.0 Anderson Creek survey transect) and [data/README.md](../data/divide/README.md) for encoding details and regeneration scripts.

- Snow supply, wind shelter, snow metamorphism, and road/bank geometry around the ford are design assumptions, not calibrated to a local snow survey.
- The 1 m DEM represents bare earth at acquisition (July 2021) without individual clasts, overhangs, snow depth, or submerged bathymetry; do not use for navigation, hazard assessment, or engineering.
- Beyond the outermost 256 m USGS level, procedural relief replaces the survey and neither the survey nor local hillslope fields repeat.
