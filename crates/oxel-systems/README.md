# oxel-systems

`oxel-systems` runs independent simulation systems that own their state and exchange data through typed ports and conservation-checked inboxes, each on its own power-of-two step rate.

## What it computes and step range

- **Multi-rate scheduler** (`Graph`, `Ladder`, `Step`): runs systems on a shared integer clock (`Time::SECOND = 40_550_400`, exact over 7000 years for standard rates). Steps are power-of-two multiples of the tick (`Step::new(-6..=6)` or `Step::within`, down to `TICK / 64`). Non-conflicting systems run in parallel via `rayon` while preserving a fixed order (longest step, then rank, then name) so thread count and registration order do not change results.
- **Conservative exchanges** (`Inbox`, `Look`, `settle`, `draw`, `Agenda`): transfers amounts (N s, J, kg) across differing step rates without loss, settles stiff exchanges without overshoot, tracks per-item rates and sleeping for large collections in `Agenda`, and saves/loads bit-identically via `Keep` and `Tape`.
- **Clock, rotation, and skins** (`clock`, `cores`, `spin`, `skin`): `clock::Live` runs a `Simulation` and `Picture` pipeline on background threads with smooth interpolation, in ticks of the time that has passed or of a fixed `Rate`; `cores::near_the_cache` pins threads to the largest L3 cache group on Linux; `tumble` integrates torque-free rigid-body spin; `skin::meet` solves coupled body-medium impulses with Kačanov iteration.
- **Parameters** (`params!`, `params`): numbers, switches and choices declared once beside the struct that uses them, with a range, a unit and a sentence. A menu lists and searches them by path, an `Order` turns one between two ticks, and a `Configuration` is a name and the changed values as JSON. `params::shader` writes a struct of them for WGSL, so that shaders read them by name.
- **Step range**: tests verify rate invariance and conservation across 15 to 240+ ticks/s and for ticks of uneven lengths (`tests/ladder.rs`, `tests/places.rs`, `tests/laws.rs`).

## Starting points

- `Graph` (`Graph::new`, `port`, `add`, `advance`, `advance_to`, `save`, `load`, `loops`, `check`, `dot`): owns systems, ports, and schedule.
- `Ports`, `Wires`, `Io`: shared `air`, `gravity`, `bodies`, `pushes`, and `skins` ports plus declared access handles (`Read`, `Write`, `Give`, `Take`).
- `Inbox`, `Look`, `settle`: amount transfer, interpolated state views, and unconditionally stable two-sided exchange.
- [`ground`](src/ground.rs): the contract between a ground with its water and whatever touches it (`Ground`, `Contact`, `Immersion`, `Underside`). This crate has no ground itself.
- `Location` and `math`: places on an exact lattice, vectors and turns.
- [`params`](src/params.rs): `params!`, `Tuned`, `Params`, `Order`, `Configuration`, `Board`.
- `Agenda`: per-part adaptive steps, borders, and sleep inside a single system.
- `clock::Live`, `clock::Simulation`, `clock::Picture`: threaded real-time loop.
- See [guide.md](guide.md) for a worked example of adding a custom physics system.

## Running tests

```sh
cargo test -p oxel-systems
```

Integration tests: `agenda`, `attacks`, `clock`, `ladder`, `lake`, `laws`, `numbers`, `params`, `places` (plus unit tests in `clock`, `cores`, `field`, `skin`, `spin`). `agenda::what_it_costs` is `#[ignore]` and runs with `-- --ignored --nocapture`.

## Workspace dependencies

No workspace runtime dependencies (only `rayon` and `serde`, plus `rustix` on Linux). `oxel-hydro` is a dev-dependency for `tests/lake.rs`. `tests/laws.rs` scans sibling workspace crates to ensure laws use `dt` rather than counting ticks, and `tests/numbers.rs` that no new number stands bare in them: it has to be a parameter. It also counts who takes gravity for a constant instead of asking the place.

## Data and sources

`data/numbers.txt` counts the bare numbers that each source still has. It may only get shorter. The same goes for `data/gravity.txt` and gravity as a constant. Atmospheric formulas in `src/field.rs` follow US Standard Atmosphere 1976 (Sutherland viscosity, 100–1900 K) and Jennings (1988); `src/skin.rs` cites Potyondy (1961); `src/spin.rs` cites Ashbaugh, Chicone, and Cushman (1991).

## Limits

- `cores::near_the_cache` is a no-op outside Linux or when all cache groups have equal size.
- `Graph::save` does not serialize `Field` closures; callers re-install them after `load`.
- On `wasm32`, step durations are reported as zero so systems run serially.
