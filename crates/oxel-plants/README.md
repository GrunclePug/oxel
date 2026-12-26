# oxel-plants

Simulates standing forests and dynamic trees that stand by their roots, sway in gusts, bend, yield, snap, uproot, float, and build triangle meshes.

## What it computes

- **Root anchorage (`roots::Roots`)**: a stiff soil-and-root plate held by tension-only root strands (peeling and Weibull breaking/sliding curves), bearing and tearing soil pads, and Rankine passive lateral resistance. Wind, winches, impacts, scour, excavation, water table, and frost all act on this single law without choosing beforehand whether a tree uproots or snaps.
- **Articulated stem (`beam::Chain`, `moving::Moving`)**: an implicit backward-Euler multi-link beam (up to 12 links, Cholesky solve) with elasto-plastic bending, stem snapping, breakable branch brushes, ground contact/friction, buoyancy/added-mass/Gippel cross-flow drag in water, wind drag, winched cables, and body impacts.
- **Limbs and leaves (`shape`)**: every tree grows from its species, size, light and seed: whorls of spruce and young pine, crooked crowns of old pine and oak, hanging twigs of birch, canes of hazel, with roots that spread over the ground. Thickness of limbs follows the pipe model. No shape is stored.
- **Standing forests (`grove::Grove`, `sway::{Sway, Swing, Gusts}`, `forest::Forest`)**: deterministic Matérn-thinned tile placement in layers (giants, main storey, thin trees, shrubs, saplings, snags) and damped single-mode wind sway driven by Eurocode 1-4 gust spectra; `Forest` promotes trees to `Moving` bodies when touched, sawn, undermined, or overloaded by wind, and returns sound trees to standing stems.
- **Step range**: standing sway and vehicle-trunk crashes hold from 15 to 240 steps/s; `Moving::step` sub-steps internally to `Moving::holds` (1/480 s under impact or whipping, 1/1920 s for fast spin, 1/120 s when falling, 1/60 s when moving, up to 1/20 s while swaying gently).

## Where to start

- `forest::Forest`: `Forest::join(&mut world)` attaches trees to a `oxel_ground::Domain`; `grow`, `plant`, `saw`, `tie`, `standing`, and `moved` drive and inspect them.
- `Tree` and `species::{SPRUCE, SITKA, PINE, BIRCH, OAK, HAZEL, PALM}`: dimensions, wood properties, crown geometry, and drag.
- `Roots` (`Roots::grow`, `pull_over`) and `Ground`: static anchorage and soil profiles.
- `moving::Moving` (`Moving::whole`, `struck`, `trunk`, `step`, `part`, `snap`): standalone moving-tree solver.
- `shape::mesh` and `forest::Drawn::{mesh, pose}`: `Near`/`Middle`/`Far` triangle meshes and bone skinning.

```rust
use oxel_ground::{Column, Domain, Location};
use oxel_plants::{forest::Forest, species::SPRUCE, Tree};

let loam = |_: [f64; 2]| Column { soil: [0.1, 0.4, 0.7, 0.], ..Column::default() };
let mut world = Domain::new_empty(loam);
let forest = Forest::join(&mut world);
let at = Location::new(4., 0., 4.);
let tree = forest.plant(&mut world, Tree::new(&SPRUCE, 0.1, 7.), at, 0.);
forest.saw(&mut world, tree, 0.3, [1., 0., 0.]);
for _ in 0..60 * 8 { world.step_empty(1. / 60., at); }
let lies = &forest.moved(&world)[1];
assert!(lies.links[0].put([0., 6., 0.].into()).x > 5.);
```

## Running tests and examples

- Tests: `cargo test -p oxel-plants` (unit tests plus `forest`, `moves`, and `water` integration tests).
- Time a tick of the woods, from a calm forest to a storm: `cargo run --release -p oxel-plants --example cost`. Run it alone.
- Fit root-law constants to `data/expected.json`: `cargo run --release -p oxel-plants --example fit`.
- Render software overview sheets (sheets of each species, `*-heights.png` from foot to top, `walk.png` inside a wood): `cargo run --release -p oxel-plants --example picture -- target/captures/plants`.
- Validation rigs: `cargo run --release -p oxel-validation -- plants`.

## Dependencies, limits, and data

Needs `oxel-ground` (`Domain`, `Land`, `Location`, `Clod`, `Contact`), `oxel-soil` (soil profiles and bearing plates), `oxel-systems` (graph ports, air field, bodies, pushes, the `Ground` trait), and `oxel-vehicle` (reference pickup hull), plus `glam` and `rayon`.

Limits stated in the code: trees lean and fork only in pictures, their bodies are upright and have one stem; `Forest` state cannot be saved yet (`Keep::keep` refuses); `Moving` is capped at 12 links; peat soil is unmodelled; palm roots/drag, dead-wood rot rate, limb hooking/damping, and root-clod shedding rates are estimates; `water::sinks_after` does not apply to twigs below 0.1 m diameter.

Data file provenance: [data/SOURCES.md](data/SOURCES.md). Pictures of bark and twigs: [assets/ATTRIBUTION.md](assets/ATTRIBUTION.md).
