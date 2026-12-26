# oxel-soil

Constitutive mechanics for loose ground (gravel, sand, dirt, mud) and snow under load, shear, flow, seepage, frost, and breakup, in SI units (Y-up).

## What it computes

- **Bearing and rutting:** Bekker pressure-sinkage, Janosi-Hanamoto shear, multi-pass compaction (`soil_cycles`), and pore-pressure/slurry softening on four mineral fractions (`Layer::strength`, `Layer::press_covered`, `Plate`).
- **Granular and snow flow:** Conservative finite-volume transfers across uniform or 2:1 refined faces (`flux`, `exchange`, `advance`, `snow::flux_between`, `snow::advance_resolved`). Restrict 2D substeps to `0.4 / courant_rate(dx)`; snow heap dynamics are calibrated for 15 to 240 steps per second.
- **Depth profiles and slopes:** Van Genuchten pore suction and Brooks-Corey permeability (`pores`), frost and bedrock layering (`Profile`, `Strata`), and Culmann bank/slab stability (`wedge`).
- **Detached clods and blades:** Ballistic, water-coupled, and air-dragged parcel motion with tread shatter (`Grain`, `collide_all`), snow ageing/compression/lofting (`snow::Snow`), and resistive force theory for moving plates (`plough::Bearing`, `plough::Hold`).

## Starting points

- `Layer` — four-mineral column (`strength`, `press_covered`, `detach`, `settle`).
- `flux`, `exchange`, `advance` — finite-volume granular transport.
- `Profile` and `wedge` — depth-resolved strength and bank failure.
- `Grain` — detached clod flight, water/air drag, shatter, and collisions.
- `snow::Snow` — snow settling (`rest`), bonding, compression (`press`, `squeeze`), and flow.
- `plough::Bearing` — soil resistance on moving faces of arbitrary tilt.

## Example

```rust
use oxel_soil::{Layer, Profile};
let sand = Layer { soil: [0., 2., 0., 0.], moisture: 0.2, ..Layer::default() };
let beach = Profile::new(sand);
let flooded = Profile { table: 0., ..beach };
assert!(beach.at(0.3).cohesion > 400.);
assert_eq!(flooded.at(0.3).cohesion, 0.);
```

## Running tests

```sh
cargo test -p oxel-soil
```

The integration tests are one program, `laws`, with the parts `aero`, `bank`, `column`, `depth`, `edges`, `extremes`, `front`, `grading`, `grains`, `load`, `optical`, `plate`, `settle`, `snow`, `veneer`.

## Dependencies, data, and limits

- **Dependencies:** Standard library only; no other workspace crates required.
- **Data:** No external data files; constitutive constants are defined inline in `src/` with their published sources (Bekker, Wong, NASA TM-20250006958, van Genuchten, Willibald et al. 2020, Abele 1970/1990, Li-Zhang-Goldman 2013) and calibrated quartz properties in `src/measured.rs`.
- **Limits:** Optimum moisture and saturated repose limits are phenomenological (`contact.rs`); dry clay suction is capped at 20 kPa (`pores.rs`); `plough` omits pre-stirred weakening and bodies deeper than 10 widths; `snow` owns no heat transfer, phase change, or grid storage, and `Snow::sinks` overpredicts wheel rolling work on 22–31 cm snow by 3–5x.
