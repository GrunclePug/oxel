# oxel-soil

Empirical compression, tension, shear, friction, and stress-relaxation models for soft solid materials (rubber, cork, spruce across the grain, and compressed fibre sheet), and the laws of what sticks to a surface (soil, snow, ice and water), with no geometry, world, or solver.

## What it computes

- **Compression (`Soft::press`)**: stress and tangent slope from compressive strain (positive when pressed), peak past strain, and shape factor `Room` (loaded area over free edge area).
  - `Curve::Rubber`: Mooney-Rivlin uniaxial response (Treloar 1944; Rivlin & Saunders 1951) plus parabolic-edge bulging (`2 k S^2` at small strain, Gent & Lindley 1959), coupled to bulk compressibility via Newton iteration.
  - `Curve::Cells`: linear elastic up to cell folding, then cellular collapse and densification with permanent set and power-law unloading (cork and wood across the grain).
  - `Curve::Fibre`: exponential loading turning linear past `known`, with exponential unloading and permanent set (Takaki & Fukuoka 2003).
- **Tension, shear, bulge, friction**: uniaxial stretch (`Soft::pull`), shear modulus (`Soft::shears`), free-edge bulge (`Soft::bulge`), and pressure-dependent friction against steel (`Grip::under`).
- **Stress relaxation (`Memory`, `Ahead`)**: 8-decade relaxation spectrum spanning 1 s to 10^7 s (~115 days). Exact for any step duration `dt` while strain stays constant (`steps_do_not_matter` checks 1 step against 1000 steps over 10 s).

- **What sticks (`coating`)**: strength and viscosity of mud over its water (Wroth & Wood 1978; Vardanega & Haigh 2014; Hotta et al. 2024; Mahaut et al. 2008), its hold on rubber (Yuan et al. 2025) and steel, dust that clings (Perko 2002), snow and ice on steel (Cao et al. 2022, 2024), films and drops of water, drying (Blocken & Carmeliet 2015), and how a layer splits between two surfaces that part.

## Starting points

- `coating::Stock` (what lies on a piece of surface) and `Base` (what that is made of) give a `State`, whose `creeps` and `keeps` say what a pull does to it.

- `Soft`: material record with constants `Soft::RUBBER`, `Soft::CORK`, `Soft::SPRUCE`, `Soft::FIBRE`, and methods `press`, `pull`, `shears`, `bulge`.
- `Curve`: constitutive law (`Rubber`, `Cells`, `Fibre`).
- `Room`: layer shape factor (`Room::ring` for an annular seal).
- `Grip`: friction against steel (`Grip::even`, `Grip::under`).
- `Memory` and `Ahead`: log-time stress relaxation state and per-step linearised response (`Memory::ahead`, `Memory::pass`, `Ahead::of`).

## Limits

- `Soft::CORK`: unloading shape and relaxation slope are estimates; recovery data is only for a 15 MPa load.
- `Soft::SPRUCE`: measurements only reach 2% strain, so the curve past 2% is an estimate; relaxation is taken from second-hand timber bolt loss figures.
- `Soft::FIBRE`: time relaxation is not modelled (`eases = 0.0`).
- `Soft::pull`: nonlinear tension is only modelled for `Curve::Rubber`; `Cells` and `Fibre` use initial linear stiffness.

- `coating`: no measurement exists for mud on car paint, for the hold of dried mud on metal or rubber, or for snow on rubber or paint. Those numbers are estimates and say so.

## Dependencies and data

- Depends only on the Rust standard library (no other workspace crates).
- Contains no data files; all parameters live as constants in `src/matter/soft.rs` alongside their published citations.

## Tests

```sh
cargo test -p oxel-soil
```

Runs the unit tests in `src/matter/coating.rs`, `src/matter/soft.rs` (`pressing_further_takes_more`, `slopes_belong_to_their_curves`) and `src/matter/relax.rs` (`steps_do_not_matter`).
