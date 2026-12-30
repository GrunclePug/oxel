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
2. Submit `brick.encode().edits(address, quantity)` together. Step 32 holds six byte bounds (low inclusive, high exclusive) and a flags byte. Steps 16, 8, 4, 2 and 1 add disjoint samples in the existing hierarchical order. Each band is raw little-endian u32 or, if shorter, runs of u16 count plus u32 value. Flag 128 marks a brick whose words are all below 256. Its bands hold one byte per cell or, if shorter, runs of count minus one and value. Files without that flag still open. Builds from before it reject files with it. A uniform cube needs one word. The writer recomputes bounds and rejects incomplete or stale replacements before publishing. `RayBands::reset` restores generation. An explicit empty replacement keeps a dug void empty. The existing OXO and OXCB envelopes stay unchanged. Older readers reject the new rule. Negotiate it before opening a world that uses it.
3. Pin the commit through the last request. On a worker call `store.rays(commit, origin, radius_in_cubes, pitch, quantity)`. This loads tree links and bounds in the window. Use `cache.snapshot_over(&generated)` with a matching window and generator revision, or `snapshot()` for the stored layer alone. A generator can `declare` a candidate before filling it. Undeclared, absent space has no entry. Supply conservative candidates for generated terrain before relying on a miss.
4. Trace the immutable arrays. The nearest missing or too coarse page produces `Feedback`. A ready coarse page still answers. With no samples the ray continues to the next ready surface. Combine requests at the same version by address and brick, keeping the largest pixel count. On workers call `cache.fill(&store, request)` for stored pages, or generate requested pages and insert them in the generated scene. Only missing prefix bands are read. A failed read leaves the preceding prefix usable. Retry at the next picture within the loading budget. Only simulation observers select awake tiers.
5. `cache.advance(&store, next)` walks changed hashes, installs bounds and drops stale pages together. Edits to another quantity keep the page. Publish a new snapshot at a picture boundary and retire old arrays after the last reader or GPU fence. The mixed-volume snapshot still repacks the resident window on publication. This costs worker allocations and copies. For a view that changes while somebody plays, keep [`RayPages`](src/ray_pages.rs) on the worker instead. Bricks stay in place on the card, and `publish` returns the new words and the tree. Upload the words over as many pictures as you like, replace the tree, then ask for the next patch. Compressed `Field::slice` reads also use temporary prefix storage. Neither happens in a ray.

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
* Input is eight f32s in order, eye xyz in metres, angular width, direction xyz, exclusive range in metres. The output starts with tile ID plus one (or face plus one), i, j, material (1 land, 255 water), distance bits in metres, stride in fine cells (or globe level), requested tile plus one, and packed node and sample counts. A nonzero request without bit 31 is **unknown**. With bit 31 set, the walk used a coarse prefix and the answer is valid. The low bits name the first such tile. A zero hit on a valid walk means clear sky. A query never runs the generator.

[Generator bounds](../../games/lab/src/maps/ray_probe/bounds.rs) enclose the lowest soil and highest visible surface over the square footprint. This interval also classifies any vertical cube above or below it. Lake propagates shore and noise slope bounds through the terrain blends and includes the river, graded pads and cuts. Divide encloses survey posts in the contributing Catmull–Rom stencils, expands by the tensor filter's maximum negative weight (0.28125 of the span), and includes road and pool modifications. Large rectangles use outward bounds for entire survey grids. Both charts add the spherical drop at the nearest and farthest radii and round outwards. The generators own these assumptions. Change the guards and formulas together when changing a generator.

All shader walks have finite bounds. The terrain walk visits each node at most once and at most 31 columns per page (15 crossings on each axis plus the first column). The globe admits at most 14 subdivisions per face axis. Within a face a ray crosses each grid line at most once and the stride can double at most 14 times. Run the renderer's loop guard before dispatching a changed shader.

At a grazing orbital crossing, floating-point evaluation of the chord can put a sea hit on the opposite side of a wall. Close to the wall the two walks test the squared radius there using the same fixed-point coordinates. With wall parameter N/D they compare the squared length of D times the eye plus N times the direction against the squared cap radius scaled by D². The card uses pairs of 32-bit words. Nearly parallel crossings use the computed wall parameter directly to avoid amplifying error in a small numerator. Equality belongs to the next angular cell. The walk starts outside the roundoff interval so the test also covers a planet whose highest cap is the sea.

