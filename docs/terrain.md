# Terrain generation

`crates/oxel-terrain` turns a recipe (a small RON file) and its seed into a world: a global height grid with its drainage, lakes, sea, climate and biomes, then fine samples per 64 m chunk for rendering and physics. Generation is deterministic: f64 arithmetic with transcendentals through `libm`, no hash maps, seeded noise and PCG32 streams, and threads that each write their own rows, so the output is bit-identical across runs, machines and thread counts.

![Shaded relief of the demo island](terrain/relief.png)

## Use

```rust
let recipe = oxel_terrain::Recipe::parse(&text)?;
let (world, from_cache) = oxel_terrain::World::load_or_generate(&recipe, cache_dir, threads)?;
let chunk = world.chunk(cx, cz); // the chunk spanning x in [cx*64, cx*64+64], z likewise
```

`World::generate` builds without a cache. `World::chunks` samples many chunks in parallel, in input order. `World::height_at(x, z)` gives the fine ground height anywhere.

## The recipe

Positions are `(x, z)` metres from the world centre, +X east, -Z north. Fields with defaults can be left out. `recipes/isle.ron` is the 16 km demo island; `recipes/small.ron` is a 4 km world the tests use, and `recipes/trek.ron` the same world with seed 4, whose valley lake (level 84.3 m, 22 m deep) the streaming test walks into.

| Field | Meaning |
|-------|---------|
| `name`, `seed` | A name for maps and logs; the seed for every random choice. |
| `size_m` | Side of the square world, a multiple of 256 (the isle: 16384). |
| `cell_m` | Spacing of the global grid (isle: 16 m; up to 8192 cells a side). |
| `sample_m` | Chunk sample spacing: 0.25, 0.5, 1, 2, 4 or 8 m (default 1). Powers of two keep sample positions exact. |
| `sea_level_m` | Height of the sea surface (default 0). |
| `peak_m` | Height of the highest land outside the volcano. |
| `land` | Blobs `(centre, radius_m)`; their union with a noisy coast is the land. |
| `coast` | `noise` (wobble as a fraction of a radius), `scale_m` (bay size), `shelf_depth_m`, `shelf_width_m`. |
| `ranges` | Mountain ranges: a crest polyline `points`, half-width `width_m`, relative `uplift`. The crest is domain-warped and its strength modulated by noise. |
| `hills` | Background uplift of all land relative to a range (default 0.12). |
| `plains` | `(centre, radius_m, flatten)`: uplift is scaled down by `flatten` inside, leaving low, gentle ground for towns. |
| `volcano` | `centre`, `radius_m`, `height_m`, `crater_radius_m`, `crater_depth_m`, `crater_lake` (water, or a lava lake when false), `lava_flows`, `lava_length_m`, `lava_width_m`. |
| `lakes` | `count` basins to dig into valleys, their `radius_m` and `depth_m` ranges; depressions shallower than `min_depth_m`, smaller than `min_area_m2` or larger than `max_area_m2` are filled with sediment instead. |
| `rivers` | `min_catchment_km2` (rain-weighted) for a river; width `width_m_per_sqrt_km2 * sqrt(catchment)` clamped to `min_width_m..max_width_m`; depth `0.3 + width * depth_per_width`. |
| `climate` | `wind_from_deg` (0 north, 90 east), `sea_level_temp_c`, `lapse_c_per_km`, `north_south_c` (south edge warmer by this), `snow_temp_c`, `rain_shadow` (0 to 1). |
| `erosion` | `iterations` per resolution level (coarsest first, each level halves the spacing, the last is `cell_m`), `time_step_yr`, `uplift_m_per_yr`, `erodibility` (stream-power K), `diffusion_m2_per_yr` (hillslope), `post_iterations`, `talus_deg`, `thermal_passes`. |
| `detail` | Chunk detail noise: `amplitude_m` on all land, `rock_amplitude_m` extra ridged detail on steep ground, `scale_m`. |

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

## Chunks

A chunk holds `(64 / sample_m + 1)²` samples (65 x 65 at 1 m), both edges included, so neighbours share their edge samples. Each sample is:

