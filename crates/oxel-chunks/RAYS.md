# Ask a world snapshot what a ray meets

Use the same snapshot for all views of a picture. A query never opens a file, allocates a page or wakes a simulation. A ray can be provisional even when it misses. Check its feedback before treating a clear path as authoritative.

```rust
use oxel_chunks::{Address, ColumnSample, RayBrick, RayScene};

let origin = Address::flat(8, [0; 3]);
let mut scene = RayScene::new(origin, 0.5, 37);
scene.insert(origin, RayBrick::columns(|_, _| ColumnSample {
    height: 3., water: 4., material: 9,
}));
let view = scene.snapshot();
let trace = view.ray([1., 1., 5.], [0., 0., -1.], 0., 10.);
assert!(trace.feedback.is_none());
let hit = trace.hit.unwrap();
assert_eq!((hit.version, hit.distance, hit.material), (37, 3., oxel_chunks::WATER));
```

The start is in metres from the low corner of the origin cube, along i, j and h. Give a nonzero direction, pixel width per metre and an exclusive range in metres. Use width zero for the finest answer. The hit identifies a cube, local cell, distance, entering side (none inside), material, world version, sample step and whether that step sufficed at the hit. A nearer missing page can still change the answer. Optical depth integrates extinction up to the first surface or range limit. Transmission is exp(−depth).