On the earlier explicit-ray probe an RTX 5090 returned row 182 for pixel 1,913,243 and the CPU returned 183. With the original inputs a double-precision reference puts the wall 0.235 m below sea level, so the ray hits row 182 first. The regression checks both camera formulations and neighbouring rays against the reference. It compares cell and material without any tolerance.

### Reproduce the whole picture

Run the following on the card with Vulkan timestamps. The first command writes distance images, with water in blue. Leave the output variable unset to skip images.

```sh
OXEL_RAY_OUT="$PWD/target/first-hits" cargo test --locked --profile play -p oxel-lab --features ray-probe --bin oxel-lab -- maps::ray_probe::world::first_hit --exact --ignored --nocapture
cargo test --locked --profile play -p oxel-lab --features ray-probe --bin oxel-lab -- maps::ray_probe::stream::moving_lake --exact --ignored --nocapture
```

The first command warms three times and times 40 dispatches per case. It reports minimum, median and p95, excluding setup, transfers, readback and shading. `OXEL_RAY_SMALL=1` uses 160 × 90 and three measured passes. `OXEL_RAY_ONCE=1` uses one untimed dispatch per case. The full untimed run below used software Vulkan (llvmpipe, LLVM 20.1.2). Check the 2 ms goal on hardware.

An earlier run with explicit rays on the RTX 5090, driver 620.85.02, 40 passes with other work paused, measured median times of 22.4, 19.4 and 5.30 ms with generated bounds at Lake, Divide and the aircraft. With measured bounds these fell to 3.47, 3.75 and 1.99 ms. Only the aircraft reached 2 ms at the median. Orbit stopped on the disagreement above. Rerun the new camera and crossing rule on the card.

The resident benchmark first follows CPU feedback to materialise exactly the requested pages offline. It runs the GPU once with the generator bounds, then refits just the frozen index using the extrema of the loaded pages. Unloaded leaves keep their original bounds. All 3,686,400 CPU answers per terrain view agree before and after refitting, including distance bits. Each pass also checks every 997th GPU answer against the CPU for identity, material, stride and feedback. There are no outstanding requests. Real-time loading is measured separately below.

| Eye | Hits | Loaded / slots | Scene B | Mean excess m | Steps per ray, mean | Median ray | Median tile | Worst tile |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Lake driver | 2,530,864 | 43,941 / 48,000 | 60,071,496 | 26.840 | 155.01 → 40.29 | 76 → 37 | 76.00 → 37.00 | 7,498.67 → 725.26 |
| Divide driver | 2,809,858 | 11,407 / 12,000 | 23,192,936 | 56.804 | 295.66 → 56.38 | 229 → 51 | 231.27 → 51.50 | 2,164.30 → 416.64 |
| Lake at 3 km | 2,170,050 | 103,356 / 110,000 | 119,809,860 | 230.138 | 66.26 → 26.58 | 76 → 33 | 81.12 → 36.48 | 284.33 → 189.71 |
| Orbit at 400 km | 1,712,237 | six faces | 1,573,952 | — | 2.40 | 1 | 1.00 | 11.71 |

Arrows go from analytical to refitted. Excess is the mean extra vertical span per loaded page, including terrain between sampled points and soil below water. One step is one node or shell/face test or one column sample. Tile costs are the mean steps per ray in each 16 × 16 screen tile. Lake's worst rays graze the horizon. Scene bytes count the GPU index, directory and entire reserved page arena, or the globe table and cells. The [camera shader](../oxel-chunks-render/src/camera.wgsl) generates rays from a 64 B uniform and writes one 16 B texel per pixel. The GPU now holds 58,982,464 B for the camera and result image at 2,560 × 1,440. Explicit ray and result buffers previously used 235,929,600 B. The headless check adds a 58,982,400 B GPU readback buffer for the final picture, CPU reference arrays, small query buffers and driver overhead.

