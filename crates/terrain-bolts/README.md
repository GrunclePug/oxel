# `terrain-bolts`

Contact-driven simulation of nuts, bolts, clamped assemblies, and the hand or impact tools that turn them.

## What It Computes

Threads are generated from ISO 68-1 geometry and ISO 965-1 `6H`/`6g` limits. A nut advances because contact points on its teeth slide on the bolt's helical flank surface; no kinematic screw constraint couples rotation to travel.

A `Cluster` integrates rigid bodies in momentum form (conserving linear and angular momentum) with an implicit Newton solver over:
- Stick-slip contacts with rough-steel compliance (`ROUGH = 1 µm`) and Mindlin tangential stiffness on thread flanks, flat or conical seats, and hexagonal tool jaws.
- Elastic-plastic bolt shanks (ISO 898-1 stress area, Wileman-Choudhury-Green member stiffness, Nishimura head tilt, Yokoyama-Izumi-Sakai thread stiffness, Ohashi-Ishimura plastic seat galling) and VDI 2230 thread stripping.
- Modal out-of-plane flange bending (`Flex`), compressible gaskets (`Bed`), plastic hex-corner rounding (`Hex`), and impact-driver hammer/anvil dogs (`Dogs`).

Any caller time span is subdivided internally to at most `1/480 s` (`cluster::LONGEST`, tested for step-size invariance from `1/30 s` to `1/1920 s`; coarser steps let a loose nut skip threads). Settled nuts fold into lumped springs (`Still`) or contact-free `Clamp` records that cost nothing at rest and wake back to full contacts on slip, overload, or tool contact.

## Where to Start

- `m` / `Size` and `Joint`: construct an ISO metric thread and joint (`Joint::new(m(12., 1.75), 0.03)`).
- `Stand`: single-bolt test rig (`Stand::new`, `Stand::tight`, `tighten`, `undo`, `cycle`).
- `Assembly`: multi-bolt clamped plate (`Assembly::flange`, `Assembly::wheel`, `take`, `push`, `squeeze`, `step`).
- `Clamp` and `Kind`: lightweight tightened-bolt state (`Clamp::rest`, `check`, `slide`, `wake`).
- `Works`, `Exhibit`, and `Hands`: wheel and flange workbenches mounted in a `terrain::Domain`.

```rust
use terrain_bolts::{Joint, Stand, m};
let joint = Joint::new(m(12., 1.5), 0.02);
let mut stand = Stand::new(&joint, 1e-4);
stand.tighten(110., |_| false);
let preload_n = stand.tension();
```

## Running Tests and Examples

- Unit and integration tests (`assembly`, `bench`, `hosts`, `stiffness`, `tools`): `cargo test --release -p terrain-bolts`
- Software-rendered bench images (no GPU): `cargo run --release -p terrain-bolts --example picture -- <folder>`
- Validation rigs against `data/expected.json`: `cargo run --release -p terrain-rigs -- bolts`

## Dependencies and Data

Uses `glam` for double-precision math, `terrain-matter` for compressible gasket laws (`Bed`), `terrain-systems` for graph scheduling and impulses (`Carried`, `Bench`), and `terrain` + `terrain-bodies` for the world-integrated workbench (`Works`). Dev-dependency `image` is only for `examples/picture.rs`.

Validation targets live in [data/expected.json](data/expected.json); full provenance and citations are in [data/SOURCES.md](data/SOURCES.md).

## Known Limits

- Hex-corner rounding uses an assumed confinement factor (`HELD = 1.5`) because no published torque-to-round measurements were available.
- The impact driver's cam release torque is estimated, and its hammer inertia is fitted to one Makita DTW300 mode curve.
- Gasket sealing pressure thresholds (`bench::tight`) use ASME VIII Appendix 2 values written from memory.
- `Bench` does not yet support checkpointing (`Keep::keep` refuses).
