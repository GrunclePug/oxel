# oxel

A game engine for 3D pixel-art games, written in Rust on wgpu.

![The demo in third person, beside a column in its lamplit gallery](docs/demo.png)

## Overview

Oxel renders high-quality 3D drawn as pixel art: physically based light on scanned material maps, soft shadows, ambient occlusion and height fog, tone-mapped to full colour at 384x216, under a free perspective camera in first or third person, with pixels that stay attached to the world while the camera turns. Games are Rust crates linked against the engine, and every asset (materials, models, scenes, animations) is a plain text file, apart from material maps and body meshes, which are committed beside the scripts that make them. Every run is deterministic and can be replayed and checked headless, with screenshots and a text dump of the world state. The workspace includes `oxel-demo`, a small game with a walkable gallery and an outdoor yard under a moving sun, which exercises the engine end to end and which the engine's tests run. Games built on Oxel live in their own repositories and depend on its crates.

Oxel is in early development. [SPEC.md](SPEC.md) describes the design and the milestone plan.

## Features

* **Walker traversal**: configurable jumps carry momentum, buffer presses before landing and allow a short coyote window; holding jump against a clear low ledge climbs it, with saved movement and animation state.
* **Dynamic weather**: seeded rain, snow, fog and volcanic ash change light, air and surfaces, with wind-driven precipitation and exact save continuation.
* **Windowed play**: a window with a locked pointer, keyboard and mouse bindings, and frames interpolated between 60 Hz ticks.
* **Recording and replay**: a play session records its input to a text script that replays it exactly, in a window or headless.
* **Headless runs**: play an input script offscreen and save screenshots and world dumps.
* **Deterministic**: fixed 60 Hz simulation, seeded random numbers and recorded input, so runs replay exactly.
* **Text input scripts**: input is a readable list of tick ranges, actions and mouse movement.
* **Stable pixels while turning**: an anchored canvas keeps every pixel on its world direction between re-anchors, so turning doesn't make textures crawl.
* **Surface-stable shading**: point-sampled material maps with whole-level mips, and lighting, shadows and fog evaluated once per texel.
* **Physically based light**: diffuse and GGX specular from albedo, normal, roughness, metalness and occlusion maps, in HDR with an AgX tone map.
* **Sun and sky**: a time of day the simulation owns, a sun or moon with soft cascaded shadows a few hundred metres out, a physically based sky with stars at night, aerial perspective, sky light in the shade, and an exposure set by the hour.
* **Lighting**: coloured point lights with soft shadows and seeded flicker, screen-space ambient occlusion, and height fog that scatters the lights' glow.
* **Scanned materials**: CC0 scans fetched by a script that records each file's URL, licence and SHA-256, packed into two PNGs per material; flat colours and small text textures for simple props.
* **First and third person**: one camera rig with a toggle; the third-person boom shortens against walls instead of passing through them.
* **Collision**: a capsule character walks over the level's colliders, sliding along walls and climbing steps, through rapier physics.
* **Swimming and diving**: lakes, seas and continuous rivers that a character wades through, swims across at the surface and dives under, with buoyancy, drag, currents and a breath meter that drowns.
* **Items and inventories**: game-defined item tables, inventories with stacks, slot and weight limits, and equipment slots that swap atomically, all in the state dump.
* **Crafting**: validated text recipes, atomic inventory transactions and saved timed work with lossless pending refunds. See [crafting](docs/crafting.md).
* **Gathering**: seeded resource yields, saved harvest progress, game-clock regrowth and stable terrain placement. See [gathering](docs/gathering.md).
* **Fishing**: saved casts, seeded bites, timed catch windows and weighted game-owned catches, with snapshot bobbers and lines. See [fishing](docs/fishing.md).
* **Text assets**: palettes, textures, materials, models, scenes, skeletons and animations are RON files, checked when the game builds.
* **Modular buildings**: text kits and blueprints snap model pieces to a 2 m or 4 m grid, validate sockets and door clearances at build time, and share placement across drawing, collision and navigation; two sample halls stand east of the village cottage, with room-owned openings that blend indoor lighting at the entry and stair exit, and stairs to outdoor decks.
* **Scheduled residents**: two village residents follow daily RON routines, walk navmesh routes to hall activity anchors, run when late, wait for closed doors, step around character capsules and optionally face a nearby player; saves retain their paths, avoidance, gait and animation phase. Games reuse `oxel_nav::npc::step` with their own movement and reaction tuning, or `step_with_doors` with saved door permissions and optional closing behind.
* **Skinned bodies**: a body file names a committed glTF with three detail levels skinned to one rig, exported from MakeHuman's CC0 assets for humans or generated by a Blender recipe for quadrupeds; the build checks it and registers its rig as a skeleton. See [creature recipes](docs/creatures.md).
* **Animated characters**: keyframe clips on a body's rig, sampled and skinned on the GPU; the demo's player is a woman who idles, walks, runs and sprints with her gait, crossfades between clips, plants her feet on slopes and stairs and steps round when turning in place.
* **Stepping turns**: games set a walker's ticks per quarter turn, re-aim along the shortest arc during or between step pairs, and query when the turn finishes or is cancelled. Same-direction step pairs carry heading speed where the next arc allows it, and fast continuations can build and shed speed over several ticks. Smaller arcs take fewer ticks per step pair, down to the four-tick floor capped at the quarter-turn setting. Anchored pairs start from authored foot positions when the body has moved more than 25 cm from the previous contact pose's origin at unit scale.
* **Viewmodel and carried light**: in first person the player's own arms hold a lantern, drawn over the world with their own field of view; its light, placed by the simulation, lights and shadows the world.
* **Navigation meshes**: tiled navmeshes built per chunk from level geometry, with deterministic paths through doorways and up stairs, raycasts, off-mesh links and seeded wander points.
* **Creature movement**: full rest-bound cylinders protect long bodies while walking, running and turning, with per-kind navigation clearance, mixed character avoidance and door swing checks; see [controller measurements](docs/creature-controller-options.md).
* **Measurement**: headless runs report pixel crawl between frames and per-stage CPU and GPU timings against the frame budget.
* **Asset previews**: any asset renders to a PNG contact sheet through the real renderer.
* **Small game entry point**: a game's `main` builds its client with `Client::new(name, version, assets)` and sets only the options it uses; every option has a default.
* **Large worlds**: 64-bit positions, rendered relative to the camera.
* **Pure Rust**: a Cargo workspace with no `unsafe` code, rendering through Vulkan.

