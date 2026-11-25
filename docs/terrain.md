# Terrain generation

`crates/oxel-terrain` turns a recipe (a small RON file) and its seed into a world: a global height grid with its drainage, lakes, sea, climate, biomes, settlement platforms and routed roads, then fine samples per 64 m chunk for rendering and physics. Generation is deterministic: f64 arithmetic with transcendentals through `libm`, no hash maps, seeded noise and PCG32 streams, and threads that each write their own rows, so the output is bit-identical across runs, machines and thread counts.

![Shaded relief of the demo island](terrain/relief.png)

## Terrain attachment correction

Terrain now writes the shared attachment contract: octahedral geometric
normal in XY and texel-centre tangent offsets in ZW. Surface axes use the
normal rounded to attachment half precision, matching world geometry and
the composite. No extra filtering or colour history is used.

| View | Before crawl / shimmer | Corrected crawl / shimmer | Near shimmer / considered |
|---|---|---|---|
| Valley | 0.950% / 0.170% | 0.927% / 0.148% | 100246 / 71938626 |
| Ridge | 0.900% / 0.183% | 0.899% / 0.183% | 15748 / 10691078 |
| Haven street | 2.921% / 0.900% | 3.172% / 1.220% | 115544 / 9472812 |

Both combined valley/ridge paths meet 1.6% crawl / 0.25% shimmer with zero
crawl between re-anchors. Exact near-band ceilings are 116045 / 71938626
for valley and 15748 / 10691078 for ridge. The original standing-height,
120-frame street turn is independently guarded by `make terrain-street`
at 3.49% crawl / 1.342% shimmer, about 10% headroom over the landed
3.172% / 1.220%. SPEC 8.6 scopes this exception to the original camera,
full look, path, speed and metric, retaining zero between-anchor crawl.
The [street investigation](street-turn.md) records the grazing primary-texel
selection residual, rejected canonical representations and unbuilt sparse,
branch-aware dynamic field. Averaging visibly removed detail and still
missed the general outdoor target; no renderer change is retained.

Near material detail remains sharp: inspected
[scree before](../games/demo/tests/support/wp71-contract-validation/scree-before.png),
[scree after](../games/demo/tests/support/wp71-contract-validation/scree-after.png),
[ridge before](../games/demo/tests/support/wp71-contract-validation/ridge-before.png) and
[ridge after](../games/demo/tests/support/wp71-contract-validation/ridge-after.png).
The 17 changed goldens cover terrain-beach, terrain-beach-sea,
terrain-valley, terrain-valley-dusk, terrain-cliff, terrain-overview;
foliage-near, foliage-mid, foliage-impostor; exact-water-sea,
exact-water-river, exact-water-river-flow; island-0000, island-0240,
island-0420, island-0540, island-0780. Their changes follow corrected
normal and point reconstruction for fog, occlusion and water-bottom planes.

Quiet timing fails the declared three-pair confirmation: lavapipe deltas
are +1.13, +1.14 and +0.48 ms; RTX deltas are +0.04, +0.03 and +0.05 ms.
RTX passes the every-pair +1 ms limit. The lavapipe delta limit was waived
for this correctness fix on 2026-11-15; its full-look cost attribution
remains unresolved. SPEC 2's software budget is unchanged and is tracked
in WP-0061 with the corrected renderer. All six preflights passed.
Earlier valid deltas, including the +1.75 ms failure, remain
recorded. The [evidence report](../games/demo/tests/support/REPORT.md)
preserves timings, preflights, hashes, filtering trials and the rejected
containing-triangle lookup's cost breakdown. The [archive instructions](../games/demo/tests/support/README.md)
reproduce the historical experiments on pinned source exports, without
replacing live production files. The lookup investigation is WP-0091.

The [contract-cost attribution](../games/demo/tests/support/attribution.md)
records per-shot and per-frame pass timings, the paired SSAO knockout and
a rejected fixed-index SSAO candidate. Loaded software timings remain
inconclusive; no performance optimization is retained.

The [constant-cost attribute screens](terrain-attributes.md) record WP-0091's
rejected dense bake, analytical-grid hybrids and triangle-payload limitation.
No replacement attribute renderer is retained; its loaded timings establish
no shared-budget headroom for the street coverage work.

