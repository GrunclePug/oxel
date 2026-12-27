# Terrain generation

`crates/oxel-landscape` turns a recipe (a small RON file) and its seed into a world: a global height grid with its drainage, lakes, sea, climate, biomes, settlement platforms and routed roads, then fine samples per 64 m chunk for rendering and physics. Generation is deterministic: f64 arithmetic with transcendentals through `libm`, no hash maps, seeded noise and PCG32 streams, and threads that each write their own rows, so the output is bit-identical across runs, machines and thread counts.

## Use

Try `make example-terrain` to sample the [small island recipe](../crates/oxel-landscape/recipes/small.ron).

```rust
let recipe = oxel_landscape::Recipe::parse(&text)?;
let (world, from_cache) = oxel_landscape::World::load_or_generate(&recipe, cache_dir, threads)?;
let chunk = world.chunk(cx, cz); // the chunk spanning x in [cx*64, cx*64+64], z likewise
```

`World::generate` builds without a cache; `World::try_generate` does the same but fails with `TerrainError::BadPin { name, problem }` when a pinned site's footprint, blend or terrace covers sea, lake or river (or its blend can't be made walkable), and with `TerrainError::Unreachable(name)` when a pinned site has no road to the others (cut off by sea, cliffs or a river too wide to bridge); `load_or_generate` and the streaming source use it. `World::chunks` samples many chunks in parallel, in input order. `World::height_at(x, z)` gives the fine ground height anywhere, `World::ground_height_at(x, z)` the same without road beds, and `World::water_surface_at(x, z)` the surface of any sea, lake or river there. `oxel_landscape::switchbacks(&road)` lists a road's switchbacks: points off bridges where the heading 30 m of arc either side turns by 120° or more and the road climbs at least 15 m within 100 m of arc either side. Spatial queries `world.sites_in(x0, z0, x1, z1)` and `world.bridges_in(x0, z0, x1, z1)` return settlement sites and bridges touching an area.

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

The demo uses `oxel_landscape` to generate terrain for `oxel_chunks`.

* `TerrainSource::new(Arc<World>)`, or `TerrainSource::from_recipe(recipe, cache, threads)` to generate on the loader thread, is the `oxel_chunks::CubeSource` of `TerrainChunk`s: a chunk's samples, its sea and lake water as `Pool` rectangles, the whole river courses reaching it (`River`), with stable upstream cell ids, and the settlement sites, road pieces and bridges touching it. The authored surface uses level-zero flat addresses `[x, z, 0]`. The cube loader accepts addresses on any chart and level.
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

## Rendering

Enable `generated-terrain` on `oxel-app` for `WorldField`. Pass a terrain factory to `Client::terrain` and share the same `Arc<World>` between the simulation and renderer. The [demo island](../games/demo/src/island.rs) shows how to share the world and load a recipe once. A custom provider can implement `TerrainField` directly.

## Maps

Run `make terrain-maps` to render the default recipe under `target/terrain-maps/`. The [maps example](../crates/oxel-landscape/examples/maps.rs) accepts a recipe and output directory, plus `--fresh` to skip the cache or `--edit 'old|new'` to try a change in memory.