Both driver eyes are 1.65 m above the local surface. The tangent views use the ground's actual 9/64 m pitch, follow curvature to a 400 km limit and hit strides up to 8, 32 and 512 respectively. Orbit looks down 20 degrees along the +X/+Y seam. Both faces contribute. These pictures test the query in isolation. The game still draws its usual scene.

### Keeping an answer while travelling

[Pages](src/surface.rs) can hold one ordered array per leaf in two parts. Its first samples remain in place for the life of the window. A detail slot holds only the rest. Evicting a slot clears one directory word. Reading the same leaf then takes a larger stride through the prefix. The initial upload includes every prefix and both tables. For immutable terrain, `Horizon::tighten_page` measures both parts on the first complete arrival and refits ancestors. The publisher includes each changed pair of heights exactly once with the new data. The eight bytes already in each node stay valid after eviction because the remaining samples are a subset. The CPU uses an extra four bytes per leaf and four per group of siblings for lookup. Replace the index when the terrain itself changes.

The [Lake probe](../../games/lab/src/maps/ray_probe/stream.rs) prepares a corridor 601 m long and a view out to 400 km. It keeps step 16 within 96 m of the eye box, step 32 to 192 m and step 64 farther away. Where the leaf spacing is already large, it keeps at least one column per 4 × 4 group. All steps count cells of 9/64 m. The directory and prefixes take 159,868 B for 4,737 leaves. There are also 2,048 replaceable slots of 1,024 B each and a separate conservative tree.

[Travel](src/travel.rs) uses velocity and signed camera turn to predict which leaves might enter the picture within 0.4 s. It orders them by earliest arrival, distance and tile ID. A nearer arrival can displace a distant resident. These are conservative visibility requests, so some may lie behind intervening terrain. Six workers share twelve buffers. Each job groups up to 32 nearby pages. The worker checks interest on pickup and again after the imposed delay. Even IDs read the missing words from a prepared file, which the OS may cache. Odd IDs evaluate Lake columns. The tick checks interest again before installing any result.

[Calibration](../oxel-chunks-render/src/limits.rs) replaces permuted pages in a full arena, from one to 4,096 per batch, 21 readings per size after warmup, with one leaf envelope per replacement. Travel also charges for remeasuring new pages and propagating parent changes. Select the largest batch with p95 installation and packing below 0.25 ms and p95 transfer below 0.27 ms. This reserves time for planning and variation. On a card the transfer includes waiting for completion. On software Vulkan the quota uses host submission time and the test also prints the full wait. If no batch fits, the probe reports the failure and measures one page at a time.

The tick checks the clock before scheduling each job and accepting each page. It stops launching new work at 0.3 ms. When processing completions it leaves 0.1 ms plus 0.5 µs per installed page for packing and handoff. The [publisher](../oxel-chunks-render/src/scatter.rs) packs the changed words and destination spans into one write. A separate thread submits one compute dispatch and waits for the queue. While the only packet is busy, the next tick can still update demand. The timing lines count all pictures above 0.5 ms on the tick, 0.3 ms through submission, 0.3 ms through completion and 1 ms on the tick. A percentile does not guarantee any individual deadline.

The camera moves sideways for 120 pictures at 60 Hz, turning through a sinusoid of amplitude 0.12 radians. Workers sleep 2, 8 or 30 ms per job before the actual work. The tick records installations and acknowledgements. Replay casts 96 × 54 rays per picture using only transfers completed before that tick. This keeps CPU ray tracing outside the loading budget. Replay must reproduce the final arena byte for byte. The final view and jumps also check every pixel against the shader.

The first 60 pictures count as cold. For the next 60, exact and within two compare the step at a terrain hit with the requested step on that leaf. Within two allows up to four times the requested spacing. Sky and unknown have separate counts. A coarse sample anywhere along the path counts separately, even for a ray that ends on a fine hit or clear sky. The widest sample is the maximum hit spacing divided by the product of distance and camera cone, in pixels at the probe resolution.

On a shared Xeon E5-2680 virtual machine, eight logical CPUs available, play profile and llvmpipe, the five runs chose 256, 128, 128, 256, 256 pages. Exact and within two count terrain hits. Coarse path counts all rays, including sky. All five runs shared the worker with builds and simulations. Other jobs used more than eight logical CPUs in at least one one-second sample in each run. The deadline counts show what happened under contention. No run qualified for an isolated timing estimate. Quality and deadline counts include all runs and all quiet pictures.

