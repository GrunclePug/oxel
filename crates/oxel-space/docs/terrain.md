# oxel-space

`oxel_space::terrain` generates real-size Earth-like planets deterministically from a 64-bit seed using tectonics, climate, and drainage-network erosion down to 0.14 m soil columns, with an on-disk cache for the coarse globe.

## What it computes

- **Coarse globe** (`sphere`, `globe`, `climate`, `store`): an equal-angle cubed sphere (`RADIUS = 6,371,000 m`) rotated so cube corners fall in deep ocean. At level 10 (~9.8 km cells), plate tectonics, GDH1 sea-floor age-depth (Stein and Stein 1992), continental margin profiles, moisture-advection rainfall, Fu/Budyko runoff, and global stream-power drainage (`S = k_s (A + A_0)^-0.45`, `k_s = 257 E^0.45`) with closed basins and lakes are solved once, on all cores and with the same bits on any number of them, and cached to disk with a check sum (`globe-<seed>-10-5.bin`, ~230 MB).
- **Climate** — Each degree of latitude takes its annual heat and seasonal range from `oxel_sky::climate`. The stored cell keeps its swing in the spare byte beside its outlet. Use `Draft::under` and convert the result into a `Globe` to try another orbit or atmosphere without reading or changing the Earth cache.
- **Hierarchical refinement** (`tile`, `law`): each finer level locks major rivers from its parent and re-solves the land between them inside a fixed margin down to level 19 (~19 m), producing identical bits regardless of traversal order or thread count.
- **Fine ground and airless bodies** (`fine`, `land`, `moon`): stateless sub-cell evaluation adds gullies, coastal cliffs, dunes, soil horizons and snow down to `oxel_ground::CELL` (0.14 m). `moon::moon` models cratered airless bodies (Neukum et al. 2001, Pike 1977, McGetchin 1973).
- **Rivers and shores** (`rivers`, `fine`): widths and depths by the flow at the top of the banks (Parker et al. 2007), bars inside the bends, deltas in sheltered bays and spits on open coasts. `Land::far` shows them as water of the same width. Beaches are as steep as their grain, from fine sand to pebbles, and `Column::strand` tells how far waves come up (Stockdon et al. 2006).
- **What covers the ground** (`cover`): one rule for snow, bare rock, soil, grass, dry grass, moss, litter and wood, from rain, warmth, slope, uplift, waves and rivers. Trees end where the summers get too cold (Paulsen and Körner 2014), and snow lasts where more falls than the summer melts (Ohmura et al. 1992). A cell of 0.14 m asks it once, and a square seen from an orbit takes its mean over the slopes inside, so a mountain has the same colour from afar and under the boots.
- Static terrain generator (no simulation time step); `Land` implements `oxel_space::Relief` for use in `oxel_ground::Domain`.

## Starting points

- `land::Land` (`Land::open`, `Land::prepare`, `Land::spot`, `Relief` impl): main entry point with background neighbour prefetching.
- `Land::far`, `Land::near` and `Land::climate`: height and colour of a square of any width, colour of the ground at a place, and its rain and warmth, for whoever draws the planet or plants trees on it.
- `store::Globe` (`Globe::open`, `Globe::kept`, `store::folder`): coarse globe generation and disk cache. `places::making` and `store::Progress` tell how far it is.
- `tile::World`: on-demand multi-level tile cache (`World::tile`, `World::ready`).
- `places::Place` / `places::planet`: preset start sites on `places::SEED` (`7`) as a `ChartGround`.
- `tuning::Covering`: what a player turns, from the level of the sea to the tree line. `places::cover` tells the planet of all places.
- `moon::moon`: procedural cratered height and mare fraction for an airless body.
- `check` (`order`, `windows`, `seams`, `uphill`, `ends`): determinism and drainage invariant checks.

## Running tests and examples

```sh
cargo test -p oxel-space
cargo run --release -p oxel-space --example terrain_pictures -- globe
cargo run --release -p oxel-space --example terrain_play -- bay 20
cargo run --release -p oxel-space --example terrain_bits
```

Unit tests live beside the code. `tests/terrain/faults.rs` holds faults of the ground that were repaired. `tests/terrain/cover.rs` compares the colour of far land with that of the ground there. `pictures` writes PNGs to `target/captures/world` (`globe`, `sites`, `above`, `from`, `moon`).

## Workspace dependencies

Depends on `oxel-ground` (`Column`, `Location`, `CELL`), `oxel-space` (`Relief`, `ChartGround`, `Globe`, `Shape`, `direction`), and `oxel-systems`, plus `bytemuck`, `glam`, `half`, `rayon` (and `image` for examples).

## Data and sources

Reference Earth measurements in [data/expected.json](../data/terrain/expected.json) and all dataset licences and literature citations are documented in [data/SOURCES.md](../data/terrain/SOURCES.md).

## Limits

- Building a level-10 globe for a new seed takes seconds on the first run (`cargo run --release --example terrain_first FOLDER` measures it) and writes ~230 MB to the user cache folder (`store::folder()`). A broken file is made again, a second game waits for the first, and where nothing can be written the globe stays in memory.
- Another level of the sea or relief moves heights as they are: no wave cuts the new shore, and rivers end where the old one was. Ground that somebody has asked for before stays.
- Rivers wider than 150 m end without a delta or a spit.
- `Land` uses a spherical planet (`RADIUS`, zero flattening).
- As noted in [data/SOURCES.md](../data/terrain/SOURCES.md), the GDH1 sea-floor and lunar crater parameters were taken from secondary/memory references rather than primary papers read in full.
