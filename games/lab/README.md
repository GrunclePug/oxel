# oxel-lab

Playable desktop sandbox and headless replay runner for the `oxel-ground` physics and rendering crates, with a pickup, boat, ships, crates, bolted benches, and a person on foot.

## Build and start

Requires a Vulkan, Metal, or DX12 graphics card (`--headless --blind` runs physics without a GPU). From the workspace root:

```sh
make lab
```

Pass options with `make lab ARGS='--map lake --site slip'`. Run tests with `cargo test -p oxel-lab`.

Configurations that players saved keep loading: a parameter that changes its path is noted in `src/moved.rs`, and `data/saved` has files from earlier versions, which a test loads. `SAVE=<date> cargo test -p oxel-lab saved` adds one.

### DLSS Ray Reconstruction

On a supported NVIDIA RTX card, the optional `dlss` build can reconstruct ray-traced lighting and bring the image back to the window size. The HUD and menus stay at window resolution. For a local Vulkan build, install Clang, the Vulkan SDK and the [NVIDIA DLSS SDK 310.9.1](https://github.com/NVIDIA/DLSS/tree/v310.9.1) with its binary files. Set `VULKAN_SDK` and `DLSS_SDK` to their absolute roots. Leave `DLSS_SDK` set when starting the game so it can find both release libraries. When such a build starts on a supported card, NVIDIA's library looks online for newer versions of itself.

```sh
cargo run --profile play --locked -p oxel-lab --features dlss -- --map lake --site slip --rays
```

Open **Conditions and look** and enable **Ray traced light**. On a supported card, **DLSS RR** offers **Quality**, **Balanced**, **Performance** and **Off**. The window starts with Balanced unless you already chose an upscale mode. Off keeps ray-traced light with the game's own denoiser. The lower-right view label shows **DLSS RR** when the last frame used it.

Headless replays keep their original defaults. Use `--rays` and set `"picture/upscale": "DLSS RR balanced"` in a script's `set` object. The other choices are `"DLSS RR quality"`, `"DLSS RR performance"` and `"off"`. The log reports the actual input and output sizes. Check for a **DLSS Ray Reconstruction** pass in `--timings` to verify that the runtime was active. A missing runtime or unsupported card falls back to the portable upscaler for an explicit DLSS request.

## Worlds, sites, and crafts

Select a world with `--map`, a starting site with `--site` (alias `--scenario`), and a starting craft with `--craft`:

- `divide` (default): `route` (default), `bog`, `coast`, `quarry`, `rollover`, `dam`
- `lake`: `slip` (default), `beach`, `trees`, `bar`, `island`, `ford`, `meadow`, `pad`
- `grounds`: soil strips — `dirt` (default), `gravel`, `sand`, `wet-sand`, `mud`, `flooded`
- `snow`: snow strips, slope, and bank — `start` (default), `powder`, `settled`, `old`, `slab`, `wet`, `deep`, `slope`, `bank`
- `planet`: `bay` (first visit generates and caches the planet, which takes several minutes)
- `hall`: [23 live experiments](../../docs/fixture-hall.md) from `oxel_validation::scenes` (`floating-sphere`, `drop-into-sand`, `pipe-flange`, `tarpaulin-in-a-storm`, `puff-in-wind`, `motorcycle-lean-and-balance`, `ridges-under-snowfall`, `rut-in-loose-sand`, `column-collapse`, `waves-on-a-beach`, `ruts-of-trucks`, `plate-on-tilled-loam`, `bolted-joint`, `strapped-crate`, `breached-dam`, `run-ashore`, `into-shallow-water`, `winched-into-a-pond`, `raft-under-sail`, `days-of-thaw`, `pull-and-tow-on-clay`, `dam-break-profile`, `dam-break-box`) plus interactive benches (`wheel`, `flange`)

Crafts (`--craft`): `pickup` (default), `person`, `crate`, `boat`, `wheel`, `flange`, and on `lake` only: `lander`, `rocket`, `orbiter`. Any craft without a berth on the map spawns beside the current craft.

## Saved terrain

The window saves changes to the ground and clouds together as you play. Launch without arguments to return to the last map, site and seed. Picking a site or pressing `Shift+R` puts the crafts back at their starting positions and keeps the terrain. Vehicles, people, loose objects and the time of day start again.

Each map has a slot in `$XDG_CONFIG_HOME/oxel-lab/worlds` (usually `~/.config/oxel-lab/worlds`). Sites on the same terrain share a file. Divide scenarios and Planet locations use separate files within their map because different terrain occupies the same coordinates. Hall experiments always start on their measured beds. The server owns the terrain when you join a game. On Planet the local terrain keeps the covering it started with. Changes to sea level, snow line and other covering parameters take effect on the ground at the next restart, when a different covering gets a fresh slot and the previous file is kept.

Click the place name, choose **Start this place fresh**, then **Start fresh**. This covers all sites sharing that terrain. The previous file is set aside, as are incompatible files, including a different seed. The terminal prints their paths. Older per-site saves remain in their original folders.

Search for **save limit** in `F2` to change the budget per active terrain file. It starts at 2 GB (2,000,000,000 bytes). Old intermediate versions go first. The store needs free pages for its next write. If the next allocation would cross the limit, saving stops and play continues in memory. This can happen below the displayed budget because the file grows in blocks. The last successful save stays on disk. Lowering the limit never truncates the file. Files set aside (`.previous-1`, `.previous-2`, and so on) still take up disk space. A warning in the window shows when saving fails. Hover over it to see which terrain or resume settings could not be saved. The lab retries the settings file when it next records preferences. A failed terrain writer stays stopped for the rest of the visit. Reopen with more space or confirm a fresh start to keep the last successful file and discard unsaved edits.

The [ground tests](../../crates/oxel-ground/tests/ground_store.rs) measure terrain alone. Moving a simulation centre 240 m in two minutes without digging added zero bytes. One cut per second on the same walk added 2.25 MB, about **67 MB per hour** at that rate. The 300 m/s test cut fresh ground every 10 m for 5 km and returned over it. Across three runs it added 16.10 to 16.90 MB in 33.3 seconds, about **1.74 to 1.82 GB per hour**. These are short runs extrapolated by game time. Reusing free pages, revisiting terrain and pruning old versions all change the rate.

Allow space for the first write as well. One run of the [terrain film](#watch-the-terrain-survive-a-restart) on a fresh pair of slots left **71 MB on Grounds and 289 MB at Lake** after about eight seconds of play on each map. Those sizes include allocated pages. They do not predict hourly growth.

Use `--no-store` for a temporary game or `--store DIR` to keep a separate set of slots. Headless replays use temporary terrain unless you give them `--store DIR`.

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
- `F3` or **Reset** in Telemetry starts a fresh timing sample. The key also works with the panel closed.
- `F11` / `Ctrl+Q`: borderless fullscreen / quit

**Telemetry** (`Tab`) shows the last 120 frame intervals with a green mark for how much simulated time each one showed. If the marks fall behind the bars at normal speed, motion can stutter even at high frame rates. Scroll for world, visibility and wheel readings. [How the clocks and percentiles work](REPLAY.md#desktop-timings).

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
- Benches (`wheel`, `flange`): `Q` next tool, `Shift` both arms, `G` pull wheel/flange off when unbolted. The amber circle marks the selected nut. A fuller dot means more bolt tension.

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

### Watch the terrain survive a restart

[The terrain film](replays/terrain.json) cuts an eight-metre trench and blasts a crater on Grounds, then repeats the trip at Lake. The camera flies 2 km back, climbs 1 km, holds the shot and returns. The world closes and reopens at frames 438 and 918. Compare frames 436 and 438 on Grounds, then 916 and 918 at Lake. The trace samples the trench first and the crater second in `probes`.

With a new set of slots for each run, both cuts remain after reopening.

```sh
mkdir -p target/captures
target/play/oxel-lab --headless --no-hud --map grounds --site dirt \
  --script games/lab/replays/terrain.json --frames 961 --every 2 --sparse \
  --width 960 --height 540 --store "$(mktemp -d target/captures/slots.XXXXXX)" \
  --capture target/captures/kept --trace target/captures/kept.jsonl
```

Without the store, both cuts disappear on reopening.

```sh
target/play/oxel-lab --headless --no-hud --map grounds --site dirt \
  --script games/lab/replays/terrain.json --frames 961 --every 2 --sparse \
  --width 960 --height 540 --no-store \
  --capture target/captures/temporary --trace target/captures/temporary.jsonl
```

Play each PNG sequence in filename order at 30 frames per second. For a physics-only run, replace `--every 2 --sparse` and `--capture DIR` with `--blind`.

See [REPLAY.md](REPLAY.md) for the full JSON script format and `--film` flicker sheets.

## Dependencies and assets

Builds on `oxel-ground` (core solver), `oxel-ground-render` (wgpu renderer), `oxel_ground::divide`, `oxel_space::terrain`, `oxel_validation::scenes`, `oxel-bodies`, `oxel-boat`, `oxel_boat::whitewater`, `oxel_bodies::bolts`, `oxel_ground::drift`, `oxel-plants`, `oxel-space`, and `oxel-walker` (`draw` feature). Simulation holds from 15 to 240 ticks/s; ships are only available on `lake`.

Third-party assets and licences:

- Pickup 3D model and baked occlusion texture: [pickup credits](../../crates/oxel-scene-render/assets/vehicle/ATTRIBUTION.md) (CC BY 4.0)
- [Fleet models and credits](../../crates/oxel-scene-render/assets/vehicle/fleet/ATTRIBUTION.md)
- [Animal calls](../../crates/oxel-audio/recordings/calls/NOTICES.md) (CC0 and CC BY 4.0)
- Person, clothes and walk: [ATTRIBUTION.md](../../crates/oxel-walker/assets/ATTRIBUTION.md) (CC BY 4.0)
- Embedded HUD fonts (`SurveySans`): [fonts/README.md](fonts/README.md) and [fonts/OFL.txt](fonts/OFL.txt) (SIL OFL 1.1)