| m/s | Delay ms | Exact % | Within two % | Widest px | Unknown | Coarse path % |
|---:|---:|---:|---:|---:|---:|---:|
| 0 | 2 | 100.000 | 100.000 | 2.435 | 0 | 0.000 |
| 0 | 8 | 100.000 | 100.000 | 2.435 | 0 | 0.000 |
| 0 | 30 | 100.000 | 100.000 | 2.435 | 0 | 0.000 |
| 40 | 2 | 100.000 | 100.000 | 2.502 | 0 | 0.000 |
| 40 | 8 | 100.000 | 100.000 | 2.502 | 0 | 0.000 |
| 40 | 30 | 100.000 | 100.000 | 2.502 | 0 | 0.000 |
| 300 | 2 | 100.000 | 100.000 | 4.14 | 0 | 3.667 |
| 300 | 8 | 100.000 | 100.000 | 4.14 | 0 | 4.667 |
| 300 | 30 | 100.000 | 100.000 | 4.14 | 0 | 6.667 |

Over all 5,400 pictures, 233 ticks exceeded 0.5 ms and 86 exceeded 1 ms. Submission took over 0.3 ms on 203 pictures. Waiting through completion took over 0.3 ms on 3,448. That wait ran on the publication worker. At 300 m/s, 47 of 1,800 ticks exceeded 1 ms. The busiest picture sent 217,360 B. The physical card run below also measures the bus.

A jump within the corridor uses the pinned prefixes immediately. An unannounced move 1,152 m outside it keeps the previous picture until a worker has built the new tree, generated all prefixes, uploaded them and waited for completion. The experiment checks the old view during loading and the destination at first use. Time to readiness excludes rendering that first picture.

The first picture after each of 45 in-window jumps had zero unknowns. The widest hit was 51.666 pixels. For five jumps per delay outside the chart the corresponding figures were zero and 44.049 pixels.

| Delay ms | Median ready ms | Max ready ms | Unknown | Widest px |
|---:|---:|---:|---:|---:|
| 2 | 106.68 | 235.508 | 0 | 44.049 |
| 8 | 114.697 | 180.701 | 0 | 44.049 |
| 30 | 136.156 | 163.801 | 0 | 44.049 |

### Moving Lake on an RTX 5090

The card run of `maps::ray_probe::stream::moving_lake` at `1ce99e1` passed all nine cases. The host was busy. Treat the maxima as observations under load. No picture blocked or refused work. The initial base took 18–50 ms and the destination after a jump took 60–81 ms.

| Speed (m/s), 30 ms delay | Main thread median (ms) | p95 | Max |
|---:|---:|---:|---:|
| 0 | 0.063 | 0.088 | 0.293 |
| 40 | 0.068 | 0.100 | 0.245 |
| 300 | 0.077 | 0.170 | 0.794 |

At 300 m/s with 30 ms delay the upload took 0.16/0.27/0.82 ms (median/p95/max) for 3.75 kB on average and 4.3 kB at most. Fence waits took 0.33/0.74/1.57 ms. No rays were unknown. A coarse sample lay on 4.5% of paths cold, 9.9% warm and 12.3% after a jump.

Of 2,080 requests, 936 expired and 330 arrived stale. The planner computes both entry and exit from the moving field of view but ranks only by entry and distance. A nearby page about to leave can outrank one visible for the next several frames. Compare the remaining time in view against measured worker latency before choosing which detail to request first.

### Earlier travel baseline

The following figures describe the earlier moving Lake probe at revision `21dc3b1`. It used explicit rays and stopped on a missing page. Its CPU time included casting. The current command above measures the work of loading separately.

The earlier experiment starts cold, looks forward while travelling sideways for 120 pictures at a target of 60 Hz, and casts 96 × 54 CPU rays per picture. It precomputes the camera track and one conservative index for up to 600 m of travel. The arena holds 512 of 4,357 tiles. Six workers share 24 pooled pages. At most 24 requests and 24 completions enter one picture, with the most requested pages first. The hard publication limit is 24,768 B per picture. There is no lookahead.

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