## Use

```rust
let recipe = oxel_terrain::Recipe::parse(&text)?;
let (world, from_cache) = oxel_terrain::World::load_or_generate(&recipe, cache_dir, threads)?;
let chunk = world.chunk(cx, cz); // the chunk spanning x in [cx*64, cx*64+64], z likewise
```

`World::generate` builds without a cache; `World::try_generate` does the same but fails with `TerrainError::BadPin { name, problem }` when a pinned site's footprint, blend or terrace covers sea, lake or river (or its blend can't be made walkable), and with `TerrainError::Unreachable(name)` when a pinned site has no road to the others (cut off by sea, cliffs or a river too wide to bridge); `load_or_generate` and the streaming source use it. `World::chunks` samples many chunks in parallel, in input order. `World::height_at(x, z)` gives the fine ground height anywhere, `World::ground_height_at(x, z)` the same without road beds, and `World::water_surface_at(x, z)` the surface of any sea, lake or river there. `oxel_terrain::switchbacks(&road)` lists a road's switchbacks: points off bridges where the heading 30 m of arc either side turns by 120° or more and the road climbs at least 15 m within 100 m of arc either side. Spatial queries `world.sites_in(x0, z0, x1, z1)` and `world.bridges_in(x0, z0, x1, z1)` return settlement sites and bridges touching an area.

## The recipe

Positions are `(x, z)` metres from the world centre, +X east, -Z north. Fields with defaults can be left out. `recipes/isle.ron` is the 16 km demo island; `recipes/small.ron` is a 4 km world the tests use, and `recipes/trek.ron` the same world with seed 4, whose valley lake (level 84.3 m, 22 m deep) the streaming test walks into.

| Field | Meaning |
|-------|---------|
| `name`, `seed` | A name for maps and logs; the seed for every random choice. |
| `size_m`, `size_z_m` | East-west extent (`size_m`) and optional north-south extent (`size_z_m`, defaults to `size_m`), multiples of 256 (the isle: 16384). |
| `cell_m` | Spacing of the global grid (isle: 16 m; up to 8192 cells per axis). |
| `sample_m` | Chunk sample spacing: 0.25, 0.5, 1, 2, 4 or 8 m (default 1). Powers of two keep sample positions exact. |
| `sea_level_m` | Height of the sea surface (default 0). |
| `peak_m` | Height of the highest land outside the volcano. |
| `land`, `sea` | `land` blobs `(centre, radius_m)` unioned with a noisy coast; optional `sea` blobs subtracted to carve bays, straits and channels. |
| `coast` | `noise` (wobble as a fraction of a radius), `scale_m` (bay size), `shelf_depth_m`, `shelf_width_m`. |
| `ranges` | Mountain ranges: a crest polyline `points`, half-width `width_m`, relative `uplift`. The crest is domain-warped and its strength modulated by noise. |
| `hills` | Background uplift of all land relative to a range (default 0.12). |
| `plains` | `(centre, radius_m, flatten)`: uplift is scaled down by `flatten` inside, leaving low, gentle ground for towns. |
| `regions` | Optional elliptical climate/landform regions `(centre, radius_m: (rx, rz), angle_deg, temp_c, moisture, style: Normal \| Dunes \| Mesas \| Lush \| Volcanic, relief_m)` for deserts, stepped mesas, oases and volcanic belts. |
| `volcano` | `centre`, `radius_m`, `height_m`, `crater_radius_m`, `crater_depth_m`, `crater_lake` (water, or a lava lake when false), `lava_flows`, `lava_length_m`, `lava_width_m`. |
| `lakes` | `count` valley basins plus optional `pinned` basins `(centre, radius_m, depth_m)`; `radius_m` and `depth_m` ranges; depressions outside `min_depth_m` or `min_area_m2..max_area_m2` are filled with sediment. |
| `rivers` | `min_catchment_km2` (rain-weighted) for a river; width `width_m_per_sqrt_km2 * sqrt(catchment)` clamped to `min_width_m..max_width_m`; depth `0.3 + width * depth_per_width`. |
| `climate` | `wind_from_deg` (0 north, 90 east), `sea_level_temp_c`, `lapse_c_per_km`, `north_south_c` (south edge warmer by this), `snow_temp_c`, `rain_shadow` (0 to 1). |
| `erosion` | `iterations` per resolution level (coarsest first, each level halves the spacing, the last is `cell_m`), `time_step_yr`, `uplift_m_per_yr`, `erodibility` (stream-power K), `diffusion_m2_per_yr` (hillslope), `post_iterations`, `talus_deg`, `thermal_passes`. |
| `detail` | Chunk detail noise: `amplitude_m` on all land, `rock_amplitude_m` extra ridged detail on steep ground, `scale_m`. |
| `settlements` | `kinds` definitions (name, count, footprint `radius_m`, `max_slope`, `blend_m`, `min_spacing_m`, `height_range_m`, `water: Coast \| River \| Any \| None`, `tier`), `pinned` hand placements `(name, kind, centre, terrace_m)`, where `terrace_m` (default 0) cuts a level bench of that radius into the global grid around the pin, eased back to the ground over half the radius again, and global `min_spacing_m`. |
| `roads` | `max_grade` (maximum vertical gradient outside bridges, default 0.15), `main_width_m` (default 6.0), `path_width_m` (default 3.5), `verge_m` (default 2.5), `max_bridge_length_m` (default 160), `max_cut_m` (deepest cut or fill of a road bed below or above the natural ground outside bridges and pads, default 3), `extra_loop_edges` (default 2), `per_landmass` (route per passable landmass component instead of rejecting separate islands, default false). |

