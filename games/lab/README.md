# oxel-lab

Playable desktop sandbox and headless replay runner for the `oxel-ground` physics and rendering crates, with a pickup, boat, ships, crates, bolted benches, and a person on foot.

## Build and start

Requires a Vulkan, Metal, or DX12 graphics card (`--headless --blind` runs physics without a GPU). From the workspace root:

```sh
make lab
```

Pass options with `make lab ARGS='--map lake --site slip'`. Run tests with `cargo test -p oxel-lab`.

Configurations that players saved keep loading: a parameter that changes its path is noted in `src/moved.rs`, and `data/saved` has files from earlier versions, which a test loads. `SAVE=<date> cargo test -p oxel-lab saved` adds one.

## Worlds, sites, and crafts

Select a world with `--map`, a starting site with `--site` (alias `--scenario`), and a starting craft with `--craft`:

- `divide` (default): `route` (default), `bog`, `coast`, `quarry`, `rollover`, `dam`
- `lake`: `slip` (default), `beach`, `trees`, `bar`, `island`, `ford`, `meadow`, `pad`
- `grounds`: soil strips — `dirt` (default), `gravel`, `sand`, `wet-sand`, `mud`, `flooded`
- `snow`: snow strips, slope, and bank — `start` (default), `powder`, `settled`, `old`, `slab`, `wet`, `deep`, `slope`, `bank`
- `planet`: `bay` (first visit generates and caches the planet, which takes several minutes)
- `hall`: 21 published-experiment scenes from `oxel-validation-scenes` (`floating-sphere`, `drop-into-sand`, `tarpaulin-in-a-storm`, `puff-in-wind`, `ridges-under-snowfall`, `rut-in-loose-sand`, `column-collapse`, `waves-on-a-beach`, `ruts-of-trucks`, `plate-on-tilled-loam`, `bolted-joint`, `strapped-crate`, `breached-dam`, `run-ashore`, `into-shallow-water`, `winched-into-a-pond`, `raft-under-sail`, `days-of-thaw`, `pull-and-tow-on-clay`, `dam-break-profile`, `dam-break-box`) plus interactive benches (`wheel`, `flange`)

Crafts (`--craft`): `pickup` (default), `person`, `crate`, `boat`, `wheel`, `flange`, and on `lake` only: `lander`, `rocket`, `orbiter`. Any craft without a berth on the map spawns beside the current craft.

## Controls

Common controls:

- `W`/`S` or `Up`/`Down`: primary axis (throttle/reverse, walk, lean, tighten/loosen)
- `A`/`D` or `Left`/`Right`: steer, sidestep, next nut, or previous/next experiment in `hall`
- `Space`: brake, jump/swim up, stop engines, climb/thrust, fit nut/part, or restart experiment in `hall`
- `E`: get out on foot or enter a nearby craft (disabled in `hall` exhibits and airborne ships)
- Mouse: right-drag (or left-drag in Drive mode) orbits, middle-drag pans, scroll zooms (scroll in on foot for first-person)
- `I`/`J`/`K`/`;`, `U`/`O` (hold `Shift` for 5x speed): free camera flight; `C`: next view, from behind, over the bonnet, from the cab, and orbit. In the cab the mouse looks around and the wheel zooms in
- `1`–`6`: brush tools (Drive, Dig, Soil, Water, Blast, Grade); left-drag applies; `[` / `]` scales radius (0.1–8 m)
- `R` / `Shift+R`: recover craft / restart site; `P` / `.` / `M`: pause / step one tick / slow motion (Real, 1/4, 1/16)
- `F2`, or `Ctrl+F` for its search: parameters, see below
- `V` / `Tab` / `H` / `F1` / `Esc`: view mode / telemetry / toggle HUD / controls help / close panel and return to Drive
- `F11` / `Ctrl+Q`: borderless fullscreen / quit

Gamepad, beside keyboard and mouse. The names are those of an Xbox pad. `F1` shows what fits the craft you are in, and `src/pad.rs` holds the table:

| | Vehicles, boat | On foot, crates | Benches | Ships |
| --- | --- | --- | --- | --- |
| Right / left trigger | ahead / back | | tighten / loosen | up / down |
| Left stick | steer | walk, push | next nut | lean |
| Right stick | look around | look around | look around | look around |
| `A` | brake | jump | fit nut or part | legs |
| `B` | held: right stick zooms | crouch or dive | next tool | drop a stage |
| `X` | cable to a tree | saw a tree, bob | pull it off | autopilot |
| `RB` / `LB` | winch or engines, `Q` / `Z` | run, push harder / | both arms / | spin right / left |
| D-pad up / down | 4WD / low range where there is one, else nearer / farther | nearer / farther | nearer / farther | hover or rocket / hold a marker |
| D-pad left / right | lock / tyres | | | slower / faster time |

