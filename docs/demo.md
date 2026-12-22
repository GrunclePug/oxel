# Playing the demo

Run these commands from the workspace root. They use installed binaries. After `make build`, you can also use `./target/release/oxel-demo`.

## Gallery and controls

Record ten seconds of input and save the final simulation state.

```sh
oxel-demo play --ticks 600 --record session.input.ron --dump session.ron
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
| `F5` | Quick-save to `$XDG_DATA_HOME/oxel-demo/saves/oxel-demo/quicksave.ron` |
| `F9` | Quick-load that save into the running game |
| `F6` | Pause to load, delete or save a game. Press again to resume |
| `Escape` | Close dialogue; otherwise open the pause menu (resume, go to a place, the game's own settings, pixel scale, saves, quit) |
| Click | Capture the pointer again |

The gallery and each stair height have separate save folders under `$XDG_DATA_HOME/oxel-demo/saves/`. Older saves in that directory still open in the matching mode. The gallery autosaves every five minutes of play, filling three slots before replacing the oldest. Modes without saving omit the save menu and shortcuts.

## Rebinding controls

Pass `oxel-demo play --bindings controls.ron`. Each listed action replaces all of its bindings. Omitted actions keep their defaults. For example, this file moves jump to I and the right mouse button and unbinds the bow.

```ron
{
    Jump: [Key(KeyI), Mouse(Right)],
    Bow: [],
}
```

Use physical key positions and up to 64 bindings in total. A game running its own loop can call `Session::rebind` with the same action-to-input mapping. Recordings store the resulting actions.

## Replay

Watch the recording in a window or compare its final state with a headless replay.

```sh
oxel-demo replay session.input.ron
oxel-demo headless --adapter software --script session.input.ron --dumps 600 --out out/session
cmp session.ron out/session/state-000600.ron
```

A recording can hold 24 hours of input. Exceeding that limit, loading a save or using a pause-menu jump or game choice discards the current recording. Play continues. A `--ticks` limit counts ticks played in this session, including those before a load.

For a recording of a different length, use its `ticks` value in `--dumps` and the matching filename in `cmp`.

The [gallery tour](../games/demo/tests/scripts/tour.input.ron) is ready to play. This command writes two screenshots, the final state and a summary of the run under `out/tour/`.

```sh
oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron \
    --shots 120,400 --dumps 720 --out out/tour
```

The [sound example](../games/demo/tests/scripts/sounds.input.ron) mixes footsteps, a swing, a splash and wind into `out/sounds/audio.wav`. Windowed play and replay use the default audio device when it supports 48 kHz stereo float or signed 16-bit samples. If the device is unavailable, the game logs a warning and continues silently. Headless runs never open a sound device.

```sh
oxel-demo headless --adapter software --script games/demo/tests/scripts/sounds.input.ron --audio --out out/sounds
```

## Island

```sh
oxel-demo play --island
oxel-demo headless --island --script games/demo/tests/scripts/island.input.ron --shots 240,780,1200 --out out/island
```

Recordings identify the scene. Replay island recordings with `--island` and gallery recordings without it. Older scripts that omit the scene work in either.

## Quests and dialogue

Press J to start the guide conversation, then K to accept a welcome token, L to refuse or J to leave. Escape closes dialogue without making a choice. If the pack is full, the reward waits until a slot is available. The current dialogue and journal survive saves.

The [guide dialogue](../games/demo/assets/dialogue/welcome.ron) uses the [welcome quest](../games/demo/assets/quest/welcome.ron). The build checks NPCs and items against the [story catalog](../games/demo/assets/story-catalog.ron) and [item names](../games/demo/src/item_names.rs). It also catches unreachable nodes and cycles without exits.

## Encounters

Press G to visit the village. Two residents follow a [daily schedule](../games/demo/data/daily.ron). Approach one from the front to stop her, then move away to let her resume.

Press N to summon a [melee opponent](../games/demo/data/melee.ron) and an [archer](../games/demo/data/archer.ron). Make noise to draw the melee opponent around the cottage. Swing at close range or hold B and release to fire the bow. A full draw takes 60 ticks. Arrows stick in walls and deal 25 damage to the gallery dummy.

Replay two shots with the [ranged script](../games/demo/tests/scripts/ranged.input.ron).

```sh
oxel-demo headless --adapter software --script games/demo/tests/scripts/ranged.input.ron \
    --shots 63,90,162,180 --dumps 90,180 --out out/ranged
```

The [creature script](../games/demo/tests/scripts/creature.input.ron) summons a yard wolf on the green. Its lunge deals damage at the clip's [strike event](animation-events.md). It flees after two arrows.

## Stairs

Use `--stairs 14`, `--stairs 18` or `--stairs 21` to walk the hall stairs in cutaway. The number sets the character's height in decimetres. Hold W to walk. This mode is experimental and can pause while finding foot placements after a stop.

```sh
oxel-demo replay --stairs 18 games/demo/tests/scripts/stairs-18.input.ron
oxel-demo headless --stairs 18 --adapter software \
    --script games/demo/tests/scripts/stairs-18.input.ron \
    --shots 215,285,328 --dumps 305,539 --out out/stairs-18
```

## Configuration

Global scene flags work before or after the subcommand.

| Variable | Flag | Default | Description |
|----------|------|---------|-------------|
| | `--island` | off | Explore the generated island |
| | `--stairs` | | Hall stair walk at height `14`, `18` or `21`; conflicts with `--island` |
| | `--water-frame` | | Inspect a named river, lake or ocean shot. Run `oxel-demo --help` for the available frames. |

Pass the recording as a positional argument to `replay`. Both windowed commands accept the following options unless marked for `play` only.

| Variable | Flag | Default | Description |
|----------|------|---------|-------------|
| | `--seed` | `0` | `play`: simulation seed |
| | `--res` | saved scale in `play`, `384x216` in `replay` | Internal resolution; the window shows it at the largest whole scale. The pause menu's 1x, 1.5x or 2x choice is kept in `$XDG_CONFIG_HOME/<game>/settings.ron` |
| | `--bindings` | built-in controls | `play` only. Read action overrides from a RON file |
| | `--record` | | `play`: write the session's input here on exit |
| | `--dump` | | Write the final state dump here on exit |
| | `--ticks` | | `play`: quit after this many ticks |
| | `--adapter` | `auto` | `auto`, `software` (lavapipe), or part of an adapter's name |
| | `--tier` | `raster` | Lighting tier: `raster`, or `rt` for ray-traced sun shadows near the eye (needs a GPU with ray queries; see [ray tracing](rendering.md#ray-tracing)) |
| | `--water-debug` | `off` | Water shading knockouts, domains and sun cascades. See the mode table below. |
| | `--profile` | | Write per-stage timings here on exit |

Use these options with `headless` to render offscreen.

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
| | `--tier` | `raster` | Lighting tier: `raster`, or `rt` for ray-traced sun shadows near the eye (needs a GPU with ray queries; see [ray tracing](rendering.md#ray-tracing)) |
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

All three runners accept these `--water-debug` values.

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
