# oxel-bodies

Real-time simulation of woven cloth and sheets (tarpaulins, flags, canvas, rubber) with self-collision, rigid-body contact, wind, tearable eyelets, and torn tie-down cords.

## Physics and step range

- **Threads and weave** (`src/cloth/weave.rs`): warp and weft threads are solved implicitly along each full thread (eight threads wide, using AVX on x86_64 or a bit-identical scalar fallback) with weave crimp, Euler buckling, shear, twist, and out-of-plane bending with yarn stick-slip friction.
- **Air** (`src/cloth/air.rs`): flat-plate normal drag and turbulent skin friction (Hoerner), plus advected added-mass air along the sheet to capture flag flutter.
- **Contacts and self-collision** (`src/cloth/near.rs`, `src/cloth/touch.rs`): coupled cloth-body (point, edge, box/hull corner) and cloth-cloth contacts with Coulomb friction, followed by a separating-plane gate that prevents edge-triangle crossings.
- **Pins, fabric tearing and torn cords** (`src/cloth/piece.rs`, `src/cloth/cord.rs`, `src/cloth/weave.rs`): eyelets and cords tear when averaged load exceeds strength, seeding hem notches; fabric links tear progressively along high-tension paths with notch concentration, splitting `Net` into ragged zero-pop flaps; `Clothes::hang` replaces a torn cord with a jointed capsule chain on its peg.
- **Wet cloth** (`src/cloth/wet.rs`): per-vertex water absorption, capillary wicking, wind/humidity/sunlight evaporation, rain uptake, wet mass increase and bending softening, Laplace capillary cling, Archimedes buoyancy and semi-implicit underwater drag.
- **Character garments** (`src/cloth/garment.rs`, `src/cloth/rig.rs`, `src/cloth/strand.rs`): `Outfit` bundles an elliptical flared jacket hem (`Sheet::skirt`), open-rim resting hood (`Sheet::hood`), and dangling pack straps and boot laces (`Strands`) with `OutfitLod::{Player, Nearby, Far}`, swim-to-sun drying, rigid relocation, and motion-vector mesh buffers (`OutfitMesh`).
- **Surface mesh** (`src/cloth/mesh.rs`): `Net` subdivides the cloth with a smooth bicubic patch clamped against nearby body and self-collision clearances, interpolates per-vertex wetness (`Net::lay_wet`), and splits torn cells cleanly on `Net::sync`.
- **Time step**: tested at tick rates from 15 to 240 Hz; ticks subdivide internally into substeps of at most `place::MOST` (`1/240` s), halving adaptively down to `1.5/960` s under sudden loads.

## Starting points

- `Fabric` and `Sheet` (`src/cloth/sheet.rs`): material parameters (`Fabric::canvas`, `cotton`, `nylon`, `shell`, `knit`, `sailcloth`, `woven`, `rubber`) and flat or tubular mesh patterns (`Sheet::rectangle`, `disc`, `tube`, `skirt`, `hood`, `cut`).
- `Weave` (`src/cloth/weave.rs`): thread and cell solver state built from a `Sheet` and `Fabric`.
- `Cloth` (`src/cloth/piece.rs`): standalone solver (`Cloth::new`, `tick`, `pins`, `Pin::fixed`, `Pin::fixed_blended`, `soak`, `rain`, `tear_link`, `cut_segment`, `rests`, `wake`, `revision`, `topology_revision`) interacting with `Solid` / `Form`.
- `Outfit`, `OutfitLod`, `OutfitEnv`, `OutfitMesh`, `Rig`, `Strands` (`src/cloth/garment.rs`, `src/cloth/rig.rs`, `src/cloth/strand.rs`): high-level dynamic person garments (`Outfit::person`, `tick`, `lay_hem`, `lay_hood`), articulated body collider rigs, and lightweight 1D strand chains.
- `Clothes` (`src/cloth/place.rs`): `oxel_ground::Domain` system (`Clothes::join`, `params`, `add`, `lie_on`, `meet`, `tie`, `untie`, `hang`, `sync_net`, `lay`, `lay_wet`, `soak`, `rain`, `set_sun`).
- `Net` (`src/cloth/mesh.rs`): smooth render mesh (`Net::new`, `sync`, `lay`, `lay_with_tangents`, `lay_wet`, `uvs`, `hem_edges`).

## Dependencies

Standalone simulation (`Cloth`, `Weave`, `Sheet`, `Fabric`, `Net`, `Solid`) depends only on `glam`. World integration (`Clothes`, `cord`) requires `oxel-ground` (`Domain`, `Land`, `Location`), `oxel-bodies` (`Bodies`, `Shape`, `Solid`, `Joint`, `rapier` convex hulls), and `oxel-systems` (`Ports`, `Field`, `Body`, `Push`, `Store`, scheduling). Examples also use `image` and `rayon`.

## Limits

- Saving `Clothes` state inside a `Domain` is not implemented yet (`Keep::keep` refuses cleanly with an error).
- `examples/pace.rs` reads Linux `/proc/thread-self/schedstat`.

## Running tests and examples

- All unit and integration tests (`gate`, `rest`, `world`): `cargo test -p oxel-bodies`
- Single integration suite: `cargo test -p oxel-bodies --test cloth_rest`
- Drape timing and optional software-rendered PNGs: `cargo run --release -p oxel-bodies --example cloth_drape -- ball 32 240 4` (args: `ball|box|pile points hz seconds [image_dir]`)
- Step-size convergence benchmark (Linux): `cargo run --release -p oxel-bodies --example cloth_pace`

## Data and sources

Material constants, aerodynamic laws, and reference targets (`data/cloth/expected.json`) come from published textile, aerodynamics, and rope data documented in [data/SOURCES.md](../data/cloth/SOURCES.md).