* **Height:** a Catmull-Rom (bicubic) sample of the global grid, plus small-scale detail noise (soft on all land, ridged on steep rock, faded out near water), with river channels carved in: the river network is turned into smoothed curves (D8 paths with seeded jitter, quadratic Bezier through each corner, bucketed per 256 m block), and each sample near a curve is lowered toward a channel profile below the river's surface, with a bank blending back into the ground.
* **Normal:** central differences over the padded sample grid, so edge normals match across chunks.
* **Masks:** nine surface weights, indexed by `Surface` (`SURFACES = 9`): rock, scree, grass, forest, sand, snow, bed, lava and ash, summing to exactly 255, from fine slope, coarse slope, temperature, moisture, lava, the volcano's upper flanks (ash), distance to the ocean (beaches) and water, with patch noise breaking up their borders.
* **Water:** none, sea, lake or river, with the water surface height.

Every sample depends only on its world position and the global grid, never on the chunk being built, so shared edges are bit-identical.

## Cache

`World::load_or_generate` keeps the global grid in a binary file named by an FNV-1a hash of the recipe's canonical RON and `GENERATOR_VERSION`, written to a temporary file and renamed into place. Bump `GENERATOR_VERSION` when generation changes on purpose; the tests' pinned hash will change with it.

## Streaming

`oxel_terrain::stream` puts the world into a game's simulation (SPEC 5.5, 5.9, 5.19):

* `TerrainSource::new(Arc<World>)`, or `TerrainSource::from_recipe(recipe, cache, threads)` to generate on the loader thread, is the `ChunkSource` of `TerrainChunk`s: a chunk's samples, its sea and lake water as `Pool` rectangles, and the river segments reaching it (`River`, with a current from 0.3 m/s on the flat to 2 m/s, faster on steeper grades). Coordinates are columns at `y = 0`.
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

## Maps

`cargo run --release -p oxel-terrain --example maps -- [recipe] [out dir] [--fresh] [--edit 'old|new']` writes, for the isle by default into `docs/terrain/`:

* `relief.png`: shaded relief, one pixel per 16 m cell, coloured by height.
* `water.png`: rivers (shaded by catchment), lakes and the sea over a grey relief.
* `biome.png`: biomes over relief, with the larger rivers.
* `chunks.png`: four 4 x 4 chunk blocks (256 m each, 1 m samples) coloured by their surface masks and water: a mid-size river in a valley, the highest peak, the largest river mouth and the volcano's crater rim.

`--fresh` rebuilds the grid instead of using the cache and times it; `--edit` substitutes recipe text, for trying variants.

## The demo island

On the 16 km isle (1024 x 1024 cells of 16 m), measured on the 16-core development machine in release:

| Step | Time |
|------|------|
| Global grid, 32 threads | 3.4 to 3.7 s |
| One chunk (65 x 65 samples), one thread | 1.5 to 1.7 ms |
| 64 chunks, 32 threads | 8 to 14 ms |
| `TerrainChunk::build` (samples, pools, rivers), one thread, 512 chunks | median 1.81 ms, 1.68 to 4.06 ms |
| `Physics::add_terrain` (65 x 65 heightfield), 512 chunks | median 0.008 ms, at most 0.03 ms |
| First physics step after adding 512 terrain colliders | 0.25 ms |

The streaming timings come from `cargo test --release -p oxel-physics --test terrain -- --ignored --nocapture`, over a 16 x 16 block on the interior plain and range and one around the big lake's outlet down to the coast (586 pools).

The island has 131 km² of land, highest point 2277 m (outside the volcano), 56 km of river channel (3473 river cells, largest catchment 22 km²) and three lakes. The coast is ragged, with bays, headlands and islets off the north and west. The main range runs west to east across the north with snow on its crest, sharp ridges and deep dendritic valleys draining north to the sea and south to the interior; a lower range curves down the west side. The interior plain in the centre is a gently sloped alluvial fill with swells, and its river network joins the largest lake (0.82 km², level 26 m) in the south-centre, which drains south to the coast through its outlet at (-264, 4120). The two small lakes sit at the foot of the main range: 0.14 km² at level 110 m (outlet (1800, -88)) and 0.09 km² at level 56 m (outlet (4632, -712)). The volcano stands inland in the east-centre: a cone with radial gullies from about 100 m at its foot to a rim of 1050 to 1116 m around a sunken lava crater (floor about 910 m), ash on its upper flanks and five lava flows.