`Recipe::parse` rejects unknown fields and values out of range with a message naming the field.

## Method

1. **Uplift.** The land mask is the union of the blobs, domain-warped into bays and headlands, with fractal and ridged noise roughening the coast and leaving small islets offshore. Uplift is the strongest range profile at each point (a quartic falloff from the warped crest), plus noisy background hills, scaled down in plains and near the coast. Cells outside the land are sinks at sea level.
2. **Erosion, coarse to fine.** Starting from low noise, an implicit stream-power solver (Braun and Willett 2013, m = 0.5, n = 1) runs on the coarsest grid: each iteration adds uplift, fills depressions (priority flood with a small epsilon), finds D8 receivers, accumulates drainage area along the stack and lowers each cell toward its receiver. Explicit hillslope diffusion follows each iteration, rounding ridges and setting how closely valleys are spaced. The grid is then doubled (bilinear plus a little noise) and the next level runs; the isle runs 120, 40 and 12 iterations at 64, 32 and 16 m. This gives dendritic valleys and sharp ridges at every scale without grid-sized artefacts.
3. **Scale and the volcano.** Heights are scaled so the highest land outside the volcano reaches `peak_m`. The volcano's concave cone, rising to a rim around its crater, is added on top, then a few more stream-power iterations, this time keeping depressions, cut gullies into it.
4. **Talus.** Jacobi thermal erosion moves material from any slope steeper than `talus_deg` downhill, in three rounds with a rescale between them so the peak stays close to the recipe's. The crater is then cut as a bowl below the mean height of its rim.
5. **Lake basins.** Seeded sites on mid-sized rivers, away from the coast, plains and the volcano, get bowl-shaped basins with noisy outlines.
6. **Hydrology.** A priority flood without epsilon finds every depression and its spill level. Depressions passing the `lakes` limits become lakes: each has one outlet, found by following the epsilon-filled flow out of it, and every lake cell is routed breadth-first to that outlet, so the whole lake surface sits at the outlet's height. Smaller, shallower or larger ones are filled with sediment. The fill is an alluvial plain, not a flat: it rises at 5 m per km with distance from where the depression spills, and carries up to 6 m of broad swells (about 1.1 km across) and 2 m of smaller bumps (about 350 m), so rivers branch and wander across it toward the spill point. A lava crater (`crater_lake: false`) is neither filled nor flooded: its cells keep their sunken height, carry no river, and routing passes across the crater to its rim. Everything else routes strictly downhill (epsilon fill), so every cell drains to a lake, the sea or the map edge.
7. **Rain and rivers.** Rain comes from the prevailing wind: more on windward slopes, less behind higher ground upwind (rain shadow). Rain-weighted drainage area gives each cell its catchment; cells above `min_catchment_km2` carry a river, with width and depth from the catchment.
8. **Sea floor, climate, biomes, lava.** The sea floor falls across a shelf and then to deeper water. Temperature falls with height and rises southward; moisture combines rain and distance to water. Biomes (beach, grassland, steppe, forest, wetland, alpine, snow, volcanic, lake, ocean) follow from temperature, moisture and slope. Lava flows are traced downhill from seeded points on the crater rim, widening as they go, and blurred.
9. **Settlements.** A routing grid marks the passable cells (land, slope under 0.55, rivers no wider than `max_bridge_length_m`) and splits them into connected components. Pins with a `terrace_m` get their bench cut into the grid first. Pinned sites are placed first, exactly where pinned; a pin whose footprint, blend (plus one cell) or terrace covers sea, lake or river is a `TerrainError::BadPin`. Procedural sites must lie in the first pinned site's component (else the largest), with the platform and its blend (plus one cell) clear of sea, lake and river; candidates are scored for flatness across the footprint, access to preferred water (coast or river), spacing from other sites, plains, and height. Each site gets a jittered footprint polygon and a platform plane (least squares fit to the dry ground cells only, slope capped at half the kind's limit). Its blend margin is the narrowest, from `blend_m` up in 20% steps, that keeps the eased ground under a 0.13 grade everywhere in the ring, so no step between 1 m samples exceeds a walker's 0.15 m (`WALKER_STEP_M`, matching the physics character's autostep); a procedural candidate whose blend cannot fit is skipped. Platforms and blends are applied in the fine height function (below), not in the global grid.
10. **Roads.** After the river curves are derived, the sites are joined: all site pairs sorted by distance, Kruskal's algorithm builds a minimum spanning tree, and `extra_loop_edges` more edges add loops. A* routes each edge over the routing grid with 48 moves (the 8 neighbours and moves up to 4 cells long, as shallow as 14° off an axis, so a road can hold its grade across faces as steep as 0.55). A move may not cut a corner past a river or impassable cell, so every river crossing enters a river cell, and it may not pass over a cell further than `max_cut_m` (plus what the ends' slope explains) from the straight line between its ends. A step between cell centres steeper than the planned grade costs 100 000 per metre, so the route itself supplies the grade and turns back on itself up steep ground; every step onto a river cell costs 120 extra, and a step onto a dry cell beside water costs its length again. The planned grade is tried at 0.85, 0.7, 0.55, 0.4 and 0.3 of `max_grade` in turn until the smoothed road stays within `max_cut_m` of the ground and every bridge within `max_bridge_length_m`. Paths are simplified with Ramer-Douglas-Peucker and smoothed into Catmull-Rom splines sampled about every metre. Points within reach of a derived river curve form `Bridge` spans with a level deck at least 1.5 m above the water; the rest of the profile follows the ground, pinned at platforms and decks, and passes forward and backward hold it to 0.95 of `max_grade`. A pinned site outside the network's component is reported by `World::try_generate` as `TerrainError::Unreachable`.

