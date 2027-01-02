# oxel-boat

Sparse 3D stirred-water solver for propeller wakes, jets, bubbles, and surface foam.

## What it computes

Water lives on sparse 8x8-column tiles (`Block`) that spawn where flow moves and retire
when calm. Each sub-step advects three staggered velocity components and two bubble-size
concentrations by direction-split QUICKEST advection (Leonard 1979), enforces
incompressibility with a 4-level red-black multigrid pressure solver (`Press`), tracks a
free-surface height over arbitrary bathymetry, and updates bubbles and surface foam:

- **Bubbles** (`air`): 4 mm and 0.5 mm sizes (Deane & Stokes 2002; rise speeds from
  Tomiyama et al. 1998), Smagorinsky (1963) / Lilly (1967) sub-grid dissipation, Hinze
  (1955) and Martinez-Bazan et al. (1999) breakup, and surface entrainment (Derakhti &
  Kirby 2014; Lamarre & Melville 1991).
- **Foam** (`foam`): Catmull-Rom semi-Lagrangian advection at 2x horizontal resolution.
- **Blade forcing** (`Spinner`): deposits impulse, plane-wake eddies (Pope 2000), and air
  along turning blade rings without meshing blade geometry.

`Block::advance` sub-steps any caller `dt` so flow stays within a 1.3-cell CFL reach and
0.7 stretch per step (tests and examples step at 60 to 240 Hz).

## Starting points

- `Block` (`new`, `wake`, `dig`, `push`, `blow`, `vent`, `advance`, `tend`) — sparse 3D tile grid.
- `Race` (`new`, `advance`, `take_over`, `draw`) — tile lifecycle and `Over` handoff.
- `Spinner` and `Section` (`Spinner::lay`) — turning-blade impulse and air deposition.
- `Stirred` and `Work` (`follow`, `shown`) — background `oxel_ground::Ground` integration and `Churn` output.

## Running tests and examples

```sh
cargo test -p oxel-boat
cargo run --release -p oxel-boat --example whitewater_look -- speed=14 time=0.6 out=target/captures/race
cargo run --release -p oxel-boat --example whitewater_water_bench -- speed
```

`water_bench` accepts `speed`, `open`, or `calm`.

## Dependencies, data, and limits

- **Dependencies**: `oxel-ground` (`Ground`, `Location`, `CELL`, `foam`, `systems::Froth`), `rayon`;
  examples also use `oxel-boat` and `image`.
- **Data**: no external data files; physical constants are cited inline in `src/whitewater/air.rs`,
  `src/whitewater/carry.rs`, and `src/whitewater/spinner.rs`.
- **Limits**: columns must be 16 or 32 cells deep; `Race` caps active tiles at `MOST` (64),
  `REACH` (7 m), or 3 s after last stirring; speeds above 80 m/s trigger a solver fault that
  clears all tiles; the 1 m to 2.5 m shallow-water handoff depths in `src/whitewater/world.rs` are
  uncalibrated heuristics.
