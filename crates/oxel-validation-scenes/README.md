# oxel-validation-scenes

Small, self-contained worlds reproducing published physical experiments for interactive viewing and validation rigs.

## What it builds

Each module configures a `oxel_ground::Domain` world and a step callback comparing simulated quantities against published data or analytical laws across the 21 scenes in `SHOWS`:

- **Water and waves**: dam breaks (`cases::dam_break_box`, `cases::dam_break_flume`), Froude-scaled Ting–Kirby surf on sand (`beach::surf`), sand-dam overtopping (`dam::overtopped`), shallow-water splashes (`splash::two_splashes`), and landing-craft beaching (`shore::landing`).
- **Soil, snow, and wheels**: single-column soil plate sinkage (`plate`, `cases::plate_on_loam`), granular column collapse (`cases::sand_column`), single-wheel soil bins on sand, snow, and clay (`soil_bin`, `wheel`, `cases`), snow-covered tyre prints (`prints`, `cases::print_under_snow`), and April snow-thaw mobility (`thaw::from_snow_to_mud`).
- **Bodies, cloth, plants, and air**: rigid-body drops (`cases::ball_into_sand`, `ball_into_water`), wind-borne dust (`cases::puff_in_wind`), bolted joints (`joint::two_joints`), EN 12195-1 strapped cargo braking (`cargo::hard_brakes`), storm-loaded tarpaulins (`tarp::scene`), a sailing raft (`sail::across_the_pond`), and tree winching (`winched::winched_tree`).

`pace` defaults to 60 steps/s (`tick`, `ticks`, `scaled`); `tests/scenes.rs` steps every scene in `SHOWS` to completion at 30, 60, and 144 Hz.

## Where to start

- `SHOWS` (`&[Show]`): catalogue of all 21 scenes with rig ID, title, and `fn() -> Scene`.
- `Scene`, `Play::step`, `Seen`, and `Graph` (`scene`): world, time-stepping closure, camera view, body/outline visuals, and measured-vs-simulated curves.
- `scene::Stand`: `oxel_ground::Geology` wrapper framing a test box on a floor with optional tank rims.
- `pace::{tick, ticks, scaled, set_tick}`: process-wide tick rate helpers shared by the rigs.
- `soil_bin::{SoilBin, Bed}` and `wheel::Wheel`: single-wheel soil-bin test harnesses.

## Example and tests

```rust
let show = &oxel_validation_scenes::SHOWS[0];
let oxel_validation_scenes::Scene { mut world, mut play } = (show.begin)();
while play.step(&mut world, 1. / 60.) {}
```

- Run all unit tests and the 21-scene `libtest-mimic` suite (`tests/scenes.rs`): `cargo test -p oxel-validation-scenes`
- Run one scene by rig name: `cargo test -p oxel-validation-scenes --test scenes -- scene/water/dam-break-box`

## Dependencies and limits

Depends on `oxel-ground`, `oxel-boat`, `oxel-bodies`, `oxel-bolts`, `oxel-cloth`, `oxel-hydro`, `oxel-matter`, `oxel-plants`, `oxel-sea`, `oxel-soil`, `oxel-vehicle`, `glam`, and `rayon` (`libtest-mimic` in dev-dependencies).

Limits stated in the code: `pace::set_tick` may be called at most once before any scene reads `tick()`; `tarp::EYELET` (120 N) is a chosen worn-eyelet strength rather than a measured value; `dam::overtopped` notes that its sand dam stands much longer than the Zurich flume reference; `table()` assumes one header row followed by numeric CSV rows.

## Data and sources

See [data/SOURCES.md](data/SOURCES.md) for citations and licences of `data/janosi-2004.csv` and `data/kleefsman-2005.csv`.
