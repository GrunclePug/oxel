# terrain-space

`terrain-space` simulates real-size planets, multi-body orbits, and rigid-body spacecraft with rocket engines, aerodynamics, water buoyancy, and ground contact without a break between ground and orbit.

## Physics and step range

- **Planets and charts** (`globe`, `planet`): ellipsoidal surfaces with Bowring normal projection, conformal stereographic cube-face charts (`Globe`, `Chart`), `J2` zonal gravity, and centrifugal weight.
- **Orbits and warp** (`sky`, `course`, `ode`): N-body ephemerides integrated with Dormand-Prince 8(5,3) into 4-day 13-term Chebyshev records (`Sky`) and precomputed coast trajectories (`Course`) that evaluate identically at 1x and 1,000,000x time warp.
- **Spacecraft** (`ship`, `parts`, `pilot`, `skin`, `swim`, `touch`, `flight`): a rigid body whose mass, centre of mass, and inertia track propellant burn (`terrain-burn`) and structural separation; atmospheric drag and radiative heating (`terrain-sky`, Sutton-Graves nose heating); crushable landing struts and soil contact (`terrain-vehicle`, `terrain`); and buoyancy, added mass, and wave damping in water (von Karman, Lamb, Haskind, Hoerner).
- **Step range**: powered, atmospheric, and ground steps split any caller interval to at most 1/60 s (`LONGEST`) and 1/240 s near ground; tests check invariance at 30, 60, and 144 steps/s (`tests/flight.rs`, `tests/ship.rs`).

## Starting points

- `Sky` (`Sky::solar`, `Sky::with_relief`, `Sky::with_map`): stars, planets, moons, and ephemerides.
- `Flight` (`Flight::standing`, `Flight::flying`, `Flight::advance`, `Flight::instruments`): one spacecraft switching seamlessly between ground-stand and inertial frames.
- `Design` (`Design::lander`, `Design::on_booster`): tree of parts, tanks, engines, legs, and thermal skin.
- `Auto` (`Auto::launch`, `Auto::land`): closed-loop guidance using only `Flight::instruments` and `Controls`.
- `Worlds` and `Relief` / `Rough`: on-demand `terrain::Domain` grounds per chart and planetary relief trait.

## Running tests and examples

```sh
cargo test -p terrain-space
cargo run --release -p terrain-space --example fly -- land Moon 60
cargo run --release -p terrain-space --example fly -- launch Earth 60
```

Integration tests: `flight`, `map`, `ship` (plus unit tests in `parts` and `skin`).

## Workspace dependencies

Depends on `terrain-systems` (clock, locations, `Air`, `Body`, `tumble`, `ground`), `terrain-burn` (engines, tanks, plumes), `terrain-sky` (atmosphere profiles, flow pressure), `terrain` (`Domain`, `Geology`, `Guest`, `Column`), and `glam`.

## Data and sources

Initial solar-system states (2026-01-01 00:00) and `GM` constants in `src/sky.rs` come from JPL Horizons DE441/DE440 and IAU rotational elements. DOP853 coefficients in `src/dop853.rs` are from SciPy (BSD-3-Clause, notice in [LICENSE-SCIPY.txt](LICENSE-SCIPY.txt), after Hairer, Norsett, and Wanner). Validation targets are listed in [expected.json](expected.json), their sources in [sources.md](sources.md).

## Limits

- `Sky` holds at most `MANY` (10) bodies and covers 359 years from its start.
- `AirColumn::earth` cuts off at 200 km to avoid orbital decay on long flights.
- Lee-side heating (5 %), thermal scorch rate, and lander water hydrodynamics are approximate models without measurements for this hull shape, as noted in source comments.