## Chunks

A chunk holds `(64 / sample_m + 1)²` samples (65 x 65 at 1 m), both edges included, so neighbours share their edge samples. Each sample is:

* **Height:** a Catmull-Rom (bicubic) sample of the global grid, with settlement platforms graded to planar building pads and smoothed into the terrain across their blend margins; small-scale detail noise (soft on all land, ridged on steep rock, faded out near water and damped across platforms); river channels carved below the water surface; and road beds cut or filled with banked shoulders.
* **Normal:** central differences over the padded sample grid, so edge normals match across chunks.
* **Masks:** nine surface weights, indexed by `Surface` (`SURFACES = 9`): rock, scree, grass, forest, sand, snow, bed, lava and ash, summing to exactly 255, from fine slope, coarse slope, temperature, moisture, lava, the volcano's upper flanks (ash), distance to the ocean (beaches) and water, with patch noise breaking up their borders.
* **Road masks:** two channels `[u8; 2]` per sample, representing road bed surface and verge / shoulder coverage (0 to 255), computed from orthogonal distance to road spline pieces. Within road width, the terrain is cut or filled to the spline's graded bed height, and outside the bed the verge blends back to the natural ground with banked shoulders.
* **Water:** none, sea, lake or river, with the water surface height.

Every sample depends only on its world position and the global grid, never on the chunk being built, so shared edges are bit-identical.

