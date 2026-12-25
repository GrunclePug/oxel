# terrain-burn

Combustion, rocket and piston engines, exhaust plumes, and ground impingement.

## What it computes

- **Chemical equilibrium (`gas`, `table`)**: Gibbs free-energy minimisation (Gordon & McBride, NASA RP-1311) over 20 NASA gas species, precomputed into a bicubic/tricubic table over mixture ratio, chamber pressure (0.2–400 bar), and nozzle area ratio (2–300).
- **Rocket engines (`tank`, `engine`, `nozzle`, `cool`, `makes`, `system`)**: cryogenic boiling, venting, and Bond-number settling; valve, pipe, and turbopump transients; subsonic and supersonic nozzle flow with Stark (2010) separation; Bartz (1957) wall heat transfer and radiative skirt cooling; and a `terrain-systems` graph node.
- **Exhaust plumes and impingement (`plume`, `blast`, `scour`, `flame`)**: vacuum spread (Roberts 1963) transitioning across the Mach disk (Ashkenas & Sherman 1966) to a turbulent jet in air (Witze 1974; Beltaos & Rajaratnam 1974; Poreh et al. 1967; Verhoff 1963); surface pressure, shear, and heat transfer (Homann; Colebrook); water cavities (Banks & Chandrasekhara 1963); grain-by-grain soil erosion (Owen 1964; Shao & Lu 2000; Metzger 2024); and plume / bow-shock radiance.
- **Piston engines and drivetrain (`piston`, `gears`)**: equilibrium Otto cycle with empirical friction, wall-loss, and volumetric-efficiency fits, manifold pressure dynamics, thermostat cooling, torque-converter slip, and automatic shifting.

Every law accepts an arbitrary time step. The `burn/any-step` validation rig compares 1/240 s to 1/10 s; rocket engines internally subdivide steps longer than 1/30 s.

## Starting points

- `gas::Gas::nasa` and `table::Table::pair` — load the 20-species NASA gas table and build a lookup table for a propellant pair (such as `gas::METHANE` and `gas::OXYGEN`).
- `engine::Design` and `engine::Engine::step` — size a liquid, solid, or cold-gas rocket engine and step it against `tank::Tank`s.
- `system::engines` — attach a `system::Craft` of rocket engines and tanks to a body in a `terrain_systems::Graph`.
- `blast::Reach` — compute a plume's surface pressure, shear, heat transfer (`at`, `on`, `dents`), and induced wind (`wind`).
- `piston::Make`, `piston::Motor`, and `gears::Drive` — step a petrol piston engine through a torque converter and automatic gearbox.

## Running tests

```sh
cargo test -p terrain-burn
cargo run --release -p terrain-rigs -- burn
```

The second command runs the validation rigs in `terrain-rigs` against measured engines, jets, craters, and lunar landings.

## Dependencies

Requires `terrain-systems` for atmospheric state (`Air`), coordinates (`Location`, `Vec3`), blending/serialisation (`Blend`, `keep!`, `amounts!`), and the simulation graph (`Graph`, `Ports`, `Body`, `Push`) used by `system`.

## Limits

- `gas` covers 20 C/H/O/N/Ar species; NASA polynomial fits start at 200 K and hold heat capacity constant below that.
- `cool` uses Bartz's correlation, which can underpredict measured throat heat flux by up to 60 %.
- `flame` emissivity, CO glow, and nitrogen colour ratios are unmeasured estimates; `flame::pushed` assumes Earth air.
- `tank` free-fall propellant drift (`DRIFT`) is an estimate; `plume::torn` is fitted to low-pressure lab tests and underpredicts industrial spray rates; `gears` extrapolates converter curves below speed ratio 0.55 and models engine-braking slip as a symmetric coupling.

## Data and sources

Data file provenance and third-party licences (NASA CEA Apache-2.0, Cantera BSD-3-Clause, US EPA public data, and published crater measurements) are in [data/NOTICE.md](data/NOTICE.md); full citations are in [data/SOURCES.md](data/SOURCES.md).
