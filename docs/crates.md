# Choosing crates

Start with the smallest set your game uses. The [demo manifest](../games/demo/Cargo.toml) shows how to combine them. Features in the table are opt-in unless marked as defaults.

| Crate | What you get | Optional features |
| --- | --- | --- |
| `oxel-core` | Fixed ticks, ECS, seeded RNG, input, snapshots, saves and replays | `water` for snapshot bodies, `weather` for conditions and the weather process |
| `oxel-asset` | Text types, typed IDs, scene data and RNG | `runtime` for built assets, `pipeline` (default) adds validation and glTF and PNG import |
| `oxel-inventory` | Item tables, stacks and equipment | `events` for pickups, drops and dumps, `visuals` for garments and held models (both default) |
| `oxel-quests` | Quest progress, dialogue, journals and story validation, usable on its own | |
| `oxel-lifeskill` | Crafting and gathering with inventory | `fishing` (default) adds fishing and water |
| `oxel-combat` | Health and ordered damage | `physics` for melee, projectiles and drawn weapons |
| `oxel-npc` | Schedules, activities and saved progress | `hostile` for combat decisions, `movement` for following routes with a walker |
| `oxel-nav` | Navigation meshes and path queries without Rapier | `doors` for door links |
| `oxel-physics` | Rapier colliders, casts, contact queries and kinematic movement | `doors` for moving door colliders |
| `oxel-character` | Characters, gaits, walking, jumping, ledges and grounding on physics | `swim` for swimming, diving and breath |
| `oxel-world` | Doors, interiors and lighting transitions without physics | |
| `oxel-water` | Pools, rivers, currents, waves and surface queries | |
| `oxel-weather` | A seeded, serializable weather process | |
| `oxel-ui` | Menus, widgets, logical input and draw lists without a window or GPU | |
| `oxel-app` | The windowed and headless client | `audio` and `generated-terrain` (both default), `audio-device` for windowed playback |
| `oxel-anim` | Skeleton poses, clip blending and foot placement | |
| `oxel-chunks` | Cube addresses, loading and residency | `disk` for persistent world revisions |
| `oxel-landscape` | Seeded continents, water, roads and settlements by cube address | |
| `oxel-render` | Offscreen and windowed rendering with wgpu | |
| `oxel-tiles` | 2D worlds of tiles: digging, collisions, walking, light and noise, without a renderer | |
| `oxel-2d` | Sprites, tiles and light for [2D games](2d.md), with windowed and headless play | `audio-device` for windowed playback |
| `oxel-audio` | Positional audio and deterministic mixing | |
| `oxel-experimental` | The renderer’s opt-in to wgpu ray queries | |

## Simulation crates

These crates simulate ground, water, air and the things that move on them, using published laws checked against published measurements. [The lab](../games/lab/README.md) is the game that runs them together. Start it with `make lab`.

| Crate | What you get |
| --- | --- |
| `oxel-ground` | Soil, snow and water that give way, keep tracks and flow, without a renderer |
| `oxel-soil` | Laws of soil, sand, mud and snow under load |
| `oxel-hydro` | Shallow water, tyres in water, spray and immersion |
| `oxel-sea` | Waves from deep water to the beach |
| `oxel-whitewater` | Water stirred in three dimensions: propeller wash, bubbles and foam |
| `oxel-drift` | Snow and dry sand carried by the wind |
| `oxel-sky` | Air, light, weather and ground heat on any planet |
| `oxel-plants` | Trees that bend, break, tip over and float |
| `oxel-matter` | Measured properties of rubber, cork and wood, and of what sticks to a surface |
| `oxel-coat` | Mud, snow, ice and water on any object, and what its motion does to them |
| `oxel-coat-render` | Draws those coats in the picture of `oxel-ground-render` |
| `oxel-systems` | Systems that own their state, share it through ports and run at their own steps |
| `oxel-bodies` | Rigid bodies on Rapier that share the ground, the water and each other |
| `oxel-vehicle` | A pickup with tyres, suspension, engine and gearbox |
| `oxel-boat` | A boat driven by its propellers |
| `oxel-walker` | A person who walks, climbs, wades, swims and digs. `draw` adds the model |
| `oxel-cloth` | Tarpaulins, flags and sails that drape, tear and hang from eyelets |
| `oxel-bolts` | Nuts, bolts and tools that work by contact alone |
| `oxel-burn` | Rocket and piston engines, their exhaust and its effect on the ground |
| `oxel-planet` | Full-size planets from a seed, with mountains, rivers, coasts and seas |
| `oxel-space` | A solar system at full size and a ship that travels through it |
| `oxel-divide` | A surveyed mountain valley as a map |
| `oxel-ground-render` | A wgpu renderer for all of the above, with replaceable styles |
| `oxel-validation-scenes` | Small worlds that rebuild published experiments |
| `oxel-validation` | Those experiments measured and compared with the published numbers |

They don't use the engine crates yet, and the engine doesn't use them. A few names sound alike:

| For | Engine | Simulation |
| --- | --- | --- |
| Ground | `oxel-landscape` generates an island that keeps its shape | `oxel-ground` changes under load. `oxel-planet` generates whole planets for it |
| Water | `oxel-water` answers queries about pools and rivers | `oxel-hydro` and `oxel-sea` move the water |
| Weather | `oxel-weather` picks weather from a seed | `oxel-sky` computes it from air, sun and ground |
| People | `oxel-character` moves a capsule by rules | `oxel-walker` moves by forces at the feet |
| Drawing | `oxel-render` draws pixel art | `oxel-ground-render` draws the simulation at full resolution |