## Cache

`World::load_or_generate` keeps the global grid in a binary file named by an FNV-1a hash of the recipe's canonical RON and `GENERATOR_VERSION`, written to a temporary file and renamed into place. Bump `GENERATOR_VERSION` when generation changes on purpose; the tests' pinned hash will change with it.

## Streaming

`oxel_terrain::stream` puts the world into a game's simulation (SPEC 5.5, 5.9, 5.19):

* `TerrainSource::new(Arc<World>)`, or `TerrainSource::from_recipe(recipe, cache, threads)` to generate on the loader thread, is the `ChunkSource` of `TerrainChunk`s: a chunk's samples, its sea and lake water as `Pool` rectangles, the whole river courses reaching it (`River`), with stable upstream cell ids, and the settlement sites, road pieces and bridges touching it. Coordinates are columns at `y = 0`.
* `required_around(&feet, COLLISION_RADIUS)` is the set each tick requires: the 3 x 3 chunk columns around every character, ascending.
* The physics world is `Physics::with_floating_origin()`. Each tick: `physics.follow(player_feet)`, then `physics.sync_terrain(...)` with a `Heightfield { side, heights }` per resident required chunk, and `water(view, &coords)` for the water bodies.

```rust
let coords = required_around(&[feet], COLLISION_RADIUS);
physics.follow(feet);
physics.sync_terrain(coords.iter().filter_map(|&c| {
    view.get(c).map(|t| (c, Heightfield { side: t.chunk.side, heights: &t.chunk.heights }))
}))?;
let water = water(view, &coords);
```

The collider is the samples triangulated, and the generator's `height_at` is bilinear between cells, so the two differ by a few centimetres on curved ground. A capsule on a slope stands with its lowest point `r (1 / cos(slope) - 1)` above the ground under its centre (12 cm for a 0.3 m radius at 45 degrees). Ground steeper than 45 degrees can be walked down but not up.

The streaming test (`crates/oxel-physics/tests/terrain.rs`) walks a 4-minute route on the trek world over 9 chunk boundaries on slopes of up to 0.79, into the valley lake to swim and back out. It replays to identical dumps whether chunks load at once or 0 to 4 ms late with render-side wants mixed in, and on land the feet stay within 0.074 m of resting on the collider. The same walk at 12 km from the origin moves exactly as one at the origin (0 m difference; 2.5e-5 m without the floating origin).

## Rendering

`oxel-render` draws a world given as a `TerrainField` (`oxel_app::WorldField` for a `World`), as SPEC 7.11 sets out. In short:

* **Levels.** A quadtree of 32 x 32-quad patches from 32 m (1 m samples) to 4096 m nodes, chosen by 2D distance from the eye (2.5 node sizes per level), morphing heights, normals, weights and macro variation toward the next level by distance, with skirts as a backstop. The patches are built on the render thread when first needed (on all cores) and kept for a minute after last use. A continuous sea plane runs from the shore to 1000 km out.
* **Materials.** Ten CC0 scans, fetched by `tools/terrain/fetch_terrain.py` into `target/terrain-src` with their URLs, licences and SHA-256 in `games/demo/assets/material/SOURCES-terrain.txt`, repacked by `make terrain-materials` (`oxel terrain-materials`) into `terrain_<surface>` map sets, each with its displacement, stretched over its 1st to 99th percentiles, as the surface map's alpha. `WorldField` maps the generator's surfaces to them (river bed and road verge to dirt, road bed to road).
* **Height blending.** The three heaviest weights show; each adds its map's height to its weight and shows within 0.2 of the highest, so pebbles and stones of scree and rock poke through grass and dirt instead of cross-fading.
* **Triplanar and texel snapping.** The axis the geometric normal faces most picks the texel grid: its texel at a whole mip level (from the eye and the surface with the quarter-level bias, as SPEC 7.6 step 1, never from screen derivatives) is the one the pixel snaps to, and position, normal, weights and macro variation are carried to that texel's centre. The second projection (only where its sharpened, eighth-power weight passes 3%) is sampled at that same centre at its own whole level, so a texel stays one colour even on a cliff where the two blend. The far maps (16 times wider, faded in from 30 to 150 m by the snapped point's distance) use level `L - 4`, whose texels cover exactly the near map's texel at `L`.
* **Water** is still and opaque: sky reflection by Fresnel, the sun's glint, colour by depth. **Shadows:** patches cast into the sun's cascades at levels 0, 0, 1 and 2, within the cascades' 400 m up-light reach, so a ridge 400 m above a valley floor shades it at dusk only within that reach.

