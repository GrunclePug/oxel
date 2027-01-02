# `oxel-validation`

Validation harness that rebuilds published physical experiments in small isolated scenes and judges the workspace's simulation crates against their measured numbers, analytical laws, and conservation bounds.

## What It Computes

Each `Rig` (under `src/rigs/subjects/`, covering 35 subjects across boats, rigid bodies, bolts, rocket and piston engines, adaptive chunks, cloth, dust, external physics engines, granular and soil mechanics, snow, water, waves, sea, sky, space, plants, vehicles, walkers, and coupled scenes) runs one experiment without a renderer or full map and records readings on a `Bench`.

- `Flume` (`src/rigs/flume.rs`) runs `oxel-hydro` directly on cells of any size; world-level rigs run on `oxel_ground::Domain` (14 cm base cells).
- Readings are tagged as `Use::HeldOut`, `Use::Seen`, `Use::Fit`, `Use::Table`, `Use::Must`, or `Use::Assumed`. Known model discrepancies are marked with `Reading::gap`, which passes while missing and fails once the gap closes so stale notes are removed.
- Step-rate checks (`steps::RATES`, `--steps`) run rigs across `1/240`, `1/144`, `1/120`, `1/60`, `1/30`, and `1/15` s ticks and flag readings that drift from the `1/60` s reference.

## Where to Start

- `Rig` (`Rig::new`, `Rig::slow`, `Rig::measure`) and `all()`: define, enumerate, and run experiments.
- `Bench` (`Bench::near`, `Bench::within`, `Bench::target`, `Bench::curve`): record bounded readings and diagnostic curves.
- `Report` (`Report::passes`, `Display`) and `Verdict` (`Hit`, `Miss`, `Gap`, `Closed`): scoreboard formatting and pass/fail verdicts.
- `Targets` (`Targets::read`, `Targets::get`): load JSON benchmark target tables (`expected.json`).
- `flume::Flume`: standalone bounded shallow-water flume (`Flume::new`, `step`, `run`, `at`, `level`).

## Running Tests and Examples

- All non-slow rigs as individual tests (via `libtest-mimic`): `cargo test --release -p oxel-validation --test rigs` (append `-- --ignored` for slow rigs, or `-- <filter>` to select by name).
- Unit tests (`steps`, `targets`, and target coverage): `cargo test -p oxel-validation --lib`
- CLI scoreboard and curve export to `target/captures/rigs/<rig>-<curve>.csv`: `cargo run --release -p oxel-validation -- [filter] [--slow] [--list] [--step 1/144] [--steps]`
- Wheel soil-bin diagnostic printout: `cargo run --release -p oxel-validation --example spin -- <snow|sand|dirt|mud|gravel|all> [speed] [slip] [seconds] [load]`

## Dependencies and Data

Depends on `oxel-ground`, `oxel_validation::scenes` (re-exporting `pace`, `plate`, `scaled`, `scene`, `soil_bin`, `tick`, `ticks`, `wheel`), and the simulation crates under test (`oxel-boat`, `oxel-bodies`, `oxel_bodies::bolts`, `oxel_vehicle::burn`, `oxel_bodies::cloth`, `oxel_ground::drift`, `oxel-hydro`, `oxel_soil::matter`, `oxel-plants`, `oxel_boat::whitewater`, `oxel_hydro::sea`, `oxel-sky`, `oxel-soil`, `oxel-space`, `oxel-systems`, `oxel-vehicle`, `oxel-walker`, `oxel_space::terrain`), plus `glam`, `rayon`, `rapier2d-f64`, `rustfft`, `num-complex`, `serde_json`, and `libtest-mimic`.

Bundled measurement files in `data/` are documented in [data/SOURCES.md](data/SOURCES.md). Several subjects also embed `expected.json` and measured tables from sibling crates (`crates/oxel-boat/data/`, `crates/oxel-bodies/data/bolts/` and so on) via `include_str!`.

## Known Limits

- Rigs marked `.slow()` take more than ten seconds on one thread and are skipped by default unless `--slow`, `--ignored`, or an exact rig name is passed.
- `--steps` spawns one subprocess per tick rate because subjects cache shared lookup tables in process-global `LazyLock` statics.
- Readings with `.gap(...)` represent known model limits rather than passing physics; `examples/spin.rs` requires at least one CLI argument (`<bed or all>`).