A step may take from 1/240 to 1/15 s. The simulation crates use the platform's math and threads, so unlike the engine they don't give identical bits on every machine.

## Starting a game

Run `make example-game`. The [counter](../examples/game.rs) implements `Game` with one action, `oxel_chunks::Empty` and a state dump. Its only dependencies are `oxel-core`, `oxel-chunks`, `serde` and `anyhow`. Change the score rule in `tick` and rerun it to see the result. Add `extract` when you have something to draw.

## Connecting systems

For a standalone inventory, set `default-features = false` on `oxel-inventory`. Construct items with `ItemDef::new(max_stack, weight, kind)` so they work whether another crate enables equipment visuals or not. The [inventory example](../examples/inventory.rs) uses this build. For crafting and gathering without water, turn off default features on `oxel-lifeskill` too.

For a game with inventory and quests, depend on `oxel-inventory` and `oxel-quests`. The game passes item counts to `QuestManager` and delivers rewards through a callback. A game with location or dialogue objectives alone can use `oxel-quests` by itself.

For a game with scheduled NPCs, `oxel-npc` alone stores routines. Add `hostile` to make decisions using health without pulling in physics. Add `movement` to drive walkers through `oxel_npc::movement`. It enables door support in navigation and physics. Neither feature requires the other.

For seeded weather, enable `weather` on `oxel-core` and set `const WEATHER: bool = true;` in the game's `Game` implementation. Otherwise the runner leaves authored conditions alone and omits weather state from saves and dumps, even when the renderer enables the fields. A standalone simulation can also step `oxel_weather::WeatherState` directly.

## Snapshots and saved components

Other crates can enable snapshot fields through Cargo feature unification. Start with `Environment::default()` or `Snapshot::default()` and assign the fields you use so the same code builds with and without the renderer.

Import `Character`, `Walker` and `Swimmer` from `oxel_character`, damage and attacks from `oxel_combat`, schedules and hostile decisions from `oxel_npc`, and doors and interiors from `oxel_world`. Use `oxel_water` for water data. A swimmer returns the damage owed through `take_drowning_damage()`. The game can queue that amount if it uses combat.

In `Game::components`, call `oxel_character::register` and `oxel_combat::register` as needed. Games saving `Health` need the combat registration even if they have no attacks. Keep the same component names for existing saves. See [the demo](../games/demo/src/lib.rs) for an example.

## Compiling game data

Use `oxel-asset` with `default-features = false` and `features = ["runtime"]` for in-memory meshes, materials, fonts and animation data. Enable `pipeline` where you load source files or call `AssetSet::build`.

For each kind of data you use, add the corresponding crate to both `[dependencies]` and `[build-dependencies]`. Call its compiler in `build.rs` and include its file from `OUT_DIR` in your assets module, as in [the demo build script](../games/demo/build.rs) and [library](../games/demo/src/lib.rs).

| Data | Build call | Generated file |
| --- | --- | --- |
| Rendering and scene assets | `oxel_asset::build::compile("assets")` | `assets.rs` |
| Quests or dialogue | `oxel_quests::build::compile("assets", None)` | `quests.rs` |
| Recipes or gathering | `oxel_lifeskill::build::compile("assets", &items, &stations)` | `lifeskill.rs` |

Pass `Some(&items)` to the quest compiler to check item references against the game's table. The quest compiler reads NPC keys from `assets/story-catalog.ron`. With `None` it reads item names there too. For a quest with no NPCs or items the catalog is simply `(npcs: [])`. Inventory alone needs no build step.

## Client features

On `oxel-app`, `audio` provides the mixer, sound bank and headless `--audio` flag. Enable `audio-device` to send that mix to the default output during windowed play and replay. The demo enables it through `sound`. Build with only `client` for silent windows and WAV output, or turn off all demo features for the simulation library alone.

The `generated-terrain` feature provides `WorldField` for `oxel-landscape`. A custom terrain provider can return its own `TerrainField` through `Client::terrain`.

## From tick to frame

The [game](../crates/oxel-core/src/game.rs) owns the order of its systems. Each tick, the runner loads the requested chunks, retires simulation chunks outside the new set and delivers an input frame. Callers that prefetch render chunks through `oxel_chunks::Residency::want` manage their own eviction. `Game::tick` advances the simulation at 60 Hz. `Game::extract` fills a [snapshot](../crates/oxel-core/src/snapshot.rs) with instances sorted by key. The renderer can interpolate between snapshots without affecting game state.

Use the same seed and recorded input to replay a run headless. If you change the shape of a game's save data, bump the version in `SaveKind` and implement `Game::migrate`. Keep serialized component names stable when moving code. Use `save.rename_state("points", "score")?` to rename a saved field in a migration, then set `save.version` to the new version.

Existing demo saves open directly. Saving back to the same slot preserves the original as `.ron.legacy`. Each slot records its own revision in the world database beside it. The RON also carries the required cube addresses, so you can copy a slot on its own. The scene or landscape source regenerates the contents.