### The terrain walk

`games/demo/src/walk.rs` generates `crates/oxel-terrain/recipes/small.ron` (a 4 km island) and picks its spots by rule: a beach (-1136, -1392) at 2.3 m, a river valley (-48, -176) at 92 m, the highest ridge outside the volcano (-752, -720) at 887 m, the steepest slope (-1232, -848), and the place where scree, grass and rock are most evenly mixed (1480, 72). The walk's look scales aerial perspective to 2.5 (the demo's 12 buries the island's far side in white). `games/demo/tests/terrain.rs` renders nine goldens (`terrain-*.png`) at a 6000 m view distance and checks that, looking straight down from 250 m over the valley and the ridge, every pixel holds terrain (no cracks between levels). `make terrain-walk` writes the shots, rotation crawl and frame times to `target/terrain-walk/report.txt`. Historical measurements from 2026-11-10 (superseded by the attachment-correction table above):

| Measure | Value |
|---------|-------|
| Valley, yaw 0.05°/frame (600 frames) | crawl 0.291%, shimmer 0.055%, 7 re-anchors |
| Valley, yaw 0.4°/frame (300 frames) | crawl 2.417%, shimmer 0.426%, 30 re-anchors |
| Ridge, yaw 0.05°/frame | crawl 0.483%, shimmer 0.333%, 7 re-anchors |
| Ridge, yaw 0.4°/frame | crawl 3.593%, shimmer 2.157%, 30 re-anchors |
| Both turns overall | valley crawl 0.949%, shimmer 0.170%; ridge crawl 1.507%, shimmer 0.933% |
| Valley, both turns, ground under 1 km (71.9 M pixels) | crawl 0.941%, shimmer 0.161% |
| Valley, both turns, ground beyond 1 km (0.11 M pixels) | crawl 6.027%, shimmer 5.885% |
| Ridge, both turns, ground under 1 km (10.7 M pixels) | crawl 1.334%, shimmer 0.145% |
| Ridge, both turns, ground beyond 1 km (30.8 M pixels) | crawl 1.567%, shimmer 1.207% |
| Frames that crawled without a re-anchor | 0 |
| lavapipe, 6000 m view, 9 shots x 20 frames | GPU median 34.37 ms, worst 50.99 ms; CPU prepare and encode 3.24 ms (machine busy with other builds; on a quiet machine before the mip change: median 27.63 ms, worst 34.80 ms, CPU 2.67 ms) |
| RTX 4080, 12 000 m view | GPU median 1.09 ms, worst 1.67 ms; CPU 3.11 ms |
| First frame of a shot, every view and cascade patch built (CPU, 16 cores) | median 94.0 ms, worst 152.7 ms (lavapipe run), 86.0 ms median (RTX run), both under load; 64 to 81 ms on a quiet machine |

The lavapipe and CPU figures depend on what else the machine is running. Lavapipe renders on the same cores, so a parallel build slows it by a quarter or more: one earlier commit measured a median of 28 ms on a quiet machine and 36 ms under load. At the 6000 m headless view distance the median stays within the 40 ms budget; under load, worst frames go over it. The crawl figures are exact and repeat run to run.

The table above is historical. Its ridge result did not reproduce on the
unchanged pre-correction renderer (0.900% / 0.183%). The current contract
correction meets SPEC 8.6's outdoor 1.6% crawl / 0.25% shimmer bounds at
both valley and ridge with zero crawl between re-anchors. Near shimmer is
100246 / 71938626 and 15748 / 10691078 respectively; the exact ceilings
are 116045 / 71938626 and 15748 / 10691078. Filtering trials did not
resolve the street residual, now held to the scoped SPEC 8.6 guard above.