## Installation

### Requirements

* Rust 1.99 or newer (stable, through rustup)
* Make
* Wayland or X11, for `play` and `replay`
* A Vulkan driver; the tests use lavapipe, Mesa's software Vulkan driver (`vulkan-swrast` on Arch, `mesa-vulkan-drivers` on Debian and Ubuntu)

### Build

```sh
git clone https://github.com/grunclepug/oxel
cd oxel
make build
sudo make install    # optional: installs oxel-demo and oxel to /usr/local/bin
```

## Usage

Walk the demo's gallery in a window, recording the session's input:

```sh
oxel-demo play --record session.input.ron
```

| Key | Action |
|-----|--------|
| `W` `A` `S` `D` or arrow keys | Run |
| `Ctrl` (held) | Walk |
| `Space` | Jump; hold while walking into a low ledge to climb it |
| `Shift` | Sprint while held; a tap keeps sprinting until you stop or run out of stamina |
| Mouse | Look |
| `V` | Switch between first and third person |
| `1` `2` `3` | Put on or take off the dress, leggings and boots |
| `4` | Take up or put away the staff (shown in third person) |
| `T` | Travel between the gallery and the yard outdoors |
| `H` (held) | Hasten the yard's clock, half a game hour a second |
| `G` | Go to the village and its cottage, or back to the gallery |
| `N` | Start the village combat encounter: a melee opponent and an archer |
| `J` | Open the sample guide dialogue; select the third available response while open |
| `K` / `L` | Select the first / second available dialogue response |
| `E` | Open or close the door within reach |
| Left button or `F` | Swing her free arm |
| Hold `B`, then release | Draw and fire the test bow; first use places a target dummy in the gallery |
| `F5` | Quick-save to `$XDG_DATA_HOME/oxel-demo/saves/quicksave.ron` |
| `F9` | Quick-load that save into the running game |
| `F6` | Open or close the save menu: load, delete or save (autosaves every 5 minutes of play) |
| `Escape` | Close dialogue; otherwise open the pause menu (resume, go to a place, the game's own settings, pixel scale, saves, quit) |
| Click | Capture the pointer again |

Watch the recording, or replay it headless to the same state:

```sh
oxel-demo replay session.input.ron
oxel-demo headless --script session.input.ron --dumps 600 --out out/session
```

For the headless run, `--dumps` takes the tick count from the recording's `ticks` field; `play --dump FILE` writes the state that dump should match.

In the village (`G`), two residents walk to work in the halls east of the cottage. Their routine is `games/demo/data/daily.ron`: travel at 06:00, work at 08:00, wander at 17:00 and sleep at 21:00. The village clock starts at 15:30 on the first visit and advances one day per 24 minutes while you are there. Approach a resident from the front to make her stop and face you; move away to let her resume.

Press `N` in the village to spawn two hostile characters. When summoned from the village spawn point, the melee opponent starts behind the cottage west wall; make noise to draw it around the corner. They pursue using the shared navmesh follower, attack with melee swings or arrows, retreat when hurt and return home after losing you. One player hit makes the melee opponent retreat; hostile arrows and melee swings do not damage allies. Swing within reach to fight back, or run away. Their RON tuning lives in `games/demo/data/melee.ron` and `archer.ron`; perception, memory, routes and cooldowns survive saves. Recorded inputs use `Hostiles`.

Play an input script offscreen, saving screenshots and state dumps:

```sh
oxel-demo headless --script games/demo/tests/scripts/tour.input.ron \
    --shots 120,400 --dumps 720 --out out/tour
```

`out/tour` then holds `run.txt` (seed, or `load:` and the save's path for a run started with `--load`; adapter, resolution), `shot-000120.png` (the 384x216 canvas) and `state-000720.ron` (the world state as text). The demo's scripts use the actions `Forward`, `Back`, `Left`, `Right`, `Camera` (first and third person), `Sprint`, `Walk`, `Travel` (to the yard and back), `Hasten` (the yard's clock), `Visit` (to the village and back), `Use` (a door) and `Swing`.

Mix a script's sounds (footsteps, a swing, a splash in the yard's pond, the yard's wind) into `out/sounds/audio.wav`, with its checksum in `run.txt`. Windowed play mixes them too but plays silently: there is no sound device backend yet.

```sh
oxel-demo headless --script games/demo/tests/scripts/sounds.input.ron --audio --out out/sounds
```

Render any asset to a contact sheet: a turntable and the levels of detail for models, the mip chain and a lit cube for textures, a lit sphere and cube for materials, a turntable at rest, the levels of detail and face close-ups for skinned bodies, and a frame strip across one cycle, from the front and the side, for animations of a body's rig:

```sh
oxel preview --assets games/demo/assets model/lamp_post --out lamp.png
oxel preview --assets games/demo/assets body/woman --out woman.png
oxel preview --assets games/demo/assets anim/run --out run.png
```

Write a skinned body's idle, walk, run and sprint cycles, fitted to its legs, with strides matched to the walk, run and sprint speeds (m/s); the body's rig must use MPFB's game-engine bone names:

```sh
oxel anims --assets games/demo/assets body/woman --speeds 1.6,3.5,6.0 --out games/demo/assets/anim
```

Quadrupeds take walk and run speeds and write body-prefixed idle, walk, trot
(`run`) and non-looping lunge clips. The lunge carries `events: [(18, "strike")]` at 60 Hz. Optional named
animation events are checked at build time and exposed through `AnimData.events`,
`events_at(elapsed)` and generated `anim::events::<NAME>` constants. See
[animation events](docs/animation-events.md) for endpoints and loops. See [creature clips](docs/creatures.md) for bounds and frame strips.

```sh
oxel anims --assets games/demo/assets body/yard_wolf --speeds 1.0,2.5 --out games/demo/assets/anim
```

Retarget a motion clip made on another skeleton (Mixamo's, say) onto a body's rig: convert its FBX with Blender, then time a cycle to a gait speed or cut and resample a span (SPEC section 10):

```sh
blender -b --python tools/anims/fbx_to_glb.py -- walking.fbx walking.glb
oxel retarget --assets games/demo/assets body/woman --source walking.glb --loop --speed 1.6 --out games/demo/assets/anim/walk.ron
```

Measure pixel stability along camera paths through a test hall (on lavapipe):

```sh
oxel crawl --variants raw,surface,anchored-3 --out out/crawl
```

`out/crawl/crawl.txt` holds the crawl and shimmer percentages per variant and path; `--sheets` adds frame sheets, `--maps 105` adds crawl maps for a frame, and `--display-metric 3` measures the presented image at 3x. [docs/stability.md](docs/stability.md) explains the method and the results.

Measure a game scene: crawl along a script, with and without the anchored canvas, then compare the runs. Or time each stage against the frame budget:

```sh
oxel-demo headless --script games/demo/tests/scripts/tour.input.ron --crawl --out out/anchored
oxel-demo headless --script games/demo/tests/scripts/tour.input.ron --crawl --stabilize off --out out/naive
oxel crawl --report out/anchored out/naive
oxel-demo headless --script games/demo/tests/scripts/tour.input.ron --profile --out out/profile
```

Render the demo's yard at dawn, morning, noon, dusk and night, with its crawl under the noon sun and its frame times ([docs/look.md](docs/look.md)):

```sh
oxel sky --sheets docs/look --crawl --times --out out/sky
```

Compare flat and displaced geometry at corners, doorways, floor contacts and a boulder:

```sh
oxel look --displaced --times --out out/displaced
```

The four sheets put flat geometry on the left and displacement on the right. Height-mapped materials can set `displace` (default 1, zero disables geometric displacement); parallax keeps its own depth. Meshes reduce displacement detail with distance, and colliders keep the base shape. [docs/look.md](docs/look.md) records the visual limits and measurements.

[docs/performance.md](docs/performance.md) has the development machine's numbers. Compare two images with the golden tests' tolerance, writing the differing pixels in magenta:

```sh
oxel diff expected.png actual.png --out diff.png
```

The test bow uses a linear draw curve from 12 to 45 m/s over 60 ticks. Its arrows sweep the world and character capsules every tick, stick in walls and take 25 health from the dummy. Replay the two test shots with:

```sh
oxel-demo headless --adapter software --script games/demo/tests/scripts/ranged.input.ron --shots 63,90,162,180 --dumps 90,180 --out out/ranged
```

The hall stair walk has a cutaway view and a pause before restarting. Heights
are in decimetres: `14`, `18` or `21`. Hold W to walk in this mode.
This mode is experimental: some pauses and restarts trigger long contact searches.
Use `stairs-18-tap.input.ron` for a brief mid-climb release followed by a
walk across and off the deck. `stairs-21-blip.input.ron` and
`stairs-21-restart.input.ron` exercise a one-frame interruption and a
nine-frame pause with the tallest body.

```sh
oxel-demo replay --stairs 18 games/demo/tests/scripts/stairs-18.input.ron
oxel-demo headless --stairs 18 --adapter software \
  --script games/demo/tests/scripts/stairs-18.input.ron \
  --shots 215,285,328 --dumps 305,539 --out out/stairs-18
```

### Configuration

Global scene flags work before or after the subcommand:

| Variable | Flag | Default | Description |
|----------|------|---------|-------------|
| | `--island` | off | Explore the generated island |
| | `--stairs` | | Hall stair walk at height `14`, `18` or `21`; conflicts with `--island` |

`play` and `replay` take these flags:

| Variable | Flag | Default | Description |
|----------|------|---------|-------------|
| | `--seed` | `0` | `play`: simulation seed |
| | `--res` | the pause menu's pixel scale, else the game's | Internal resolution; the window shows it at the largest whole scale. The pause menu's 1x, 1.5x or 2x choice is kept in `$XDG_CONFIG_HOME/<game>/settings.ron` |
| | `--record` | | `play`: write the session's input here on exit |
| | `--dump` | | Write the final state dump here on exit |
| | `--ticks` | | `play`: quit after this many ticks |
| | `--adapter` | `auto` | `auto`, `software` (lavapipe), or part of an adapter's name |
| | `--tier` | `raster` | Lighting tier: `raster`, or `rt` for ray-traced sun shadows near the eye (needs a GPU with ray queries; see [ray tracing](docs/raytracing.md)) |
| | `--water-debug` | `off` | Water shading knockouts, domains and sun cascades. See the mode table below. |
| | `--profile` | | Write per-stage timings here on exit |

`headless` takes these:

| Variable | Flag | Default | Description |
|----------|------|---------|-------------|
| | `--script` | | Input script to play (`*.input.ron`) |
| | `--ticks` | script length | Ticks to run; ticks past the script's end have no input |
| | `--seed` | script seed | Simulation seed |
| | `--res` | `384x216` | Internal resolution; both sides even |
| | `--shots` | | Ticks to save screenshots at, comma-separated |
| | `--shot-every` | | Also save a screenshot every N ticks |
| | `--dumps` | | Ticks to save state dumps at, comma-separated |
| | `--dump-every` | | Also save a dump every N ticks |
| | `--adapter` | `auto` | `auto`, `software` (lavapipe), or part of an adapter's name |
| | `--tier` | `raster` | Lighting tier: `raster`, or `rt` for ray-traced sun shadows near the eye (needs a GPU with ray queries; see [ray tracing](docs/raytracing.md)) |
| | `--water-debug` | `off` | Water shading knockouts, domains and sun cascades. See the mode table below. |
| | `--subframes` | `1` | Frames rendered per tick, interpolated between ticks |
| | `--crawl` | | Measure pixel crawl between frames into `crawl.txt`; lights are held steady and only static things cast shadows, in the screenshots too |
| | `--profile` | | Write per-stage CPU and GPU timings to `profile.txt` |
| | `--audio` | | Mix the snapshots' sounds into `audio.wav` (48 kHz float stereo) and write its checksum to `run.txt` |
| | `--stabilize` | `on` | The anchored canvas; `off` renders the naive baseline |
| | `--display` | | Also save each screenshot as presented at this size (`display-NNNNNN.png`) |
| | `--save-at` | | `TICK PATH`: save the whole simulation to PATH after tick TICK, written atomically; repeatable |
| | `--load` | | Start from this save, at its tick, instead of from the start; conflicts with `--seed` |
| | `--out` | | Output directory |
| `RUST_LOG` | | `warn` | Log filter, written to stderr |
| `OXEL_BLESS` | | | In tests only: rewrite golden images and dumps instead of comparing |

All three runners accept these `--water-debug` values. See [Water rendering](docs/look/water.md#diagnostics) for details.

| Value | Effect |
|-------|--------|
| `off` | Regular water rendering |
| `no-bed-colour` | Replace refracted bed radiance with neutral grey |
| `no-transmission` | Omit transmitted scene radiance |
| `no-depth-absorption` | Bypass optical depth and absorption |
| `no-reflected-sky` | Omit the reflected sky lobe |
| `no-foam` | Omit contact foam |
| `no-lattice-snap` | Use continuous surface shading coordinates |
| `no-course-frame` | Use world axes for river surface shading |
| `no-refraction-offset` | Sample the bed at the original screen pixel |
| `no-shadows` | Bypass sun and point shadows in water and its scene samples |
| `no-caustics` | Omit caustics |
| `no-shore-height` | Bypass the terrain height guard |
| `no-reflection-trace` | Omit the underwater reflection trace |
| `domain` | Colour water by source, body and world chunk, with 64 m edges |
| `shadow-cascades` | Tint the water surface and refracted bed by sun cascade and show their shadow texel boundaries |
| `sun-casters` | Colour sun-shadow blockers by category on visible and refracted receivers |
| `sun-coverage` | Show the fine map's lateral bounds and the cascade or full light used as fallback |
| `foliage-columns` | Show foliage column residency and the shadow filter taps blocked by foliage |
| `no-sun-casters-terrain` | Omit terrain and its skirts from the sun cascades |
| `no-sun-casters-water` | Omit water from the sun cascades. Built-in water surfaces already cast no opaque shadows |
| `no-sun-casters-models` | Omit static and skinned models from the sun cascades |
| `no-sun-casters-foliage` | Omit streamed foliage proxies from the sun cascades |

Use `--water-frame river-foliage-shadow --water-debug sun-casters` to see off-camera tree shadows cross a 64 m column boundary on the river bed and bank.
Use `--water-frame river-wide-foliage-shadow --water-debug foliage-columns` to see a wide canopy cast from a shadow-only column.

## Assets

A game keeps its assets under `assets/`, one directory per kind:

| Kind | Holds |
|------|-------|
| `palette/` | Named sRGB colours for text textures |
| `texture/` | Character grids of 8, 16 or 32 texels a side, each character a palette colour |
| `material/` | A map set (`<name>.base.png` with albedo and occlusion, `<name>.surface.png` with normal, roughness and metalness, sources in `SOURCES.txt`), a flat colour, or a text texture, with texel density, transparency and emission |
| `model/` | Parts built from boxes, cylinders, cones, spheres, lathes, extrusions, wedges and seeded rocks, plus mirror and array operations, with a material per face and levels of detail |
| `scene/` | One chunk of a level: brushes (level geometry that also collides), placed models, lights with flicker, fog, ambient light, an open sky with its time of day, and the spawn point |
| `body/` | A skinned body: a `.glb` with three detail levels and their rig, its material map and levels of detail; the rig becomes `skeleton/<name>` |

Names starting with `preview_` are reserved for the preview tool's helper assets. The game's build script validates every file and generates typed IDs (`assets::model::LAMP_POST`), so a missing or misspelled asset fails the build with a `file:line:column` error. [SPEC.md](SPEC.md) section 9 documents each format, and `games/demo/assets` has examples.

## Terrain

`oxel-terrain` builds an open-world landscape from a small RON recipe and a seed: coast and sea floor, eroded mountain ranges, rivers, lakes, a volcano, climate and biomes, sampled per 64 m chunk as heights, normals, surface masks and water. Output is bit-identical on every machine and thread count. Write the maps of the demo island (`crates/oxel-terrain/recipes/isle.ron`) to `docs/terrain/`:

```sh
cargo run --release -p oxel-terrain --example maps
```

Games stream it with `oxel_terrain::TerrainSource`: the 3 x 3 chunks around each character become heightfield colliders and lake, sea and river water as she moves, and physics keeps a floating origin so a walk 12 km out moves exactly like one at the centre. [docs/terrain.md](docs/terrain.md) documents the recipe format, the method and streaming.

The renderer draws a world to the horizon (`Renderer::set_terrain` with `oxel_app::WorldField`): a quadtree of patches, finer near the eye and morphed by distance so levels meet without cracks or popping, ten scanned CC0 materials height-blended by the generator's masks and projected triplanar on cliffs, water with depth absorption, refraction, sky reflection, shoreline foam and caustics, and terrain shadows in the sun's cascades. Underwater, light attenuates with depth and visibility closes. Generated lakes follow the interpolated banks, river ribbons use the simulation's whole courses and the ocean reaches from the generated coast to the horizon. Both runners consume `Snapshot::water`, including on replay and after load. Share an `Arc<oxel_core::water::WaterScene>` until the bodies change. Its `looks` table sets optics for authored bodies. `WorldField::with_water_looks` gives the generated sea, lakes and rivers their palettes at every distance. An explicitly empty snapshot clears water. Direct rendering also accepts bodies through `Renderer::set_water` ([water rendering](docs/look/water.md)). The demo's terrain walk on a small generated island renders a beach, a river valley, a ridge, a cliff, dusk and an overview, with crawl and frame times:

```sh
make terrain-walk   # shots and report in target/terrain-walk
```

Underwater absorption and scattering follow the body containing the camera. Generated water and its palette extend beyond the resident simulation chunks.

Play on the generated island in a window: she starts on a beach and can walk, swim and climb its slopes while the sun moves (`H` hastens the clock). Trees, shrubs and grass follow the biome and moisture masks, with cutout leaf cards, mesh detail levels and eight-view tree impostors. The first run generates the island into `~/.cache/oxel-demo/terrain`; later runs load it. A game gives the runner its world through `Client::terrain` ([docs/terrain.md](docs/terrain.md) has an example):

```sh
oxel-demo play --island
oxel-demo headless --island --script games/demo/tests/scripts/island.input.ron --shots 240,780,1200 --out out/island
```

`--island` appears in `oxel-demo --help` and works before or after the subcommand. Recordings include the selected scene (`gallery` or `island`); replaying one in the other scene fails before simulation starts. Older scripts without a scene remain accepted in either scene.

## Navigation

`oxel-nav` builds a tiled navigation mesh from a level's triangles, one tile per 64 m chunk, for a character of a given radius, height, step and slope. It answers nearest-point, path, raycast and seeded random-point queries, with off-mesh links for ladders and jumps. Tiles rebuild one at a time, and the same input gives the same tile bytes on every machine. Write the top-down images of the test level, a town and a terrain tile to `docs/nav/` and print build and query timings:

```sh
cargo test --release -p oxel-nav -- --ignored --nocapture evidence
```

[docs/nav.md](docs/nav.md) documents the parameters and the method.

## Quests and dialogue

`J` opens the sample guide conversation; pressing it again selects the third available response (Leave at the greeting), closing it without starting the quest. `K` accepts a welcome token, which goes into her pack and completes the sample quest; `L` refuses it and fails the quest. Dialogue and journal text appear at the bottom of the screen. RON assets live in `games/demo/assets/quest` and `dialogue`, with NPC keys declared in `story-catalog.ron`; the story's item names come from the demo's item table (`games/demo/src/item_names.rs`), so naming an item the table lacks fails the build, and so does an unreachable node or a cycle without an exit, at that node's line and column. A given item waits in the quest manager until the pack has room. Story state, including the current dialogue node, is saved and dumped after the first conversation. Escape closes the conversation without selecting a response. Recorded inputs use `Talk`, `ChooseFirst`, `ChooseSecond` and `CloseDialogue`.

The separate `games/demo/tests/scripts/creature.input.ron` encounter moves onto the green and summons a yard wolf with the `Creature` script action. It notices, chases and lunges through the shared melee damage path, then flees after two arrows. Behaviour tuning lives in `games/demo/data/creature.ron`; movement speeds and lunge reach stay in the game. The damage window starts at the immutable clip's named `strike` event. Chase, active lunge and flee saves resume exactly.

## Development

`make -C games/demo jump` plays a fixed traversal over a one-metre gap and onto a 0.7 m ledge, checks bone motion and compares six software-rendered frames with the committed goldens in `games/demo/tests/golden/jump-climb-*.png`.

```sh
make run      # run the demo in a debug build (pass arguments with ARGS="...")
make test     # unit, determinism and golden-image tests (needs lavapipe)
make golden   # rewrite golden images and dumps on local lavapipe
make golden-ci RUN=<id>   # take the goldens a failed CI run rendered
make crawl    # pixel-crawl report for all camera paths, in target/crawl
make crawl-tour   # pixel crawl along the demo's tour, anchored and naive
make profile  # stage timings along the demo's tour, in target/profile
make -C games/demo grounding-profile   # island simulation timings, in target/grounding-profile
make -C games/demo grounding-single-budget   # one walker on the slope stress path (quiet machine)
make -C games/demo grounding-budget   # four walkers; timing assertion requires a quiet preflight
make -C games/demo grounding-island-budget   # complete island simulation with the player and four walkers
make -C games/demo grounding-cancellation-budget   # simultaneous slope-turn recovery for two walkers
make -C games/demo grounding-playback   # native playback in target/grounding-playback/index.html (Python 3)
make -C games/demo grounding-solver-diagnosis   # deferred planner reference: CPU timing and captures
make -C games/demo stairs-goldens   # update the nine hall stair goldens on lavapipe
make -C games/demo stairs-captures   # capture the interrupted tall stair walks in target/stairs-21-*
make -C games/demo stairs-full   # full stair timing matrix and fresh-process determinism sweeps
make look     # the look prototype's chamber: views, crawl and frame times (docs/look.md)
make terrain-walk   # terrain walk shots, rotation crawl and frame times, in target/terrain-walk
make terrain-timing # the same frame timings alone; requires a quiet host
make terrain-attribution # per-shot/frame/pass diagnostics, full look then SSAO off; no acceptance result
make terrain-street # SPEC 8.6 standing-height Haven street regression guard
make -C games/demo ranged-goldens   # rebless the four ranged goldens
make -C games/demo foliage-report   # forest rotation stability and frame budget, in target/foliage
make -C games/demo foliage-report-full   # full 600/300-frame forest acceptance paths
make -C games/demo water-goldens # regenerate the island water and fixed 1x and 2x fixtures
make -C games/demo water-captures # capture water views, including the shallow lake phase sweep, head contact and Snell's window beside a bank, on an RTX 4080 at 1x and 2x
make -C games/demo foliage-tour QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=your-unique-run # reserved window; use an unused run name; island <=52 ms, overhead <=15 ms, gallery <=40 ms
make -C games/demo foliage-budget-evidence  # check saved round-7 acceptance evidence without rendering (Python 3)
make flight   # terrain flight benchmark, both patch-building modes, GPU and lavapipe (docs/performance.md)
make terrain-materials   # repack the terrain materials from target/terrain-src (fetched by tools/terrain/fetch_terrain.py)
make look-maps   # repack the scanned materials from target/look-src (fetched by tools/look/fetch_scanned.py)
make preview ASSET=model/crate   # contact sheet of one of the demo's assets, in target/preview
make bodies   # fetch MakeHuman's CC0 assets, re-export each game's bodies/<name>.py to assets/body/<name>.glb and its map sets (needs Blender with MPFB2)
make bodies-test # check separate source records for two bodies (needs fetched assets and Blender with MPFB2)
make creatures # regenerate quadruped bodies from game recipes (Blender, no downloaded sources)
make creatures-test # compare two Blender exports with the committed creature and check pinned human hashes
make creatures-golden # update only the standing creature render golden on lavapipe
make anims    # regenerate gait, jump, ledge climb and creature animations with oxel anims
make creature-strips # render all creature animation frame strips on lavapipe
make lint     # clippy, warnings as errors
make fmt      # format the code
make ci       # format check, lint and tests, as CI runs them
make build    # release build
make clean    # remove build output
```

## Contributing

Fork the repository and open a pull request.

## License

Proprietary. All rights reserved. See [LICENSE](LICENSE).

## Author

Chad Humphries | [Website](https://grunclepug.com/) | [GitHub](https://github.com/GrunclePug) | [More projects](https://github.com/GrunclePug?tab=repositories)