The mixed-volume `RaySnapshot` spans one face, level and cell pitch. Integer addresses are subtracted before conversion to local f32. Rebase within 2¹⁹ cubes per axis, sooner when subcell precision matters. Use [the surface walks](#from-the-driver-to-the-limb) for a whole terrain or planet view. The mixed-volume walk still needs local segments across charts.

At a horizontal tie the ray takes the cell it enters and steps both axes at a corner. The exit is open. A column top at integer level L in 1/128 cell units belongs to vertical cell (L − 1) / 128 with integer division. This avoids reconstructing the height index from a shallow floating-point ray. Tangent contacts of zero length on a box do not count.

## From a commit to a picture

1. Register a quantity with `Merge::RayReplace` (wire value 4). Its law supplies one 16³ volume or 16² columns per cube. A volume word holds a u16 material and u16 extinction in units of 1/256 per metre. Zero material transmits. A column word holds an 8-bit material and two 12-bit levels, ground then water, clamped to the cube and rounded in 1/128 cell units. Reserve material 255 for water. Keep conserved amounts in their own additive fields.
2. Submit `brick.encode().edits(address, quantity)` together. Step 32 holds six byte bounds (low inclusive, high exclusive) and a flags byte. Steps 16, 8, 4, 2 and 1 add disjoint samples in the existing hierarchical order. Each band is raw little-endian u32 or, if shorter, runs of u16 count plus u32 value. A uniform cube needs one word. The writer recomputes bounds and rejects incomplete or stale replacements before publishing. `RayBands::reset` restores generation. An explicit empty replacement keeps a dug void empty. The existing OXO and OXCB envelopes stay unchanged. Older readers reject the new rule. Negotiate it before opening a world that uses it.
3. Pin the commit through the last request. On a worker call `store.rays(commit, origin, radius_in_cubes, pitch, quantity)`. This loads tree links and bounds in the window. Use `cache.snapshot_over(&generated)` with a matching window and generator revision, or `snapshot()` for the stored layer alone. A generator can `declare` a candidate before filling it. Undeclared, absent space has no entry. Supply conservative candidates for generated terrain before relying on a miss.
4. Trace the immutable arrays. The nearest missing or too coarse page produces `Feedback`. A ready coarse page still answers. With no samples the ray continues to the next ready surface. Combine requests at the same version by address and brick, keeping the largest pixel count. On workers call `cache.fill(&store, request)` for stored pages, or generate requested pages and insert them in the generated scene. Only missing prefix bands are read. A failed read leaves the preceding prefix usable. Retry at the next picture within the loading budget. Only simulation observers select awake tiers.
5. `cache.advance(&store, next)` walks changed hashes, installs bounds and drops stale pages together. Edits to another quantity keep the page. Publish a new snapshot at a picture boundary and retire old arrays after the last reader or GPU fence. The mixed-volume snapshot still repacks the resident window on publication. This costs worker allocations and copies. Compressed `Field::slice` reads also use temporary prefix storage. Neither happens in a ray.

The packed tree splits between cubes. Bounds skip gaps and fix near-to-far order. A uniform volume takes one sample. In mixed volumes 584 bits mark uniform aligned blocks of side 2, 4 or 8, padded to 19 words. The walk jumps to the exit of the largest such block and reads its value from the original array. Columns walk in two dimensions and intersect heights analytically. The index contains no averaged samples.

Use `RaySnapshot::input`, `walk` and `decode` for the packed interface. [WGSL](src/ray.wgsl) group 0 binds nodes, words, rays and results at 0–3 respectively. Supply a zero node for an empty array. Inputs and results are each 32 bytes. Direction ratios are preserved. Multiply the returned ray parameter by direction length and pitch for metres, and the raw extinction integral by direction length. Slots refer to this snapshot only. The two counters saturate independently at 65,535.

## Measurements

Run from the workspace root with the play profile.

```sh
cargo run --locked --profile play -p oxel-chunks --features disk --example ray_cost
cargo run --locked --profile play -p oxel-chunks --example flicker
cargo nextest run --locked --cargo-profile play --profile sim --all-features -p oxel-chunks -p oxel-chunks-render
cargo nextest run --locked --cargo-profile play --profile sim -p oxel-ground-render -E 'test(every_loop)'
```

[Spatial cost](examples/ray_cost.rs) counts each reachable encoded object once by digest, including the root. The denominator is the exposed interior voxel face area at 25 cm pitch. The 32 m through tunnel has radius 1.25 m. The cave has ellipsoid radii 6.5, 3.25 and 2.5 m. Database pages, retained history and working memory are separate.

| Fixture | Cubes | Area m² | Object B | B/cube | B/m² | Hits / 1,024 | Node tests/ray | Samples/ray |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Tunnel, from mouth | 32 | 320 | 12,468 | 389.6 | 38.96 | 704 | 14.500 | 16.688 |
| Cave, from inside | 16 | 287 | 18,838 | 1,177.4 | 65.64 | 1,024 | 8.070 | 4.273 |

Before reuse, staging including commit metadata took 23,292 and 24,286 B. Logical bounds took 224 and 112 B within the stored objects. The packed views held 2,016 and 992 B of nodes (32 B each), 2,432 and 608 B of skip bits and 128 and 64 B of flags, plus pitch, samples and host address/step tables. Rays requested 32/32 and 8/16 pages respectively.

An untouched 1,000 km planet interval adds **zero cube or index bytes, zero node tests and zero samples** in an empty chart. World identity and one pitch word are constant. Placing one solid cube a million metres away takes one node test and one sample to hit it. This measures empty space. Generated land needs bounds and data when visible.

**Convergence** uses 512 vertical rays over a 32 × 16 m footprint, 1 m cells, 60 pictures/s and 120 pictures starting cold. Requests from each picture all arrive by the next one. There is no prefetch or eviction. This is a deterministic response model, independent of disk speed.

| Speed m/s | First complete picture | Complete / 120 | Fine rays | Loaded / 48 | Payload B |
|---:|---:|---:|---:|---:|---:|
| 0 | 2 | 119 | 99.17% | 2 | 2,048 |
| 40 | 3 | 114 | 99.04% | 7 | 7,168 |
| 300 | 3 | 81 | 96.12% | 40 | 40,960 |

A moving view exposes fresh pages after its first complete picture. All three views were complete on the arrival picture when motion stopped at the tested positions.

**Flicker** is the RMS change in linear luminance error against 8 × 8 samples per pixel. The [test scene](examples/flicker.rs) pans 0.25 pixels per picture over a striped checkerboard 1,000 m away, at 3.25 m per pixel. All rays read step one from 1 m cells. The run covers 24 × 12 pixels and 64 pictures from cold.

| One sample per picture | Luminance RMSE | Flicker RMS |
|---|---:|---:|
| Centre | 0.34667 | 0.62255 |
| Shifted | 0.35962 | 0.51343 |
| Shifted and gathered | 0.11006 | 0.07539 |

[History](src/ray_history.rs) is a CPU reference. It shifts rays over 16 subpixel positions and reprojects linear colour with current minus previous unjittered pixel motion. Supply the previous **drawn** position and predicted depth. Reject cuts, unknown movement, changed surface revisions and depth discontinuities. Keep one history per view and advance each once after all views have drawn.

## From the driver to the limb

[Whole views](../../games/lab/src/maps/ray_probe/world.rs) take one ray per pixel. Choose a chart once for the picture. There is no host-side ray segmentation.

* [Horizon](src/horizon.rs) covers generated land and open water. Give it an i128 anchor in fine cells, metres per cell, a radius in powers of two cells, the eye (or an eye box for travel), and the narrowest pixel cone. The tree works in offsets from the anchor. Only the generator and `Tile::cell` deal in absolute coordinates. A page has 16 × 16 columns. A column holds the bits of its top in metres with the low bit reserved for water. It is solid below its top. Trees, caves, edits, snow and volume extinction are outside this surface probe.
* A node splits while its sample pitch exceeds the narrowest footprint at the closest possible surface. The walk can increase the stride again at page entry using the actual ray width. Strides are powers of two on one lattice. They pick the low sample of an aligned block. A hit or miss describes that sampling level. Subpixel peaks can disappear. The higher-resolution bounds remain conservative, even for an unloaded page.
* [Orbit](src/orbit.rs) takes a planet-centred eye and direction in cube axes. One enclosing shell skips empty space. Plane crossings move between equiangular cells and all six faces. The walk can change stride within a cell. It checks radial walls and the far side of closest approach. The probe uses the actual level 8 Globe means, about 39 km per nominal cell. That is the finest available data in this run. A finer ray cannot recover the missing terrain detail.
* Input is eight f32s in order, eye xyz in metres, angular width, direction xyz, exclusive range in metres. The output starts with tile ID plus one (or face plus one), i, j, material (1 land, 255 water), distance bits in metres, stride in fine cells (or globe level), requested tile plus one, and packed node and sample counts. A zero hit with a nonzero request is **unknown**. A clear path has both zero. A query never runs the generator.

[Generator bounds](../../games/lab/src/maps/ray_probe/bounds.rs) enclose the lowest soil and highest visible surface over the square footprint. This interval also classifies any vertical cube above or below it. Lake propagates shore and noise slope bounds through the terrain blends and includes the river, graded pads and cuts. Divide encloses survey posts in the contributing Catmull–Rom stencils, expands by the tensor filter's maximum negative weight (0.28125 of the span), and includes road and pool modifications. Large rectangles use outward bounds for entire survey grids. Both charts add the spherical drop at the nearest and farthest radii and round outwards. The generators own these assumptions. Change the guards and formulas together when changing a generator.

All shader walks have finite bounds. The terrain walk visits each node at most once and at most 31 columns per page (15 crossings on each axis plus the first column). The globe admits at most 14 subdivisions per face axis. Within a face a ray crosses each grid line at most once and the stride can double at most 14 times. Run the renderer's loop guard before dispatching a changed shader.

### Reproduce the whole picture

Run the following on the card with Vulkan timestamps. The first command writes distance images, with water in blue. Leave the output variable unset to skip images.

```sh
OXEL_RAY_OUT="$PWD/target/first-hits" cargo test --locked --profile play -p oxel-lab --features ray-probe --bin oxel-lab -- maps::ray_probe::world::first_hit --exact --ignored --nocapture
cargo test --locked --profile play -p oxel-lab --features ray-probe --bin oxel-lab -- maps::ray_probe::stream::moving_lake --exact --ignored --nocapture
```

The first command warms three times and times 40 dispatches per case. It reports minimum, median and p95, excluding setup, transfers, readback and shading. `OXEL_RAY_SMALL=1` uses 160 × 90 and three measured passes. `OXEL_RAY_ONCE=1` uses one untimed dispatch per case. The full untimed run below used software Vulkan (llvmpipe, LLVM 20.1.2). Check the 2 ms goal on hardware.

The resident benchmark first follows CPU feedback to materialise exactly the requested pages offline. It runs the GPU once with the generator bounds, then refits just the frozen index using the extrema of the loaded pages. Unloaded leaves keep their original bounds. All 3,686,400 CPU answers per terrain view agree before and after refitting, including distance bits. Each pass also checks every 997th GPU answer against the CPU for identity, material, stride and feedback. There are no outstanding requests. Real-time loading is measured separately below.

| Eye | Hits | Loaded / slots | Scene B | Mean excess m | Steps per ray, mean | Median ray | Median tile | Worst tile |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Lake driver | 2,530,864 | 43,941 / 48,000 | 60,071,496 | 26.840 | 154.52 → 40.09 | 76 → 37 | 76.00 → 37.00 | 7,481.49 → 721.28 |
| Divide driver | 2,809,858 | 11,407 / 12,000 | 23,192,936 | 56.804 | 293.89 → 55.66 | 227 → 51 | 228.68 → 51.40 | 2,107.61 → 395.89 |
| Lake at 3 km | 2,170,050 | 103,356 / 110,000 | 119,809,860 | 230.138 | 66.26 → 26.58 | 76 → 33 | 81.12 → 36.48 | 284.33 → 189.71 |
| Orbit at 400 km | 1,712,237 | six faces | 1,573,952 | — | 2.40 | 1 | 1.00 | 11.71 |

Arrows go from analytical to refitted. Excess is the mean extra vertical span per loaded page, including terrain between sampled points and soil below water. One step is one node or shell/face test or one column sample. Tile costs are the mean steps per ray in each 16 × 16 screen tile. Lake's worst rays graze the horizon. Scene bytes count the GPU index, directory and entire reserved page arena, or the globe table and cells. Add 235,929,600 B for the probe's explicit input and result arrays and 117,964,800 B for its readback copy, plus small query buffers and driver overhead. An integrated renderer can generate camera rays in the shader.

Both driver eyes are 1.65 m above the local surface. The tangent views use the ground's actual 9/64 m pitch, follow curvature to a 400 km limit and hit strides up to 8, 32 and 512 respectively. Orbit looks down 20 degrees along the +X/+Y seam. Both faces contribute. These pictures test the query in isolation. The game still draws its usual scene.

### Publication during travel

[Pages](src/surface.rs) owns a fixed directory and a circular arena. Begin a picture after submitting the previous reads on the same queue. Pin every page the last walk read, including intervening pages, with `visit` and `touch`. A full pinned set defers replacements. A free slot costs 1,024 B plus a 4 B mapping. Reuse clears another 4 B mapping. Rewriting a resident page costs only its payload, or zero for identical data. `SurfaceBuffer::upload` coalesces changed ranges and submits them in queue order. It never repacks the window. The directory and conservative index cover the entire planned route. A new region, changed generator or edits beyond those bounds need a new index. Never stream new heights under the diagnostic frozen refit.

The [moving Lake experiment](../../games/lab/src/maps/ray_probe/stream.rs) starts cold, looks forward while travelling sideways for 120 pictures at a target of 60 Hz, and casts 96 × 54 CPU rays per picture. It precomputes the camera track and one conservative index for up to 600 m of travel. The arena holds 512 of 4,357 tiles. Six workers share 24 pooled pages. At most 24 requests and 24 completions enter one picture, with the most requested pages first. The hard publication limit is 24,768 B per picture. There is no lookahead.

Each worker actually sleeps for the listed delay, then reads one uncompressed page from a prepared file for even IDs or evaluates all 256 Lake columns for odd IDs. The OS may cache the file. Queueing adds to the specified delay. The camera polls once per batch and leaves missing samples unknown until a later picture. A completed picture may become incomplete as the eye moves.

The table gives medians of five cold runs per case on a shared Xeon E5-2680 VM, eight logical CPUs available to the process, play profile and software Vulkan. Upload time is host time through queue submission. CPU time includes publication, casting and feedback. Both exclude pacing, final drain and the final GPU parity check. These times do not measure PCIe bandwidth or a hardware first-hit pass. The last column counts evictions over the whole run.

| m/s | Added ms/job | B/picture mean / p95 | Upload ms p50 / p95 | CPU ms p50 / p95 | Unknown rays | Evictions |
|---:|---:|---:|---:|---:|---:|---:|
| 0 | 2 | 2,673 / 21,588 | 0.001 / 0.214 | 14.35 / 17.02 | 4.4% | 0 |
| 0 | 8 | 2,673 / 12,336 | 0.001 / 0.187 | 13.94 / 16.73 | 5.6% | 0 |
| 0 | 30 | 2,673 / 6,168 | 0.083 / 0.165 | 13.70 / 14.67 | 17.9% | 0 |
| 40 | 2 | 6,510 / 18,504 | 0.106 / 0.184 | 14.75 / 16.14 | 7.5% | 247 |
| 40 | 8 | 6,433 / 12,336 | 0.150 / 0.196 | 14.93 / 16.31 | 10.2% | 238 |
| 40 | 30 | 3,290 / 6,168 | 0.100 / 0.166 | 12.58 / 13.88 | 57.6% | 0 |
| 300 | 2 | 4,704 / 18,504 | 0.087 / 0.195 | 5.43 / 15.71 | 91.0% | 37 |
| 300 | 8 | 3,992 / 12,336 | 0.093 / 0.156 | 5.52 / 15.22 | 92.4% | 0 |
| 300 | 30 | 1,790 / 6,168 | 0.122 / 0.167 | 5.56 / 13.38 | 94.3% | 0 |

At rest the 312 pages arrived by picture 33, 38 and 107 respectively (medians, counting the first as 1). Every later picture uploaded zero bytes. At 40 and 300 m/s the picture never fully resolved. The camera moves 5 m per picture at 300 m/s. A fine page spans 2.25 m. Even the shortest delay delivers many pages behind the camera. The smaller CPU times reflect early exits on missing data. A moving view needs requests ahead of travel and a coarse answer while waiting.

All 45 runs checked the byte total against installs and evictions, the final GPU results against CPU hits and feedback, and every worker receipt. There were no file errors or refusals for a full pinned set. The longest 120-picture run took 2.139 s. Some pictures exceeded 16.67 ms. With 30 ms added, mean time through each worker queue reached about 99 ms at 40 m/s. Other builds shared this machine. These are workload observations, with no claim about relative speed on a player's machine.

## Local patch comparison and integration

The [lab probe](../../games/lab/src/maps/ray_probe.rs) uses real Lake and Divide columns and a curved nadir patch sampled from the planet at 400 km altitude. Each patch has 256 × 256 samples. It is an isolated compute pass. To test the 2 ms target on a Vulkan card with timestamps, leave `OXEL_RAY_SMALL` unset.

```sh
cargo test --locked --profile play -p oxel-lab --features ray-probe --bin oxel-lab -- maps::ray_probe::first_hit --exact --ignored --nocapture
```

The command casts 2,560 × 1,440 rays per map, warms up three times and reports minimum, median and p95 over 40 resident passes. It excludes generation, uploads, camera ray construction, readback and shading. Every 997th result checks the CPU hit slot, cell, material and face. With `OXEL_RAY_SMALL=1`, software Vulkan (llvmpipe, LLVM 20.1.2) returned 11,823, 12,130 and 14,400 hits out of 14,400 in map order. The [parity test](../oxel-chunks-render/tests/parity.rs) separately checked 16,384 rays including all 4,096 cells, feedback and counters, with absolute tolerance 0.0001 on the two packed floats.

An earlier RTX 5090 run of these small patches gave medians of 0.526, 0.577 and 0.542 ms and p95 of 0.980, 1.192 and 1.086 ms under concurrent load. Three sampled Divide tops were one vertical cell high with identical distance bits. The integer rule above and its 2,032 shallow-angle cases address that discrepancy. Repeat the patch check on the card after this change. These timings say nothing about the cost of tracing a whole horizon.

For the game, use a common drawn time and jitter across raster and ray passes. Vehicles, people and trees keep their triangles. Unproject the nearest opaque triangle depth to a ray distance, cap the query there and project a closer world hit back into the same reversed depth buffer. Write the winning normal, material and motion together. Integrate clouds only up to the winner. A water hit marks the interface. Transmission needs another path starting beyond it.

For Solari keep the same posed triangle instances in the acceleration structures. Cap the sparse walk at the nearest triangle for secondary rays too. Either hit can block a shadow. Run the sparse walk alongside hardware triangle queries where procedural intersections are unavailable. Hold both scenes at the same drawn moment through the last view. These are renderer integration requirements. The lab probe does not change the game.

## Prior work

[NanoVDB HDDA](https://github.com/AcademySoftwareFoundation/openvdb/blob/master/nanovdb/nanovdb/math/HDDA.h) (Apache-2.0) motivates changing the step at a block boundary. [GigaVoxels](https://www-sop.inria.fr/reves/Basilic/2009/CNLE09/CNLE09.pdf) motivates demand from rays. [Brick maps](https://graphics.pixar.com/library/IrradianceAtlas/paper.pdf#page=1) show how to cache spatially local tiles. Here every step is a prefix of one array.

[Aokana](https://arxiv.org/abs/2505.02017) combines streaming voxel DAGs and meshes. [GPU SVDAG Editing](https://github.com/mathijs727/GPU-SVDAG-Editing) (MIT) and [Cubiquity](https://github.com/DavidWilliams81/cubiquity) (CC0 core) are useful implementation references. The world already shares equal bands by digest. A second editable DAG would need separate lifetime and invalidation rules. The Rust and WGSL walks here are original implementations.