The first frame at a new place builds every patch on the render thread: 64 to 81 ms on a quiet machine, up to about 150 ms under load. Later frames build only the few patches the eye moves onto. A teleport therefore hitches by about that much; moving the builds to a loader thread is the fix if a game needs it.

## A game on generated terrain

A game declares its terrain to the runner with `Client::terrain` (SPEC 5.10, 5.19): a plain function that builds or loads its `World` and returns it as the renderer's `Terrain`. The runner calls it once per run before the first tick, with a `TerrainEnv` holding the grid cache directory (`$XDG_CACHE_HOME/<game>/terrain`, else `~/.cache/<game>/terrain`) and a thread count. Headless, the runner waits for it; in a window it runs on its own thread while the window keeps handling events and draws a plain frame with "Generating the world...", then the renderer gets the terrain and the session starts.

The game keeps the world in one process-wide `Arc<World>`, so the simulation (its `TerrainSource` and its own state) and the renderer share it and nothing is generated twice. The hook runs first and fills it through the cache; the game's `chunk_source` and `new` take clones. A minimal game:

```rust
use std::sync::{Arc, OnceLock};

use oxel_app::{Client, Terrain, TerrainEnv, WorldField};
use oxel_terrain::{Recipe, TerrainChunk, TerrainSource, World};

static WORLD: OnceLock<Arc<World>> = OnceLock::new();

/// The world, generated (or loaded from `cache`) by the first caller.
fn world(cache: Option<&std::path::Path>, threads: usize) -> anyhow::Result<&'static Arc<World>> {
    if let Some(w) = WORLD.get() {
        return Ok(w);
    }
    let recipe = Recipe::parse(include_str!("../land.ron"))?;
    let w = match cache {
        Some(dir) => World::load_or_generate(&recipe, dir, threads)?.0,
        None => World::try_generate(&recipe, threads)?,
    };
    Ok(WORLD.get_or_init(|| Arc::new(w)))
}

/// The terrain hook: the same `Arc` as the renderer's field.
fn terrain(env: &TerrainEnv) -> anyhow::Result<Terrain> {
    let w = world(env.cache.as_deref(), env.threads)?;
    Ok(Terrain {
        field: Arc::new(WorldField::new(Arc::clone(w))),
        materials: MATERIALS, // the game's ten terrain map sets, in TERRAIN_SURFACES order
        view_distance: 6000.0,
    })
}

impl Game for Land {
    type Action = Act;
    type Chunk = TerrainChunk;

    fn chunk_source() -> Box<dyn ChunkSource<TerrainChunk>> {
        let w = world(None, oxel_terrain::default_threads()).expect("the land generates");
        Box::new(TerrainSource::new(Arc::clone(w)))
    }
    // new, required_chunks and tick follow "Streaming" above.
}

fn main() -> std::process::ExitCode {
    oxel_app::run::<Land>(
        &Client::new("land", env!("CARGO_PKG_VERSION"), assets)
            .bindings(BINDINGS)
            .terrain(terrain),
    )
}
```

`world(None, ..)` in `chunk_source` only generates when no hook ran first, as in a test that builds a `SimRunner` alone. The demo's island (`games/demo/src/island.rs`, `oxel-demo play --island`) is this pattern in full: she starts on a beach of `small.ron`, walks, swims and climbs, and the clock moves the sun. Its test (`games/demo/tests/island.rs`) runs a scripted walk down the beach into the sea and back out headless twice, against goldens (`island-*.png`, `island-1200.ron`), and replays it through a windowed replay session to the same dump; `tests/island_world.rs` checks that the simulation and the renderer hold the same `Arc<World>`.

## Maps

`cargo run --release -p oxel-terrain --example maps -- [recipe] [out dir] [--fresh] [--edit 'old|new']` writes, for the isle by default into `docs/terrain/`:

