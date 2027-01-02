# oxel-space

`oxel-space` simulates real-size planets, multi-body orbits, and rigid-body spacecraft with rocket engines, aerodynamics, water buoyancy, and ground contact without a break between ground and orbit.

## Physics and step range

- **Planets and charts** (`globe`, `planet`): ellipsoidal surfaces with Bowring normal projection, conformal stereographic cube-face charts (`Globe`, `Chart`), `J2` zonal gravity, and centrifugal weight.
- **Orbits and warp** (`sky`, `course`, `ode`): N-body ephemerides integrated with Dormand-Prince 8(5,3) into 4-day 13-term Chebyshev records (`Sky`) and precomputed coast trajectories (`Course`) that evaluate identically at 1x and 1,000,000x time warp.
- **Spacecraft** (`ship`, `parts`, `pilot`, `skin`, `swim`, `touch`, `flight`): a rigid body whose mass, centre of mass, and inertia track propellant burn (`oxel_vehicle::burn`) and structural separation; atmospheric drag and radiative heating (`oxel-sky`, Sutton-Graves nose heating); crushable landing struts and soil contact (`oxel-vehicle`, `oxel-ground`); and buoyancy, added mass, and wave damping in water (von Karman, Lamb, Haskind, Hoerner).
- **Gravity of a player** (`Flight::pull`): how many times its weight the planet pulls at a ship, near the ground and in space, for its pilot, its planned way (`Course::under`), its orbit and its braking. `Planet`, `Sky` and `settle` stay those of the real planet. A sleeping ship wakes when its weight changes, and what was built or is counted on the Earth (hull stiffness, the load that an ascent holds, loads in g) stays at one standard g.
- **Step range**: powered, atmospheric, and ground steps split any caller interval to at most 1/60 s (`LONGEST`) and 1/240 s near ground; tests check invariance at 30, 60, and 144 steps/s (`tests/flight.rs`, `tests/ship.rs`), and for blows on the frame and short jet pushes from 15 to 240 steps/s (`src/ship.rs`, `tests/repairs.rs`).

## Starting points

- `Sky` (`Sky::solar`, `Sky::with_relief`, `Sky::with_map`): stars, planets, moons, and ephemerides.
- `Flight` (`Flight::standing`, `Flight::flying`, `Flight::advance`, `Flight::instruments`): one spacecraft switching seamlessly between ground-stand and inertial frames.
- `Design` (`Design::lander`, `Design::on_booster`): tree of parts, tanks, engines, legs, and thermal skin.
- `Auto` (`Auto::launch`, `Auto::land`): closed-loop guidance using only `Flight::instruments` and `Controls`.
- `SpaceParams` (`PilotParams`, `AutoParams`, `ShipParams`): the numbers behind handling, autopilot, and ship machinery, as plain values in `Pilot::params`, `Auto::params`, and `Ship::params`.
- `Worlds` and `Relief` / `Rough`: on-demand `oxel_ground::Domain` grounds per chart and planetary relief trait.

## Running tests and examples

```sh
cargo test -p oxel-space
cargo run --release -p oxel-space --example fly -- land Moon 60
cargo run --release -p oxel-space --example fly -- launch Earth 60
cargo run --release -p oxel-space --example cost
```

`cost` prints how long a read of a planet's place takes and how long a year in low orbit takes to plan.

Integration tests: `flight`, `map`, `repairs`, `ship` (plus unit tests in `brake`, `course`, `globe`, `parts`, `ship`, and `skin`).

## Workspace dependencies

Depends on `oxel-systems` (clock, locations, `Air`, `Body`, `tumble`, `ground`), `oxel_vehicle::burn` (engines, tanks, plumes), `oxel-sky` (atmosphere profiles, flow pressure), `oxel-ground` (`Domain`, `Geology`, `Guest`, `Column`), and `glam`.

## Data and sources

Initial solar-system states (2026-01-01 00:00) and `GM` constants in `src/sky.rs` come from JPL Horizons DE441/DE440 and IAU rotational elements. DOP853 coefficients in `src/dop853.rs` are from SciPy (BSD-3-Clause, notice in [LICENSE-SCIPY.txt](LICENSE-SCIPY.txt), after Hairer, Norsett, and Wanner). Validation targets are listed in [data/expected.json](data/expected.json), their sources in [data/SOURCES.md](data/SOURCES.md).

## Limits

- `Sky` holds at most `MANY` (10) bodies and covers 359 years from its start. There the clock of a `Flight` stops, and the planets stand still.
- With `Flight::pull` other than 1 the lift by the turn of the planet is scaled along with its weight near the ground, but not in free flight. On the Earth's equator at a sixth of its gravity that is 0.03 m/s² at the height where the axes change.
- `AirColumn::earth` cuts off at 200 km to avoid orbital decay on long flights.
- The cover on the roof is pushed off straight ahead in one piece. Under thrust the ship catches up with it, and pieces do not collide with each other away from the ground.
- Lee-side heating (5 %), how thin air lets the cold of space through, thermal scorch rate, and lander water hydrodynamics are approximate models without measurements for this hull shape, as noted in source comments.
