# Oxel specification

Oxel is a game engine for 3D pixel-art games, written in Rust on wgpu. This document covers the engine's goals, budgets, systems, crates, rendering pipeline, data formats, asset pipeline, test strategy, CI, milestones and risks.

Status: approved 2026-11-07 (decisions in section 15).

## 1. Goals

* **Compile-time correctness.** Games are Rust crates linked against the engine. There is no scripting language. Asset references are typed constants generated at build time, so a missing or misspelled asset is a build error.
* **Verifiable without a person.** Every feature can be checked by a headless run: render offscreen, play back recorded input, step N ticks, and write PNG screenshots plus a text dump of the world state. The headless runner comes before any windowed feature and runs on lavapipe (Mesa's software Vulkan driver).
* **Deterministic.** A fixed 60 Hz simulation tick, seeded RNG, recorded input and platform-independent math. A run replays exactly from its input file, on any machine.
* **Everything is text.** Scenes, entities, materials, palettes, textures, models, skeletons and animations are plain text files that can be read, written and diffed like code. Four generated exceptions, each made by a committed text recipe with its binary output committed beside it: a humanoid skinned body's glTF, exported by a Blender + MPFB2 script with its slider values (9.6), a generated creature body's glTF made by a committed Blender recipe without third-party sources (9.6), a static model's glTF binary (`assets/model/*.glb`) made by a committed procedural recipe without third-party sources (9.5), and a material's map set, either a CC0 scan fetched by a script that records its URL, licence and SHA-256, or baked by a Blender script (9.3).
* **A specific look.** Open-world 3D (towns, wilderness, water) at high quality, drawn as pixel art rather than retro: physically based light on scanned material maps, HDR with a tone map, soft shadows, ambient occlusion and height fog, at about 384x216, point-sampled, under a free perspective camera in first or third person, with pixels that stay attached to the world while the camera turns.

Non-goals for now: an editor, a GUI toolkit (egui or similar), scripting, hot reload, Windows and macOS, networking, mobile, and any temporal effect that smears pixels (TAA, motion blur).

## 2. Platform and performance budgets

### Target platform

* Linux on Wayland or X11, rendering through Vulkan. Windows (Vulkan or DX12) comes later and is kept possible by not using Linux-only APIs outside `oxel-app`.
* Development machine: AMD Ryzen 9 5950X (16 cores), 64 GB RAM, NVIDIA GeForce RTX 4080 (AD103) on the proprietary driver, displays at 2560x1440 and 1920x1080.
* Reference machine for correctness tests (goldens, dumps, replays): lavapipe on a GitHub Actions `ubuntu-24.04` runner (4 vCPUs).

The default internal resolution is 384x216 (games may pick another). It is an exact 5x multiple of 1920x1080; 2560x1440 letterboxes at 6x (2304x1296). Other sizes letterbox to the largest integer factor.

### Frame budget

The target is a steady 60 fps (16.7 ms) on the development machine's RTX 4080, presenting to a 2560x1440 window, with headroom left for the game. Frame budgets are judged on that GPU, not on lavapipe. They apply at every canvas scale a game may pick, from 1x (384x216) to 2x (768x432), with the full look.

| Measure (development machine, presenting at 2560x1440) | Budget, p95 over the run | Notes |
|---|---|---|
| CPU per frame: input, ticks, extract, prepare, encode and submit | 4.0 ms | At most 4 catch-up ticks per frame, then the clock is clamped. Excludes the profiler's own wait for timestamps. |
| GPU per frame: every pass, from shadow maps to present | 8.0 ms | At 2x canvas. No single frame after the first second over 16.7 ms. |

Each visual feature records its own GPU cost at 1x and 2x in `docs/performance.md`, so the remaining headroom stays visible. These budgets were approved as provisional by the owner on 2026-11-20 and are confirmed by measurement once the RTX 4080 is available again.

Measurement target: release builds, `headless --adapter auto --profile --display 2560x1440`, at `--res 384x216` and `--res 768x432`, on the demo's moving island tour (`island.input.ron`) and on the fixed test scene of each feature being judged (for water, the river bend, lake shore, ocean horizon and underwater frames). Budgets are checked at the end of each visual work package and each milestone, and recorded with the date, driver and run in `docs/performance.md`.

Content budget for the first milestone: 100k visible triangles, 1 shadowed point light plus 8 unshadowed lights, 256 materials, each a map set of up to 512x512 texels or a text texture of up to 32x32. A dressed body (9.6) is held to about 21,000, 10,500 and 5,500 triangles at its three levels, all parts counted (`docs/bodies.md`).

### Lavapipe: correctness only

Lavapipe (`AdapterChoice::Software`) renders goldens, exact dumps and replays: deterministic frames for correctness, never a measure of look or speed. Its frame times are not acceptance gates for visual work. The earlier 40 ms lavapipe budget and the island tour's 52 ms exception (WP-0061, WP-0119) are retired as of 2026-11-20; their records stay in `docs/performance.md`, and the quiet-window profiling tools remain as diagnostics. Test run time on lavapipe still has to stay practical: a suite that outgrows its CI or verification time limit is split or shortened, as `stairs-full` was.

Measurement: `--profile` on the headless and windowed runners writes per-stage CPU timings and, where the adapter supports timestamp queries, GPU pass timings to `profile.txt`. Budgets are checked by hand on the development machine. CI does not gate on timings, because shared runners are noisy.

## 3. Architecture

### Workspace

```
oxel/
  Cargo.toml            workspace: members, [workspace.package], [workspace.dependencies], [workspace.lints]
  Makefile, config.mk
  clippy.toml           disallowed types and methods (see Determinism)
  crates/
    oxel-asset/         text formats: parse, validate, build meshes and material arrays; build-script helper
    oxel-core/          simulation: tick loop, world (ECS), RNG, input, chunks, snapshots, dumps, headless sim runner
    oxel-render/        wgpu pipeline: offscreen targets, camera stabilizer, passes, capture, crawl metric
    oxel-app/           runner: shared CLI, headless and windowed modes, input recording, PNG output
    oxel-physics/       rapier3d-f64 wrapper: colliders, character controller, walker   (added when the game walks)
    oxel-anim/          skinned-body animation: clip sampling, crossfades, joint palettes   (M2)
    oxel-terrain/       world generation from a recipe, chunk sampling, the terrain chunk source   (M3)
    oxel-audio/         pure-Rust mixer: positional sound, loops, buses, synth recipes, outputs   (M4)
    oxel-tool/          the `oxel` binary: preview, crawl report, golden image diff
  games/
    demo/               the demo game `oxel-demo`: lib (simulation) + bin (client);
                        games built on Oxel live in their own repositories
  .github/workflows/ci.yml
```

The settled structure names `oxel-core` and `oxel-render` as the first crates. This spec adds four small crates beside them, each with a reason:

* `oxel-asset` holds parsing, validation and mesh building. Game build scripts depend on it, and it must stay light (serde and ron only) so that build scripts don't compile the ECS, physics or wgpu for the host.
* `oxel-app` holds windowing (winit) and the shared CLI. That keeps winit out of `oxel-render`, so the renderer works without a window.
* `oxel-physics` is a later module, added when the game first needs collision.
* `oxel-tool` is the developer binary.

### Dependency graph

```
oxel-asset   <-  oxel-core  <-  oxel-physics
     ^               ^
     |               |
oxel-render  --------+
     ^               ^
     |               |
  oxel-app  ---------+          oxel-tool -> oxel-app, oxel-render, oxel-asset
     ^
     |
  oxel-demo (bin)  ->  oxel-demo (lib) -> oxel-core, oxel-physics

oxel-nav -> oxel-core, oxel-asset, oxel-physics
```

`oxel-physics` also depends on `oxel-asset` directly, for the collider shapes models carry. `oxel-anim` (M2) depends on `oxel-asset` for skeletons and animations and on `oxel-core` for `AnimState`, and `oxel-render` on `oxel-anim` to pose skinned bodies; `oxel-core` and the simulation never depend on it. `oxel-terrain` (M3) depends on `oxel-core` only, for chunk coordinates, the `ChunkSource` trait and water bodies; it hands physics plain heights, so `oxel-physics` needs it only for its tests. `oxel-app` depends on it for `WorldField`, which hands a `World` to the renderer as a `TerrainField` (7.11); `oxel-render` itself knows nothing of it. `oxel-audio` (M4) depends on no engine crate; `oxel-app` feeds it from snapshots, and the simulation never depends on it. `oxel-core` has no GPU or window dependencies. A game's simulation lives in its library crate and depends only on `oxel-core` and the modules it uses, so a headless server binary is possible later without changes to the engine.

### Data flow per frame

```
input devices or input script
        |
        v
InputFrame per tick --> Game::tick(sim)  x N ticks (fixed 60 Hz)
                              |
                              v
                      Game::extract -> Snapshot (prev, curr)
                              |
                              v
             interpolate(prev, curr, alpha)  (render side only)
                              |
                              v
         stabilize camera -> cull, LOD -> shadow -> world -> viewmodel
                              |
                              v
       ambient occlusion -> fog -> tone map -> present (or capture)
```

Nothing flows back from rendering into the simulation. The renderer reads snapshots, never the world.

## 4. Conventions

* **Units:** metres, seconds, radians in code, degrees in text files.
* **Axes:** right-handed, +Y up, -Z forward (glam's `*_rh` conventions). Yaw is about +Y, pitch about the camera's right axis, roll about its forward axis.
* **World positions:** `DVec3` (f64), absolute within a realm. A realm is one continuous coordinate space (a level, a planet's surface, later a star system). Realms exist as a type from the start, with one realm in the first milestone.
* **Chunks:** the world is split into cubic chunks of 64 m, addressed by `ChunkCoord { x: i32, y: i32, z: i32 }`. Chunk-local data (mesh vertices, collider shapes) is f32 relative to the chunk origin.
* **Rendering positions:** camera-relative f32. Every transform is computed as `(world_pos - camera_pos)` in f64, then converted to f32. GPU data never holds absolute positions.
* **Time:** `Tick(u64)` counts simulation ticks at 60 Hz. Durations in text files are in ticks. Wall-clock time exists only in `oxel-app` (frame pacing, profiling).
* **Texel density:** 16 texels per metre by default, per material, so texel size matches across props.
* **Identifiers:** newtypes for every ID (`ModelId(u32)`, `MaterialId(u32)`, `TextureId(u32)`, `EntityKey(u64)`) and for units where mixing them up would be a bug (`Tick`, `Degrees`).

## 5. Systems

Each system lists its crate, its responsibility and its interface. Interfaces are sketches: names may change during implementation, responsibilities may not without a spec change.

### 5.1 Tick loop and time (`oxel-core`)

Runs the simulation at a fixed 60 Hz, independent of rendering.

```rust
pub const TICK_HZ: u32 = 60;

pub trait Game: Sized {
    type Action: Action;                                  // game-defined input actions
    type Chunk: Send + 'static;                           // what a loaded chunk holds
    fn chunk_source() -> Box<dyn ChunkSource<Self::Chunk>>;
    fn start_chunks() -> Vec<ChunkCoord>;                 // what `new` needs
    fn new(sim: &mut Sim, chunks: &ChunkView<Self::Chunk>) -> anyhow::Result<Self>;
    fn required_chunks(&self, sim: &Sim, out: &mut Vec<ChunkCoord>);
    fn tick(&mut self, sim: &mut Sim, chunks: &ChunkView<Self::Chunk>,
            input: &InputFrame<Self::Action>) -> anyhow::Result<()>;
    fn extract(&self, sim: &Sim, out: &mut Snapshot);     // fill the render snapshot
    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError>;
}

pub struct Sim {
    pub world: hecs::World,
    pub tick: Tick,
    pub rng: Rng,
}
```

`SimRunner<G>` owns the `Sim` and the game's `Chunks`. Before `new` and before every tick, it requires the chunks the game names and blocks until they're resident (5.5), then passes the game a `ChunkView` that shows required chunks only.

The game owns its own resources as fields of its `Game` struct. Systems are plain functions the game calls in an explicit order from `tick`. There is no scheduler, no type-map of resources and no plugin system.

The windowed loop accumulates real time and runs whole ticks. It renders with `alpha = accumulated / tick_duration`. When more than 4 ticks are due, it runs 4 and drops the rest of the backlog, so a stall slows the game instead of spiralling.

### 5.2 World and ECS (`oxel-core`)

* `hecs::World` stores entities and components. Components are plain structs. Hecs's derive macros are not enabled: bundles are tuples and queries are tuple queries.
* Iteration order is deterministic for a given sequence of operations (archetypes in creation order, entities in insertion order). Simulation code must not depend on anything else.
* Each entity that appears in a dump or a snapshot carries an `EntityKey(u64)` component, assigned from a counter in `Sim`. Keys are stable across save and load later, unlike hecs's internal IDs.

### 5.3 Random numbers (`oxel-core`)

* `Rng` is PCG32 (64-bit state, 32-bit output), implemented in about 40 lines in `oxel-core`. It is written in-house, rather than taken from `rand`, so its output sequence is frozen forever by test vectors. The `rand` crates have changed output between versions.
* `Rng::new(seed)` comes from `--seed`. `rng.fork(id: u64)` derives a child stream from the parent's stream and `id` (mixed with SplitMix64), so systems and generators don't disturb each other's sequences when one of them changes, and nested forks don't collide.
* Procedural generators take an explicit seed and never touch `Sim.rng`.

### 5.4 Input (`oxel-core`, devices in `oxel-app`)

* A game defines its actions as an enum implementing `Action` (a fixed index per variant). The `Action` trait is a small hand-written trait, not a derive.
* `InputFrame<A>` is the complete input for one tick: the set of held actions (a `u64` bitset), the actions pressed this tick, and the look delta as integer mouse counts `(i32, i32)`. Integer counts keep replays exact; the game converts counts to angles.
* `oxel-app` turns device events into input frames: winit keyboard events go through a binding table, and raw mouse motion is accumulated with its sub-count remainder carried to the next tick.
* Input scripts (hand-written) and recordings (from play) share one RON format of run-length segments (see 9.8). Both compile to a `Vec<InputFrame>` before the run starts.

### 5.5 Streaming and chunks (`oxel-core`)

The world is loaded through a streaming interface from the start, even while the game has a single chunk.

```rust
pub trait ChunkSource<D>: Send {
    fn load(&mut self, coord: ChunkCoord) -> Result<D, Box<dyn Error + Send + Sync>>;
}

pub struct Chunks<D> { /* resident set, loader thread, request queues */ }
impl<D> Chunks<D> {
    pub fn require(&mut self, coords: &[ChunkCoord]) -> Result<(), ChunkError>;  // blocks
    pub fn want(&mut self, coords: &[ChunkCoord]) -> Result<(), ChunkError>;     // render-only
    pub fn view(&self) -> ChunkView<'_, D>;                                      // simulation's view
    pub fn get_any(&self, coord: ChunkCoord) -> Option<&D>;                      // render-only
}
```

* A loader thread owned by `Chunks` reads chunks and sends them back over `std::sync::mpsc`, serving required chunks before wanted ones. Dropping `Chunks` closes both channels, and the thread exits after its current load.
* **Determinism rule:** the simulation never sees a chunk earlier or later depending on load speed. A tick doesn't run until every chunk it requires is resident. Render-only chunks (distant LOD) may arrive at any time, because rendering doesn't feed back into the simulation.
* The first `ChunkSource` reads scene files from the game's embedded assets. `oxel_terrain::TerrainSource` samples terrain chunks from a generated world (5.19).
* **Required set for terrain:** the simulation requires the `(2r + 1)²` block of chunk columns around each active character's chunk (`required_around(points, COLLISION_RADIUS)`, r = 1, so the 3 x 3 block), ascending and deduplicated, computed from simulation state at the start of the tick. A character therefore always has at least 64 m of resident ground in every direction, and a 60 Hz walk or sprint can't leave it within a tick. Every chunk is a pure function of the world and its coordinate, so its contents never depend on load order or timing.
* **Terrain patch generation off the render thread:** terrain mesh generation queries the immutable `TerrainField` (or `Arc<World>`) directly rather than routing through render-only chunks in `Chunks`. Worker threads (`std::thread`, `std::sync::mpsc`) build patch meshes off the render thread. In a window, a frame never waits for them: it requests each selected patch and every coarser ancestor it lacks, coarse levels first, draws the nearest resident ancestor in place of a patch still building (the top-level patches stay resident), uploads a bounded number of finished patches a frame, and lets workers skip requests the view has moved past. Offscreen (headless runs, tools and tests), each frame waits until every patch it selects is built, so what is drawn depends on the snapshot alone and goldens stay byte-identical.

### 5.6 Assets (`oxel-asset`)

* Every asset is a RON file under the game's `assets/` directory: palettes, textures, materials, models, scenes, skeletons and animations, bitmap fonts, and skinned bodies, whose RON file names a glTF binary exported from a text script (formats in section 9). A material may name a map set: two PNGs beside its RON file, made by a committed recipe (9.3).
* The game's `build.rs` calls `oxel_asset::build::compile("assets")`, which parses and validates every file. It checks syntax, palette keys, texture sizes, material maps (each PNG exists, decodes as 8-bit RGBA, is square, a power of two up to 512, and the same size as its pair), cross-references (models to materials, materials to textures, scenes to models), value ranges (every number finite and within 10 km), and geometry budgets (at most 100,000 triangles per model level and 256 textures). It also builds every model, so a face that can't be filled is caught. Errors fail the build through `cargo::error` as `assets/file:line:column: message`, located at the offending part, row or texel.
* The same step generates `$OUT_DIR/assets.rs`:

```rust
pub mod model {
    pub const LAMP_POST: oxel_asset::ModelId = oxel_asset::ModelId(3);
    // ...
}
pub static SOURCES: &[(&str, &str)] = &[
    ("model/lamp_post.ron", include_str!(".../assets/model/lamp_post.ron")),
    // ...
];
pub static BINARIES: &[(&str, &[u8])] = &[
    ("body/woman.glb", include_bytes!(".../assets/body/woman.glb")),   // bodies' glTF meshes
    ("material/stone.base.png", include_bytes!(".../assets/material/stone.base.png")),   // material maps
];
```

  Game code refers to `assets::model::LAMP_POST`, so referring to an asset that doesn't exist is a compile error. Each kind has its own ID type (`ModelId`, `MaterialId`, ..., and `FontId` for `assets::font::*`, an index into `AssetSet::fonts`), so an ID of one kind can't stand for another. Fonts are validated by the same step (9.10), and their errors are located at the offending glyph. Sources are embedded in the binary, so it runs with no files next to it.
* At startup, `AssetSet::build_with(SOURCES, BINARIES)` turns sources into runtime data on the CPU: meshes with per-face materials, skinned bodies, and two material arrays (albedo with occlusion; normal, roughness and metalness) with mip chains filtered in linear light, where every material, flat, text-textured or mapped, is one layer. Building is deterministic and takes milliseconds at this asset scale, so there is no baked binary format.
* `cargo` reruns the build script when anything under `assets/` changes (`cargo:rerun-if-changed`).
* **Modular buildings:** `kit/<name>.ron` defines a 2 m or 4 m grid and named pieces referencing standard models, with named sockets (local metric position, horizontal quarter-turn facing and connection kind), optional doorway clearance bounds and a stair marker. `building/<name>.ron` places pieces at integer cells with 0/90/180/270 degree yaw, declares socket connections and named room bounds. The same build step generates `KitId` and `BuildingId` constants and rejects missing references, invalid rotations, overlapping piece collision bounds, obstructed doorway clearances, mismatched socket connections and stairs without connected lower and upper landings, with source locations. Authors must keep stair risers within the character controller step budget; the kit validator does not enforce riser height. Runtime blueprints resolve to model instances; full-detail model triangles feed navigation, and model collision shapes compose the structure. Room and doorway bounds remain available for the game to create its interior and door components (5.22).

  Pieces may override `collision` with `None` (visual only) or `Box((min,max))` (simple solid geometry); omitted `Model` preserves existing model colliders and full-detail navigation triangles. Navigation omits visual-only pieces and uses box surfaces for box overrides. Layout `joins` lists placement index pairs permitted to overlap; undeclared positive collision-AABB overlaps remain errors. Self joins, missing placements and duplicate pairs (including reversed pairs) are errors. Joins never waive doorway checks, which test both selected collision bounds and original visible part bounds, including visual-only pieces. Overlapping solids rasterize into merged navigation spans; internal faces do not create walkable cracks.

  Building blueprints also declare named `openings`, each with an owning `room`, floor threshold `center` in local metres, inward `facing` (quarter turns about +Y starting at +Z, 0 to 3), `half_width` and `height`. An opening need not have a door leaf or model. Validation requires an existing room, finite coordinates, positive dimensions, a threshold on the room floor boundary, inward facing, and dimensions fitting that boundary; diagnostics point to the opening declaration. Resolved openings retain their names and room ownership. Games construct each room's runtime doorways from only its owned openings, transforming threshold points and inward vectors through the building pose. Piece doorway clearance bounds remain separate for obstruction checks. The demo hall entry owns its front and open stair exit; its open deck is outdoors.

### 5.7 Snapshots: the simulation-to-render boundary (`oxel-core`)

```rust
pub struct Snapshot {
    pub tick: Tick,
    pub water: Option<Arc<WaterScene>>, // exact resident bodies and per-body looks
    pub camera: CameraState,          // pos: DVec3, yaw/pitch/roll: f64, vfov: f64
    pub instances: Vec<Instance>,     // sorted by key
    pub bobbers: Vec<Bobber>,         // keyed line attachment and bobber positions
    pub lights: Vec<PointLight>,
    pub viewmodel: Vec<Instance>,     // camera-attached parts
    pub environment: Environment,     // ambient, fog, sky
}

pub struct Environment {
    pub ambient: [f32; 3],
    pub fog: Option<Fog>,
    pub sky: Option<Sky>,             // outdoors: the sun, moon and sky (7.5, 7.8)
    pub weather: WeatherConditions,   // seeded or game-controlled rain, snow, ash, cloud, fog density and wind
}

pub struct Sky {
    pub hour: f64,                    // local solar time, 0 to 24
    pub sun: DVec3,                   // unit vector toward the sun, world space
    pub moon: DVec3,                  // toward a full moon, opposite the sun
    pub pole: DVec3,                  // toward the celestial pole the stars turn about
    pub illuminance: f32,             // the sun's light above the atmosphere, linear
    pub haze: f32,                    // aerosol amount, 1 a clear day
}

pub struct Fog {
    pub color: [f32; 3],
    pub start: f32,
    pub end: f32,
}

pub struct Instance {
    pub key: EntityKey,
    pub model: ModelId,
    pub pos: DVec3,
    pub rot: DQuat,
    pub scale: f32,
    pub flags: InstanceFlags,         // STATIC, CASTS_SHADOW, SHADOW_ONLY, TELEPORTED
    pub fade: u8,                     // 0 = opaque .. 16 = invisible, texel-space dither
    pub skinned: Option<Skinned>,     // a skinned body and its AnimState: clips, start ticks, speeds, crossfade (5.15)
}

#[non_exhaustive] // built with Skinned::new and with_ methods
pub struct Skinned {
    pub body: BodyId,
    pub anim: AnimState,
    pub garments: Option<Garments>,  // None: the body's own outfit
    pub ground: Option<GroundPose>,  // None: no terrain correction (5.15)
}
```

* The runner keeps the previous and current snapshots. The renderer interpolates matching keys: positions linearly in f64, rotations with slerp, the camera per angle. `TELEPORTED` disables interpolation for that tick.
* Snapshots are plain data, so a future server sends them, or deltas of them, over the network without touching the renderer.
* A skinned instance (`skinned`) carries its body and animation state, never its pose: the renderer samples its bones (5.15). Games construct it with `Skinned::new(body, anim)`, which defaults optional fields to `None`, and set them with `with_garments` and `with_ground`; the struct is non-exhaustive. Dumps record the state, so animation is deterministic and replayable without the simulation computing bones.
* The simulation owns the time of day. `Sky::at(hour, &SkyData)` places the sun from the scene's latitude, declination and north (9.7): the hour rounded to the nearest game minute (kept as `Sky.hour`), hour angle `(hour - 12) * 15` degrees, the moon opposite. So the sky steps once a game minute and is a function of the snapshot alone. A game keeps its clock as a resource, so the hour is in the dump and replays exactly, and puts the sky in the environment each tick; the renderer only reads it. The demo's yard (`scene/meadow`) runs a day in the scene's `day_minutes` of real time, and Hasten (H) runs it at half a game hour per second; its `Clock` resource appears in dumps and saves from the first visit (Travel, T).

Snapshots optionally carry `water: Option<Arc<WaterScene>>`: the exact resident simulation `Water` and a per-body `WaterLook` table in body order. Missing table entries use the default look. Games reuse the same shared value until residency or looks change. `None` keeps the terrain-sampled fallback (and direct renderer registration); `Some` with no bodies explicitly removes all water, including sampled water, the apron and sampled submersion. Non-empty sets can add authored bodies. A terrain field with canonical geometry draws its generated lakes, sea and rivers across all distances without redrawing the streamed copies. Other terrain fields retain their sampled fallback. Underwater absorption and scattering come from the body containing the eye (highest surface, first body on a tie), with the original underwater appearance for default looks and sampled sea. Bobbers match by character key and interpolate both endpoints linearly in f64; new keys use current geometry and removed keys disappear. Their phase comes from the current snapshot. Water is discrete tick state, never interpolated. Games reconstruct it during load from their restored simulation and resident chunks.

### 5.8 Renderer (`oxel-render`)

```rust
pub struct Gpu { pub adapter: wgpu::Adapter, pub device: wgpu::Device, pub queue: wgpu::Queue }
impl Gpu {
    pub fn new(choice: AdapterChoice) -> anyhow::Result<Self>;   // Auto, Software (lavapipe), Named(..)
}

pub struct Renderer { /* pipelines, targets, uploaded assets, stabilizer state */ }
impl Renderer {
    pub fn new(gpu: &Gpu, config: &RenderConfig, assets: &AssetSet) -> anyhow::Result<Self>;
    pub fn render(&mut self, gpu: &Gpu, frame: &FrameInput, out: &wgpu::TextureView) -> FrameInfo;
    pub fn capture(&self, gpu: &Gpu, what: CaptureSet) -> anyhow::Result<Capture>;
}
```

* `RenderConfig` holds the internal resolution (default 384x216), vertical FOV (default 60 degrees), stabilizer settings, shadow map size, debug outputs and the game's `Look`: exposure, tone map (AgX or ACES), saturation and contrast, ground ambient, bounce, emissive radiance, light size (shadow softness), ambient occlusion strength and radius, and height fog falloff, base and scatter.
* `FrameInfo` reports what the frame did: the anchor and window used, whether the anchor changed, the display transform and CPU timings. The crawl metric reads it.
* `Capture` reads back the canvas color, the tone-mapped image before fog, the view distance, and the static mask as CPU images.
* The pipeline is in section 7, and the camera stabilizer in section 8.

### 5.9 Physics (`oxel-physics`)

Added when the game first walks (milestone M1, step 8).

* Wraps `rapier3d-f64` with `enhanced-determinism`. Rapier's public math types are glam 0.33 types (through `glamx`), the same glam the engine uses, so no conversion layer is needed.
* The first features are static colliders built from scene brushes and prop models (a cuboid per visible box part, and the convex hull of every other visible part; `oxel-asset` computes them with the model), plus a capsule player moved by rapier's `KinematicCharacterController`: it slides along walls, snaps to the ground, falls under gravity, and steps up ledges of about 25 cm.
* Colliders are the base shapes, never the displaced geometry (9.5): a capsule walking on displaced cobbles slides on the base plane without catching on stones. Navigation geometry is the base shape too: a built model keeps its full-detail level before displacement (`ModelAsset::base_mesh`), and navmeshes are baked from it, so a material's displacement never moves a route. Displacement only sinks surfaces inward, so a collider is never inside visible geometry, proud of it by up to `depth * displace` along each face normal (0.1 m for the demo rock).
* Hulls, not triangle meshes, because the character controller is costly against meshes: a capsule wedged between a wall and a lathed prop took up to 9 ms a tick as a mesh, under 1 ms as a hull. So a concave part collides filled in (a jar's neck, the gap between an operation's copies), and an opening a player walks through is built from several parts. A hull thinner than 1 cm (a flat or nearly flat part) is rounded out to 1 cm, so it collides as a thin slab, not a zero-thickness sheet; the physics crate decides this after scaling, so the asset pipeline and the game can never disagree about it. Triangle-mesh colliders stay available in `oxel-physics` for terrain later.
* Queries: a sphere cast for camera booms, and sphere and capsule overlap tests. These see world geometry only. Hit capsules on characters, and the ray and shape casts that return the entity they hit, are in 5.16.
* Swimming: `Physics::move_swimmer` moves a floating character like the walking controller, sliding and stepping up ledges, but without the snap to the ground. `oxel_physics::Swimmer` (5.17) uses it.
* Jumping walkers use the controller without ground snap during their arc. Upward collisions cancel upward speed; descending collisions report support. Ordinary walking still uses the original controller unchanged.
* **Terrain colliders:** each resident terrain chunk is one rapier heightfield (`Physics::add_terrain(coord, Heightfield { side, heights })`, the chunk's samples with both edges, so neighbours share their edge heights exactly) in the world group, with fixed internal edges so a capsule doesn't catch on triangle seams. `Physics::sync_terrain(fields)` makes the terrain colliders exactly the given chunks: it removes the missing ones, then adds the new ones, each in ascending chunk order whatever order they are given in, and keeps the rest untouched. The controller's slope limits apply: it climbs up to 45 degrees and slides down steeper ground, so cliffs are walls.
* **Floating origin:** rapier's coordinates are relative to a physics origin at a chunk corner; every call takes and returns realm coordinates. `Physics::follow(point)`, called at the same point of each tick, moves the origin to the corner of the point's chunk once the point is more than 1024 m from it along x or z, shifting every collider. Open worlds build their physics with `Physics::with_floating_origin()`, which also keeps character feet on a 2^-36 m grid (about 1.5e-11 m), exact in f64 within 131 km of the realm origin: a character's offset from a chunk corner is then exact, and its motion relative to the origin is bit for bit the same anywhere in the realm. (Without the grid, the controller amplifies rapier's rounding at 12 km to about 1e-5 m within a few seconds of walking.) `Physics::new()` keeps feet as computed, so scene-based games move and dump exactly as before.
* Physics steps once per simulation tick, with `dt = 1/60`, inside `Game::tick`.
* **Creature walkers:** `CreatureEnvelope::from_body` measures the complete full-detail authored rest bounds. Its upright cylinder has radius `sqrt(max(abs(x))² + max(abs(z))²)` about the authored yaw origin and full bounding height, including head, tail and offsets. This encloses the complete turning arc without lifting the mesh above the collider. Collision feet mark the bottom of the bounds; `model_origin` supplies the corresponding render origin. `Walker::new_creature` uses the existing kinematic controller with a 15 cm autostep, 20 cm snap and 2 cm skin; walking and running traverse 20 degree slopes and 15 cm steps. The cylinder conservatively refuses openings narrower than its diameter plus skin; fitting creatures can turn in a 2 m corridor, while oversized ones cannot enter. Human movement is unchanged. Mixed `Walker::envelope` snapshots feed `step_door_envelopes` and the existing door swing hold policy.
* Dynamic bodies, joints and queries for gameplay come when the game needs them.

### 5.10 App runner (`oxel-app`)

A game supplies exact water with `Snapshot::water` (5.7), alongside its instances and lighting. Headless and windowed rendering consume the current snapshot through the same renderer method, including replay and a freshly extracted loaded snapshot.

For game-specific options, flatten `oxel_app::Cli` into a clap parser and pass the parsed engine options to `oxel_app::run_cli::<G>(cli, &client)`. Clap is re-exported as `oxel_app::clap`. Configure the parser with the client's name and version. `run` and `run_with` retain their signatures and parse before calling `run_cli`, which initializes logging once (default filter `warn`), prints errors as `<name>: <error chain>` and returns the same success or failure exit codes. `Client::scene(..)` sets an optional scene identity, defaulting to none, for recording and replay validation. The demo names its scenes `gallery` and `island`.

A game with no options of its own has a `main` of one call, `oxel_app::run::<Demo>(&Client::new(name, version, assets).look(..).bindings(..).sounds(..).ui(..))`; one with its own options parses them as above and calls `run_cli`. Either way it gets the same CLI (`GAME` below is the game's binary). `Client` holds what only the windowed and headless runner needs: the asset set for the renderer, the sound bank (5.21), the optional terrain hook (`.terrain(..)`, 5.19) and the binding table, a list of `(Input, Action)` pairs where `Input` is a winit key code (by position, so layouts don't matter) or mouse button. Several inputs may hold one action. `Client::new` takes only the fields with no sensible default (name, version, assets); every other option has a default (`Look::default()`, no bindings beyond the runner's, an empty sound bank, no UI, no terrain, `saves::AUTOSAVE_MINUTES`) and a chained setter. Every new client option comes with a default and a setter, so a game that names only the options it uses keeps compiling as the engine grows. A binary that runs more than one game picks one and passes its own arguments with `oxel_app::run_with::<G>(&client, args)`.

```
GAME play     [--seed N] [--res 384x216] [--record FILE] [--dump FILE]
               [--ticks N] [--adapter ...] [--profile FILE]         windowed
GAME replay   FILE [--res ...] [--dump FILE] [--adapter ...]
               [--profile FILE]                                     windowed playback
GAME headless --script FILE [--ticks N] [--seed N] [--res WxH]
                [--shots 60,300,600 | --shot-every N] [--dumps 600 | --dump-every N]
                [--save-at TICK PATH...] [--load PATH]
                [--subframes K] [--crawl] [--profile] [--audio] [--adapter auto|software|NAME]
                [--stabilize on|off] [--display WxH] --out DIR
```

Games may add options beside these commands. The demo accepts `--island` globally, before or after the subcommand, and lists it in `--help`.

* Before starting, `replay` and `headless --script` check the recording's optional scene against the client's scene. A named recording requires the same named scene; a different scene or no client scene fails before the first tick, naming both identities. Scripts without a scene remain accepted everywhere.
* `headless` renders offscreen and never opens a window. Each frame is drawn at alpha 1, exactly the tick's state, so a screenshot at tick t matches the dump at tick t. With `--subframes K`, it renders K interpolated frames per tick (alpha = 1/K, 2/K, ..., 1) to test interpolation. By default it renders one frame per tick, so render-side state (the stabilizer's anchor) evolves exactly as it would in play.
* `--save-at TICK PATH` writes a save file atomically at tick `TICK` to `PATH`. `--load PATH` loads that save and starts the run from that tick (the start tick is rendered once, dumps and shots can be taken at it, and runs with `--subframes K` render the start tick once), continuing simulation and rendering from the script's inputs from that tick on.
* In `play`, F5 quick-saves, F9 quick-loads and F6 opens the save menu (5.20), unless the game binds the key. `Client::autosave_minutes` sets the autosave interval (`saves::AUTOSAVE_MINUTES = 5` by default, 0 turns it off). A session that has loaded a save writes no `--record` file, since its ticks no longer follow from the seed.
* Output directory:

```
out/
  run.txt                 version, seed, script, adapter name and driver, resolution, ticks
  shot-000060.png         internal-resolution canvas
  display-000060.png      the presented image at WxH (with --display WxH)
  state-000600.ron        world dump
  crawl.txt               per-frame and summary crawl numbers (with --crawl)
  profile.txt             per-stage timings (with --profile)
  audio.wav               the run's mixed sound, 48 kHz float stereo (with --audio; 5.21)
```

* `--crawl` measures the metric of 8.4 between consecutive rendered frames. The metric covers static geometry under static lights, so a crawl run holds each light at the position, colour and radius it first had (no flicker, and a carried light stays where it started), and only static instances cast shadows. These changes are render-side only; the simulation and its dumps are unchanged.
* `--profile` times each stage of section 2: the tick, interpolation, preparation (stabilize, lights, cull, LODs) and encoding on the CPU, and, where the adapter has timestamp queries, the shadow, world, composite and present passes on the GPU. `profile.txt` has the count, mean, 50th, 95th and 99th percentiles and maximum per stage, and marks a stage over budget when its 95th percentile is. Reading timestamps back makes each frame wait for the GPU, so a profiled run's whole-frame times include that wait. `play --profile FILE` and `replay --profile FILE` write the same report, with the present pass included.

* `play` opens a winit window, locks the pointer (locked on Wayland, confined on X11), and presents with FIFO vsync. `--record` writes the input stream on exit, as an input script (9.8) with the run's seed, also when the run stops on an error. A run that stops before its first tick doesn't overwrite an existing recording. `--dump` writes the final state, and `--ticks` quits after N ticks; a session never runs past `MAX_TICKS` (24 hours), the longest script. A default-false `Game::wants_escape(&self, sim: &Sim)` query lets a game screen claim Escape at the keyboard-event boundary. While captured and claimed, Escape uses ordinary game bindings and recording; its release still reaches the game after the claim clears. The engine UI keeps priority. Otherwise Escape releases the pointer, and a second Escape quits; a click captures the pointer again and isn't passed to the game. Losing focus releases the pointer too, and regaining it captures it again. The pointer counts as captured only once a grab succeeds (on X11 it fails until the window is viewable, and focus retries it). While it isn't captured, the game sees no input. Ticks follow the frames the window draws: a hidden window that gets no frame callbacks stops ticking, and catches up at most 4 ticks a frame when shown again.
* The windowed loop's core is `Session`, which has no window: it takes input events and elapsed real time, runs the ticks that are due (5.1) and keeps every input frame it fed the game. An input that goes down and up between two ticks counts as held for one tick. `replay` runs a `Session` from a script instead, and ends at the script's end. A tick that fails ends the session: its input is recorded once, and nothing runs after it. Tests drive a `Session` directly with synthetic events and frame times.
* A recording replays headless to the same dump as the windowed session that made it: `headless --script FILE --dumps N`, with N the recording's length, matches `play --dump`.

* **Text and UI layer (`UiContext`, `UiDrawList`, `GpuUi`):**
  * **Native presentation with integer scale:** UI renders after the display transform at native display resolution with an integer scale factor (`UiContext::recommend_scale`: 1x under 720 px high, 2x from 720 to 1440, 3x above 1440 up to 2160, 4x above 2160). Text and borders stay sharp, and the 384x216 canvas underneath is untouched. Quad edges snap to whole display pixels and the atlas is sampled nearest, so every glyph texel covers the same number of pixels.
  * **Fonts:** bitmap fonts in `oxel-asset` (`FontData`): text font assets (9.10), packed by `compile_font_atlas` into one RGBA8 atlas (white ink, coverage in alpha, plus a white cell for filled quads), with `measure` and word-wrapping `layout`. A character the font lacks draws as its fallback glyph. Without a font asset, a built-in 8x16 font covers printable ASCII, falling back to `?`. The renderer uploads the asset set's first font (or the built-in one), and the UI callback lays text out with that same font (`UiState::font`).
  * **Immediate-mode layout:** the game's UI callback (`Client::ui`) runs once per presented frame with a `UiState` (snapshot, world, font, frame timing, screen size) and the `UiContext`, and fills a `UiDrawList` of textured quads: glyphs, filled rects, outlines and 9-patches. Widgets are `panel`, `button`, `list` (selectable and scrolling: a click selects, Up and Down move the selection while it has focus, the wheel scrolls it while hovered, and the selection stays in view), `progress_bar`, `progress_bar_labeled`, `crosshair`, `label` and `debug_overlay`. `UiContext::memory` keeps small per-widget values (such as a selection) between frames. Input that arrives between frames stays visible to that frame's widgets: `begin_frame` applies Tab focus moves, and `end_frame` clears clicks, key presses and scrolling after the callback.
  * **Input routing:** while a menu is open (`UiContext::is_interactive`) the runner's router sends keys and mouse buttons to the UI as `UiEvent`s instead of the game's actions, releases the pointer and its held inputs, and drops pointer motion, so the camera and movement don't respond. Cursor position and the wheel go to the UI directly. Tab (unless the game binds it) opens the menu; while it is open Tab and Shift+Tab move keyboard focus, Enter or Space press the focused button; Escape closes the menu and recaptures the pointer.
  * **Debug overlay:** shows the tick, the frame rate and frame time (in headless runs the fixed 60 Hz, marked as such), the player's position (the game fills `DebugStats::player_pos`; the demo uses the player's feet), the camera's position, yaw and pitch, and instance and light counts.
  * **Headless testing:** `--display WxH` headless runs render the UI into `display-{tick:06}.png`, verified by golden tests.

### 5.11 State dumps (`oxel-core`)

* `SimRunner` automatically adds the resource `weather`: the entire `Sim.weather` process, including its independent RNG, regime countdown and five-second transition. Weather advances exactly once per successful fixed tick, after the game tick; extraction always copies its conditions into `Environment.weather`. Games choose `Game::weather_mode`: `Dynamic(climate)` (the default, delegating to the compatible `weather_climate` hook), `Hold(kind)`, or `Off`. Hold of the running regime retains its target, including wind, and completes any transition already in progress; Hold of a different regime eases to its fixed conditions. Off eases to neutral conditions (zero cloud, precipitation and wind, unit fog density). Both stop regime draws; returning to Dynamic draws a new regime and eases over the normal five seconds. The same seed and mode sequence produce identical dumps. Games supply local biome climate (cold, humid, volcanic), without a terrain dependency in core. The frozen numeric ASCII stream ID `weather` forks the root RNG without consuming its draws. Seven persistent weighted regimes (clear, overcast, rain, thunderstorm, fog, snow, ash) last 30–120 seconds; cold gates snow and excludes rain, and volcanic climate permits ash.
* The game registers dumpable components explicitly: `dump.register::<Transform>("Transform")` for any `T: Serialize`. There is no reflection.
* Game state that isn't a component (fields of the game struct) is added with `dump.resource(name, &value)`.
* A dump is RON: tick, seed, RNG state, resources, then entities sorted by `EntityKey`, with components in registration order. Floats print in Rust's shortest round-trip form, so the dump is exact (format in 9.9).
* Dumps are compared exactly. Any difference is a determinism bug or a real behaviour change.
* Combat state (5.16) goes in with one call, `damages.dump(sim, out)`. It adds every entity's `Health` as `"Health"`, and the resource `"damage"`: damage still pending, plus the last apply's `dealt` and `died` events. A game registers its `Swing` components itself.
* Items (5.18) go in with `log.dump::<D>(sim, out)`: every entity's `"Inventory"` and `"Equipment"`, and the resource `"items"` with the pick-up and drop events since the last clear.

### 5.12 Tool (`oxel-tool`, binary `oxel`)

```
oxel preview  --assets DIR ASSET [--angles 8] [--size 96] [--out FILE.png]
oxel anims    --assets DIR body/NAME --speeds WALK,RUN,SPRINT --out DIR   gait cycles for a body (section 10)
oxel retarget --assets DIR body/NAME --source CLIP.glb --out FILE [--from F] [--to T] [--loop] [--speed V | --length N] [--over-feet] [--still-legs]   a clip made on another skeleton, onto a body's rig (section 10)
oxel crawl    --report DIR...                   summarize crawl.txt files into a table
oxel diff     A.png B.png [--out diff.png]      golden-style comparison with the test tolerance
oxel sky      [--sheets DIR] [--crawl] [--times] the demo's yard through the day, its turn crawl and cost
```

Previews are described in section 10.

### 5.13 Camera rigs (`oxel-core`)

Games support first-person and third-person play. The camera is computed in the simulation each tick and travels in the snapshot, so it is deterministic, recorded and interpolated like everything else.

```rust
pub struct FirstPersonRig { pub eye_height: f64, pub yaw: f64, pub pitch: f64 }

pub struct ThirdPersonRig {
    pub pivot: DVec3,          // offset from the body: head height plus shoulder offset, default (0.35, 1.6, 0.0)
    pub yaw: f64,
    pub pitch: f64,            // limits -60 to +70 degrees
    pub boom: f64,             // desired distance, default 3.0 m (0.5 to 6.0)
    pub radius: f64,           // collision sphere, default 0.2 m
    current: f64,              // boom after collision and recovery
}

impl ThirdPersonRig {
    /// `cast(from, to, radius)` returns the hit fraction of a sphere cast, if any.
    pub fn update(&mut self, body: DVec3, cast: impl FnMut(DVec3, DVec3, f64) -> Option<f64>) -> CameraState;
}

/// Both rigs, one look direction, and the mode toggle. Games keep it in the player's component.
pub struct PlayerRig { pub first: FirstPersonRig, pub third: ThirdPersonRig, /* mode, blend */ }
```

* **Collision.** First the camera sphere is cast up from a radius above the feet to the pivot, and the head point drops to the hit (less a skin) under a low ceiling, coming back at once when it clears. The boom is then cast from the head to the shoulder, then from the shoulder back to the camera. It is shortened to the cast hit at once, and recovers at a capped rate (default 0.1 m per tick), so the camera never clips into walls and never snaps back abruptly. `oxel-core` doesn't depend on physics: the game passes a closure over its physics query.
* **Modes.** A game action toggles between modes. Entering third person grows the boom from 0 over 10 ticks; leaving it shrinks it, then switches. The yaw and pitch carry over.
* **Movement** is relative to the camera's yaw in both modes. In third person, the body turns toward the movement direction at a capped turn rate.
* **Walker.** `oxel_physics::Walker` bundles a capsule character, its `PlayerRig` and the body's heading, so games share one walking player instead of each writing it. A game turns its actions into a `Stride` (look change, mode toggle, four walk directions, sprint pressed and held, walk held) and calls `Walker::step` once a tick with its `Gaits` settings. It applies the look, then the toggle, then picks the tick's gait and walks at that gait's speed relative to the new yaw with diagonals normalized, then sets the heading (the look in first person, toward the walk at a capped rate in third), and finally updates the rig against the physics world and returns the camera. The heading follows `PlayerRig::mode`, the mode the camera shows, so the body keeps turning toward the walk while the boom shrinks back to the eyes.
* **Gaits and stamina.** The walker moves at one of four gaits each tick and reports it in `Walker::gait`, with its stamina beside it, so games pick animations and show stamina from them: idle with no walk input (opposite keys that cancel count as none), walk while walk is held, sprint while sprint is held or on, and run otherwise. Walk wins over sprint without turning it off. Holding sprint sprints, and releasing it returns to run; a press released within `Gaits::tap` ticks is a tap, which turns sprint on until a tick with no walk input. Stamina runs from 0 to `Gaits::stamina`, drains at `drain` per second while sprinting and regenerates at `regen` per second otherwise, both per fixed tick. When it reaches 0, sprinting stops and cannot start until stamina is back to `restart`; if sprint is still on or held then, it resumes by itself. The game passes the settings; `Gaits::default()` is walk 1.6, run 3.5 and sprint 6.0 m/s, stamina 100 draining 12.5 a second (8 s from full) and regenerating 8.33 (12 s from empty), restart at 70, and a 15-tick (0.25 s) tap. The demo binds Shift to sprint and Ctrl to walk.
* **The body.** In first person, the player's body isn't drawn but still casts shadows (`SHADOW_ONLY`), and the viewmodel is drawn instead. In third person, the body is drawn and there's no viewmodel. Only when the camera is about to pass inside the body does it fade out through texel-space dither (`fade`): drawn whole beyond 0.22 m from its centre line, gone inside 0.12 m, so close-ups keep it. `PlayerRig::zoom` scales the third-person boom (0.2 to 10 m) and `PlayerRig::nudge` slides its pivot (2 m either side, 1.2 m down, 1.5 m up); returning to third person restores both.
* **Jump and ledges.** `Stride` adds jump pressed and held. `Walker::jump` supplies height (default 0.65 m), gravity (9.81 m/s²) and air control (3 m/s²). The height gives a modest human jump with about 0.73 seconds of flight; each 60 Hz step integrates the ballistic displacement exactly. Horizontal take-off speed carries and approaches requested speed at the limited air acceleration. A press has a five-tick buffer; walking off support permits four ticks of coyote time. A consumed jump cannot jump again in flight, and holding never auto-bounces. Landing exposes `take_fall_distance`: jumps measure from their saved peak; ordinary falls estimate distance from impact speed, quantized to one tick. An ordinary fall whose impact-speed distance exceeds 0.15 m plays the eight-tick landing clip and saves its distance whatever the walker's jump history; smaller contacts only report the one-shot distance. Damage remains a game rule. Swimming and diving ignore jump, while walking and wading use the walker.
* **Ledge climb.** With jump held and horizontal input, a grounded walker capsule-casts up to 0.3 m ahead for a wall, then casts down at a point two radii plus 0.3 m ahead for a walkable top. The top must exceed the 0.15 m step and be at most `height * 1.1 / 1.7` above the feet. Capsule overlap and casts check destination headroom and both path segments. A clear climb raises the feet then moves them over the lip, each with smoothstep easing over half of 36 ticks (0.6 s); input is ignored until it ends. This conservative capsule path refuses overhangs and narrow tops. Jump settings, buffer, momentum, peak, landing state and climb endpoints and clock save with the walker; defaults and absent movement history leave existing saves and dumps unchanged for walkers that never fall more than 0.15 m. Ledge probes, their destination and the eased climb are built from the on-grid feet plus snapped local displacements, so a climb takes the same path relative to its start anywhere in the world.
* **Stability.** A first-person turn is a pure rotation, which the anchored canvas stabilizes exactly (section 8). A third-person orbit also moves the eye along a sphere around the pivot. The canvas removes the rotational part, and the eye's translation adds parallax, mostly on near geometry. Orbit paths measure it separately (8.5).

### 5.15 Characters and animation (`oxel-anim`, milestone M2)

Characters use humanoid or quadruped skinned bodies (9.6), smooth-shaded glTF meshes deformed on the GPU by a joint palette. Humanoid bodies are exported from MakeHuman (MPFB2) with about 50 bones; quadrupeds are generated by a Blender recipe with the required 26-bone rig. They render through the same pixel pipeline as everything else.

* **Animation state, not poses.** The simulation owns an `AnimState` per character: up to two clips (current and previous), each with its start tick and speed, and a crossfade with its own start tick and length in ticks. A switch starts a fresh fade from the current clip, and a fade in progress drops its older clip; a switch back to the clip the fade comes from, while it runs, instead reverses the fade from the weight it stands at, and that clip keeps its start tick (its phase), so a one-tick blip in a gait never shows a pose jump. It travels in the snapshot's `Instance.skinned`, with the body. The simulation never computes bones.
* **Sampling in the renderer.** After culling, the renderer samples each visible character's clips at the sample tick its animation LOD band gives (7.9), blends them by the crossfade, composes the bone hierarchy from the skeleton's rest pose, and uploads one joint palette per character for GPU skinning (four weights per vertex). The result depends only on the snapshot, so a frame renders identically on every run.
* **Grounded feet.** Games bake sole-marker and leg-reach geometry from their clips at build time with `oxel_anim::bake_sole_tracks`. The simulation interpolates those markers with the animation clocks, probes support beneath each foot, eases pelvis lowering (capped at 60 cm in body metres), and fades contact during the swing. It never reads future input or computes bones. Optional `Skinned.ground` carries the current compact contacts; absent correction is omitted from snapshots and dumps. After sampling and blending clips, the renderer solves the MPFB thigh/calf/foot chains with two-bone IK and aligns the feet to support normals, capped at 35 degrees. On a 20 degree slope at 1.4, 1.8 and 2.1 m, standing, walking and restarting keep planted soles within 3 cm and absolute bone motion within 15 cm per tick. Carried lights use the same pelvis offset; viewmodel arms omit grounding.
* **Stair contacts.** `Walker::probe_stair_ground` uses an exact build-time table of a stationary idle, a looping walk and every integer phase of their eight-tick crossfades. Unsupported clips or speeds return an infeasible result. Current requested travel drives a copied capsule; no later input is read. Over supported geometry, the solve covers both feet's complete next stance, with an additional cycle of geometry probes to measure any stance crossing its endpoint. A predicted loss of body support ends that future preparation; the current sample is always constructed and validated independently. Physics supplies conservative flat tread interiors; each stance keeps one support until lift. Unoccupied landings prefer the highest feasible neighbouring tread and retain certified preparation; a clip change discards only unoccupied preparation. A norm-preserving constrained solve limits planted sole error and correction motion to 29.5 mm, reserving 0.5 mm for reconstruction error. Its differential field is baked, never a posed knee evaluation. Only independently feasible current controls are published: pelvis lowering, fore/aft pelvis offset and authored-relative leg angles. Stair contacts explicitly select the baked leg plane even at zero angles; zero swing weight restores the authored leg. Saved history includes landing keys, occupied supports, warm controls, previous differential responses and an exact controller suffix invalidated by input, capsule, state or collision-epoch changes. Snapshots omit that forecast. The full hall script stands, walks, pauses at tick 240 and restarts at 300 at 1.4, 1.8 and 2.1 m: planted soles stay within 3 cm, every bone's correction changes by at most 3 cm per tick and absolute motion stays within 15 cm. The demo exposes this path through `--stairs 14|18|21`; ordinary slopes and procedural turns retain their conventional path. General grounding detail scheduling and hard execution budgets remain deferred.
* **Interrupted stair gaits.** Forecasts prepare for the other possible next input: a stop while walking, or return to the preserved walk during an interrupted stop fade. Exact fade geometry and the corresponding capsule rollout bound Euclidean sole-response travel. Until hypothetical lift, every planted sample must remain reachable on its occupied tread within elapsed ticks times 29.5 mm; the first subsequent landing may choose among probed treads. These speculative guards are excluded from independent nominal and current physical checks. A rejected stair forecast re-prepares contacts against the same occupied tread interiors. The usual additional 2 mm patch inset may be released during that stance, retaining a micrometre of reconstruction clearance; physical support and response guards remain 29.5 mm. Recovery flags clear at actual lift. A fresh demo walk first tries phase zero, then the remaining integer walk phases from the identical last applied history if complete preparation fails, selecting the first feasible preparation before the fade has weight. A reversal preserves the returning clip phase. Saved stair history records recovery flags and the tick of the last applied correction separately from speculative controls; rejected candidates never advance the applied response. Forecast failure alone never stops playback. The demo checks supported current rejection after recovery before publishing a snapshot. Continuation tests cover interruptions, recovery and re-entry.
* **Grounding transitions.** Conventional grounding uses per-foot support probes for every walker, the demo's scheduled residents and hostiles included: their contacts save with each character. Entering correction, changing gait clips, starting or leaving a procedural turn, and leaving Walking/Wading use a fixed eight-tick blend. A transition retains its initial published correction and authored markers, so the gait continues while the correction blends out; final blended sole positions are probed again against support, less the controller's skin clearance exactly as ordinary probes subtract it. The blend covers sole position, foot normal and foot yaw; contact weight and the reach floor are not part of it: weight follows the current support and swing, and pelvis lowering eases with character elevation but never drops below the current reach requirement. A 1 cm compression allowance covers baked reach uncertainty; on uneven support (a tilted or offset foot) a smooth allowance of up to 3 cm more applies during crossfades and turn preparation, and flat support pays the 1 cm alone. Tests bound the per-tick correction change at walk start and restart to its recorded maximum plus 2 mm at 1.4, 1.8 and 2.1 m. End effectors blend before IK; swing weights release terrain correction and foot tilt. Transition start contacts, elapsed ticks, clip and support mode save with the walker for identical continuation. Tests record correction-motion maxima; native-resolution playback is inspected for visible snapping. The experimental constrained contact planner and its detail policy are deferred; their captured inputs, precision audits and CPU reference remain as research evidence.
* **Turning in place.** A game requests a gameplay heading with `Walker::request_turn`. A grounded third-person walker with no movement input starts a procedural step pair when that heading is at least 45 degrees from the body. Camera orbit is independent of the turn. Each pair turns at most 90 degrees. The walker's positive `turn_ticks` setting gives the ticks per quarter turn and is captured when the turn starts. It defaults to 60 for existing walkers and saves. Each pair takes that duration multiplied by the fraction of a quarter turn it covers, rounded to the nearest tick, with a four-tick minimum capped at `turn_ticks`. Larger changes chain pairs, including a final remainder below the initial threshold. Each foot swings through one half of the pair, with eased position and yaw between world-space targets. Custom durations and pairs shortened by arc scaling ease body heading over the pair and seed the feet from the last published contacts. Shortened pairs scale added swing lift by their arc. Ordinary pairs that round to the default quarter-turn duration retain the original heading and contact timing. All durations use the existing terrain reach reserves and stance-lowering solve. The procedural steps pose the idle clip through grounding.
  Between simulation ticks, only the latest aim applies. Repeating the existing aim preserves the trajectory. During a pair or between chained pairs, a new aim less than 0.1 degrees from the current heading clears the turn and returns to ordinary grounding. A shortest arc that opposes the direction of the last simulated pair retargets that pair from the current heading, including at a boundary with a continuation pending. In the same direction, a request during a pair retargets if its aim lies inside the remaining arc. Aims at or beyond the endpoint, including same-direction requests at the boundary, queue an ordinary arc-scaled pair if another is needed. Once the final aim has been reached, a new turn requires at least 45 degrees. A retarget keeps the planted foot anchored and continues with the current swing foot, which at a boundary is the foot that just completed the second half of the pair. The extra swing lift is proportional to the retarget's arc, starting from the captured foot height within the terrain limits. The body eases heading to a stop from the previous tick's heading speed. A reversal starts with zero tangent, and a short arc may cap the initial tangent at three times its average speed to avoid overshoot. The retarget starts from the last published world contacts. Any pairs chained after it use captured world contacts as well. With captured contacts, foot trajectories supply position and yaw directly and the grounding transition still eases pelvis lowering. `Walker::is_turning()` stays true between chained pairs and becomes false on the tick the walker reaches the final requested heading. A cancelling aim clears it immediately, and movement, loss of support or first-person mode clears it on the cancellation tick. The procedural contact state may retain the final sample for that tick.
  When capturing the start of an anchored pair, compare the previous contact pose's body origin with the current body position. If they differ by more than 0.25 m at unit body scale, discard the previous pose and seed both feet from the authored soles. The limit scales with the body. At unit scale it exceeds two ticks of the default sprint's travel and leaves room for ground support correction. Using the body origin preserves contacts from the preceding gait, including at the end of a sprint. Gait speeds are in metres per second and don't scale with the body, so the limit holds only while one tick's travel stays well below it: bodies at about scale 0.4 or smaller on the default sprint, or gaits faster than about 15 m/s at unit scale, need a larger limit.
  A same-direction continuation carries the previous tick's heading speed where the next arc allows it. Below the default quarter-turn duration, a continuation that must start slower than its eased curve distributes the remaining angle across a rise in sampled speed and a fall toward rest. After an aim changes during a turn, the continuation limits the peak of this ramp to that of a nominal eased quarter turn where its arc and duration allow. The heading remains monotone and reaches the aim at the scheduled tick. Equal eased speed samples at the boundary preserve the ordinary curve. A continuation that needs a faster start caps its initial tangent at three times its average speed. A short remainder can therefore lose some speed at the boundary, even with the carry.
* **Jump clips.** `oxel anims` also emits non-looping humanoid take-off, rising, falling, landing and ledge-climb clips. `Walker::movement_clip` selects their phases and games map those phases to typed clip IDs through ordinary `AnimState` crossfades. Terrain contacts blend out over eight ticks while airborne or climbing and back in on landing. The demo uses Space and tests a recorded traversal over a gap and onto a ledge, with per-tick bone-motion bounds and software-rendered goldens (`make -C games/demo jump`).
* **Detail levels.** A body has three meshes (humanoid: about 12,000, 6,000 and 3,000 triangles; quadruped: about 6,000, 3,000 and 1,500 triangles, 7.9), chosen by projected size like any model.
* **Hits use the body's physics shapes.** Melee and other hit tests are casts against capsules attached to each character in `oxel-physics`, not against posed limbs, so they stay in the simulation and deterministic.
* **First person.** For humanoids, the viewmodel pass (7.7) draws the same body's arms, posed by the same sampler, with the camera's own field of view. The arms are an index subset computed once per body at load: the triangles whose vertices are mostly weighted to the arm chains (`clavicle_*`, `upperarm_*`, `lowerarm_*`, `hand_*` and the fingers). A carried light is held by a fixed hold pose on the right arm and fingers (`HOLD`): the arm from `upperarm_r` down is held in its parent's frame and `clavicle_r` rests, while the rest of the body (pelvis, spine, left arm, legs) plays its clip, so a world body keeps its whole gait. With `STEADY` as well, the arm's ancestors (pelvis, spine, root) rest too, so the hand stays still in the body's frame: the viewmodel arms, which must not bob, and the first-person body, whose shadow matches them.
* **Attached instances.** A snapshot's `attached` list hangs models from bones: each `Attached` names a skinned world instance of the same snapshot by key and one of its bones by name, and gives the model's position, rotation and scale in that bone's frame. The renderer places it with the palette it poses that body with, after the bodies are posed, so a held item follows the hand it is in. If the body isn't posed this frame (culled, faded out or missing) or has no such bone, the item isn't drawn.
* **Dressing at runtime.** `Skinned.garments` names the garments an instance wears as a `Garments` bitset (`Copy`, bit `i` is garment `i` of the body's sorted garment list, 9.6); `None` draws the body's own `outfit`, exactly as before. The renderer keeps each body's wardrobe (every part's triangles, tagged by the garments that delete them) and builds the dressing for a new set once, the first time an instance wears it: the garments' parts are added and skin faces in `skin~<garment>` groups of worn garments are left out, so skin never shows through. The viewmodel arms (7.7) come from the same dressing, so sleeves follow what the body wears. Held items need nothing new: the game turns an equipped item's `Held` into an `Attached` on the hand bone.

### 5.16 Hits, health and melee (`oxel-physics`, `oxel-core`; milestone M2)

These are building blocks for fighting. Every game uses them the same way: swords, arrows and creatures now, and guns later through the same ray casts. Game rules stay in the game: how much damage a hit does, weapons and factions.

* **Hit capsules.** A game gives each character an upright capsule with `Physics::set_hit_capsule(key, capsule, feet)`, usually its walker's body (`Character::place_hit_capsule`). It calls this every tick after moving the character, and `remove_hit_capsule` when the character dies or despawns. The capsules are their own collision group. The character controller, the camera's sphere cast and the overlap tests (5.9) see only the world, so a character never walks into its own capsule or anyone else's.
* **Hit queries.** `ray_cast` and `shape_cast` return the nearest hit; `ray_cast_all` and `shape_cast_all` return every hit, one per collider, where it first touches. A shape cast sweeps a sphere or a capsule (a `Probe`). Each takes a `HitFilter`: world, characters or both, and optionally one key to leave out, such as the caster. A `Hit` is a `Target` (`World` or `Character(EntityKey)`), the point on the surface, its outward normal and the distance travelled. Hits sort by distance, then target (the world first, then characters by key), then point, so ties come out the same on every run. A ray or shape that starts inside something hits it at distance 0.
* **Health and damage.** `Health { current, max }` is a component of whole numbers. Systems push `Damage` (a target, an optional source, an amount) into the game's `Damages`, and each is numbered in push order. Once a tick, after every system that deals damage, the game calls `Damages::apply`. It sorts the tick's damage by target key, then source (none first), then number, and applies it in that order. Each applied damage records a `Dealt` event (the health taken and left), and a target that reaches zero gets one `Died` event, naming the source of the damage that took the last of its health. Damage to a target with no health, or none left, is dropped without an event. The events last until the next apply and appear in the dump (5.11). So the order the game's systems ran in never changes who dies first.
* **Melee swings.** A `Swing` has a `SwingTiming` (start-up, active and recovery ticks) and a `SwingArc` in the attacker's frame (feet at the origin, facing -Z, turned by the heading): a pivot, start and end blade directions, a reach and a blade radius. The game steps it once a tick with the attacker's key, feet and heading, until it has finished. On each active tick the blade turns, at an even rate the short way round, through that tick's share of the arc. It sweeps from where it was at the last tick's end to where it is now, as flat slices no wider than 10 degrees (the blade segment from the pivot to its reach, thickened by its radius), so a swing too fast to touch a target at any tick's end still hits what it passes through. It touches characters' hit capsules only, never the attacker's own. A touch counts only when no world geometry lies between the pivot and the point hit. Each character is hit at most once per swing: `step` returns the new hits in sweep order, by key within a slice, each with its point and normal, and the swing records whom it hit. The game turns hits into damage.

* **Projectiles (M4).** `Projectile` holds world position, velocity, gravity scale, linear drag, ray or sphere radius, optional source, flight lifetime and a `Payload` (damage amount and opaque game tag). Each fixed tick damps velocity by `max(0, 1 - drag * dt)`, integrates constant gravity with `v * dt + a * dt² / 2`, and sweeps that displacement through both world and character hit queries, excluding the source. A `ProjectileHit` gives the projectile key, target, surface point and normal, impact speed and direction, and payload. `Projectile::step` exposes the hit for game-specific responses; `step_projectiles` supplies the default: ascending projectile key order, queue character damage through `Damages`, despawn character hits and expired flight, and retain world hits in `Stuck` with their position and orientation. Stuck projectiles do not age. Damage application retains its target/source/sequence ordering above, so projectile key breaks ties within a source. Games render ordinary model instances at the projectile position and orientation (-Z forward); no renderer path is needed. `dump_projectiles` registers the component in dumps, and `oxel_physics::register` registers it for saves.
* **Draw and release (M4).** `Draw` counts held ticks up to full draw, with a linear speed curve from minimum on a one-tick tap to maximum at full draw. `cancel` clears it. `release` accepts the game's origin, aim quaternion and local hand or eye offset, returns world position and velocity and clears the draw. A game can derive the aim from a camera or heading and pitch. The demo holds B to draw; `ranged.input.ron` fires into a partition and a dummy with health, with flight and impact goldens and save replay checks.

### 5.16.1 Hostile behaviour (`oxel-core`, `oxel-nav`; milestone M4)

Characters may register several ordered upright hit capsules with `Physics::set_hit_capsules`; the single-capsule setter replaces the list with one shape. Replacing, shrinking and removing update every shape. A query excluding a key excludes all its shapes; swings still hit each entity only once. Hit geometry is derived from saved character state before combat queries, including after loading.

The demo's separate creature encounter (`creature.input.ron`) uses the same hostile state machine, creature-envelope navigation and shared `Swing`/`Damages` path. Three ordered capsules cover the long body and head. Game stats set health, reach, damage, speeds and retreat threshold. The lunge starts its active window at the immutable animation's single `strike` event (9.6), with three active ticks and recovery through the end of the clip. Animation time zero and swing elapsed zero start on the same simulation tick; step increments the swing counter before querying, so startup equals the event tick. The game holds the attack heading throughout the lunge. There is no simulation forward displacement from the clip. Walker, animation, hostile memory, health, route, swing timing and hit history persist through chase, mid-lunge and flee saves.

`oxel_core::hostile` supplies a small explicit state machine. Games author a RON `Kind` per behaviour, with sight range and half-angle in degrees, hearing radius, perception cadence and memory lifetime in ticks, equipped melee and ranged distances, cooldown, per-target melee limit, retreat health fraction, retreat distance and home leash. `Kind::parse` labels errors with the source file and RON syntax locations; games validate these assets in their build scripts.

`Hostile::perceive` samples on `tick % cadence == key % cadence`, checking the cone and a game-supplied world ray cast for sight. Games retain timestamped `Noise` events for a full cadence; loudness scales the hearing radius. Seeing identifies a target; hearing remembers a point to investigate. The newest audible noise wins, then the nearest. Memory expires at its configured tick even between perception checks. Games provide only living candidate targets.

`think` yields a movement destination and optional melee or ranged attack. Its states are Idle, Alert, Chase, Attack, Flee, Home and Dead; each change records a tick and state for dumps. Sight is required to attack; knowledge alone drives pursuit. Low health retreats away from the last known position. Expired memory or the home leash returns the character home. Games step in stable key order, seed `MeleeSlots` with ongoing swings through recovery, and share the reservations for that tick. Cooldowns give other attackers a chance while a weapon recovers. No random choices are needed by this machine.

`oxel_nav::npc::move_to` executes destinations through the existing routine follower, reusing its complete paths, avoidance, capsules, gait selection and animation phases. Games execute attacks through `Swing` and `Projectile`, apply damage and register `hostile::register` for saves. Kinds, memory, cooldowns, transitions and navigation progress persist exactly. The demo encounter is opt-in with N in the village, leaving ordinary tours unchanged.

### 5.17 Water, swimming and diving (`oxel-core`, `oxel-physics`; milestone M4)

* **Water bodies** are simulation data in `oxel_core::water`: a `Water` holds `WaterBody` values, each a `Pool` (a flat surface height over an `Area` in xz, a rectangle or a polygon: lakes and the sea) or a `River` course (`RiverPoint` positions and half-widths in downstream order, with a horizontal current speed in m/s). Tangent-continuous joins define the centreline, widths ease along the course, and heights are clamped downhill and interpolated by arc length. At a tight bend where the inside bank crosses itself in plan view, the intervening inside-bank vertices collapse to a shared vertex at the crossing. Its height is fitted to the triangle fan and clamped between the heights interpolated on the incoming and outgoing edges at that crossing. The remaining bank vertices retain their arc-length heights. `depth_at(point)` is how far below the surface a point is (0 when dry), `current_at(point)` follows the local course tangent, and `at(point)` returns both with the surface height. Where bodies overlap, the highest surface wins, then the body added first. Queries intersect the same ribbon triangles the renderer draws. Water has no bottom of its own: the ground is the physics world's. Terrain fills these from its generator; tests place them by hand.
* **Swimmer.** `oxel_physics::Swimmer` wraps a `Walker` (5.13) with its water state: `mode` (`WaterMode`: `Walking`, `Wading`, `Swimming`, `Diving`), its velocity through the water, `speed` (that velocity's length), `breath`, whether the eyes are under, and drowning. Games pick clips from the mode, the speed and the walker's gait. A game calls `Swimmer::step(physics, water, stroke, gaits, swims, turn)` once a tick with a `Stroke`: the `Stride` plus ascend, descend and dive, which the game maps from its actions (5.4). Out of water it is exactly `Walker::step`; a game without water keeps using `Walker`, and its dumps don't change.
* **Modes** follow the depth of the feet, with a hysteresis band (`Swims::band`, default 0.1 m) so bobbing at a threshold doesn't flicker. Wading starts past `wade` (0.5 m) and slows the gait to `wade_scale` (60%); swimming starts past `swim` (1.25 m). A swimmer floats with its feet at `float` (1.45 m, the eyes out of the water) under buoyancy, moves horizontally at a speed per gait (0.8, 1.4, 2.2 m/s), and doesn't jump. It leaves swimming only standing on the bottom shallower than `swim - band`. Dive input, descend, or swimming forward while looking more than `dive_pitch` down dives, with a downward kick; a diver moves along the look, ascends and descends at `rise`, and sinks at `sink` when idle (neutral buoyancy otherwise). A rising diver above `float - band` swims at the surface again. Velocity eases toward what the input asks at the `drag` rate, and currents carry swimmers and divers, so holding still in a river drifts at the current and swimming upstream drifts at the current less the stroke. A swimmer or wader pushing into a ledge climbs out when its top is no more than `exit` (0.35 m) above the surface. The cameras work under water unchanged.
* **Breath** drains a second per second while the eyes are under water and refills at `refill` per second out of it, up to `Swims::breath` (30 s). With none left under water, `drown_damage` (10) is owed every `drown_every` ticks (60); `Swimmer::drown(key, damages)` pushes it into `Damages` (5.16) with no source, before `Damages::apply`. The game registers `Swimmer` as a component, so the mode, breath and drowning appear in its dumps (5.11). Every number is a field of `Swims`, the game's tuning, with these defaults.
* **Rendering (M3, M5 waves).** Games send resident bodies through `Snapshot::water` (5.7). Both runners consume it on every frame, including the first frame after a load. `Renderer::set_water` also accepts these bodies for exact pool triangles and sloped river ribbons. A terrain field can provide generated draw bodies and looks independently of residency. `WaterScene::looks` assigns optical and wave settings by body index. The default optics are linear RGB scattering [0.004, 0.018, 0.028], absorption per metre [0.48, 0.095, 0.045], foam depth 0.3 m and strength 0.8. Generated oceans, lakes and rivers have separate wave defaults. Authored bodies may opt in to any profile. The CPU wave function takes surface coordinates, fractional simulation tick, horizontal eye distance and current speed. Rivers use the shared ribbon's arc-length and across-course coordinates. The renderer evaluates the same profile in f32 and samples it on the draw mesh (7.11). Swimming, buoyancy and breath query the base pool or sloped ribbon. The renderer uses the displaced mesh to determine the medium at the near plane and the side of a visible water fragment, per canvas pixel.

#### Fishing

`oxel_core::fishing::FishingLine` is a saved component with casting, waiting,
bite, reeling and done phases. Games supply a seed, a stable `WaterBodyId`, a runtime
`CatchTable` of item IDs and weights, and `Timing`: cast range, allowed movement,
casting and reeling durations, inclusive minimum/maximum bite wait and window
length, all in fixed ticks. Construction validates finite distances, positive
durations, ordered waits, known items and a nonzero nonoverflowing weight total.
`Water::cast_surface` probes downward from an above-target point, selecting the
highest surface at or below it, then the first body on ties. Games map its
resident index to stable identity; identities must persist across residency changes.
Range uses the distance from the character to the landing surface.

The cast-local RNG forks from the supplied seed by stable body identity. Landing
occurs after the casting duration; the bite tick adds a seeded inclusive wait.
Each `tick` advances once before applying reaction input. The window is
`[bite_tick, bite_tick + window)`. Early or late input loses the catch; input
inside selects a weighted item and starts the fixed reeling duration. Moving
farther than the allowed distance from the start, or cancellation in any active
phase, ends without delivery. Reeling delivers one item through `ItemLog::pick_up`
once and returns any remainder for the game to retain or drop, including a full
inventory. Failed delivery leaves the line, inventory and events unchanged.

The component retains tuning, table, RNG, selected catch and elapsed timing;
`fishing::register` and `fishing::dump` support exact continuation in every phase.
Games extract active `Bobber` values into `Snapshot::bobbers`; the renderer draws
an opaque red bobber (yellow during a bite) and a straight line through the world
pass. The isolated demo sea-jetty script and golden exercise this boundary.

### 5.18 Items, inventories and equipment (`oxel-core`; milestone M4)

The engine provides containers and rules; each game defines its own items, and the engine never names one. Containers live in `oxel_core::items` and crafting in `oxel_core::crafting`, in ordered `Vec`s and `BTreeMap`s. Inventory transactions are pure functions of the state and their inputs, return an `ItemError` on failure, and change nothing when they fail. Timed crafting also retains progress and pending refunds as described below.

* **Item table.** `ItemTable<K>` maps an `ItemId(u32)` to an `ItemDef<K>`: `max_stack` (at least 1), `weight` per item (a whole number in the game's unit; 0 is weightless), `slots` (the names of the equipment slots that accept it) and a game-defined `kind: K`, plus optional looks: `garments` (garment names it puts on the body when equipped) and `held` (a `Held`: model, bone and the pose in that bone's frame). `Equipment::garments(table, body_garments)` gives the worn `Garments` and `Equipment::held(table)` the held models, in slot order, for the game's snapshot (5.15). It is a plain serde struct the game builds from its own data (a later asset format can fill it); `ItemTable::new` rejects duplicate IDs and a `max_stack` of 0.
* **Stacks.** A `Stack<D>` is an item, a count and optional per-stack data `D` the game defines (durability, a unique ID), serde-able for saves. Stacks merge only when item and data are equal.
* **Inventory.** `Inventory<D>` is ordered slots, a fixed number (empty slots keep their place) or unbounded (no empty slots: it grows and shrinks), with an optional weight limit. `add` merges into matching stacks in slot order, then fills empty slots in order (or appends, if unbounded), up to max stack and the weight limit, and returns what didn't fit. `remove(item, count)` takes from the first stacks onward and fails with `NotEnough` if fewer are held. `take` empties part of one slot; `move_to` moves all or part of a slot to another inventory, and what doesn't fit stays; `move_within` moves a slot onto another (into an empty slot, merging into a matching stack with room, or swapping the two stacks, a full matching stack included); `count` saturates at `u32::MAX`; `split` moves part of a stack to the first empty slot. `sort` orders stacks by a game key, stably, with a fixed inventory's empty slots last.
* **Equipment.** `Equipment<D>` is named slots in the order the game declares them (head, body, main hand), one item each. `equip(table, slot, inventory, from)` checks the item's definition lists the slot (else `NotAccepted`) and moves one item into it. An item already there swaps back into the inventory: into the slot the new one left when that emptied, otherwise added as usual; if it doesn't fit (slots or weight) the call fails with `NoRoom`. `unequip` moves it back the same way. Equipped items don't count toward the inventory's weight.
* **Events.** `ItemLog::pick_up` adds a stack to an entity's inventory and records a `PickedUp` event with what went in; `drop_from` takes from a slot, records `Dropped`, and hands the stack back for the game to place in the world. The game clears the log once a tick.
* **Dump.** The game registers `Inventory<D>` and `Equipment<D>` as components; `log.dump::<D>(sim, out)` adds them as `"Inventory"` and `"Equipment"` for every entity, in key order, and the log as the resource `"items"` (5.11).

* **Crafting.** `oxel_asset::craft` recipes live under `assets/recipe`, with ordered named input and output quantities, an optional game-defined station kind and a duration in ticks (zero for instant). `build::compile_with_recipes` validates against game item and station catalogs and generates typed recipe IDs in file-name order. Unknown names, zero counts, duplicate inputs, empty quantity lists and equal input/output totals are errors with file, line, column and field. Games resolve names through their own item table into `oxel_core::crafting::Recipe`; recipes and balance stay in the game. `craft` stages the complete transaction, counting capacity after inputs are removed, and commits only when all outputs fit. Station, missing input, slot or weight failures leave the inventory unchanged. `CraftLog` records only committed output transactions.
* **Timed crafting.** `Crafting<D>` holds a recipe snapshot, elapsed ticks and exact removed input stacks, preserving per-stack data. Station permission is checked at start. Completion that no longer fits commits no output and switches to a pending refund, as does cancellation. An explicit `refund` returns as much as fits and retains every leftover until the game retries; work cannot start while a refund remains. `crafting::register::<D>` registers progress for saves; `CraftLog::dump::<D>` writes progress components and the ordered `crafting` event resource. The game saves the log as a resource when needed and clears it each tick.

#### Resource gathering

Resource kinds in `assets/gather` define weighted item/count alternatives, interaction
range, tick duration, charges and respawn hours. Build validation resolves item names,
rejects empty yields, zero or overflowing weights, invalid count ranges and non-finite
or non-positive tuning, and emits typed IDs in filename order. Hidden files are
ignored; invalid files report source locations together. Recipe and gather accessors
are generated only when their asset directories exist.

`oxel_core::gather::ResourceNode` saves its stable kind/cell key, position, tuning,
seed, lifetime harvest counter, remaining charges, depletion hour, observed clock
high-water mark and active harvester with elapsed ticks. Start requires range and
an available charge. Each tick checks range; moving away or cancellation yields
nothing. Completion selects one weighted entry and inclusive count from the node
seed and harvest counter, without global RNG. It delivers through `ItemLog::pick_up`,
consumes one charge and returns any remainder for the game to retain or drop,
including when nothing fits. Failed delivery changes no inventory, node or events.

The game supplies cumulative hours, never solar hours modulo 24. Backward jumps
cannot lower a node's observed time or undo regrowth. Charges regrow at depletion
time plus respawn hours; the lifetime counter remains. Games retain a saved
`NodeStore` keyed by stable identity across chunk unloads and catch up regrowth
on reload. Components and the ordered store support exact saves and dumps.

`oxel_terrain::scatter` samples simulation-owned terrain for per-kind biome
probabilities, avoiding water and slopes below the game's minimum upward normal.
Its 8 m cells belong to half-open 64 m chunks by floor division, including negative
coordinates; jitter stays within each cell. Kind and global cell coordinates form
the stable key, and the world seed plus key fixes placement and harvest seed.
Output is ordered by kind, z, x, independent of chunk load order and renderer foliage.
The isolated demo script exercises two kinds near the village, depletion, a
mid-harvest load and regrowth after advancing its cumulative game clock.

### 5.19 Terrain (`oxel-terrain`; milestone M3)

* **Generation:** a recipe (RON) and its seed make a `World`: a global height grid with drainage, lakes, rivers, sea, climate and biomes, bit-identical across runs, machines and thread counts, cached on disk by recipe (`docs/terrain.md`). `World::chunk(cx, cz)` samples one 64 m chunk column: 65 x 65 heights, normals, surface masks, road masks and water, edges included.
* **Foliage:** `World::foliage(cx, cz)` scatters tree, shrub and grass layers on separate jittered cell lattices within half-open 64 m columns. Biome and moisture set density; fine ground samples reject water, steep faces, roads and settlement pads. Candidate hashes depend only on the recipe seed, layer and global cell coordinate. Games map placements to their own typed model IDs through `TerrainField::foliage`, empty by default; the terrain workers build columns once for the renderer, which retains nearby columns and evicts them on movement, independently of simulation residency. Windowed frames request columns asynchronously; headless frames wait for their wanted columns. Simulation terrain chunks do not compute or retain unused foliage placements.
* **Settlements and platforms:** a recipe declares settlement kinds (target size, max slope, elevation range, water preference) and counts, with optional hand-pinned sites (each may cut a level terrace of a given radius into the ground). A pin whose footprint, blend or terrace covers sea, lake or river makes `World::try_generate` fail with `TerrainError::BadPin`. Placement scores candidate cells by footprint flatness, elevation, and proximity to coast or fresh water, keeping sites spaced apart. Procedural sites stay on dry land connected to the pinned ones. Each placed site gets a footprint polygon and a platform plane fit by least squares to the dry ground (its slope capped at half the kind's limit), blended into the terrain over a margin wide enough that no step exceeds a walker's (0.15 m). The platforms and their blends are applied in the chunk height function itself, which every consumer (rendering, collision, water, `World::height_at`, road profiles) reads, so they all agree.
* **Building placement:** `Site::platform_frame` returns an origin inside the footprint on the fitted platform plane and a rotation from local +Y onto the platform normal. `BuildingPose::on_platform` composes this frame with the building's snapped yaw. Drawing, physics and navigation share this rigid transform, so floor vertices lie flush with the plane, including on graded platforms. The game chooses building positions and keeps their full footprints inside the platform.
* **Road network:** a connected graph joins all sites via Kruskal's minimum spanning tree with extra loop edges. Routes are found by A* over the global grid (48 moves, so a road can hold a grade across a steep face; a step steeper than the planned grade is prohibitively costly, so the route itself supplies the grade and switches back up steep ground; cliffs and the sea forbidden; every river step charged, so rivers are crossed only where narrow enough to bridge). Paths are simplified and smoothed with Catmull-Rom splines, and vertical profiles are held to the recipe's maximum grade, with the bed within the recipe's `max_cut_m` (default 3 m) of the natural ground outside bridges and pads and at least 0.5 m above any water. `oxel_terrain::switchbacks` finds a road's switchbacks (a heading change of 120° or more over 30 m of arc either side, climbing 15 m within 100 m). Road beds cut and fill into the terrain with banked shoulders, damping high-frequency detail noise across the bed. Each chunk sample receives two road mask channels: `[road_bed, verge]` (`[u8; 2]`) for material blending. Every river crossing is a `Bridge` span (endpoints, deck height, the road points it carries) for deck geometry. `World::try_generate` fails with `TerrainError::Unreachable` when a pinned site cannot be reached by road.
* **Streaming:** `TerrainSource` is the `ChunkSource` of `TerrainChunk`s: the chunk's samples, road masks, sites, roads, bridges, its sea and lake water as `Pool` rectangles (each wet sample owns the square of one spacing around it, merged into rectangles, in row order) and the whole river courses whose water reaches it, with stable upstream cell ids. It takes a shared `Arc<World>`, or a recipe it generates on the loader thread when the first chunk is loaded. Terrain chunks are columns: coordinates with `y = 0`; others are an error.
* **Rendering:** `Renderer::set_terrain` takes a `Terrain`: a `TerrainField` that samples heights, normals, ten material weights (grass, forest floor, dirt, rock, scree, sand, snow, road, ash, lava) and water on any square grid, the map set of each material, and a view distance. `oxel_app::WorldField` is the field of a `World` (its fine samples, the surface and road masks mapped to the ten weights). The renderer draws it as described in 7.11; the simulation never sees it.
* **A game's terrain:** a game declares its terrain to the runner with `Client::terrain`, a `TerrainFn` (`fn(&TerrainEnv) -> anyhow::Result<Terrain>`). The runner calls it once per run, before the simulation starts, with a `TerrainEnv`: the grid cache directory for `World::load_or_generate` (`$XDG_CACHE_HOME/<game>/terrain`, else `~/.cache/<game>/terrain`) and a thread count. The hook builds or loads the game's `World` once per process into an `Arc<World>` the game keeps (for example in a `OnceLock`), and returns a `WorldField` over that same `Arc`; the game's `TerrainSource` and its own state take clones of it, so the simulation and the renderer share one world and it is never generated twice. Headless, the runner calls the hook on the main thread and waits; in a window, on its own thread, while the event loop keeps running and draws a loading frame (a plain frame and a label) until it returns, then calls `Renderer::set_terrain` and starts the session. A hook's error ends the run.
* **Each tick** the game, whose physics is `Physics::with_floating_origin()`, requires the terrain set around its characters (5.5), moves the physics origin with `Physics::follow`, syncs the heightfield colliders with `Physics::sync_terrain` (5.9) and rebuilds its `Water` with `oxel_terrain::stream::water(view, coords)`: every resident chunk's pools in ascending chunk order, then each river course once, by ascending id, so the same chunks give the same bodies whatever order they loaded in. Walkers on the ground and swimmers in the generated lakes and sea follow from 5.13 and 5.17.

### 5.20 Save and load (`oxel-core`, `oxel-app`; milestone M4)

A game can save its whole simulation state at any tick to a file and load it back, continuing bit-identically (matching state dumps and screenshots from that tick onwards).

* **Weather persistence.** Saves retain the whole weather process, rather than only visible conditions, so loading mid-transition resumes the same future transitions and independent random stream. Older format-1 saves without weather initialize that stream from their saved seed. The last applied weather control is retained to resume controlled transitions exactly; the game derives its requested mode from its own saved state.
* **Format and header.** A save is a RON file with a versioned header read before the rest: format version (`FORMAT = 1`), the game's ID and the game's data version. It holds the tick, the root RNG, the key allocator (`next_key`), required chunk coordinates, entities grouped by archetype in world iteration order, registered components, and the game's own state (`GameState`). An optional `render` section carries the renderer's frame-to-frame state (8.8); the simulation never reads it.
* **Header validation and errors.** The header is checked before parsing entities. Loading fails with clear errors when the format is newer or older than supported (`NewerFormat`, `OlderFormat`), the game ID doesn't match (`WrongGame`), the game data version is newer (`NewerVersion`), older game data has no migration (`NoMigration`), or the file is truncated, corrupt or names an unregistered component.
* **Component registry.** Components are registered explicitly in `Registry` (no reflection or macros): `Registry::engine()` registers `Health` and `AnimState`; `oxel_physics::register` registers `Character`, `Walker`, `Swimmer`, `Swing` and `Projectile`; `oxel_core::door::register` and `interior::register` register `Door` and `InteriorSpace` (5.22); games register their own with `registry.component::<T>("Name")`, or `component_as::<T, S>("Name", to, from)` for components whose dump representation differs from their saved form (such as `Prop`); `from` returns an error for saved data that doesn't fit (an unknown model name), and the load fails naming the component instead of panicking.
* **Game state and physics rebuild.** Games declare `Game::SAVES`, `Game::components`, `Game::save` and `Game::load`: `save` puts named values into `GameState`, and `load` restores them and rebuilds transient state (such as static colliders in `Physics` and character hit capsules) from saved components. The camera rig's view isn't saved, and the game restores it from its saved camera with `set_view`. Entities spawn in archetype order, preserving deterministic query iteration.
* **Atomic write.** `save::write_atomic(path, text)` writes to a temporary file in the same directory, flushes to disk and renames over the target, so a failed write leaves any previous save intact.
* **Windowed saves.** In `play`, saves are the game's data under `$XDG_DATA_HOME/<game>/saves/` (`~/.local/share/<game>/saves/` when it is unset or relative), one `<slot>.ron` per slot, written with `save::write_atomic`; headless runs take explicit paths. F5 writes `quicksave`, F9 loads it into the running session, and autosaves go every N minutes of play (counted in ticks) to `autosave_1` to `autosave_3` in turn, serialized on the frame and written on a thread. A load replaces the running simulation, drops time not yet run and lets go of held input, then resumes the renderer from the render section (8.8), so play continues from the saved tick exactly as the saving run did. An optional `meta` section (`SaveMeta`: wall-clock save time and the game's label) dates the save for lists; the simulation never reads it. `save::summary` reads header, tick and meta without building entities; `SaveManager` lists a directory newest first with formatted dates and play times, and deletes slots. The save menu (F6, on the text and UI layer of 5.10) lists them and loads, deletes or saves.
* **Measurements.** Measured on 5,000 entities with a key, a 5-field body, `Health` and `AnimState`, release build: file size ~1.55 MB, write time ~55 ms, load time ~156 ms. RON text is compact and fast enough for several thousand entities without requiring a binary format.

### 5.21 Audio (`oxel-audio`, `oxel-app`; milestone M4)

Sound is mixed in pure Rust and driven by the simulation's snapshots; nothing flows back. The same calls render the same bits, so headless runs and tests check audio exactly, as they check dumps.

* **Format.** The mixer renders 48 kHz interleaved stereo `f32`, 800 frames per 60 Hz tick. Sounds are mono `f32` at any rate up to 192 kHz, held in a `SoundBank` and named by `SoundId` (index in the order added).
* **Sound recipes.** A sound is authored as text: a RON `Synth` recipe of layers (a sine with an optional exponential glide, or seeded white noise), each with a linear attack, hold and release envelope, a gain and optional one-pole low- and high-pass filters. Loops crossfade their tail into their start (`loop_fade`) so the seam doesn't click. Unknown fields, empty recipes, frequencies at or over Nyquist and lengths over 60 s are errors.
* **Voices.** `Mixer::play(Play { sound, bus, pos, volume, pitch, looping })` starts a voice; voices play in start order. Playback position is 32.32 fixed point, advanced by `rate / 48000 * pitch` per frame and linearly interpolated, which resamples and pitches in one step (pitch 1/16 to 16, volume 0 to 16). Up to 64 voices play; one more replaces the oldest one-shot, and if every voice is a loop the play fails. `stop` fades a voice out over 5 ms.
* **Space.** A listener (the camera's position, yaw and pitch) hears a sound at `pos` with amplitude `reference / max(distance, reference)` (intensity falls with the inverse square; `reference` 1 m), fading to silence over the last fifth of `max` (80 m). Panning is equal-power on the direction's component along the listener's right (`1/sqrt(2)` per ear in front, 1 and 0 hard to a side), and a sound straight behind loses 30% (head shadow). A voice without `pos` (ambience, music) plays centred at `1/sqrt(2)` per ear. Each block, a voice's gains move linearly from where the last block left them to the new ones, so moving sounds and turning heads pan without steps.
* **Buses.** `Sfx`, `Ambient` and `Music`, each with a gain, under a master gain (0 to 4).
* **Simulation events.** The simulation emits `SoundEvent { sound, pos: Option<DVec3>, volume, pitch }` in its snapshot (`oxel_core::SoundId` indexes the game's bank). `Snapshot::sounds` holds the one-shots started this tick (footsteps, swings, splashes), played on `Sfx`; `Snapshot::ambience` lists the loops that should be playing now, at most one per sound, played on `Ambient`: the runner (`oxel_app::Sounder`) starts a loop when its sound appears, moves it with its `pos`, and stops it when the sound is no longer listed, so a loaded save resumes its ambience with nothing saved for it. After each tick the runner hears the snapshot from its camera and mixes one tick of frames. The game gives its bank through `Client::sounds`. The simulation never reads audio state, and dumps don't include it.
* **Headless.** `headless --audio` mixes every tick it steps into `audio.wav` and writes the frame count and checksum to `run.txt`; the run's dumps are the same with and without it.
* **Outputs.** Mixed blocks go to an `Output`: `MemoryOutput` keeps them (headless runs and tests; `wav::write` saves 32-bit float WAV), `NullOutput` drops them and logs once that play is silent. Windowed play uses the null output until a sound device backend is chosen: cpal (and kira through it) needs ALSA development headers at build time, and a hand-written `dlopen` binding needs `unsafe`; the backend is decided by the owner, behind this trait.
* **Tests.** Spatial gains and resampling are checked against values worked out by hand; a scene using every feature, rendered tick by tick, is pinned bit for bit by its first samples and a checksum over the whole buffer (FNV-1a over the sample bits). The demo's scripted walk, swing and wade (`sounds.input.ron`) checks each sound kind in its snapshots, and its mix is pinned by checksum, in-process and through `headless --audio` twice.

### 5.22 Doors and interiors (`oxel-core`, `oxel-physics`, `oxel-nav`; milestone M4)

Doors open and close a doorway for walking, pathfinding and saves alike; interiors give a room its own light and air, changing smoothly across its doorways.

Scheduled residents can open permitted doors through the saved approach, wait and optional close-behind sequence in 5.14. Discovery overrides link passability only for its query; entering a crossing requires Open. If the leaf closes after entry, the resident continues toward the exit under capsule collision protection and requests reopening when permitted, without reversing Opening. Before entering the swing she instead resumes her safe approach and opening wait.

* **Door.** `oxel_core::Door` is a component: a `Hinge` (foot of the hinge line, closed heading `yaw` and full `swing`, both in degrees; a positive swing moves the free edge toward the closed leaf's -Z side), the leaf's width, height and thickness, a `DoorState` (`Closed`, `Opening`, `Open`, `Closing`), how far open `open` (0 to 1), `swing_speed` (degrees per second, default 180), an optional `auto_close` wait in ticks, and the ticks it has stood open. The leaf's angle is `swing` times `open` eased by a smoothstep, so it starts and stops gently and never turns more than twice its average step in a tick. `toggle` starts it opening or closing from wherever it is, reversing mid-swing; `stepped`/`step` advance it a tick and stop exactly at either end. `door::nearest(sim, point, range)` picks the door an interaction toggles: the nearest doorway middle within `range` metres horizontally, the lowest key on a tie. The game decides who may toggle (locks and keys are the game's).
* **Physics.** `Physics::set_door(key, &door)` places the leaf as a box collider in the world's collision groups, so a closed or half-open leaf stops characters like a wall; `step_door(key, &mut door, characters)` steps the door unless its leaf would then cut into one of the given capsules (grown by `DOOR_CLEARANCE`, 2 cm), in which case it holds where it is and tries again next tick. `remove_door` drops it. Games step doors in key order before the physics step; `load` rebuilds each leaf from the saved `Door`.
* **Navigation.** An off-mesh link made by `OffMeshLink::through_door(&door, id)` spans the doorway from one side to the other; `NavMesh::sync_door(index, &door)` enables it only while the door is `Open` (`set_link_enabled`), and the planner skips disabled links, so paths through a closed or swinging door are refused and an open one carries them.
* **Interiors.** `InteriorSpace` is a component: a name, the box of the room (the inside of its walls), its `Doorway`s (an optional `door`, the key of the `Door` that closes it; threshold middle on the floor, inward unit vector, half width, height), a `blend` distance and an `EnvironmentOverride`: indoor ambient, optional indoor fog (`IndoorFog`: colour, start, end), and `exposure`, a scale on the light seen inside. A room never has a sky: inside, `Environment::sky` is `None`, so sun, moon and sky light are off and the renderer exposes for the room's lamps. `InteriorSpace::weight(p)` is 1 inside the box and 0 outside, except across a doorway, where it eases by a smoothstep from 0 at `blend` outside the threshold through 0.5 on it to 1 at `blend` inside, and back to the box's value beside the opening; this is the doorway fully open. `Indoors::at(sim, p)` finds the interior with the greatest door-aware weight at `p`: across a doorway with a door, the band's departure from the box's value is scaled by the door's `open` eased by a smoothstep, so a closed door gives exactly 0 outside the box and 1 inside, a fully open one gives the band above, and each tick's weight step is bounded by the eased step of the door. A doorway without a door keeps the band, and one whose door entity is missing counts as closed. Where doorway bands overlap, the first doorway's band counts, mixed in by its door's eased openness over what the later bands give, so a closing door's band fades out continuously through the tick it shuts and a closed doorway cannot hide an overlapping open one; `Indoors::environment(&outdoor)` mixes the outdoor environment toward the room's continuously across the band: over the outer half the ambient moves linearly to the room's; over the inner half (eased) the sky's `Sky::daylight` falls from 1 to 0 and the fog moves to the room's (colour linearly, distances by their reciprocals, from 10 km off where only one side has fog); the sky is dropped only at weight 1, where its daylight is already 0. The renderer scales the sky's view, sky light, sun, moon and stars by `daylight` and moves its exposure geometrically from the sky's to the client's `Look`'s, so the change of exposure source has no step; at daylight 1 its output is unchanged. `Indoors::light()` is the matching scale for the game's point lights. The snapshot has no exposure field, so the override's `exposure` scales the ambient, fog colour and lamps instead. The game evaluates the mix at the camera every tick and puts it in its snapshot; the renderer sees an ordinary `Environment`.
* **Saves and dumps.** `door::register` and `interior::register` add `Door` and `InteriorSpace` to a save registry, so a door saved mid-swing loads with the same state and angle bit for bit. Games dump both components and their player's `Indoors` (interior and weight). A doorway's door link is saved with it; the door's openness comes from the saved `Door`, so nothing else is saved for it.
* **Demo.** The demo's village (chunk (32, 0, 0), `Visit`, G) is a stone cottage on a green with a 24-minute day starting in the afternoon (5.14), with an operable front door (`Use`, E, within 1.6 m), linked to its doorway so the room's light and air stay inside while it is shut, and a hearth- and lamp-lit room inside whose fog reads, from inside, as daylight glare through the doorway.
* **Tests.** Unit tests check the eased swing, reversal, auto-close and nearest-door choice; a leaf held back by a character in its way; a navmesh path refused through a closed door and found through an open one; the doorway weight's continuity, a linked door that seals its doorway closed and eases the band as it opens, and the environment mix. A toy game saves a half-open door and continues identically after loading. The demo checks that a closed door stops the player from either side, that Use swings it open smoothly and lets her in, that indoors has no sky and the room's ambient, and that a save with the door half open loads and runs on identically; `village.input.ron` renders the door and room against goldens and loads a mid-swing save into the same frames.

### 5.14 Scheduled NPCs and deferred systems

Door approaches use the final projected waypoint as their arrival target. An interrupted crossing resumes opening outside the swing or continues to the exit when already inside (5.22). Close-behind waiting uses the ordinary timeout, then drops only the closing operation for either fallback, retaining the activity destination: successful traversal must not be undone by an occupied swing region.

Quest and dialogue assets use `oxel_asset::story`: RON quests under `assets/quest`, conversations under `assets/dialogue`, and a `story-catalog.ron` of stable NPC keys and, unless the game passes its item table's names to `build::compile_with_items`, item names. Build compilation checks identifiers, stage and branch references, prerequisites, effects, stages naming themselves as `next`, unreachable dialogue nodes and cycles without exits; every error names its file, line, column and field, and graph errors name the offending node (and a cycle's nodes). The generated `assets::story()` parses the story once per process and hands out a shared reference. `QuestManager` retains stage objective counts, lifecycle status (active, completed, failed), journal entries, flags, the game's counts of story items, queued item grants and ordered combat requests; games supply recorded world events, write their inventory counts, and drain `GiveItem` grants into the receiving inventory (5.18) with `deliver`, which keeps whatever doesn't fit queued in order. `FailQuest` fails a quest; completed and failed quests are terminal, and a `SetQuestStage` reaching one changes nothing rather than failing the tick. `DialogueRunner` retains the conversation and node, filters responses by prerequisites and applies effects atomically on selection. Both serialize through the existing save and dump APIs. The demo registers a story component on first conversation (`Talk`, J), displays its dialogue and journal through the UI callback, picks the first, second or third available response with K, L or J (J closes a conversation whose node has fewer than three), puts given items in the player's pack, and offers a refusal that fails its quest.

Daily NPC routines use `oxel_core::Schedule`, a RON list of strictly increasing hours in [0, 24) and `Activity` values: `TravelTo` a world position, `Work` at an activity entity, `Sleep` at a bed entity, or `Wander` within a positive radius. Selection wraps across midnight. `Npc` retains the selected slot, activity start tick, destination, world-space waypoints, next waypoint index, wander origin and `Idle`, `Navigating`, `Interacting` or `Alarmed` state. `npc::register` adds both components to saves.

Creature kinds bake separate navigation meshes with `Config::for_creature`, using the production cylinder radius plus skin, full rest height plus vertical skin, and 15 cm climb. A shared maximum mesh would remove usable human and small-creature passages. Games pass the appropriate kind mesh to `npc::move_to`; its existing circular separation checks use the same clearance radius for creatures and people. Creature gait selection uses authored idle/walk/run clips; `Walker::animation_gait` selects walk during an in-place turn, without human turn-step clips or foot planting. The envelope and turn clock serialize with the walker, omitted for existing human saves. The demo exposes independently authored yard-wolf setup and clip mapping without inserting creatures into existing scenarios.

Residents may carry an ordered, saved set of permitted door entity keys (`Npc::door_keys`), empty for older saves. The game assigns permission. `npc::step_with_doors` accepts keyed door snapshots mapped to link indices and returns a toggle action beside its footstep flag; games apply actions and refresh snapshots in stable resident key order. Discovery uses `NavMesh::path_with_links`, a query-local override retaining link identity without changing shared passability. Only permitted disabled links participate. The resident approaches the first shut door on a complete discovery route, stopping on the side her route reaches the doorway from, outside R = leaf width + half thickness + capsule radius + clearance. Arrival tolerance is added to the stand-off. When initially inside R, she first recovers outward with the leaf Closed: distance to the hinge cannot decrease anywhere along each segment. Once clear, every approach segment stays outside R. Projected endpoints and actual movement after avoidance and collision obey the same bound. She requests opening only while clear for Closed or Closing, waits for Open and a synchronized enabled link, then crosses to a far-side clearance point before replanning to her destination. Every waiting or stalled recovery/approach tick counts toward the ordinary blocked timeout and fallback, including failed queries and a leaf held by another character. With `close_doors`, she closes a door she opened after crossing beyond its swing clearance and while no supplied blocker occupies the swing region. Door progress, recovery phase, route entry side, approach point and opening ownership survive saves. Residents without permission retain their existing movement behavior.

Approach validation includes the arrival disk around nominal segment departures. Outward recovery can also establish this planning margin when feet are already outside R. Runtime segment checks remain authoritative after avoidance and collision. A stalled approach clears its route and avoidance, retaining its pending door, entry side, destination, opening ownership and blocked time for replanning from actual feet to the validated stand-off on the next tick, even when another actor has opened the door. An empty saved approach route records this invalidation; failed replacement queries count waiting rather than resetting the timeout. Crossing starts only within the arrival radius of that stand-off, outside R, with the door Open and its synchronized link enabled. Every stalled crossing tick after collision counts once toward the same timeout and fallback. Assigning replacement paths or changing phase does not reset elapsed waiting; actual movement and the bounded detour retry policy govern resets. Facing pauses retain the route without consuming blocked time.

The game resolves activity and bed entities to anchors. `oxel_nav::npc::step` drives each resident's `Walker` along complete paths, selecting schedule slots, seeded wander targets, gaits and clips and reporting footstep events. It lives in `oxel-nav`, which depends on `oxel-physics`; neither physics nor core depends on navigation. `Tuning` supplies gait speeds, arrival radius, lateness, facing reaction, animation crossfade and foot contacts, capsule clearance, wait timeout and fallback; `Context` supplies the tick, hour, player, other capsules in stable key order and current doors. The demo supplies its anchors, clips and sounds through this API. The village mesh uses placed geometry and closed door leaves, with door links synchronized to passability. A resident waits for a closed door; the capsule handles wall and leaf collision, and doors check resident capsules before swinging. Walking changes to running after 600 ticks without arrival, counted from the slot start or the latest return to the village. Gaits select the player's authored walk/run/idle clips with eight-tick crossfades; alternating footsteps use the clip phase (24 walk ticks or 20 run ticks), which survives saving. Work and sleep use the idle pose at their anchors; each resident has her own work and bed anchors and travel point. Wander destinations use the simulation RNG within the activity's initial radius.

Within 2.5 m, within 2 m vertically and inside a 120-degree facing cone, a resident stops and faces the player. She retains her route and resumes after the player leaves range. Residents update while the village is active and select the current activity on returning. The village keeps its clock as a resource (`VillageClock`, in saves and dumps), started at the scene sky's `hour` on the first visit and advanced by its `day_minutes` while the player is there; the village sky and the schedules both read it. Local avoidance samples right then left detours around a blocking capsule within two metres of the next route stretch. Opposing residents prefer their own right. Detour segments must stay on the eroded navmesh, clear static collision sweeps and closed door planes, and clear all supplied character capsules. A resident already inside a blocker's clearance may move only in ways that do not reduce the separation. A blocker already beside her moves the first detour point forward, level with her, so she steps aside instead of backing up. Each actual movement also checks the swept horizontal capsule separation, including movement deflected by collision. The default extra capsule separation is 5 cm. A blocked detour waits and retries, and each tick a detour point is approached by less than 2 mm counts as blocked, so a point she cannot reach is abandoned once the timeout is reached; after the game-set timeout it keeps waiting or changes its destination to the activity origin. Detours found while she waits do not restart the wait, so blockers that keep moving cannot hold off the timeout. A detour found after the timeout has run out gets one fresh try of the same length, so a resident can recover when a blocker shifts enough to open a way round; if that try also runs out, a resident set to keep waiting takes no further detours and waits until the way ahead clears or she makes progress. `Npc::avoidance`, `blocked_ticks` and `retrying` retain the detour, elapsed blocked ticks and extra-try state across saves. Games step residents in stable key order, updating blocker positions after each resident. Facing the player remains optional and retains the demo default. Saves and dumps include routines, navigation, reactions, avoidance, walkers and animation phases; navigation geometry is rebuilt on load. Tests check daily boundaries, gait phases, corner and doorway traversal, headless rendering and exact continuation after a mid-walk save.

These are out of scope for the first milestone. They shape decisions now, and each becomes a crate when a game needs it.

| System               | Crate (later)      | What the foundation already provides                                                      |
|----------------------|--------------------|--------------------------------------------------------------------------------------------|
| Animation            | `oxel-anim` (M2)   | Skeleton and keyframe formats and skinned bodies (9.6); M2 adds the crate (5.15).          |
| Terrain              | `oxel-terrain` (M3) | Generation, chunk sampling, streaming with collision and water (5.19); rendering (7.11).   |
| Audio                | `oxel-audio` (M4)  | Mixer, sound recipes and headless output built (5.21); the sound device backend is still to choose. |
| AI and navmesh       | `oxel-core`, `oxel-nav` | Daily schedules, persistent progress, walker steering and proximity reactions (5.14); baked paths and door links (5.22). |
| Vehicles             | `oxel-vehicle`     | Rapier f64 (it has a ray-cast vehicle controller), fixed tick.                              |
| Planets and space    | `oxel-planet`      | Realms (separate coordinate spaces), f64, camera-relative rendering, chunk streaming.       |
| Networking           | `oxel-net`         | Simulation/render split, snapshots as plain data, input frames per tick (lockstep or server). |
| Text and UI layer    | `oxel-asset`, `oxel-render`, `oxel-app` | Immediate-mode UI, font atlas, HUD, input routing, display-resolution present pass (5.10). |

## 6. Crate choices

Versions were checked against crates.io on 2026-11-07. Each one is the latest stable release unless the notes say otherwise.

| Crate          | Version  | Used in               | Reason and notes                                                                                                                                                                                                                                                               |
|----------------|----------|-----------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| wgpu           | 30.0.1   | render                | Vulkan rendering. Default features off; enable `std`, `vulkan`, `wgsl`, `parking_lot`. Add `dx12` with Windows support. MSRV 1.87.                                                                                                                                                  |
| winit          | 0.30.13  | app                   | Windowing and input. wgpu 30's own examples use `winit 0.30.8`, and 0.30.13 (2026-03) is the latest stable release in that series. 0.31 is still in beta (0.31.0-beta.4), so it's not used.                                                                                         |
| glam           | 0.33.12  | all                   | Math. 0.34.3 is newer, but wgpu 30's examples and rapier 0.36 (through glamx 0.3) both use 0.33. Staying on 0.33 keeps one glam in the tree and lets physics types pass through unconverted. Features: `libm` (forces libm for transcendental functions, which keeps results the same across platforms), `serde`. Move to 0.34 when rapier does. |
| bytemuck       | 1.25.2   | render                | GPU buffer data, `derive` feature.                                                                                                                                                                                                                                                  |
| png            | 0.18.1   | render, app, tool     | Screenshots, goldens, previews.                                                                                                                                                                                                                                                     |
| hecs           | 0.11.2   | core                  | ECS. Small (4 dependencies), maintained (release 2026-10), archetype storage, no scheduler, deterministic iteration. Default features only; no derive macros. Alternatives: `bevy_ecs` standalone (heavier, scheduler and macros), legion (unmaintained), a hand-written store (later, only if hecs limits us). |
| rapier3d-f64   | 0.36.1   | physics               | Physics with f64 positions to match the world. `enhanced-determinism` makes it cross-platform deterministic (libm, no SIMD reordering). It has a kinematic character controller and a ray-cast vehicle controller. Pulls about 62 crates (nalgebra, parry, simba). Alternative: a hand-written collide-and-slide; cheaper now, but it would be replaced once dynamic bodies arrive. |
| ron            | 0.12.3   | asset                 | All asset text formats. RON has enums, tuples, raw strings and `Option`, which suit primitive and operation trees better than TOML, and serde gives line and column errors.                                                                                                          |
| gltf           | 1.4.1    | asset                 | Reads skinned bodies' glTF binaries (9.6): meshes, skins and accessors, validated. Default features off; `utils` and `names` (no image decoding, no URI loading). Pulls `gltf-json` and `serde_json`. |
| serde          | 1.0.229  | asset, core           | `derive` feature.                                                                                                                                                                                                                                                                   |
| clap           | 4.6.7    | app, tool             | CLI, derive.                                                                                                                                                                                                                                                                        |
| anyhow         | 1.0.104  | binaries, app         | Errors with context in binaries.                                                                                                                                                                                                                                                    |
| thiserror      | 2.0.21   | library crates        | Error enums.                                                                                                                                                                                                                                                                        |
| log            | 0.4.35   | all                   | Logging facade.                                                                                                                                                                                                                                                                     |
| env_logger     | 0.11.11  | binaries              | stderr, `RUST_LOG`.                                                                                                                                                                                                                                                                 |
| libm           | 0.2.16   | core                  | f64 transcendental functions for simulation code, the same on every platform.                                                                                                                                                                                                       |
| tempfile       | 3.27.0   | dev                   | Temporary directories in tests.                                                                                                                                                                                                                                                     |

Not used, and why:

* **pollster:** wgpu's futures on native backends need only a trivial executor. About 15 lines with `std::task::Wake` and thread parking cover adapter requests and buffer maps.
* **toml:** nothing in the first milestone has a config file. It's added if game settings need one.
* **kira 0.12.6 (audio):** maintained (release 2026-10), but it depends on cpal, which links ALSA through `alsa-sys`. That needs ALSA development headers and pkg-config at build time, which conflicts with the pure-Rust rule. `oxel-audio` mixes on its own instead (5.21). Playing through a sound device is still to decide: accept `alsa-sys` as a named exception, allow `unsafe` for a `dlopen` binding, or use a pure-Rust PipeWire or PulseAudio client.
* **gltf 1.4.1 (deferred):** the last release was 2024-05. It's only needed for importing CC0 reference models into the text format, as an optional `oxel-tool` feature. That's low risk, because it's read-only and never in a game binary.
* **image:** the `png` crate covers every image need.
* **rand:** see 5.3.

Own implementations: PCG32, the tone maps, material mip filtering, value and gradient noise for generators, the input script compiler, and the crawl metric.

## 7. Rendering pipeline

All passes render into fixed-size internal targets, except the final present.

### 7.1 Targets

| Target          | Format            | Size                      | Purpose                                                             |
|-----------------|-------------------|---------------------------|---------------------------------------------------------------------|
| `canvas_lit`    | Rgba16Float       | canvas (internal + margin) | Direct light, HDR (linear rgb); alpha: the opaque texel's world footprint, read by the underwater composite |
| `canvas_ambient`| Rgba16Float       | canvas                    | Indirect light, HDR, kept apart so ambient occlusion darkens only it |
| `canvas_normal` | Rgba16Float       | canvas                    | Geometric normal (octahedral) and the offset to the shaded texel centre along the surface's axes |
| `canvas_depth`  | Depth32Float      | canvas                    | Depth test                                                          |
| `canvas_color`  | Rgba8UnormSrgb    | canvas                    | Final tone-mapped, fogged canvas                                    |
| `debug_prefog`  | Rgba8UnormSrgb    | canvas                    | Tone-mapped colour before fog (crawl metric)                        |
| `debug_dist`    | R32Float          | canvas                    | View distance in metres (crawl metric)                              |
| `debug_mask`    | R8Uint            | canvas                    | Bit 0: static geometry; bit 1: viewmodel; bit 2: water surface (keeps underwater caustics off it) |
| `shadow_maps`   | R32Float array    | 256x256, 6 layers per light (4 lights) | Distance from each shadowed light to the nearest caster  |
| `sun_cascades`  | R32Float array    | 512x512, 4 layers         | Depth along the sun's (or moon's) light to the nearest caster, per cascade |
| `sky_view`      | Rgba32Float       | 64x32                     | The open sky's radiance by direction (7.8), outdoors only           |
| output          | swapchain or offscreen | display or capture   | Present                                                             |

The canvas is larger than the internal resolution by a margin, sized by the stabilizer (section 8). At the default 384x216 it adds a few dozen pixels on each side.

### 7.2 Stage 1: extract and interpolate (CPU)

Interpolate prev/curr snapshots at alpha. Compute every instance transform relative to the camera in f64, and convert it to f32.

### 7.3 Stage 2: stabilize the camera (CPU)

Choose the anchor orientation and the canvas window, and compute the display transform (section 8). This is a pure function of the interpolated camera and the previous anchor, so it's unit-tested without a GPU.

### 7.4 Stage 3: cull and select LODs (CPU)

Cull per chunk and per instance against the canvas frustum. Select mesh LODs by projected size in canvas pixels, with 15% hysteresis. Select an animation sample rate by distance (7.9). Instances smaller than the cull size (default 1 pixel) are skipped.

### 7.5 Stage 4: shadow maps (GPU)

* Six faces per shadowed point light (up to four lights), 256x256 each, stored as layers of an R32Float 2D array holding the distance from the light to the nearest caster. The world shader picks the face and projects with the same view matrices the faces were rendered with, so no cube-map conventions are involved. Casters draw both sides and select LOD based on projected size in the shadow face.
* Cached: a light's faces are redrawn only when the light or a shadow-casting instance in its reach changes (a signature over their keys and transforms). Faces are tracked one by one: each face keeps the signature of the casters whose bounds reach into its frustum, and only a face whose signature changed is redrawn, drawing only those casters. A light that moves redraws all six. A skinned body's triangles are sorted at load into eight slices by the height of their centres in the rest pose; each frame the body's shadow level is posed on the CPU exactly as the skinning shader poses it, each slice is bounded from its posed vertices, and a face draws only the slices reaching into it, from the posed positions (no skinning per face). The posed positions carry no texture coordinates, so a body's cutout parts (hair cards, lashes) cast solid shadows; at a 256-texel face they are a few texels across either way. A walking body near a light so redraws the two or three faces it moves through, not six. Wall torches cost nothing after the first frame.
* A frame lights at most eight lights. They are the eight whose reach comes nearest the eye: ranked by the distance from the eye to the snapped light less its radius (negative, so first, when its reach covers the eye), ties by key, whatever their order in the snapshot. A light lit last frame counts as 1 m nearer, so it isn't swapped out for one barely nearer, for the same reasons as the shadow margin below; the choice is render state kept across frames. A light entering or leaving the set doesn't fade: with the margin, a swap only happens once eight other reaches are nearer the eye, and fading one out would mean drawing a ninth light.
* Slots go to the four shadowed lights nearest the camera among the lit ones (distance from the eye to the snapped light, ties by key), whatever their order in the snapshot; the rest light without shadows. A light holding a slot keeps it, at the same slot index, until another shadowed light is more than 1 m nearer, so walking between two lights at nearly equal distance hands the slot over once instead of flickering, and a kept slot stays cached. The margin is well above the grid snap and a carried light's bob, and well below the spacing of torches in a room.
* Light positions, for lighting and shadows alike, snap to a 1/16 m grid, so a light that moves slightly (a carried torch bobbing) doesn't make its light and shadows creep. A light keeps its grid point until it's three quarters of a cell away, so jitter across a grid line doesn't flip it back and forth.
* Soft shadows (PCSS): a blocker search sizes the penumbra from the emitter's radius (`Look.light_size`), then a fixed 16-tap Vogel disk is filtered in direction space, each tap looking up its own cube face so face seams don't show. The search takes the filter pattern's eight even taps, scaled to the search radius; where the penumbra is as wide as the search, those eight comparisons are the filter's own and only the eight odd taps are added, with the same result as all sixteen. The taps are the same everywhere and evaluated at the texel centre (7.6), so a texel's shadow depends only on where it is. `light_size` 0 gives one hard comparison. The bias is a texel and a half, divided by how directly the light faces the surface (at least 0.15), so grazing light near walls and floors doesn't produce acne. Cutout and dithered texels, and faded instances, are cut out of the shadow maps too.
* **The sun's cascades.** Outdoors (an `Environment.sky`), the key light (the sun, or the moon once the sun is below the horizon) casts four square cascades of fixed radius 8, 24, 80 and 300 m, 512 texels each, centred on the eye, not fitted to the view frustum, so turning the camera never changes them. Each cascade's centre is snapped to its texel grid across, up and along the light: moving the eye by less than a texel leaves the projection unchanged, by one texel moves it by exactly one, so shadow texels stay put in the world and edges don't swim. The light-space depth of every cascade spans 400 m up-light and 400 m down-light of its centre, independent of its width. Dry receivers use the first cascade whose lateral and down-light coordinates fit inside its filter margin. Water surfaces, the sea floor and beds above sea level blend across both lateral and down-light margins. Inland beds below sea level use the full depth coverage and blend across lateral margins. Their filter compares each tap with the receiver plane at the stored shadow texel centre, using a bias in metres that is independent of cascade resolution. Casters in range draw into it, static ones and each skinned body's posed shadow slices alike, both sides, LOD by their projected size in cascade texels. Cascades are cached like the cube faces: each keeps a signature of the light's direction, its snapped cell, and the casters reaching into it, and only a changed cascade is redrawn. The renderer rebuilds the drawn sky (7.8) only when the snapshot's `Sky` changes, which its whole-minute hour (5.7) makes once a game minute, so the sun's direction, and with it the cascades, step once a game minute instead of creeping every frame, and a loaded save draws the same sky as a straight run.
* **Sun caster selection.** Each caster volume extends the fixed snapped square 400 m toward the light and 400 m away from it. Models and posed body slices use that volume independently of camera visibility. Foliage streams shadow columns independently of the draw and point-light ring. It uses the volume's horizontal bounding rectangle, padded by the maximum scaled shadow-mesh extent from a plant's root (`TerrainField::foliage_shadow_radius`, 32 m by default) and a column of worker lead. When a loaded proxy exceeds the margin, the renderer warns and expands the margin to its extent. Each cascade selects resident fixed proxies by their mesh bounds and tracks changes to the resident columns in its own coverage. The proxies use the same per-plant distance fade as drawn foliage and additionally dither down to zero as the diameter falls from two cascade texels to half a texel. The selected geometry and fade are included in the cascade signature.
* **Static caster ranges.** At upload each completed static mesh level is partitioned into at most 32 spatial index ranges by recursively sorting triangle centres along the longest bounding-box axis and halving the list. Each range has sphere and oriented-box bounds from its final displaced vertices, with 1 cm rounding slack. Static ranges use box support against the face or cascade planes; posed body slices retain their spheres. Point-light faces and sun cascades conservatively cull these ranges independently of eye visibility, and a point light also drops every range (and body slice) whose bounds lie wholly beyond its radius: such a range can't come between the light and a receiver it lights. A range with no cutout or dithered texel, of an instance that isn't fading, draws with a fragment stage that never discards, so depth is tested before shading; the stored distances are the same. The original world-pass index order, vertices, model-wide displacement/contact construction and colliders remain intact. All ranges of a caster use the same light-selected level, so partition boundaries introduce no mixed-level contacts.
* **Sun soft shadows.** A dry receiver uses the first cascade that covers its position within 92% of the lateral radius and before 92% of the down-light radius. It is unshadowed outside that coverage. Water surfaces and submerged beds blend visibility with the next covering cascade over 84% to 92% of the lateral radius. Water surfaces and beds using the ordinary water filter also blend from 92% to 116% of a cascade's radius down-light where a coarser cascade is available. For water surfaces and submerged beds, visibility fades to unshadowed across the final 16 m of the projection depth in either direction and across the outermost lateral blend. A PCSS search over the eight even taps of the 16-tap Vogel disk finds the blockers' mean depth. The search radius is `tan(sun_size) * 30 m`, clamped to 1.5 through 12 cascade texels. The penumbra radius is `tan(sun_size)` times the distance to the blockers, clamped between one texel and the search radius, and filtered with the same 16 taps (the shortcut of the point-light filter applies). The taps follow the receiver's plane along the light with a clamped slope. The below-sea inland bed filter also accounts for the offset to the stored shadow texel centre. Its bias is 2 cm divided by the surface facing (clamped to at least 0.15), plus 2 cm. The other receivers use 1.5 cascade texels divided by the same facing, plus 2 cm. Shadows are evaluated at the texel centre (7.6).

### 7.6 Stage 5: world pass (GPU, forward)

Draws opaque and cutout geometry, static and skinned, front to back into `canvas_lit`, `canvas_ambient` and `canvas_normal`, with the canvas projection from stage 2. Static models and skinned bodies share one shading function, so a body is lit, shadowed and fogged exactly like the room around it. Per fragment:

1. **Texture LOD.** Compute the mip level from the eye and the surface, not from screen derivatives, which change with the canvas anchor and would move every mip boundary on a re-anchor: `rho` is the long axis, in texels, of the ellipse a one-pixel cone (the canvas focal length) cuts from the surface, from the eye distance, the slant `n.v` (clamped at 0.1) and the per-face texel axes `T` and `B` (step 2). The level is `log2(rho) + 0.25` rounded to nearest: the quarter-level bias keeps texels from shrinking far below a pixel, where a re-anchor resamples them past each other, without softening the look (`docs/stability.md`, WP-0022). Sample both material arrays with `textureSampleLevel` at that integer level, point-sampled. Mip chains are built on the CPU, box-filtered in linear light; normals are averaged as vectors and the length the average loses widens the roughness, so a distant bumpy surface turns rough instead of sparkling.
2. **Texel snapping.** Snap the texel coordinate to the texel centre of the chosen mip, and move the world position to match: `P_c = P + T * (u_c - u) + B * (v_c - v)`. Here `T = dP/du` and `B = dP/dv` are per-face vertex attributes. They are known exactly, because the mesh builder generates the UV mapping, so no derivatives are needed. Lighting, shadows and fog are all evaluated at `P_c`, so they're constant across each texel and can't crawl inside it.
   **Parallax occlusion** comes first on a map set with a height map (9.3): the view ray is marched through the height field in texel space, from where it enters the surface down to the material's `depth`, in steps of at most one texel of the chosen mip (at most 32; the view's slant is clamped at a cosine of 0.2), then refined linearly between the last step above the field and the first below it. The march reads the height array at the same whole mip level as the shading. The texel it lands in is the one snapped to and shaded, wholly (albedo, normal, roughness, AO), so each texel stays constant inside itself; `P_c` stays on the geometric surface, at the centre of that texel, so shadow maps don't shadow the displaced point. The depth fades out with distance, from where it spans a quarter of a canvas pixel to a whole pixel, so far walls don't alias. Parallax writes no fragment depth: the offset is at most `depth` (a few centimetres), and writing depth would turn off early depth testing.
3. **Physically based light.** Lambert diffuse and GGX specular with height-correlated Smith visibility and Schlick Fresnel, from the texel's own albedo, normal (tangent-space map through T and B), roughness and metalness. Each light falls off with inverse-square distance (softened near the light) times a window `saturate(1 - (d/r)^4)^2`, so it ends at its radius. Lights beyond their bounding radius from the shading point are culled early in the shader. The light is continuous HDR, not banded. Indirect light is the scene's ambient from above, `Look.ground` times it from below, and a bounce term (`Look.bounce` of each light's unshadowed light), written to `canvas_ambient`. The material's AO map multiplies all light.
4. **Shadows.** The soft-shadow filter (7.5) at `P_c`, so shadow edges follow the surface texel grid. On a parallax surface each shadowed light (the shadowed point lights and the sun) also marches from the landed texel's centre and depth toward the light, up to 16 steps out of the height field; the highest the field rises above that ray, against the light's penumbra at that distance (its size over its distance, or the sun's angular radius), dims it: half the light where the ray grazes, none where the field is a penumbra above it. So a light raking across a wall casts each stone's shadow into the joints beside it.
5. **Transparency.** No alpha blending. Cutout uses alpha 0 or 1 from the texture; a `Cutout` map set (hair cards, brows, lashes) reads its base alpha as coverage, cut at 0.5, and takes no AO from it. Partial coverage (`Dither(level)`, LOD cross-fades, foliage) uses a 4x4 Bayer threshold indexed by texel coordinates, so the pattern sticks to the surface and doesn't swim like screen-space dither.
6. **Texel point.** `canvas_normal` holds the geometric normal (octahedral) and the offset from the pixel's point to `P_c` along the surface's axes, so stage 7 rebuilds `P_c` from the view distance: fog and ambient occlusion (7.8) are constant across each texel.
7. **Emissive** materials skip lighting and emit their colour times `Look.emissive`.
8. **Sun and sky light.** Outdoors the key light (7.5) adds one directional term with the same BRDF, coloured by the atmosphere's transmittance at its elevation and shadowed by its cascades. The open sky adds indirect light: diffuse from its irradiance as order-2 spherical harmonics, and specular from its radiance in the mirror direction, blended toward the irradiance as roughness rises, both through the split-sum environment term and the AO map, so SSAO darkens them with the rest of `canvas_ambient`. Indoors (no sky) nothing changes.
9. **Skin** materials (`skin: true`) replace Lambert with a wrapped diffuse, `saturate((N.L + w) / (1 + w))` per channel with `w = (0.45, 0.2, 0.1)`, so light bleeds past the terminator warmer in red, as light scattered under skin does, and scale the specular by 0.7. At a few pixels per face this reads as soft skin instead of plastic; a pre-integrated lookup would cost a texture for no visible gain at this resolution.

Draw order and instance batching are sorted by (pipeline, material, depth bucket) for a stable, deterministic draw order.

Foliage uses two-sided cutout cards with texel-space Bayer coverage and wrapped diffuse transmission (`Material.foliage`, default false), using `max((N.L + 0.6) / 1.6, 0)` in each colour channel. Skin wrap takes precedence when both flags are set. Near branches and cards crossfade to reduced meshes, then to eight precomputed orthographic impostor views. Adjacent views dither over an 11.25 degree band centred on each 45 degree sector boundary, independently of the distance fade. Distance and eye position choose the representation and world-facing views; turning in place cannot move them. The demo builds its original text assets and eight views from `games/demo/tools/foliage.py`. Complementary Bayer comparisons fade representations over distance bands; a final distance band fades vegetation away. Fixed mesh proxies cast into the sun cascades selected in 7.5 independently of the visual representation, while visual cards receive all terrain and foliage shadow cascades through the world shader.

### 7.7 Stage 6: viewmodel pass (GPU)

Clears depth and draws camera-attached instances into the same canvas, with the true camera orientation and its own FOV. The draw is mapped into canvas pixels through the inverse display transform, so it lands camera-locked on screen while sharing the world's pixel grid. Lighting uses the same lights and the same physically based shading, writing the same HDR targets, so the arm and the held lamp are tone-mapped and fogged with the world.

* **Its own FOV.** Viewmodel instances are placed in camera axes (`Instance.pos` and `rot` relative to the eye) and drawn with a 60 degree vertical FOV (`RenderConfig.viewmodel_vfov`), whatever the world's FOV: camera-space x and y are scaled by the ratio of the two focal lengths before the world's projection.
* **Depth only.** The pass clears depth and loads the lit colour, the distance target and the mask; it writes colour, distance and `debug_mask`, so every viewmodel pixel has mask bit 1 set and bit 0 clear. A viewmodel pixel replaces the world's even where a wall is nearer than it, because the world's depth is gone.
* **No shadows on it.** The viewmodel takes light but no shadows: the first-person body (`SHADOW_ONLY`) would otherwise shadow its own arms. The world still receives the shadows of a carried light.
* **Arms.** An `ARMS` instance draws a skinned body's arm subset (5.15). With `HOLD`, a body's right arm takes the hold pose, whether it's drawn as arms in the viewmodel or as the whole body in the world. The viewmodel arms and the first-person body add `STEADY`, so the held hand doesn't bob; a third-person world body holds only the arm and plays the rest of its gait (5.15).
* **The carried light.** The simulation places a carried light, so its position is in the dump and replays exactly. `oxel_core::Carry` gives the offsets: in first person a fixed point right of, below and ahead of the eye where the held hand is, and in third person the held hand's point in the body's frame for the current clip and phase, from a table measured from the posed clip, blended across crossfades, turned with the body's facing. The simulation looks the table up from the `AnimState` it already owns (each clip's elapsed time, looped, and the crossfade weight, as the renderer samples them), so it never computes bones. The game measures its tables once with `oxel_render::held_offsets` (built on `HeldPoser`, which poses a body on the CPU exactly as it is drawn) and writes them in as constants. The lamp's model is drawn in the viewmodel at the light in first person, and in third person as an attached instance on the held hand (5.15), which the table keeps within the light grid's step (7.5) of the light.
* **The carried light is a fill on the viewmodel.** A light whose entity key is also a viewmodel instance's (the carried lamp, drawn in the viewmodel at the light) lights the viewmodel at 3% of its colour, its direct and bounce terms alike; other lights, however close, light it in full, and the world gets the carried light in full. A hand's breadth from the emitter, the inverse-square falloff would make the carried light some sixty times brighter on the hand and lamp than a torch two metres off and clip them white; softening it as a sphere light of the lamp's size changes that by less than half, so the light's own geometry is left alone and the viewmodel takes it as a fill about as bright as the room, which keeps the hand's shading.

### 7.8 Stage 7: ambient occlusion, fog and tone map (GPU, canvas resolution)

* **Weather.** Off conditions contribute no sunlight attenuation, haze, fog change, wetness or precipitation; Clear also has neutral shading because cloud attenuation starts above 0.1. `Environment.weather` attenuates direct sunlight with cloud coverage and increases atmospheric haze. Fog banks shorten the scene fog distances (or supply outdoor fog where absent) and raise its base. Rain darkens diffuse albedo and lowers roughness for sharper highlights on world meshes and terrain, and increases light in-scattering for halos. Snow brightens upward-facing surfaces and cools the fog; volcanic ash adds grey haze and sparse embers. Outdoor influence follows `Sky.daylight` through interior blends and vanishes without a sky. A screen-space pass reconstructs world ray angles from anchored canvas texel centres and hashes angular cells, advected by fixed-tick time and horizontal wind, into slanted rain streaks, slower snowflakes and ash. No particle buffers or frame history are used; the viewmodel and underwater view receive no precipitation overlay. As in section 8.4, rotation metrics use the before-fog buffer; final weather pixels are also required to remain identical while turning within an anchor at a frozen tick.
* **Ambient occlusion.** A screen-space term, strength `Look.ssao`, darkens `canvas_ambient` only. It is evaluated at the texel's point `P_c` (7.6 step 6): 16 fixed taps over the hemisphere of the geometric normal, in the surface's own axes, out to `Look.ssao_radius` metres. Each tap is projected into the canvas, the surface there is rebuilt as a plane from its distance and normal and met along the tap's ray, and the tap counts as occluded when that surface is in front of it, rises above the texel's plane and lies within twice the radius. The taps are fixed in the world, not in canvas pixels, so a texel's occlusion is the same at every pixel of it and barely changes on a re-anchor.
* **Height fog.** Exponential fog in the scene's fog colour, its density falling with height (`Look.fog`: falloff, base height), using the closed-form optical depth along each ray; the scene's `start` and `end` set where it begins and how thick it is. In-scattering adds a closed-form integral of each lit light's inverse-square light along the ray (`scatter`), so lights have halos. Nothing accumulates over frames.
* **The open sky.** Outdoors, a physically based atmosphere after Hillaire (2020): Rayleigh and Mie scattering and ozone absorption over a 6360 km planet, Mie scaled by the sky's `haze`. Built on the CPU in plain f32 and `libm`, so it is the same everywhere: a transmittance table and a multiple-scattering table once per haze, and, whenever the drawn sky changes (7.5), a 64x32 sky-view table of radiance by direction (azimuth all round, elevation packed toward the horizon), the sky's irradiance as spherical harmonics, the key light's colour at the ground, and the exposure. Pixels nothing was drawn on show the sky-view table, the sun's disc (`Look.sun_size` degrees in radius, its colour after the atmosphere), and by night a full moon (lit at 0.004 of the sun, tinted blue, an artistic choice so night reads as dark blue rather than black) and stars: hashed cells on a cube about the celestial pole, turning with the hour, fading in as the sun sets.
* **Aerial perspective.** Drawn world pixels fade into the sky's colour in their view direction by their optical depth, `exp(-extinction * Look.aerial * distance)` with the air's extinction near the ground (`Look.aerial` 12 makes a few hundred metres read as distance). It applies before height fog and is left out of `debug_prefog` and the viewmodel.
* **Tone map.** HDR light times `Look.exposure` goes through AgX (default) or ACES, then an optional saturation and contrast grade, into `canvas_color`. There is no palette, LUT, toon band or shading dither: full colour. Outdoors the exposure comes from the time of day alone and replaces `Look.exposure` (a game's indoor scale): `(2 / E)^0.75`, clamped to 0.05 to 40, where `E` is the horizontal illuminance at the ground from the key light and the sky. The power below 1 keeps nights darker than days while both read. It is a function of the sky, never of the last frame: no auto-exposure.
* The pass also writes the tone-mapped colour before fog to `debug_prefog`, which the crawl metric reads.

### 7.9 LOD

* **Meshes.** Models declare LOD levels (9.5). Most are generated automatically by reducing `sides` on cylinders, lathes and spheres. A model that declares no levels but has displaced faces (9.5) gets two: below 80 px at `sides` 0.5 (displaced, the edge twice as long, a quarter of the triangle cap) and below 30 px at `sides` 0.25, the flat base shape with parallax alone. A displaced model that declares its own levels keeps them, split at 80 and 30 px where a level spans those sizes; a level is displaced as its `sides` say only if it is never drawn below 80 px, at most at `sides` 0.5 if never below 30 px, and is flat otherwise. A level is chosen by the projected diameter, in canvas pixels, of the model's bounding sphere (centred on its bounding box), with 15% hysteresis when growing back to a finer level.
* **Materials.** Point-sampled, whole-level mips filtered in linear light, with roughness widened by normal spread (7.6).
* **Skinned bodies.** Three meshes per body from the export (about 12,000, 6,000 and 3,000 triangles), switched like model levels.
* **Animation frame rate.** The renderer samples animation in distance bands at 60, 20, 10 and 5 Hz. The sample tick is `floor(tick / step) * step`, so stepped animation is deterministic and identical between runs. Close objects get more frames, and far objects step like sprites.
* **Culling.** Objects below 1 pixel are skipped. Static render bounds contain every built LOD: a coarse base shape can extend beyond its inward-displaced finest level. These renderer bounds do not change simulation metadata or colliders.

### 7.10 Stage 8: present (GPU, display resolution)

* Integer factor `k = max(1, min(W / w, H / h))`, letterboxed and centred.
* Each display pixel is mapped through the display transform (section 8) to canvas coordinates and point-sampled. When the camera sits exactly on its anchor, this is an exact integer upscale.
* Upscale filter: `nearest` by default. `sharp` is an option for the prototype to compare: point sampling with a one-display-pixel area blend on canvas pixel borders, which removes uneven pixel widths while the canvas grid is sliding.
* Headless capture saves the canvas cropped to the internal resolution by default, since that's the canonical image goldens use. With `--display WxH`, it also saves the presented image.

### 7.11 Terrain (milestone M3)

* **Field wrappers.** Every `TerrainField` hook implemented by `WorldField` is required, including any added later. A game wrapping the field forwards each hook or supplies a deliberate override. Standalone fields can return no ocean domain and no exact inland geometry and use default sea optics.
* **Patches.** A quadtree over the world: a level-`L` node is `32 * 2^L` m across (levels 0 to 7, 32 m to 4096 m) and is drawn as one patch of 32 x 32 quads, so level 0 samples every metre. The classic CDLOD selection by the 2D distance from the eye: a node is drawn at its level within 2.5 node sizes of the eye, and as its four quadrants otherwise split among finer children, out to the view distance. Selection depends on the eye's position only, never its direction, so turning never changes what is drawn; patches are culled against the canvas frustum by bounding sphere.
* **Morphing, not popping.** Each vertex carries its own height, normal, weights and macro variation and those of the next coarser level at its position (the even samples themselves, the odd ones halfway along the coarse triangle's edge, so a fully morphed patch lies on the coarse level's triangles), and moves toward them over the last part of its level's range by its 2D distance from the eye: a function of distance, never of time. At a border between levels the fine side is fully morphed and the coarse side not at all, so both are the same surface. Skirts hang two spacings plus a metre below every quadrant's edges as a backstop, so no background shows through a level border. A single sea surface extends to 1000 km at sea level.
* **Materials.** Each terrain material is a scanned map set (9.3), CC0, fetched with its source recorded (`tools/terrain/fetch_terrain.py`, `oxel terrain-materials`); its surface map's alpha is its height. A texel shows the three heaviest weights, height-blended: a material shows where its weight plus its height comes within 0.2 of the highest, so stones push through grass at a transition instead of a soft cross-fade. Maps are projected along the axis the surface faces most (triplanar), adding the second projection where it holds more than 3% of the sharpened (eighth-power) blend, so cliffs don't stretch. A 512-texel map spans 4 m, dividing every patch origin, so maps continue across patches. Beyond 30 m the same maps spread 16 times wider fade in (fully by 150 m), so tiling doesn't read as a grid at a distance, and the generator's macro variation tints the albedo.
* **Stability.** As in 7.6: the dominant projection's texel at a whole mip level picks the snap, the level chosen from the eye and the surface as 7.6 step 1 says (the texel axes are the projection's), and position, normal, weights, macro variation and the far fade are carried to that texel's centre along the triangle's plane by the screen derivatives, so each texel is one colour. The second projection samples at its own whole level at the snapped point; the wide maps' texels at level `L - 4` cover the same ground as the near maps' at `L`. A morphing vertex moves with the eye's position, never its direction.
* **Water.** A separate pass after opaque geometry preserves its HDR colour and ray distance. Water transmits refracted scene colour with exponential wavelength-dependent absorption from the depth difference, blends sky-view radiance by Schlick Fresnel (F0 0.02), and adds the cascade-shadowed sun glint (roughness 0.08). Foam covers contacts shallower than 0.3 m. Sun-projected caustics illuminate bottoms shallower than 5 m. Generated lake domains extend beneath the banks, with the visible shoreline cut by opaque terrain depth. Simulation pool rectangles are clipped to resident chunks and water below solid ground is unreachable by swimming. A single sea surface spans the coast and the horizon. Its horizontal domain follows the generator’s ocean classification, including the interpolation cells along the coast and open water outside the world grid. The surface pass, displaced near-plane map and eye-medium query all use this coverage. Terrain depth cuts the visible coast. Generated rivers use the shared `oxel-core` ribbon independently of terrain LOD or chunk residency. Their arc-length and across-course UVs advect downstream. Terrain-owned surfaces draw once. Authored water can still be supplied with `Renderer::set_water`. Contact foam uses a nonzero texture modulation across its shallow band. Normals and procedural details use world texel centres, distance-based whole levels and footprint filtering. Underwater, the surface is two-sided with total internal reflection outside Snell's window, and the composite replaces air fog with depth light extinction and visibility closing from 30 to 15 m. Details and software fixtures are in `docs/look/water.md`.
* **Water viewed from below.** The displaced surface launches reflected and refracted rays from each visible water pixel into the preserved opaque canvas. Water-to-air dielectric Fresnel approaches total internal reflection at the 48.6° critical angle. Footprint-filtered slopes soften the rim of Snell's window. Refraction falls back to directional sky radiance. Reflected hits attenuate along the reflected leg and fade into the same scattering colour as the underwater composite. The composite applies extinction along the eye leg from the surface texel centre. Near the interface, the displaced mesh is also rasterized into a small local height map. The composite evaluates the ray's near-plane point against that map when the water surface itself was clipped or occluded.
* **Water waves.** The sea surface uses a world-aligned grid centred on an 8 m camera lattice, with spacings of 0.5, 1, 2 and 4 m and a flat continuation out to 1000 km. Adjacent rings share edge vertices. Vertex heights morph to the next coarser surface before that resolution can replace them as the eye moves. Each grid filters the swell fundamental and crest harmonic before sampling. Lakes subdivide their draw rectangles on a common grid near the camera. Rivers subdivide the original ribbon triangles and make the same decision on both sides of every shared edge. Wave height and slope fade by horizontal distance, with separate ranges for long ocean swell, wind-driven lake chop and current-driven river ripples. The water pass uses displaced positions for depth and contact foam and evaluates wave slopes and small ripples at the mip-selected texel centres. As fine ripples fade, the ocean's broad swell shading blends back to the continuous position. Wave time comes from the fractional simulation tick. Terrain depth still cuts the shoreline.
* **Shadows.** Terrain blends between three shadow filters using interpolated receiver classes from the terrain samples. A sample with water above the ground uses the below-sea bed filter if the field has no sea, or if the ground is below sea level and the water height differs from sea level. Other submerged samples use the ordinary water filter. Terrain casts into the sun's cascades. Each cascade draws the patches whose bounds reach into it, at a fixed level per cascade (0, 1, 2 and 3 for 8, 24, 80 and 300 m), within the cascades' 400 m up-light reach (7.5). Their keys and a count of `set_terrain` calls join the cascade's signature, so a cascade is redrawn only when its terrain patches or the terrain change.
* **In the runner.** Snapshot water (5.7) supplies the current resident bodies and per-authored-body optical values through the common render entry point in both runners; an empty set clears all water geometry, and no body copies are needed for an unchanged shared value. The windowed client and the headless runner both draw a game's terrain from its `Client::terrain` hook (5.19), set once before the first tick. In a window, patches are built on worker threads and a patch not yet built is drawn by its coarser ancestor; headless, each frame waits for its patches, so shots are the same every run. Dumps never depend on either.

## 8. Pixel stability under a perspective camera

This is the biggest risk in the project, so it gets its own section, a prototype gate in the first milestone, and a metric.

### 8.1 The problem

At 384x216 with a 60 degree vertical FOV, one pixel at the screen centre covers about 0.31 degrees (0.37 at M1's 320x180). When a low-resolution perspective camera turns, every surface's projection moves by a non-integer number of pixels. Point sampling and rasterization then pick a slightly different set of texels and edge pixels each frame. Stair steps reshape, thin features blink, and textures appear to swim. That's pixel crawl.

An orthographic camera avoids it by moving in whole-pixel steps (and shifting the upscaled image by the sub-pixel remainder), because an orthographic shift moves every depth by the same screen distance. A perspective rotation isn't a translation of the image: at the edge of a 90 degree horizontal view, content moves about twice as far as at the centre. So no screen-space shift can make a turning perspective view rigid across the whole screen.

### 8.2 Known approaches

| Approach                                                                 | Rotation | Translation | Cost and problems                                                                                                     |
|--------------------------------------------------------------------------|----------|-------------|-----------------------------------------------------------------------------------------------------------------------|
| Orthographic snap plus sub-pixel display offset (t3ssel8r; ProPixelizer, UPixelator) | n/a (orthographic only) | Exact | Doesn't apply to perspective.                                                                 |
| Naive low-resolution perspective                                         | Crawls   | Crawls      | The baseline.                                                                                                         |
| Surface-stable shading: texel-snapped lighting, texel-space dither, point-sampled mips, LOD | Partial | Partial | Removes shading crawl and distance noise. Leaves edge and texel-boundary crawl. Needed in every approach.          |
| Texel marching (tesseractcat, "Shadowglass 3D pixel-art style"): low-resolution cubemaps from fixed origins, screen-space ray march through a depth cubemap to reproject | Stable (cube is world-aligned) | Mostly stable between re-renders | Disocclusion holes, a guessed depth thickness, edge shimmer from the fallback cube, about 36 face renders per frame unoptimized. |
| Texel splatting (Ebert, arXiv 2603.14587, 2026): cubemap at a grid-snapped probe origin, each texel splatted as a world-space quad, Bayer cross-fade between probes | Stable | Stable within a probe cell | Disocclusion is the main open problem; animated geometry and LOD are listed as future work. Under 4 ms on an RTX 4090 at 384² per face. Cube texels vary in angular size by up to 2x across a face, so apparent pixel size changes with view direction. |

What Shadowglass itself does isn't published. Its developer describes it as a stable perspective camera achieved by several techniques together, with point filtering and LUTs only the surface layer. Both cubemap methods come from people reproducing that look. Their key insight is that a pixel grid anchored to world directions, rather than to the screen, doesn't move when the camera rotates.

### 8.3 Proposal: the anchored canvas

Oxel keeps the cubemap methods' key insight but drops the cube. It rasterizes onto a single image plane anchored to a world orientation near the view direction, and re-anchors in discrete steps.

1. **Anchor.** The anchor is an orientation `A` (yaw, pitch, roll) taken from a fixed lattice with step `q` (default 2 degrees), and it defines an image plane at focal distance `f = (h/2) / tan(vfov/2)` canvas pixels. Canvas pixel `(i, j)` on that plane always shows the same world direction, as long as the anchor doesn't change.
2. **Window.** The canvas window is centred on the anchor's axis and stays fixed while the anchor holds. Its margins are measured numerically so that every view the thresholds accept fits inside it. The world pass renders that window with an off-axis projection, orientation `A` and the camera's true position. Because the window doesn't move, the rasterizing projection is bit-identical between frames of one anchor. A window that followed the view in whole pixels would change the projection's offset, and the rasterizer's sub-pixel snapping turns those rounding differences into whole flipped columns along vertical edges (measured in the prototype: 0.45% of pixels per frame). Internal resolutions must be even, so the screen centre falls on a canvas pixel corner and the display transform at rest is an exact whole-pixel upscale.
3. **Display transform.** The homography `H = K_screen * R_camera * A^-1 * K_canvas^-1` maps canvas pixels to screen pixels. The present pass inverts it per display pixel. Geometry on screen is exactly what the true camera sees, while the pixels themselves are canvas pixels.
4. **Re-anchoring.** When the angle between the camera's forward vector and the anchor's exceeds `theta` (default 3 degrees), or the twist about the view direction exceeds `phi` (default 3 degrees), or the view no longer fits the window, the anchor moves to the camera orientation snapped to the lattice (or to the camera itself if the snapped orientation is already outside the thresholds). Snapping to a lattice means returning to an orientation brings back the same anchor and the same image, and the threshold gap is the hysteresis.

What it gives:

* **Turning within a cell is crawl-free by construction.** For pure rotation, the anchor and camera position are unchanged, the window moves by whole pixels on a fixed plane, and every canvas pixel keeps its world direction. The rasterized content is identical, apart from floating-point ties, which the metric measures. On screen, the pixels slide smoothly with the world, the way t3ssel8r's offset slides an orthographic image, but for perspective and for all three rotation axes, roll included.
* **Uniform pixels where you look.** Because the anchor stays within a few degrees of the view direction, canvas pixels near the screen centre are within about 1% of square. The distortion grows toward the edges, to roughly `1 +/- 2*theta` in pixel scale (about 10% at theta = 3 degrees), and resets on every re-anchor. Cubemaps instead vary up to 2x with view direction.
* **Exact integer upscale at rest.** When the camera sits on a lattice orientation, `H` is a pure integer scale.
* **Everything else works unchanged.** It's an ordinary forward rasterizer into one target, so dynamic and animated objects, viewmodels, mesh and animation LOD, and shadows need no special handling. Its cost is one canvas somewhat larger than the screen (about 1.5 times the pixel count at M1's 320x180).
* **Moving objects share the grid.** Objects render into the same canvas, so they move over the world's pixel grid, not the screen's.

What it costs:

* **A re-anchor is a pop.** Every canvas pixel is re-rasterized from a direction a few degrees away, so that frame crawls like the naive renderer, and edge pixels change shape. Turning slowly at one centre pixel per frame re-anchors about every 8 frames, and fine aiming much less often. That's measured, not assumed. Mitigations for the prototype to try:
  * a larger `theta` (fewer pops, more edge distortion)
  * opportunistic re-anchoring once past `theta/2` on frames that already carry large motion (fast turns, steps), which masks the pop
  * a 2 to 4 frame dithered cross-fade, as texel splatting does
* **A third-person orbit is only partly stabilized.** Orbiting moves the eye, so the translation part behaves as described next. The rotation part, which dominates for distant geometry, is still stabilized.
* **Translation is not stabilized.** The canvas is re-rasterized every frame from the true eye position. Parallax under perspective has no global snap, so edges and texel boundaries step as in any low-resolution renderer. Surface-stable shading (7.6) removes the shading and aliasing part. The rest is what the metric's translation paths measure. If it is unacceptable, the follow-up is texel splatting's translation idea: render from a grid-snapped eye and reproject. It's a known design with known disocclusion costs, and it fits on top of the anchored canvas.
* **Strict integer upscaling holds only at rest.** While the camera is off-anchor, canvas pixels are shown through a slight projective warp: the pixels slide and, at the edges, stretch by a few percent. That's the price of world-locked pixels under perspective rotation. With `nearest`, pixel widths can differ by one display pixel during motion, and the `sharp` filter removes that.

The stabilizer can be switched off (`--stabilize off`). The canvas then equals the screen, and the result is the naive baseline that every measurement compares against.

### 8.4 Pixel-crawl metric

Measured on the canvas pixels, since they're the unit the viewer perceives. Static geometry and static lights only. The metric runs with flicker and animated lights off.

For each frame pair (t-1, t) and each canvas pixel p in frame t with the static bit set:

1. Reconstruct the world point `X` from p, the view distance `D_t(p)` and the frame's exact projection (anchor, window, eye), all reported in `FrameInfo`.
2. Project `X` into frame t-1's canvas to get `q`. If `q` is off the previous screen, or any of the four pixels around `q` is outside the previous canvas, or the pixel containing `q` doesn't show a static surface within 2% of `|X - eye_{t-1}|`, then p is newly visible (disoccluded, or at the edge of the view) and isn't counted. Requiring the very pixel the point came from keeps occlusion changes (a silhouette sliding over the background) out of the count.
3. **Crawl:** p counts as crawl if its pre-fog colour differs from the pre-fog colour at `round(q)` in frame t-1. This is strict: it's zero exactly when the motion moved content rigidly by whole pixels, as an orthographic snap does.
4. **Shimmer:** p counts as shimmer if its colour matches none of the four pixels around `q`. This tolerant measure ignores sub-pixel edge stepping and catches aliasing, flicker and unstable shading, which look worst.

Reported per frame and summarized per path: considered pixels, crawl %, shimmer %, re-anchor count, and frames with any change. The pre-fog image is used because fog depends on camera distance by design. The numbers come from images read back to the CPU and are computed in Rust, so they're deterministic for a given driver.

A secondary display-level metric repeats the comparison at display resolution, with `sharp` and `nearest` presentation, to quantify pixel-width shimmer from the present pass.

### 8.5 Camera paths

Input scripts on a dedicated test scene, "crawl hall": textured walls, a floor, pillars, a sloped roof, and geometry from 1 m to 120 m away, with one static shadowed light.

| Path          | Motion                                                     |
|---------------|------------------------------------------------------------|
| `idle`        | No input for 120 ticks.                                    |
| `yaw-slow`    | Yaw at 0.05 degrees per tick (sub-pixel per frame), 600 ticks. |
| `yaw-medium`  | Yaw at 0.4 degrees per tick (about 1 pixel per frame).    |
| `yaw-fast`    | Yaw at 3 degrees per tick.                                 |
| `pitch`       | Pitch sweep from -45 to +45 degrees at 0.3 degrees per tick. |
| `yaw-pitched` | Yaw at 0.4 degrees per tick while pitched down 40 degrees. |
| `roll`        | Roll from -15 to +15 degrees and back.                     |
| `strafe`      | Strafe at 1 m/s past a wall 2 m away.                      |
| `walk`        | Walk forward at 4 m/s.                                     |
| `orbit-slow`  | Third-person orbit at 0.1 degrees per tick, 3 m boom.      |
| `orbit-medium`| Third-person orbit at 0.4 degrees per tick, 3 m boom.      |
| `orbit-tight` | Orbit in a 2 m corridor, so the boom shortens against walls. |
| `play`        | Recorded mixed walking and looking, 1200 ticks.            |

### 8.6 Targets

Set from the prototype's measurements (`docs/stability.md`), approved 2026-11-07. Two baselines appear: `raw` is the naive renderer without surface-stable shading, and `surface` is the naive renderer with it. Canvas percentages are of static pixels visible in both frames. "At 3x" means the display-level metric with point-sampled presentation.

| Measure                                                              | Target                                                        | Measured (anchored, 3 degrees) |
|----------------------------------------------------------------------|---------------------------------------------------------------|--------------------------------|
| `idle`: changed pixels                                               | 0                                                             | 0                              |
| Rotation paths, frames without a re-anchor: crawl                    | 0                                                             | 0                              |
| Rotation paths overall (`yaw-*`, `pitch`, `yaw-pitched`, `roll`): crawl | at most 15% of `raw`; at most 1.6%                         | 7.6% of raw; 1.227%            |
| Rotation paths overall: shimmer                                      | at most 10% of `raw`; at most 0.16%                           | 1.6% of raw; 0.071%            |
| Sunlit outdoor scenes turning in place (`yaw-slow`, `yaw-medium`): crawl and shimmer | at most 1.6% crawl; at most 0.25% shimmer       | yard 0.945% / 0.174%           |
| Standing-height Haven street turn over generated terrain (exception below): crawl and shimmer | at most 3.49% crawl; at most 1.342% shimmer | 3.172% / 1.220% |
| Translation paths (`strafe`, `walk`): crawl and shimmer              | no worse than `surface` on the canvas; shimmer at most 0.75%  | 10.20% / 1.14% (surface 10.28% / 1.22%) |
| Translation, at 3x                                                   | within 10% of `surface`                                       | walk shimmer 9.18% (surface 8.49%) |
| Orbit paths (`orbit-*`): crawl and shimmer                           | no worse than `surface`; shimmer at most 0.5%                 | 7.63% / 0.546% (surface 9.88% / 0.699%) |

The Measured column is the physically based look at 384x216 (`docs/stability.md`, WP-0022); the 3x row is still the palette prototype's. The rotation targets also hold for the demo's gallery turning in place at the `yaw-slow` and `yaw-medium` speeds (`oxel sky --crawl`): 1.079% / 0.105%. Sunlit outdoor scenes get their own row: the sunlit yard turning at those speeds measures 0.174% shimmer, over the 0.16% indoors, and 0.25% is that plus slack as a regression guard. Sharpness comes first: a coarser mip would bring the yard under 0.16% (0.137% at a half-level bias), but it visibly softens the stones and the floors and drops about a tenth of a room view's colours, so some rotation shimmer outdoors, where far paving reaches texels near a pixel across, is accepted for it. The absolute bounds are regression guards with room for driver differences. CI runs the paths on lavapipe and fails on any miss (`crates/oxel-tool/tests/crawl.rs`); the continuous-tone look still misses the translation and orbit shimmer ceilings, and the tests hold those paths to their measured values instead. Translation is not stabilized beyond surface-stable shading. If the game shows visible swimming while walking, the next levers are hysteresis on the distance-based mip selection (7.6), then texel splatting's snapped-eye reprojection.

The Haven exception applies only to the original standing-height turn in
place on the settlement street over generated terrain: the camera, full
look, path and metric in `games/demo/tests/terrain.rs::street_full_probe`,
120 frames at 0.4 degrees per frame, theta = phi = 3 degrees and the
2-degree lattice. It retains zero crawl between re-anchors and holds the
landed 3.172% crawl / 1.220% shimmer to about 10% headroom, the same rule
as the ridge guard; all other targets and valley/ridge near-ground guards
are unchanged (`make terrain-street`, [evidence](docs/street-turn.md)).
Primary-texel selection for near ground at grazing angles dominates the
measured residual; WP-0091 rejected float and packed canonical grids costing
45.75 / 3.11 ms and 50.22 / 3.09 ms (software / RTX), against a loaded
44.60 / 1.65 ms baseline, leaving a sparse, branch-aware dynamic field
unbuilt. Sharpness takes priority: the fully averaged endpoint still
measured 1.5348% / 0.3724% and visibly removed detail.

### 8.7 Prototype plan (milestone M1, step 4)

1. Build the crawl hall from engine test primitives: boxes with a checker texture and a stone texture at 16 texels per metre. No asset formats are needed yet.
2. Implement the metric and the paths, and measure the naive baseline with and without surface-stable shading.
3. Implement the anchored canvas and the display transform, then measure.
4. Sweep `theta` over 2, 3, 5 and 8 degrees, `nearest` versus `sharp`, and the three re-anchor mitigations. Look at frame sequences, captured at display resolution as contact sheets, for each variant.
5. Write the results into `docs/stability.md` (numbers, chosen defaults, sample frames) and stop for approval before building further on it.

If the anchored canvas misses its targets or looks wrong, the fallback is the naive renderer plus surface-stable shading, with texel splatting evaluated as a separate prototype. That decision changes this spec, so it's brought back first.

### 8.8 Frame-to-frame state and saves

Some render choices hold from one frame to the next so they don't pop or flicker; a frame then depends on earlier frames, not on the snapshot alone. For a load to draw the same frames as a run that never stopped (5.20), that state travels with the save.

* **Inventory.** The renderer's frame-to-frame state is `oxel_render::RenderState`: the stabilizer's anchor (8.3), each light's held point on its 1/16 m grid, the held set of lit lights, the shadow slot each light keeps, each model's held LOD, and each animated body's held sampling band. Everything else is either rebuilt each frame and never read back (attachment transforms, the last frame's camera), a pure cache whose rebuilt contents are identical (sampled joints, shadow levels), or a function of the snapshot (sky, atmosphere and exact resident water with its looks).
* **Shadow caches are eye independent.** Cached shadow faces and sun cascades are drawn with each caster placed relative to its light or cascade centre, never relative to the eye, so a cached face holds the same depths whichever frame first drew it.
* **Saving.** `Renderer::state()` returns the state the last frame leaves; `RenderState::to_ron` writes it as a versioned RON value. The headless runner's `--save-at` stores it in the save as an optional `render` section beside the simulation state (`save::with_render`). The simulation never reads it, and a save without it still loads.
* **Loading.** The headless runner's `--load` reads the section (`save::render_of`) and calls `Renderer::resume` before the first frame. A section of another version is ignored with a warning and the renderer starts fresh. Re-drawing the saved tick from the saved state is idempotent: every held choice is a fixed point of its own hysteresis.
* **General.** The section stores the anchor rotation itself, not the rule that produced it, so the re-anchor rules and `theta`/`phi` can change without touching saves; the version bumps only when the fields change.

## 9. Data formats

All formats are RON. Every struct has `#[serde(deny_unknown_fields)]`, so a typo is an error, and optional fields have documented defaults. Names refer to other assets by path stem within their kind: `"slate"` in a material's `texture` means `assets/texture/slate.ron`.

### 9.1 Palette (`assets/palette/*.ron`)

Palettes only name colours for text textures (9.2): the renderer draws in full colour and has no palette stage.

```ron
Palette(
    colors: [
        ("void",    "#0a0c12"),
        ("slate_0", "#1c212c"),
        ("slate_1", "#2c3442"),
        ("slate_2", "#435064"),
        ("slate_3", "#64748a"),
        ("oak_0",   "#2f2a10"),
        ("oak_1",   "#5c4a22"),
        ("oak_2",   "#8a6c34"),
        ("brass_1", "#7a5a22"),
        ("brass_2", "#c49a44"),
        ("glow_0",  "#f0b45a"),
        ("glow_1",  "#ffe2a0"),
    ],
)
```

At most 256 colours. Order is preserved, and names are unique.

### 9.2 Texture (`assets/texture/*.ron`)

```ron
Texture(
    palette: "demo",
    keys: [('#', "slate_0"), ('.', "slate_1"), ('o', "slate_2"), ('+', "slate_3")],
    transparent: None,          // or Some('-')
    rows: r#"
        ################
        #oo.ooo+#oo+oooo
        #o.ooooo#ooo.o.o
        #.......#.......
        ################
        ooo#oo+ooo.#ooo+
        o.o#ooooo.o#o.oo
        ...#.......#....
        ################
        #oo+oo.o#o.ooooo
        #ooooooo#ooo+o.o
        #.......#.......
        ################
        o+o.#ooooo.o#ooo
        oooo#.oo+ooo#o.o
        ....#.......#...
    "#,
)
```

One character per texel. Leading and trailing whitespace on each row is ignored, and rows must be equal length. Width and height are each 8, 16 or 32. A key may not be whitespace, since rows are trimmed. Text textures are a cheap way to author a small albedo map (a pattern on cloth, a sign) as text; a material uses one as its albedo, with flat roughness and metalness (9.3).

### 9.3 Material (`assets/material/*.ron`)

A material is a physically based surface. Exactly one of three sources says what it looks like:

```ron
// A map set: two PNGs beside this file (scanned or baked).
Material(
    base: "stone.base.png",     // sRGB albedo, ambient occlusion in alpha
    surface: "stone.surface.png", // normal x, normal y, roughness, metalness
    height: "stone.height.png", // optional: 8-bit grey, white at the surface (parallax, 7.6)
    depth: 0.04,                // metres from white down to black; with height only, above 0, at most 0.1
    displace: 1.0,              // optional, with height only: displaced geometry (9.5) sinks by depth times this;
                                //   default 1, 0 turns it off, depth times it at most 0.1; parallax keeps depth
    texel_density: 256,         // texels per metre; default 256 for maps
    alpha: Opaque,              // Opaque | Cutout (base alpha is coverage, not occlusion)
    skin: false,                // shaded as skin (7.6); not with emissive
)

// A flat colour: glow, brass trim, simple props.
Material(
    color: "#c49a44",
    roughness: 0.35,            // 0 to 1; default 0.6
    metallic: 1.0,              // 0 to 1; default 0
)

// A text texture (9.2) as the albedo.
Material(
    texture: "cloth",
    roughness: 0.9,
    texel_density: 16,          // default 16 for text textures
    alpha: Opaque,              // Opaque | Cutout | Dither(level: 8)   (level out of 16)
    emissive: false,            // lit by nothing; glows in its colour times Look.emissive
    double_sided: false,
    foliage: false,             // thin-leaf wrapped diffuse (7.6); default false
)
```

* **Map sets.** Both PNGs are 8-bit RGBA, square, the same size, and a power of two up to 512. The normal is tangent-space, x and y stored as `0.5 + 0.5 * n`, z rebuilt. `roughness` and `metallic` apply only to flat and text-textured materials; a map set carries its own. Each set is made by a committed recipe and its packed PNGs are committed beside the RON file: a CC0 scan (ambientCG, Poly Haven) fetched by a script that records its page, URL, licence and SHA-256 in `SOURCES.txt` beside it and packed by `oxel look-maps`, or a Blender script that bakes it.
* **Map layers.** A game may load at most 256 distinct map sets, within the default device array-layer limit and a 768 MiB map budget at 512x512 with all mip levels. Arrays allocate only the loaded layers. Sets with byte-identical base, surface and optional height files and the same height depth share a layer; material names and displacement scales do not affect sharing. Layers follow first occurrence in material validation order. Exceeding the limit reports the first excess material file and line.
* **Height maps.** A map set may add a height map: an 8-bit greyscale PNG the size of its pair, white at the surface and black `depth` metres below it, which gives the surface depth by parallax occlusion (7.6). A scan's displacement map is packed by `oxel look-maps`, stretched to the full byte range, so `depth` is the distance from its highest texel to its lowest. Deeper relief than 0.1 m is real geometry.
* **Displacement scale.** Optional `displace` defaults to 1.0 and scales geometric sinking alone (9.5), leaving parallax depth unchanged. An explicit value requires a height map, must be finite and nonnegative, and `depth * displace` must be at most 0.1 m. Zero keeps the base geometry.
* **Arrays.** Every material, flat, text-textured or mapped, becomes one layer of two 512x512 arrays and a one-byte height array (all white without a height map), tiled to fill the layer, so the layer's mip `k` is the material's own mip `k` (7.6). Height mips are plain averages.
* **Validation** (5.6) names the file and field: a map that is missing, not a PNG, not square, not a power of two, too large, or a different size from its pair; a height map that isn't 8-bit greyscale, a height map without `depth` or `depth` without one, either on a material without a map set; more or fewer than one source; a value out of range; and an unknown material named by a model, body or scene.

### 9.4 Transforms (shared)

```ron
(pos: (0.0, 1.5, 0.0), rot: (90.0, 0.0, 0.0), scale: (1.0, 1.0, 1.0))
```

`rot` is (yaw, pitch, roll) in degrees. Every field defaults (zero position, no rotation, unit scale), so `()` is the identity.

These transforms also place `Card` parts (9.5): their local XY plane rotates
with the part; `Material.foliage` changes shading, not the transform.

### 9.5 Model (`assets/model/*.ron`)

A model is either a list of named primitive parts, or a static glTF binary (`assets/model/*.glb`) mapped to engine materials. Mixing `parts` and `mesh` in the same definition is a build error.

#### Primitive models

Each part is a primitive or an operation on earlier parts, with materials assigned per named face. UVs are generated per face by projecting onto the face plane at the material's texel density, so every surface has the same texel size in metres and exact `T`/`B` vectors for texel snapping.

```ron
// A lamp on a post, with a brass ring array and levels of detail.
Model(
    parts: [
        (
            name: "foot",
            shape: Cylinder(radius: 0.2, height: 0.08, sides: 8),
            material: { "*": "brass" },
            at: (pos: (0.0, 0.04, 0.0)),
        ),
        (
            name: "pole",
            shape: Lathe(profile: [(0.05, 0.0), (0.04, 0.2), (0.035, 1.7)], sides: 6),
            material: { "side": "brass", "top": "brass" },
            at: (pos: (0.0, 0.08, 0.0)),
        ),
        (
            name: "bracket",
            shape: Extrude(outline: [(0.0, 0.0), (0.14, 0.0), (0.14, 0.03), (0.03, 0.03), (0.03, 0.1), (0.0, 0.1)], depth: 0.02),
            material: { "front": "brass", "*": "oak" },
            at: (pos: (0.0, 1.7, 0.0), rot: (-90.0, 0.0, 0.0)),
        ),
        (
            name: "glass",
            shape: Box(size: (0.12, 0.16, 0.12)),
            material: { "*": "glow" },
            at: (pos: (0.0, 1.86, 0.0)),
        ),
        (
            name: "rings",
            shape: Array(part: "ring", count: 3, step: (0.0, 0.5, 0.0)),
            at: (pos: (0.0, 0.5, 0.0)),
        ),
        (
            name: "ring",
            shape: Cylinder(radius: 0.05, height: 0.02, sides: 6),
            material: { "*": "brass" },
            hidden: true,               // used only by Array
        ),
    ],
    lod: [
        (below_px: 40, sides: 0.5),     // halve `sides` on round shapes
        (below_px: 10, drop: ["rings", "bracket"]),
        (below_px: 1, cull: true),
    ],
)
```

First-milestone primitives:

| Shape                                   | Faces                                  |
|-----------------------------------------|----------------------------------------|
| `Box(size)`                             | `+x -x +y -y +z -z`, aliases `top bottom sides` |
| `Cylinder(radius, height, sides)`       | `side top bottom`                      |
| `Cone(radius, height, sides)`           | `side bottom`                          |
| `Sphere(radius, sides, rings)`          | `side`                                 |
| `Lathe(profile, sides)`                 | `side top bottom`: profile segments facing more up than sideways are `top`, more down are `bottom`; ends with a nonzero radius are capped as `top` and `bottom`. The profile runs bottom to top around the outside. |
| `Extrude(outline, depth)`               | `front back edge`                      |
| `Wedge(size)`                           | `slope back bottom sides`              |

M3 adds `Card(size: (width, height))`, face `front`: a zero-thickness XY
rectangle centered on X, based at Y=0, with front normal +Z. Both dimensions
must be finite and positive. As with other shapes, `double_sided` materials
add the reverse face; `foliage: true` selects thin-leaf shading (7.6).

First-milestone operations: `Mirror(part, axis)`, `Array(part, count, step)`, and transforms on every part. `"*"` is the fallback face name. A material key that matches no face the shape produces is an error. CSG booleans and bevels are deferred until a model needs them. Seeded generators are shapes too: `Rock(seed, size, detail)` produces a low-poly sphere with seeded jitter, the same rock at every level of detail.

Displaced faces: at build time, every face of a model or scene brush whose material has a height map and a depth, and isn't `double_sided`, is displaced, at levels with `sides` of 0.5 or more (7.9). Each face is cut into triangles by halving each triangle's longest edge at its midpoint until no edge is longer than the level's edge length, 0.2 m at full detail and `0.2 / sides` below it, so long thin faces become well-shaped triangles; every edge longer than the length is halved whichever triangle it belongs to, so two faces sharing an edge cut it alike. If the model's displaced faces would make more than 4,000 triangles times `sides` squared, the edge is lengthened until they fit: shadow faces draw the spatial ranges whose conservative bounds reach them, at the light-selected LOD, so this cap limits both shadow work and visible geometry (measurements in `docs/performance.md`). Every vertex then sinks inward, never outward, by its faces' height maps: each face samples the mean height over a square half an edge across at the vertex's texture coordinate, and the vertex moves along the sum of its faces' normals so that each face's plane sinks by the mean of those samples. A sample sinks by the material's `depth` times its `displace` (9.3) where the height map is black. Because surfaces only sink, a deep `displace` also shrinks a small shape such as a rock a little. Coincident vertices receive identical movement, so the edges of a shape stay closed. Two kinds of vertex stay at the base shape: those on a rim, an edge with no matching edge on another displaced face (a displaced face meeting a flat one, an open edge), and those lying on a face that isn't their own, where parts touch (a wall standing on a floor, a lintel's end against a wall). Both sides of a contact therefore meet on the base plane, and no slit opens between them. Parallax (7.6) still runs on displaced faces at the material's full depth, so low-frequency relief appears in both geometry (scaled by `displace`) and parallax. Rocks are displaced the same way when their material has a height map. Colliders and navigation geometry are the base shapes (5.9).

Texture coordinates are an isometric projection onto each face's own plane at the material's texel density, taken after the part's transform, so texels keep their size on tilted, scaled and round faces; round sides wrap the texture around without seams between columns. Materials with `double_sided` get a back-facing copy of each face.

#### Static glTF models (`assets/model/*.glb`)

For organic or sculpted shapes (trees, flora, hero props) that need smooth normals, branching silhouettes, or custom UV layouts, a `Model` may reference a committed embedded `.glb` file beside `assets/model/*.ron` and map every glTF material name used by its meshes to an engine material:

```ron
Model(
    mesh: "oak.glb",
    materials: {
        "bark": "oak_bark",
        "leaves": "oak_leaf",
    },
    lod: [
        (below_px: 48.0, mesh: 1),
        (below_px: 8.0, cull: true),
    ],
)
```

* **Validation and geometry.** Only embedded glTF 2.0 binaries (`assets/model/<name>.glb`) with triangle-list primitives and valid non-cyclic strict-tree document node hierarchies (whose selected scene roots have no parents) are accepted. Authored `NORMAL` vectors must be finite and non-zero in both mesh and transformed space; when `NORMAL` is omitted, flat per-triangle normals are emitted (glTF 2.0 §3.7.2.1). Textured engine materials require `TEXCOORD_0`, scaled at load time into the material's texel space with derived per-vertex `T`/`B` vectors. `double_sided` materials duplicate each triangle with flipped winding and inverted normals while preserving UVs. Material mappings in `materials` are validated against the LOD levels actually requested and built: every primitive material in those levels must be mapped, and every entry in `materials` must be used by at least one built level.
* **Levels of detail.** Level naming applies to the meshes selected from the default scene, falling back to the first scene when no default is declared (or all meshes in the file when the selected scene places none). When any selected mesh carries a `lod<k>` or `<prefix>.lod<k>` name, every selected mesh must name its level and `lod0` is required; otherwise all selected meshes belong to `lod0`. Each `lod` entry selects either `mesh: <k>` (`k >= 1`) or `cull: true` (at strictly decreasing positive `below_px` thresholds) and may not use `sides` or `drop`.
* **Displacement, collision, and loading.** Static glTF meshes are not automatically height-displaced at build time (surface relief uses normal maps and parallax) and generate no automatic `colliders` (games add explicit collision shapes where needed). Because loading reads binary assets alongside the RON definition, `oxel_asset::model::build_model`, `build_base`, and `colliders` reject `mesh`-backed `Model`s with `ModelError::ExternalMesh` and direct callers to `AssetSet::build_with`.

### 9.6 Skeleton, animation and skinned body (`assets/skeleton`, `assets/anim`, `assets/body`; milestone M2)

A skeleton names bones and their rest transforms relative to their parents. Hand-written skeletons serve procedural and rigid uses; a skinned body brings its own (below).

```ron
Skeleton(
    bones: [
        (name: "root"),
        (name: "hips",    parent: "root",  at: (pos: (0.0, 0.95, 0.0))),
        (name: "chest",   parent: "hips",  at: (pos: (0.0, 0.25, 0.0))),
        (name: "head",    parent: "chest", at: (pos: (0.0, 0.32, 0.0))),
        (name: "arm_r",   parent: "chest", at: (pos: (-0.2, 0.22, 0.0))),
        (name: "fore_r",  parent: "arm_r", at: (pos: (0.0, -0.28, 0.0))),
    ],
)
```

An animation keys bones of one skeleton at integer ticks. Keys are offsets from the skeleton's rest pose, measured in the body's own axes as it stands at rest (X right, Y up, Z back), whatever way each bone points, so the same numbers mean the same motion on every rig. A rotation key (yaw, pitch, roll in degrees, the convention of 9.4) turns the bone about its pivot by that much about those axes; a position key moves it that many metres along them; both are carried along by its parents' motion. With `W` the bone's rest rotation in body space and `K` the key's rotation, the posed local rotation is `rest_local * (W^-1 * K * W)`, and the posed local position is the rest position plus the key's offset turned into the parent's rest frame. A bone without a track stays at rest. `Linear` interpolates (rotations by slerp), `Step` holds; before its first key a track holds the first value, and past its last key a track holds that value until the clip ends. A looped animation then starts again from its first keys, so a seamless loop repeats its first key at `length`; an unlooped one holds.

```ron
Anim(
    skeleton: "humanoid",
    length: 48,                         // ticks
    looped: true,
    interp: Linear,                     // Linear | Step
    tracks: [
        (bone: "arm_r", rot: [(0, (0.0, 20.0, 0.0)), (24, (0.0, -20.0, 0.0)), (48, (0.0, 20.0, 0.0))]),
        (bone: "hips",  pos: [(0, (0.0, 0.0, 0.0)), (12, (0.0, -0.02, 0.0)), (24, (0.0, 0.0, 0.0))]),
    ],
)
```

Optional `events: [(18, "strike")]` carries named events as immutable clip data. Omit the field when empty. Build validation requires non-empty names (not whitespace only), unique names per tick, and ticks in `0..=length` for non-looping clips or `0..length` for loops. Different names may share a tick, and a name may recur at different ticks; file order is preserved and need not be chronological. Tick zero occurs at playback start and at each loop wrap. A non-looping endpoint occurs once at `length`; holding the last pose produces no more events. `AnimData.events` exposes the authored pairs, and `events_at(elapsed)` queries names at one integer elapsed tick without storing state; consumers query each elapsed simulation tick once. Games access the clip through the generated `anim::<NAME>` typed ID in `AssetSet.anims`; event-bearing clips also generate `anim::events::<NAME>: &[(u32, &str)]` constants for access without loading assets. Events are independent of rendered poses and animation LOD.

A skinned body is a RON file naming the glTF its script exported, with its materials. For a humanoid, the script, `bodies/<name>.py` at the game's root, builds the body with Blender and MPFB2 from slider values written in it, smooth-shades it, decimates it to its three detail levels, keeps MPFB's game-engine rig, and exports `assets/body/<name>.glb`; `make bodies` runs every script on a machine that has Blender and MPFB2, and the outputs are committed, so builds need neither. Humanoid bodies are female by default (a project rule). MakeHuman and MPFB2 core assets are CC0; third-party clothes, hair and skins carry their own licences. Skins, eyes, brows, lashes, hair and clothes come from MakeHuman's CC0 system assets pack, fetched by `tools/bodies/fetch_makehuman.py` into `target/` at a pinned SHA-256; the script fits each proxy (`.mhclo`) to the body, gives it the body's weights, packs its maps into map sets (9.3) `material/<name>_<part>.{base,surface}.png`, and records every source file's URL, licence and SHA-256, and every output's SHA-256, in `assets/body/SOURCES-<name>.txt`. That pipeline is the engine's: the Blender library `tools/bodies/dress.py`. A game's script holds only its choices (sliders, height, proxies by MakeHuman path, map settings, levels) and hooks for its own mesh edits, finds the library through `$OXEL` (the oxel checkout, which `make bodies` sets; a game in another repository passes its path, for example `../oxel`), and calls `dress.export`; `docs/bodies.md` shows a minimal script.

```ron
Body(
    mesh: "woman.glb",
    materials: { "skin": "woman_skin", "hair": "woman_hair", "dress": "woman_dress", "boots": "woman_boots" },
    outfits: { "travel": ["dress", "boots"] },        // outfit -> garments (parts)
    outfit: "travel",                                  // what the body wears; none: no garments
                                                       // (a snapshot's Garments overrides it; bit i = i-th garment name in sorted order)
    lod: [(below_px: 90, mesh: 1), (below_px: 40, mesh: 2), (below_px: 1, cull: true)],
)
```

A body is several skinned parts sharing one skeleton and one joint palette: the body itself, the parts it always wears (eyes, brows, lashes, hair) and garments. Each glTF mesh is named `PART.lodK` (`body.lod0`, `hair.lod1`, `dress.lod2`); `body` is required, and every part has the same three levels. A part is a garment when an outfit names it; a part no outfit names is always drawn. Each triangle's glTF material maps by name to a material (9.3), usually a map set, through `materials`. A body triangle under garments carries the material `BASE~G1+G2` (for example `skin~dress+boots`): it is shaded as `BASE` and dropped when the body wears any of those garments, so skin never pokes through clothes. The export tags this way the body faces in each garment's MakeHuman delete group (the base-mesh vertices the garment covers), rather than deleting them, so the same glTF serves every outfit. `BodyData::dress(outfit)` assembles the levels for an outfit, so a game (and later equipment) picks what she wears; the RON's `outfit` is the default. Every vertex carries `TEXCOORD_0`; a textured material on a mesh without it is an error. Texture coordinates are scaled to texels of the material's map at load, and each face gets `T = dP/du` and `B = dP/dv` per texel for texel snapping (7.6). A double-sided material's triangles (hair cards, lashes) get back-facing copies at load.

The build checks the glTF: three `body` meshes of about 12,000, 6,000 and 3,000 triangles for humanoids or 6,000, 3,000 and 1,500 for quadrupeds, each with 25% tolerance (other parts must not gain triangles from one level to the next), every vertex with a normal and at most four joint weights summing to one, joints forming one tree, every glTF material mapped, and a humanoid body 1.4 to 2.1 m tall (petite to very tall characters). The rig must be fitted to its own mesh: every bone's rest position, composed to body space, lies inside the full-detail mesh's bounding box grown by 5 cm (joint centres sit inside the flesh, so 5 cm covers fitting error while a rig sized for another body fails); the error names the bone furthest outside, its position and the box. MPFB2 fits its rig from the `joint-*` vertex groups that come only with `detailed_helpers=True`. The outfits are checked too: a garment that is not a part, `body` as a garment, a material tag naming an unknown garment and an unknown `outfit` are errors at their place in the RON, as is a material whose map set is missing. The body's skeleton is registered as `skeleton/<name>`, so animations name it like any skeleton; a hand-written skeleton of the same name is an error. Animations for bodies are text keyframes (above) on the rig's bone names.

Generated quadrupeds use `creatures/<name>.py` recipes calling `tools/creatures/generate.py`. `make creatures` builds the mesh, skin, rig, materials and three detail levels without third-party sources, exporting `assets/body/<name>.glb` and `SOURCES-<name>.txt` beside the RON body. Outputs are committed; builds need no Blender. Any CC0 material maps use the source records of 9.3.

`Body.rig` defaults to `Humanoid`. `Quadruped` selects body mesh budgets of 6,000 / 3,000 / 1,500 triangles, with the existing 25% tolerance; other parts cannot gain detail. Human budgets and height checks are unchanged. `BodyData.height` remains the full-detail body's Y extent. A quadruped also reports shoulder height (the highest front upper-leg joint above the lowest foot joint in rest pose), required to be 0.6–1.0 m, and body length (the full body mesh's Z extent, including head and tail), required to be 0.8–2.5 m. All bones must fit the full-detail body bounds grown by 5 cm.

The stable required quadruped hierarchy is:

* `pelvis` is the root.
* `spine_01` → `spine_02` → `spine_03` descends from `pelvis`.
* `neck` → `head` → `jaw` descends from `spine_03`.
* `tail_01` → `tail_02` → `tail_03` descends from `pelvis`.
* Each leg has `upperleg_SUFFIX` → `lowerleg_SUFFIX` → `foot_SUFFIX` → `toe_SUFFIX`, for front left `fl`, front right `fr`, hind left `hl` and hind right `hr`. Front legs descend from `spine_03`, hind legs from `pelvis`.

Rest-space checks require shoulders above feet (+Y up), toes towards -Z, left leg joints strictly on -X and right leg joints strictly on +X (no centreline joints), the head forward of the neck and the front spine forward of the pelvis, and the tail behind the pelvis. Additional bones are allowed within the same tree and mesh-fit bounds. Missing bones and wrong parents fail with the body's file name.

Keyframe times are integer ticks. Procedural motion (sway, flicker, bob) is ordinary Rust in the game, driven by tick and seed.

### 9.7 Scene (`assets/scene/*.ron`, one chunk each)

```ron
Scene(
    chunk: (0, 0, 0),
    environment: (
        ambient: ("#5a6478", 0.03),   // sky light from above, linear; Look.ground sets light from below
        fog: Some((color: "#0a0d12", start: 2.0, end: 40.0)),   // height fog (7.8)
        // Outdoors only: an open sky with a sun (5.7, 7.5, 7.8). Defaults:
        // day_minutes 0 (the clock stands), latitude 45, declination 0, north 0,
        // haze 1, illuminance 8.
        sky: Some((hour: 9.5, day_minutes: 24.0, latitude: 45.0, declination: 10.0,
                   north: 20.0, haze: 1.0, illuminance: 8.0)),
    ),
    spawn: (pos: (10.0, 0.0, 18.5), rot: (0.0, 0.0, 0.0)),
    brushes: [
        // Level geometry; also static colliders. Brushes are model parts named
        // `brush<index>` unless given a `name` (needed only for Mirror and Array).
        (shape: Box(size: (12.0, 0.2, 16.0)), at: (pos: (10.0, -0.1, 12.0)),
         material: { "top": "tiles", "*": "slate" }),
        (shape: Box(size: (0.4, 3.0, 16.8)), at: (pos: (3.8, 1.5, 12.0)),
         material: { "*": "slate" }),
    ],
    props: [
        (model: "lamp_post", at: (pos: (8.0, 0.2, 5.5))),
        (model: "barrel",    at: (pos: (14.2, 0.0, 19.3), rot: (40.0, 0.0, 0.0))),
        (model: "boulder",   at: (pos: (15.1, 0.0, 4.8)), generator_seed: Some(6)),
    ],
    lights: [
        (pos: (8.0, 2.3, 5.5), color: "#ffc27a", intensity: 1.6, radius: 11.0,
         shadows: true, flicker: Some((hz: 6, depth: 0.12, seed: 3))),
    ],
)
```

Positions are chunk-local metres, rotations (yaw, pitch, roll) in degrees. Props are static unless the game spawns them as entities, and their scale must be uniform. A scene's brushes build into one model named `scene/<name>`, placed after the models from files, and its props and brushes are the chunk's colliders. Colours are sRGB hex; ambient and light intensities multiply them in linear light, as HDR radiance before the game's exposure and tone map (5.8). `flicker` is seeded value noise: the intensity dips by up to `depth`, moving to a new level `hz` times a second. The asset build checks that every reference resolves, every value is in range, and no two scenes fill the same chunk; `SceneChunks` serves them to the game as chunks. A prop's `generator_seed` reseeds the model's seeded shapes (its `Rock` parts), so one rock model gives many rocks: each distinct model and seed builds one variant model, named `<model>#<seed>` and placed after the models from files and before the scene's brushes, and a seed on a model with nothing seeded is an error.

`sky` makes the scene outdoors. `hour` is the local solar time it opens at; `day_minutes` is how many real minutes a game day lasts (the game's clock reads it; 0 stops the clock); `latitude`, `declination` (the season) and `north` (the yaw of north from -Z, degrees) place the sun's path; `haze` scales the air's aerosols; `illuminance` is the sun's light above the atmosphere in the same linear units as light intensities. The build checks `0 <= hour < 24`, `0 <= day_minutes <= 10000`, `|latitude| <= 90`, `|declination| <= 23.5`, `|north| <= 360`, `0 <= haze <= 10` and `0 < illuminance <= 1000`. Outdoors, the sky lights the shade (7.6), so `ambient` is only a trace.

### 9.8 Input script and recording (`*.input.ron`)

```ron
InputScript(
    seed: 42,
    ticks: 600,
    segments: [
        (from: 0,   to: 119, hold: [Forward]),
        (from: 120, to: 299, look: (4, 0)),            // mouse counts per tick
        (from: 300, to: 300, press: [Use]),
        (from: 301, to: 599, hold: [Forward, Left], look: (0, -1)),
    ],
)
```

Action names are the game's `Action` variants, checked when the script is compiled. Recordings use the same format, with run-length segments merged automatically.

An optional `scene: Some("island")` field identifies the scene. It defaults to none and is omitted when absent, preserving existing recording bytes. `InputScript::record(seed, frames)` keeps its signature and starts without a scene. `play --record` attaches the client's optional scene. Replay and headless reject a named scene that differs from the client's (including a client with none); scene-less scripts are accepted in every scene.

### 9.9 State dump (`state-NNNNNN.ron`)

```ron
Dump(
    tick: 600,
    seed: 0,
    rng: (seed: 0, stream: 0, state: 6364136223846793006, inc: 1),
    resources: {
        "clock": (hour: 7, minute: 30),
    },
    entities: [
        (key: 2, components: {
            "Prop": (name: "column", pos: (6.5, 0.0, 8.0), rot: (0.0, 0.0, 0.0, 1.0), scale: 1.0),
        }),
        (key: 18, components: {
            "Lamp": (pos: (12.0, 2.3, 5.5), color: (1.6, 0.8631672, 0.31138855), radius: 11.0, shadows: true,
                     flicker: Some((hz: 6.0, depth: 0.12, seed: 3))),
        }),
    ],
)
```

### 9.10 Font (`assets/font/*.ron`)

```ron
Font(
    line_height: 10,            // pixels from one line's top to the next
    fallback: '?',              // drawn for characters the font lacks; default '?'
    glyphs: [
        (ch: '?', rows: "
            .###.
            #...#
            ...#.
            ..#..
            .....
            ..#..
        ", y_offset: 1),
        (ch: 'i', rows: "
            #
            .
            #
            #
            #
        ", y_offset: 2, advance: Some(2)),
    ],
)
```

A bitmap font for the UI (5.10), drawn as text like a text texture (9.2): one character per pixel, `#` ink and `.` empty, with leading and trailing whitespace on each row ignored and rows of equal length. `y_offset` (default 0) is the pixels from the top of the line to the glyph's first row; `advance` (default the glyph's width plus one) is how far the pen moves after it. The build checks that `line_height` is 1 to 64, that there are 1 to 256 glyphs with no character twice and no control characters, that each glyph is 1 to 32 pixels wide and 1 to 64 high with only `#` and `.`, that `y_offset` is at most 64 and `advance` 1 to 64, and that the fallback has a glyph. `AssetSet::build` packs the glyphs into one square power-of-two RGBA8 atlas, white with the coverage in alpha, in a 16-column grid of cells sized to the largest glyph; cell 0 is solid white, for filled quads. A font is authored here as text, so its licence is the game's own; a font drawn from an outside bitmap font must come from a CC0 source, recorded in a comment in the file.

### 9.11 Modular kits and buildings (`assets/kit`, `assets/building`)

```ron
Kit(grid: 2.0, pieces: {
    "roof": (model: "roof"), // collision: Model is the default
    "chimney": (model: "chimney", collision: Box(((-0.4,3.4,-0.4),(0.4,5.8,0.4)))),
    "trim": (model: "trim", collision: None),
})
Building(kit: "house", pieces: [
    (piece: "roof", cell: (0,0,0)),
    (piece: "chimney", cell: (0,0,0)),
    (piece: "trim", cell: (0,0,0)),
], joins: [(0,1)])
```

`collision` applies to the entire reusable piece. Box min/max coordinates must be finite, strictly ordered on every axis and within 10000 metres. Its local box follows the placement rotation and building pose in both physics and navigation. `joins` defaults to empty and uses zero-based placement indices; a pair permits all selected collision shapes of those two placements to intersect. It grants no permission for any third placement or doorway obstruction. Socket `connections`, stair landing rules, room bounds and named openings are independent of joins. Visual-only pieces still contribute their original visible part bounds to doorway clearance. Models and their render meshes are unchanged by these policies.

## 10. Asset pipeline and preview tool

### Pipeline

```
assets/*.ron, *.glb --(build.rs: oxel_asset::build::compile)--> validated, assets.rs with typed IDs and embedded sources
                                                          |
              startup: AssetSet::build_with(SOURCES, BINARIES)
                                                          |
             meshes (per-face materials, T/B, LODs) + two material arrays with linear-light mips
                                                          |
                                         Renderer::new uploads once
```

* Validation is complete at build time. Runtime building can't fail on valid input, so failures there are bugs (`expect` with the invariant).
* Mesh building is deterministic, with the same vertex order every time, so mesh-level unit tests compare exact vertex and index counts and bounds.
* Reference assets: only CC0 sources, only as reference, never copied into `assets/`. Any reference used is noted in the asset file's header comment. The three exceptions (section 1) are committed with their recipes: body glTFs and their parts' map sets (9.6, fetched by `tools/bodies/fetch_makehuman.py`, recorded in `assets/body/SOURCES-<name>.txt` and exported by `make bodies`), generated creature body glTFs (9.6, Blender recipes under `creatures/`, no third-party sources, recorded in `assets/body/SOURCES-<name>.txt`, exported by `make creatures`), and material map sets (9.3), whose scans are fetched by `tools/look/fetch_scanned.py`, recorded in `SOURCES.txt` and packed by `make look-maps`.

### Preview (`oxel preview`)

Renders any asset to one PNG contact sheet with the real renderer, so its look can be checked.

* **Models:** a turntable of 8 yaw angles at two elevations (10 and 35 degrees), each tile rendered at 96x96 internal pixels with a fixed key light and ambient, through the same physically based path and tone map as the game. Each tile is integer-upscaled 3x. The tile row also shows LOD levels at their switch distances, a 1 m texel-density grid on the ground, and a label strip (name, triangle count, LOD sizes).
* **Textures:** the texture at 8x, its mip chain, and a lit cube using it.
* **Materials:** lit spheres and cubes, flat, text-textured or mapped.
* **Scenes:** four fixed overview cameras plus the spawn view.
* **Bodies:** the model turntable of the body in its outfit at rest, its levels at their switch distances, and three face close-ups (front, three-quarter, side) framing the head. Quadruped close-ups frame the composed rest-space `head` bone with a 0.32 m radius; humanoid framing is unchanged.
* **Animations (M2):** a frame strip at the asset's rate.

Previews are golden-tested too (section 11), so an asset change that alters its look shows up as a reviewable image diff.

### Gait cycles (`oxel anims`)

Humanoid sole-track baking applies only to humanoid bodies and clips; creature bodies and clips are excluded from that bake. The gait generator dispatches on `Body.rig`.

`oxel anims --assets DIR body/<name> --speeds 1.6,3.5,6.0 --out DIR/anim` writes a humanoid skinned body's player movement as text animations (9.6) on `skeleton/<name>`: `idle.ron` (a 3 s breath), and `walk.ron`, `run.ron` and `sprint.ron` at the given walk, run and sprint speeds in m/s, which should be the game's gait speeds.

* The rig needs MPFB's game-engine bones (`pelvis`, `spine_01` to `spine_03`, `head`, `thigh_*`, `calf_*`, `foot_*`, `ball_*`, `clavicle_*`, `upperarm_*`, `lowerarm_*`, `hand_l`); a missing one is an error naming it.
* Rest positions come from the body: each bone's rest transform composed to body space. Legs are planar two-bone IK in the body's (Y, Z) plane: the ball of a planted foot moves back at the gait's speed, so feet hold still when the body moves at that speed; the heel lifts before toe-off, the swing foot arcs forward, and the hips bob, lowered where a planted leg needs the reach. Swing height, stance placement and hip bob scale with the body's leg length; arms swing against the legs about their own elbow hinges.
* Output is deterministic (`libm`, fixed decimals), so regenerating is byte-identical. Each cycle loops, and its planted foot moves within 15% of its speed; tested at the demo's speeds on bodies from 1.4 to 2.1 m. A speed the legs cannot reach is an error, not a cycle. The demo's cycles come from `make anims`.
* The baked cycles describe a flat support plane. Runtime contacts and leg IK adapt them to terrain (5.15); turning in place uses procedural sole targets rather than additional authored clips. Both corrections consume simulation snapshot data and never feed posed bones back into movement.

Quadrupeds take two finite, positive, rising speeds (walk, run): `oxel anims --assets DIR body/<name> --speeds 1.0,2.5 --out DIR/anim`. Outputs are `<name>_idle.ron`, `<name>_walk.ron`, `<name>_run.ron` and `<name>_lunge.ron`, using the required quadruped bones (9.6). A 48-tick four-beat lateral walk plants each foot for 65% of its cycle; a 30-tick diagonal trot plants for 45%. A trot gives symmetric diagonal support without a gallop's spine flexion. Per-leg rest-space planar IK holds toes on the ground moving back at the selected speed; articulated feet and a small spine pitch supply reach, and the pelvis stays 3 cm below idle during locomotion. Lift begins in the last stance keys and the swing keeps the stance velocity across the contact intervals before a Hermite return, so feet don't skid as they land or lift. Unreachable speeds fail with the clip, speed and reach error. Idle has a 180-tick breath with a head and tail sway and fixed feet.

The 48-tick lunge springs forward with head and jaw motion, is non-looping and returns exactly to its starting stance. It contains exactly one named event, `events: [(18, "strike")]`, at 60 Hz (9.6). The header and `oxel_tool::anims::CREATURE_STRIKE_TICK` retain the generator timing; gameplay reads the validated clip event or generated typed event constant. Locomotion remains in place; the lunge's root displacement is visual and returns to zero.

Creature generation is deterministic (`libm`, fixed decimals), and cycle endpoints are identical. Tests sample every toe at eight samples per tick over the whole cycle, touchdown and toe-off included: planted toes stay within 1 mm of the ground with velocity error at most 15% of the selected speed, and the interior stance covers at least 25% of each cycle. Idle feet remain stationary. Tests cover the demo and rigs scaled independently to the supported shoulder-height/body-length endpoints (0.6 m / 0.8 m and 1.0 m / 2.5 m). All ordered pairs of idle, walk, run and lunge, at eight phases of each clip and with both clocks advancing, must keep every composed joint's consecutive-tick displacement during an 8-tick and a 12-tick linear crossfade within 1.5 times the largest single-tick step of the two clips involved. Human output remains byte-identical. `make anims` regenerates both demo bodies' clips; inspected creature frame strips live in `docs/`.

### Retargeted clips (`oxel retarget`)

`oxel retarget --assets DIR body/<name> --source CLIP.glb --out FILE` turns a motion clip made on another skeleton, such as motion capture, into a text animation (9.6) on `skeleton/<name>`. The source is a glTF binary of the source skeleton's bones as nodes at their rest pose with one sampled animation; `tools/anims/fbx_to_glb.py` makes one from an FBX with Blender. `--map mixamo` (the default and the only map) names Mixamo's bones onto the UE-style rig of 9.6's bodies: hips, three spine bones, neck, head, clavicles, arms, hands and three joints of each finger, legs, feet and toes; the body's other bones (in-between spine and neck bones, metacarpals, helpers) stay at rest.

* **Pose.** Each mapped bone of the body is first turned, about its joint, to point where its source bone points at rest (her A-pose arms raised to a T-pose, say), measured from each bone to the mapped bone it aims at; a bone that aims at none takes its nearest mapped ancestor's turn. At each output tick it then turns with its source bone's turn away from the source's rest, in the world. The keys are those poses as offsets from the body's rest in its axes, so the clip plays through the sampler unchanged. The source's axes are lined up with the body's by a turn about Y that takes its left-to-right shoulder line onto +X.
* **Hips.** The hips' height and sway are scaled by the body's hip height over the source's. Travel is taken out (the walker moves the body): the hips' mean horizontal velocity over the frames used, and then their mean horizontal offset. `--over-feet` measures the height from the lower foot instead of the floor, for clips in the air whose flight the walker already moves the body through; `--still-legs` holds the pelvis and legs at the first frame's pose, for an idle the stair stepping reads its legs from (it must not change with phase).
* **Timing.** `--from` and `--to` pick source frames, counted from 0. `--speed V` times the clip so the source's travel, scaled to the body, covers `V` m/s (a gait cycle at the game's gait speed); `--length N` resamples it to `N` ticks; otherwise it keeps its own pace at 60 ticks a second. `--loop` makes a seamless loop: the last key repeats the first.
* Output is a key every tick on every bone that turns, rotations to 0.01 degrees and positions to 0.1 mm. A mapped bone either rig lacks is an error naming it. Tested by retargeting onto a rig that rests where the source does, which must reproduce the source's world rotations to within key rounding.

## 11. Headless runner and test strategy

### Tiers

| Tier                | What                                                                                                   | Where                          |
|---------------------|--------------------------------------------------------------------------------------------------------|--------------------------------|
| Unit                | RNG vectors, input compiler, asset parsing and validation errors, mesh builder, material maps and mips, stabilizer math, crawl metric on synthetic images | `#[cfg(test)]` in each crate |
| Determinism         | Run a script twice in one process and once in a fresh process: dumps must be byte-identical. Committed dump goldens must match exactly. | `games/demo/tests/`, `crates/oxel-core/tests/` |
| Render golden       | Engine test scenes, game scenes and asset previews rendered on lavapipe and compared to committed PNGs | `crates/oxel-render/tests/`, `crates/oxel-tool/tests/` (previews and crawl), `games/demo/tests/` |
| Crawl               | Camera paths from 8.5 with the targets from 8.6                                                        | `crates/oxel-render/tests/`    |
| Windowed smoke      | Open a window, render 60 frames, exit. Local only, since CI has no display.                            | `make run ARGS=...`            |

### Golden images

* Golden tests choose the software adapter explicitly (`AdapterChoice::Software`: device type CPU, driver lavapipe), so they render on lavapipe locally even with the NVIDIA driver present. If lavapipe is missing, they fail with an install hint; they never skip silently.
* Comparison: a pixel differs when any channel differs by more than 8. Shading is continuous, so lavapipe's rounding can move a channel by a step or two; the tolerance absorbs that. A test fails when more than 0.1% of pixels differ (configurable per test). On failure, the test writes `actual.png`, `expected.png` and a highlighted `diff.png` to `target/oxel-test-out/<test>/`.
* `make golden` re-renders every golden on local lavapipe. CI is the reference: when local and CI Mesa versions disagree beyond the tolerance, `make golden-ci RUN=<id>` downloads that CI run's rendered images (`gh run download`), and those are committed.
* Goldens are 384x216 canvases (or a test's own size) or preview sheets, tens of KB each in full colour.

### Determinism rules (enforced)

* `clippy.toml` disallows `std::collections::HashMap` and `HashSet` (use `BTreeMap`/`BTreeSet` or `Vec`), `std::time::Instant::now` and `SystemTime::now`, and the f32/f64 transcendental methods (`sin`, `cos`, `tan`, `atan2`, `exp`, `ln`, `powf`, and so on). Those go through the `libm` crate (re-exported as `oxel_core::libm`). The few legitimate uses in `oxel-app` (frame pacing) carry `#[expect(clippy::disallowed_methods, reason = "...")]`.
* glam is built with `libm`, and rapier with `enhanced-determinism`.
* No threads touch simulation state. Chunk loading hands finished data to the tick through the require/resident rule (5.5).
* Simulation ticks never read wall-clock time, render state or file system state after startup.

## 12. CI

GitHub Actions, `.github/workflows/ci.yml`, on every push and pull request:

```yaml
name: ci
on: [push, pull_request]
jobs:
  check:
    runs-on: ubuntu-24.04
    steps:
      - uses: actions/checkout@v<current>
      - name: Toolchain
        run: rustup toolchain install stable --profile minimal -c rustfmt,clippy && rustup default stable
      - name: Lavapipe
        run: sudo apt-get update && sudo apt-get install -y mesa-vulkan-drivers libvulkan1
      - uses: actions/cache@v<current>
        with:
          path: |
            ~/.cargo/registry
            ~/.cargo/git
            target
          key: ${{ runner.os }}-cargo-${{ hashFiles('Cargo.lock') }}
      - run: make fmt-check
      - run: make lint
      - run: make test            # unit, determinism, golden and crawl tests on lavapipe
      - if: always()
        uses: actions/upload-artifact@v<current>
        with:
          name: oxel-test-out
          path: target/oxel-test-out/
```

* Only first-party actions (`actions/*`), pinned to their current major versions when the workflow is written.
* `target/oxel-test-out/` is always uploaded: the images of every golden that failed (actual, expected, diff, at paths mirroring the goldens) and `crawl.txt`. Goldens that failed only because of Mesa differences are refreshed from it with `make golden-ci`; matching goldens stay as they are, and `make golden` only rewrites goldens that no longer match.
* `make ci` runs the same three steps locally.

Make targets, on top of the standard set (`all build run test fmt lint clean install uninstall`):

| Target        | Purpose                                                      |
|---------------|--------------------------------------------------------------|
| `fmt-check`   | `cargo fmt --all --check`                                    |
| `ci`          | `fmt-check lint test`                                        |
| `golden`      | Re-render all goldens on local lavapipe                      |
| `golden-ci`   | Fetch goldens from a CI run (`RUN=<id>`)                     |
| `crawl`       | Run all camera paths and print the crawl table               |
| `crawl-tour`  | Crawl along the demo's tour, anchored and naive, and print `oxel crawl --report` |
| `profile`     | Stage timings along the demo's tour on the best adapter, presenting at 2560x1440 |
| `preview`     | `oxel preview` for `ASSET=...`, written to `target/preview/` |

`install` installs the demo binary (`APP = oxel-demo` in `config.mk`) and the `oxel` tool.

Local prerequisite: lavapipe (Arch package `vulkan-swrast`) must be installed on the development machine for golden tests.

## 13. Milestones

Milestones are named M1, M2 and so on. Versions follow the project's semver policy independently: each completed feature bumps the minor version, starting from 0.1.0. Each milestone ends with a git tag.

### M1: first walk

Walk through a small hand-authored area of the game in first or third person at 320x180, with stable pixels while turning, one shadowed torch, a palette LUT and fog, and a few text-authored props, all reproducible headless in CI.

| Step | Deliverable                                                                                                       | Done when                                                                                       |
|------|-------------------------------------------------------------------------------------------------------------------|-------------------------------------------------------------------------------------------------|
| 1    | Workspace scaffold: crates, Makefile, `config.mk`, `clippy.toml`, README, LICENSE, CI with fmt, clippy and tests | CI is green on an empty test suite with lavapipe installed                                     |
| 2    | Headless simulation: tick loop, `Sim`, hecs world, PCG32, input scripts, dumps, chunk interface with one chunk    | A scripted test game produces identical dumps across runs and matches committed dump goldens   |
| 3    | Headless rendering: `Gpu` with software adapter, canvas targets, one unlit pass, capture, PNG, golden harness, `headless` CLI | A box scene golden passes locally and in CI on lavapipe                                |
| 4    | **Stability prototype (gate):** crawl hall, metric, camera paths, naive baseline, surface-stable shading, anchored canvas, display transform, parameter sweep, `docs/stability.md` | Targets in 8.6 met or revised with approval                    |
| 5    | Assets: palette, texture, material, model formats; build-time validation and typed IDs; mesh builder with LODs; texture array with palette mips | Invalid assets fail the build with locations; mesh unit tests pass               |
| 6    | Preview tool: model, texture and material sheets                                                                  | Preview goldens for the first props pass                                                        |
| 7    | Lighting: point lights with toon bands, cube shadows, palette LUT, quantized fog, texel-space dither               | Lighting goldens pass; crawl targets still hold with lighting on                                |
| 8    | A walkable game area: scene format, `oxel-physics` with the character controller, first- and third-person camera rigs with boom collision and a mode toggle, a light with flicker | Scripted walkthroughs in both modes: dump and screenshot goldens pass; neither the player nor the camera passes through walls |
| 9    | Props and textures for the area, generated rocks, and the player character as rigid segmented parts in a static pose | Preview sheets reviewed; scene goldens updated |
| 10   | Windowed runtime: winit window, pointer lock, bindings, interpolation, present with display transform, `--record`, `replay` | A recorded windowed session replays headless to the same dump                            |
| 11   | Wrap-up: crawl report on a game scene, profile on the development machine against section 2, README complete    | Budgets met; tag ready to push on approval                                                      |

Each step goes through the same loop: implement with tests (screenshots where it renders), look at the screenshots, review the diff against this spec, fix, commit.

### M2: first fight

Skinned, animated characters through the pixel pipeline, a carried light in first person, and a first melee fight in the demo.

| Step | Deliverable | Acceptance |
|------|-------------|------------|
| 1    | Skeleton and animation formats (9.6) | Invalid files fail the build with locations; unit tests pass |
| 2    | Skinned bodies (9.6): `Body` format, glTF import through `gltf`, validation, `make bodies` with the demo's first body | The demo builds with a committed body; invalid bodies fail the build with locations |
| 3    | `oxel-anim` (5.15): sample and crossfade clips, compose the skeleton, joint palettes | Sampled bones match hand-computed values; identical across runs |
| 4    | Skinned rendering: GPU skinning, shadows, smooth shading, body LODs, `AnimState` in snapshots with interpolation | Posed-body goldens pass on lavapipe |
| 5    | Animation LOD (7.9) | A fixed scene's characters step at their bands' rates |
| 6    | The demo's player as a female body, idle, walk and run animations; `oxel preview` for bodies and animation frame strips | Third-person walkthrough goldens; crawl targets (8.6) still hold with an animated character on screen; preview sheets reviewed |
| 7    | Viewmodel pass (7.7) with the body's arms and a carried light | First-person goldens show the arms and the light; crawl targets hold while turning |
| 8    | Hit queries: capsules on characters, ray and shape casts returning entity keys | Unit tests; dumps identical across runs |
| 9    | Health and melee building blocks: a health component, damage events, a timed melee shape cast | Unit tests; dumps carry health |
| 10   | One demo enemy (a second body): approach, swing, take hits, die | A scripted fight replays to identical dump and screenshot goldens |
| 11   | Wrap-up: crawl report and profile with skinned characters, README | Budgets met; tag ready to push on approval |

### Later milestones (outline, to be specified when reached)

* **M3: outside.** Terrain chunks from a seeded generator, streaming of many chunks, foliage with dithered cutout, mesh LOD at range, sky and sun with shadows.
* **M4: life.** NPC AI and navmesh (daily schedules, walker gaits, activity anchors and proximity reactions, 5.14), doors, items and inventory, save and load (serde, atomic write), text and UI layer (immediate-mode UI, font atlas, HUD elements, debug overlay), audio.
* **Beyond:** vehicles, networking, planets, Windows support.

## 14. Risks

| Risk                                                                                         | Impact | Mitigation                                                                                                                          |
|----------------------------------------------------------------------------------------------|--------|-------------------------------------------------------------------------------------------------------------------------------------|
| Anchored canvas misses crawl targets, or the warp and re-anchor pops look wrong              | High   | Gate in M1 step 4, measured against the naive baseline, with sweeps and visual review. Fallbacks: naive renderer plus surface-stable shading, or a texel-splatting prototype. |
| Translation crawl remains visible (parallax has no global fix)                               | Medium | Surface-stable shading removes shimmer. Measured separately. Snapped-eye reprojection is a known follow-up.                         |
| Lavapipe output differs between local Mesa (26.x) and CI Mesa (Ubuntu 24.04)                 | Medium | Tolerance, CI as the golden reference, `make golden-ci`. If drift is frequent, run CI in an Arch container to match local Mesa.     |
| Lavapipe is too slow for long crawl paths on 4 vCPUs                                         | Medium | 384x216 is small, but the physically based path costs more mostly in redrawn shadow maps; per-face shadow updates with CPU-posed body slices (7.5) keep the demo's tour practical (`docs/performance.md`). Paths render only the canvas. Lavapipe times are not gates (section 2), but suites must fit their time limits. Paths can be shortened. |
| Floating-point determinism across machines (libm, compiler versions, SIMD)                   | Medium | `libm` everywhere in simulation, clippy bans on std transcendentals, rapier `enhanced-determinism`, exact dump goldens checked in CI on a different machine. |
| wgpu and winit API churn (wgpu breaks in most majors; winit 0.31 is in beta)                 | Medium | Pin exact versions in `Cargo.lock`, keep wgpu and winit usage inside `oxel-render` and `oxel-app`, upgrade deliberately one crate at a time. |
| rapier pulls 62 crates and adds compile time; glam version coupling (rapier on 0.33)          | Low    | Physics is its own crate, compiled only by games that use it; dev profile builds dependencies at `opt-level = 2` once.             |
| hecs limits (no change detection, no relations)                                              | Low    | Keep ECS usage behind plain functions in games; change detection isn't needed for a fixed-tick simulation with snapshots.          |
| Text model format can't express a needed shape                                               | Medium | Add primitives and operations as the game asks; `Rock` shows the generator path; CC0 glTF import for reference only.               |
| Texel snapping on non-planar or seamed faces (lathe and sphere triangles)                    | Low    | Per-triangle `T`/`B` are exact for planar triangles; seams are visible as at most a one-texel shading step, checked in previews.    |
| A sound device needs ALSA headers (cpal) or `unsafe` (`dlopen`), which conflicts with the rules | Low now | Mixing is pure Rust and checked headless (5.21); play is silent until the owner chooses a device backend behind `Output`.           |
| Scope creep from the long-term targets                                                       | Medium | The game drives the engine: a feature lands only when a game needs it.                                                                                           |

## 15. Decisions

Settled on 2026-11-07:

1. **Stability approach:** the anchored canvas (section 8). Strict integer upscaling holds only when the camera is at rest on its anchor; while turning, pixels are shown through a slight warp.
2. **Crates:** `oxel-asset`, `oxel-app` and `oxel-tool` beside `oxel-core` and `oxel-render`.
3. **glam 0.33,** matching wgpu's examples and rapier, until rapier moves to 0.34.
4. **Physics in M1:** rapier3d-f64 for the character controller and camera collision.
5. **Games live in their own repositories** and depend on the engine's crates. M1 was built alongside a first game; the engine repository carries `games/demo`, a small gallery that its tests, measurements and README use.
6. **Milestones** are named M1, M2 and so on; versions bump per feature under the project's semver policy.
7. **Lavapipe** is installed on the development machine through the dotfiles.
8. **Cameras:** first-person and third-person play, both in M1 (section 5.13).
9. **Stability gate (M1 step 4):** the anchored canvas is adopted with theta = phi = 3 degrees, a 2 degree lattice, point-sampled presentation and the window fixed per anchor. Translation and orbit are held to "no worse than surface-stable shading" plus absolute ceilings (section 8.6). Internal resolutions are even.
10. **Look (2026-11-09):** the look prototype (`docs/look.md`) passed with the scanned material set and is the only renderer path: physically based light on material map sets, HDR with an AgX tone map, soft shadows, ambient occlusion and height fog, at 384x216 by default. The palette LUT, toon bands, dithered fog and palette-quantized mips are removed. Materials are map sets (CC0 scans or Blender bakes, committed with their recipes), flat colours, or text textures (9.3). Surface depth (parallax, displacement) comes next.
