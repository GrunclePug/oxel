# oxel-validation

Small, self-contained worlds for interactive experiments and validation rigs.
The [fixture audit](../../../docs/fixture-hall.md) lists the input, reference, reading
and limitations of each live comparison.

## What it builds

Each module configures an `oxel_ground::Domain` world and a step callback comparing simulated quantities against published data or analytical laws across the 23 scenes in `SHOWS`:

- **Water and waves**: dam breaks (`cases::dam_break_box`, `cases::dam_break_flume`), Froude-scaled Ting–Kirby surf in a smooth flume beside a mobile sand lane (`beach::surf`), sand-dam overtopping (`dam::overtopped`), shallow-water splashes (`splash::two_splashes`), and landing-craft beaching (`shore::landing`).
- **Soil, snow, and wheels**: single-column soil plate sinkage (`plate`, `cases::plate_on_loam`), granular column collapse (`cases::sand_column`), single-wheel soil bins on sand, snow, and clay (`soil_bin`, `wheel`, `cases`), snow-covered tyre prints (`prints`, `cases::print_under_snow`), and April snow-thaw mobility (`thaw::from_snow_to_mud`).
- **Bodies, cloth, plants, and air**: rigid-body drops (`cases::ball_into_sand`, `ball_into_water`), wind-borne dust (`cases::puff_in_wind`), bolted joints (`joint::two_joints`), pipe flange (`flange::pipe_flange`), motorcycle lean (`bike::lean_and_balance`), EN 12195-1 strapped cargo braking (`cargo::hard_brakes`), storm-loaded tarpaulins (`tarp::scene`), a sailing raft (`sail::across_the_pond`), and tree winching (`winched::winched_tree`).

`pace` defaults to 60 steps/s (`tick`, `ticks`, `scaled`); `tests/scenes/scenes.rs` steps every scene in `SHOWS` to completion at 30, 60, and 144 Hz.

## Where to start

- `SHOWS` (`&[Show]`): catalogue of all 23 scenes with rig ID, title, and `fn() -> Scene`.
- `Scene`, `Play::step`, `Seen`, and `Graph` (`scene`): world, time-stepping closure, camera view, body/outline visuals, and measured-vs-simulated curves.
- `scene::Stand`: `oxel_ground::Geology` wrapper framing a test box on a floor with optional tank rims.
- `pace::{tick, ticks, scaled, set_tick}`: process-wide tick rate helpers shared by the rigs.
- `soil_bin::{SoilBin, Bed}` and `wheel::Wheel`: single-wheel soil-bin test harnesses.

## Example and tests

```rust
let show = &oxel_validation::scenes::SHOWS[0];
let oxel_validation::scenes::Scene { mut world, mut play } = (show.begin)();
while play.step(&mut world, 1. / 60.) {}
```

- Run all unit tests and the 23-scene `libtest-mimic` suite (`tests/scenes/scenes.rs`): `cargo test -p oxel-validation`
- Run one scene by rig name: `cargo test -p oxel-validation --test scenes_scenes -- scene/water/dam-break-box`

## Dependencies and limits

Depends on `oxel-ground`, `oxel-boat`, `oxel-bodies`, `oxel_bodies::bolts`, `oxel_bodies::cloth`, `oxel-hydro`, `oxel_soil::matter`, `oxel-plants`, `oxel_hydro::sea`, `oxel-soil`, `oxel-vehicle`, `glam`, and `rayon` (`libtest-mimic` in dev-dependencies).

`pace::set_tick` may be called once before a rig reads `tick()`.
The storm regression rig uses a chosen 120 N worn-eyelet threshold. The
hall uses a 300 N rating. The dam loses height too quickly in the first
part of the run, and the water sphere keeps oscillating too long.
Both display the reference through the end of the comparison.
`table()` expects one header row and numeric CSV rows.

## Data and sources

See [data/SOURCES.md](../data/scenes/SOURCES.md) for citations and licences of the flume, box and sphere recordings.