Everywhere: `Y` gets in and out, right stick pressed changes the view, left stick pressed is slow motion, `Back` recovers, `Start` pauses. In the hall D-pad left and right change the experiment and `A` starts it again. Dead zones, curves and look speed are in the parameters under `gamepad`.

Craft-specific controls:

- Pickup: `F` 4WD, `L` low range, `X` diff lock, `T` cycle tyres, `G` attach/release tree winch, `Q`/`Z` winch in/out
- On foot (`person`): `Shift` run, `Q` crouch or dive, `G` saw tree
- Crates (`crate`): `Shift` push harder, `B` bob downward
- Boat (`boat`): `Q`/`Z` tilt engines up/down, release controls to restart stalled engines, `G` tow/release tree
- Ships (`lander`, `rocket`, `orbiter`): `Space`/`Shift` climb/descend or throttle, `Z`/`X` yaw spin, `T` hover/rocket mode, `N` nose-hold mode, `Q` autopilot (orbit/land), `B` drop stage, `G` legs, `.`/`,` time warp, `Y` refill tanks, `Backspace` engines off
- Benches (`wheel`, `flange`): `Q` next tool, `Shift` both arms, `G` pull wheel/flange off when unbolted

## Parameters

`F2` opens a menu of everything that can be tuned while the game runs: crafts and their engines, the camera, the panels. It is built from what each crate declares with `params!` of `oxel-systems`.

- Search over names, units and descriptions. Arrows choose a line and step its value, `Shift` ten steps at once, `Enter` types one, `Delete` goes back to the default. With the mouse, click a value to type, or drag it.
- Typing takes `220`, `220k`, `1.5e3`, and `*10` for ten times the default. A slider ends at five times the default, typing goes to the end of the range.
- The craft keeps all other keys, so you can drive and turn things at once. A click on the land gives it the arrows back.
- What was changed holds in every world until the game ends. Save it as a configuration to keep it. Loading one puts everything else back to its default, but for the camera and the panels, which stay as you like them unless it names them. `Undo` goes back to how all was before. They are JSON files in `$XDG_CONFIG_HOME/oxel-lab/configurations`, and one that somebody puts there is found too. `--configuration <NAME or FILE>` starts with one.

## Command-line options

- Window and world: `--map <MAP>`, `--site` / `--scenario <SITE>`, `--craft <CRAFT>`, `--look <natural|cel|survey>`, `--seed <U32>` (default 42), `--ticks <15..=240>` (fixed step rate; default auto in window, 60 in replay), `--quality <0..=3>` (default 2), `--width <160..=7680>` (1440), `--height <120..=4320>` (900), `--configuration <NAME>`, `--no-hud`, `--session-log <FILE>`, `--start-within <SECONDS>` (close at the first picture, fail if it came later), `--credits`
- Headless replay: `--headless`, `--script <FILE>`, `--frames <N>` (default 1), `--warmup <N>` (default 30), `--capture <DIR>`, `--every <N>` (default 1), `--from <N>` (default 0), `--metrics <FILE>`, `--trace <FILE>`, `--timings <FILE>`, `--inventory-every <N>`, `--blind` (no GPU; needs `--trace` or `--timings`), `--sparse` (render saved frames only)
- Motion-flicker film: `--film <DIR>`, `--effect <LIST>`, `--moves <LIST>`, `--pace <LIST>`, `--rate <24..=1000>` (default 60), `--length <7..=3600>` (frames, default 8), `--whole`, `--above-water <M>`, `--alive`

## Headless replays

Run deterministic scripted drives offscreen with `--headless` (or physics-only with `--headless --blind`):

```sh
cargo run --release --locked -p oxel-lab -- --headless --no-hud \
  --map divide --site route --script games/lab/replays/field.json \
  --frames 361 --capture target/captures/field --every 60 --metrics target/captures/field.json
```

See [REPLAY.md](REPLAY.md) for the full JSON script format and `--film` flicker sheets.

## Dependencies and assets

Builds on `oxel-ground` (core solver), `oxel-ground-render` (wgpu renderer), `oxel-divide`, `oxel-planet`, `oxel-validation-scenes`, `oxel-bodies`, `oxel-boat`, `oxel-whitewater`, `oxel-bolts`, `oxel-drift`, `oxel-plants`, `oxel-space`, and `oxel-walker` (`draw` feature). Simulation holds from 15 to 240 ticks/s; ships are only available on `lake`.

Third-party assets and licences:

- Pickup 3D model and baked occlusion texture: [pickup credits](../../crates/oxel-vehicle-render/assets/ATTRIBUTION.md) (CC BY 4.0)
- [Fleet models and credits](../../crates/oxel-vehicle-render/assets/fleet/ATTRIBUTION.md)
- Person, clothes and walk: [ATTRIBUTION.md](../../crates/oxel-walker/assets/ATTRIBUTION.md) (CC BY 4.0)
- Embedded HUD fonts (`SurveySans`): [fonts/README.md](fonts/README.md) and [fonts/OFL.txt](fonts/OFL.txt) (SIL OFL 1.1)