* `relief.png`: shaded relief, one pixel per 16 m cell, coloured by height, with routed roads (warm ochre/sand lines), bridges (brick red spans), and settlement platform rings and markers (crimson for cities, amber for towns, gold for villages).
* `water.png`: rivers (shaded by catchment), lakes and the sea over a grey relief.
* `biome.png`: biomes over relief, with the larger rivers.
* `platform.png`: close-up 4 x 4 chunk tile (256 m, 1 m samples) of the first site, with its footprint ring (white) and blend ring (yellow) and 5 m and 25 m contours. A site wider than the tile is framed on its eastern edge: on the isle, the pinned city Oakhaven (radius 200 m, blend 45 m), whose plain is flat enough that one contour crosses the tile.
* `switchback.png`: close-up 4 x 4 chunk tile (256 m, 1 m samples) centred on the switchback (by `switchbacks`) that climbs most; the example prints its road, heading change and climb, and exits with an error when no road has one (as on `small.ron`). On the isle it frames road 0 at (-4250, 57), bed 164 m, a 146° turn climbing 18 m within 100 m either side.
* `chunks.png`: six 4 x 4 chunk blocks (256 m each, 1 m samples) coloured by their surface masks, road beds and water with elevation contours: a mid-size river in a valley, the highest peak, the largest river mouth, the volcano's crater rim, the settlement platform and the road switchback.

`--fresh` rebuilds the grid instead of using the cache and times it; `--edit` substitutes recipe text, for trying variants.

## The demo island

On the 16 km isle (1024 x 1024 cells of 16 m), measured on the 16-core development machine in release:

| Step | Time |
|------|------|
| Global grid, 32 threads | 3.4 to 3.7 s |
| One chunk (65 x 65 samples), one thread | 1.5 to 1.7 ms |
| 64 chunks, 32 threads | 8 to 14 ms |
| `TerrainChunk::build` (samples, pools, rivers, roads), one thread, 512 chunks | median 1.81 ms, 1.68 to 4.06 ms |
| `Physics::add_terrain` (65 x 65 heightfield), 512 chunks | median 0.008 ms, at most 0.03 ms |
| First physics step after adding 512 terrain colliders | 0.25 ms |

The streaming timings come from `cargo test --release -p oxel-physics --test terrain -- --ignored --nocapture`, over a 16 x 16 block on the interior plain and range and one around the big lake's outlet down to the coast (586 pools).

The island has 131 km² of land, highest point 2277 m (outside the volcano), 56 km of river channel (3473 river cells, largest catchment 22 km²) and three lakes. The coast is ragged, with bays, headlands and islets off the north and west. The main range runs west to east across the north with snow on its crest, sharp ridges and deep dendritic valleys draining north to the sea and south to the interior; a lower range curves down the west side. The interior plain in the centre is a gently sloped alluvial fill with swells, and its river network joins the largest lake (0.82 km², level 26 m) in the south-centre, which drains south to the coast through its outlet at (-264, 4120). The two small lakes sit at the foot of the main range: 0.14 km² at level 110 m (outlet (1800, -88)) and 0.09 km² at level 56 m (outlet (4632, -712)). The volcano stands inland in the east-centre: a cone with radial gullies from about 100 m at its foot to a rim of 1050 to 1116 m around a sunken lava crater (floor about 910 m), ash on its upper flanks and five lava flows.

Nine settlement sites stand on the island, four of them pinned: the city Oakhaven (radius 200 m, platform 32.7 m) at (-400, 1080) on the interior plain; the camp Ashfall Lodge (radius 30 m, platform 183.7 m) at (2808, 3144) on the volcano's lower flank; the hamlet Saltcombe (platform 1.5 m) at (-4888, -568) on the west coast; and the lookout Westwatch (platform 177.0 m, on a 90 m terrace) at (-4440, -216) on the western range's face, 570 m from Saltcombe, a straight grade of 0.31. The procedural town and four villages lie on the plain at 33 to 38 m. Ten roads (21.6 km) join them, with eight bridges, the longest 30 m. Road 0, Saltcombe to Westwatch, climbs from 2 m to 184 m over 2653 m with 8 switchbacks; road 7 climbs from 36 m to 196 m with 5; the road to the lodge (road 6) climbs from 26 m to 184 m over 6773 m with none. 13 switchbacks in all. Every road's deepest cut or fill is at most 2.50 m, and no road has sea, lake or river water beside its bed off its bridges.
