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
| `oxel-terrain` | Seeded world generation, chunks and streaming | |
| `oxel-render` | Offscreen and windowed rendering with wgpu | |
| `oxel-audio` | Positional audio and deterministic mixing | |
| `oxel-experimental` | The renderer’s opt-in to wgpu ray queries | |

## Starting a game

Run `make example-game`. The [counter](../examples/game.rs) implements `Game` with one action, `NoChunks` and a state dump. Its only dependencies are `oxel-core`, `serde` and `anyhow`. Change the score rule in `tick` and rerun it to see the result. Add `extract` when you have something to draw.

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

The `generated-terrain` feature provides `WorldField` for `oxel-terrain`. A custom terrain provider can return its own `TerrainField` through `Client::terrain`.

## From tick to frame

The [game](../crates/oxel-core/src/game.rs) owns the order of its systems. Each tick, the runner loads the requested chunks, retires simulation chunks outside the new set and delivers an input frame. Callers that prefetch render chunks through `Chunks::want` manage their own eviction. `Game::tick` advances the simulation at 60 Hz. `Game::extract` fills a [snapshot](../crates/oxel-core/src/snapshot.rs) with instances sorted by key. The renderer can interpolate between snapshots without affecting game state.

Use the same seed and recorded input to replay a run headless. If you change the shape of a game's save data, bump the version in `SaveKind` and implement `Game::migrate`. Keep serialized component names stable when moving code. Use `save.rename_state("points", "score")?` to rename a saved field in a migration, then set `save.version` to the new version.

## Simulated ground

The `terrain` crates simulate soil, snow, water, air and what moves on them with laws from the literature, checked against published measurements. They use nothing of the engine and the engine uses nothing of them, so take one alone or all of them. Each has a README. [Terrain lab](../games/terrain-lab/README.md) is the game that runs them together: `make play-terrain`.

| Crate | What you get |
| --- | --- |
| `terrain` | Deformable soil, snow and water with real contact mechanics, independent of any renderer |
| `terrain-soil` | Laws of soil, sand, mud and snow under load |
| `terrain-hydro` | Shallow water, tyres in water, spray and immersion |
| `terrain-race` | Water in three dimensions where something stirs it: propellers, bubbles and foam |
| `terrain-sea` | Waves from deep water to the wet sand |
| `terrain-sky` | Air, light, weather and heat of the ground on any planet |
| `terrain-drift` | Snow and dry sand carried by the wind |
| `terrain-matter` | Measured properties of rubber, cork and wood |
| `terrain-systems` | Systems that own their state, share it through ports and run at their own steps |
| `terrain-bodies` | Any number of rigid bodies that share the ground, the water and each other, on Rapier |
| `terrain-vehicle` | A pickup: tyres, suspension, engine and gearbox |
| `terrain-boat` | A boat driven by its turning blades |
| `terrain-walker` | A person who walks, climbs, wades, swims and digs. `draw` adds the picture |
| `terrain-cloth` | Tarpaulins, flags and sails that drape, tear and hold by their eyelets |
| `terrain-bolts` | Nuts, bolts and tools that work by contact alone |
| `terrain-burn` | Rocket and piston engines, their exhaust and what it does to the ground |
| `terrain-plants` | Trees that bend, break, tip over and float |
| `terrain-space` | Planets of real size and a ship that travels between them |
| `terrain-world` | Real-size planets from a seed: mountains, rivers, coasts and seas |
| `terrain-divide` | A surveyed mountain valley as ground |
| `terrain-render` | The wgpu renderer, with replaceable styles |
| `terrain-scenes` | Small worlds of published experiments |
| `terrain-rigs` | The same experiments measured and compared with their published numbers |

A tick may take from 1/240 to 1/15 s. The tests run with `make test-terrain`, and with the drives that last minutes with `make test-terrain-full`, which fails for as long as the known failures named in `.config/nextest.toml` are open. These crates use the maths of the platform, so unlike the engine they do not promise equal bits on every machine.
