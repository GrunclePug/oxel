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

A snapshot spans one face, level and cell pitch. Integer addresses are subtracted before conversion to local f32. Rebase within 2¹⁹ cubes per axis, sooner when subcell precision matters. Across faces or curved regions the host must split the path into local segments, accumulate distance and depth, and rotate normals. There is no automatic whole-sphere march here. At a cell boundary the ray takes the cell it enters. Tangent contacts of zero length do not count.

## From a commit to a picture

1. Register a quantity with `Merge::RayReplace` (wire value 4). Its law supplies one 16³ volume or 16² columns per cube. A volume word holds a u16 material and u16 extinction in units of 1/256 per metre. Zero material transmits. A column word holds an 8-bit material and two 12-bit levels, ground then water, clamped to the cube and rounded in 1/128 cell units. Reserve material 255 for water. Keep conserved amounts in their own additive fields.
2. Submit `brick.encode().edits(address, quantity)` together. Step 32 holds six byte bounds (low inclusive, high exclusive) and a flags byte. Steps 16, 8, 4, 2 and 1 add disjoint samples in the existing hierarchical order. Each band is raw little-endian u32 or, if shorter, runs of u16 count plus u32 value. A uniform cube needs one word. The writer recomputes bounds and rejects incomplete or stale replacements before publishing. `RayBands::reset` restores generation. An explicit empty replacement keeps a dug void empty. The existing OXO and OXCB envelopes stay unchanged. Older readers reject the new rule. Negotiate it before opening a world that uses it.
3. Pin the commit through the last request. On a worker call `store.rays(commit, origin, radius_in_cubes, pitch, quantity)`. This loads tree links and bounds in the window. Use `cache.snapshot_over(&generated)` with a matching window and generator revision, or `snapshot()` for the stored layer alone. A generator can `declare` a candidate before filling it. Undeclared, absent space has no entry. Supply conservative candidates for generated terrain before relying on a miss.
4. Trace the immutable arrays. The nearest missing or too coarse page produces `Feedback`. A ready coarse page still answers. With no samples the ray continues to the next ready surface. Combine requests at the same version by address and brick, keeping the largest pixel count. On workers call `cache.fill(&store, request)` for stored pages, or generate requested pages and insert them in the generated scene. Only missing prefix bands are read. A failed read leaves the preceding prefix usable. Retry at the next picture within the loading budget. Only simulation observers select awake tiers.
5. `cache.advance(&store, next)` walks changed hashes, installs bounds and drops stale pages together. Edits to another quantity keep the page. Publish a new snapshot at a picture boundary and retire old arrays after the last reader or GPU fence. The prototype repacks the resident window on publication. This costs worker allocations and copies. Compressed `Field::slice` reads also use temporary prefix storage. Neither happens in a ray.

The packed tree splits between cubes. Bounds skip gaps and fix near-to-far order. A uniform volume takes one sample. In mixed volumes 584 bits mark uniform aligned blocks of side 2, 4 or 8, padded to 19 words. The walk jumps to the exit of the largest such block and reads its value from the original array. Columns walk in two dimensions and intersect heights analytically. The index contains no averaged samples.

Use `RaySnapshot::input`, `walk` and `decode` for the packed interface. [WGSL](src/ray.wgsl) group 0 binds nodes, words, rays and results at 0–3 respectively. Supply a zero node for an empty array. Inputs and results are each 32 bytes. Direction ratios are preserved. Multiply the returned ray parameter by direction length and pitch for metres, and the raw extinction integral by direction length. Slots refer to this snapshot only. The two counters saturate independently at 65,535.

## Measurements

Run from the workspace root with the play profile.

```sh
cargo run --locked --profile play -p oxel-chunks --features disk --example ray_cost
cargo run --locked --profile play -p oxel-chunks --example flicker
cargo nextest run --locked --cargo-profile play --profile sim --all-features -p oxel-chunks -p oxel-chunks-render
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

## Graphics handoff

The [lab probe](../../games/lab/src/maps/ray_probe.rs) uses real Lake and Divide columns and a curved nadir patch sampled from the planet at 400 km altitude. Each patch has 256 × 256 samples. It is an isolated compute pass. To test the 2 ms target on a Vulkan card with timestamps, leave `OXEL_RAY_SMALL` unset.

```sh
cargo test --locked --profile play -p oxel-lab --features ray-probe --bin oxel-lab -- maps::ray_probe::first_hit --exact --ignored --nocapture
```

The command casts 2,560 × 1,440 rays per map, warms up three times and reports minimum, median and p95 over 40 resident passes. It excludes generation, uploads, camera ray construction, readback and shading. Every 997th result checks the CPU hit slot, cell, material and face. With `OXEL_RAY_SMALL=1`, software Vulkan (llvmpipe, LLVM 20.1.2) returned 11,823, 12,130 and 14,400 hits out of 14,400 in map order. The [parity test](../oxel-chunks-render/tests/parity.rs) separately checked 16,384 rays including all 4,096 cells, feedback and counters, with absolute tolerance 0.0001 on the two packed floats. Hardware timing remains open.

For the game, use a common drawn time and jitter across raster and ray passes. Vehicles, people and trees keep their triangles. Unproject the nearest opaque triangle depth to a ray distance, cap the query there and project a closer world hit back into the same reversed depth buffer. Write the winning normal, material and motion together. Integrate clouds only up to the winner. A water hit marks the interface. Transmission needs another path starting beyond it.

For Solari keep the same posed triangle instances in the acceleration structures. Cap the sparse walk at the nearest triangle for secondary rays too. Either hit can block a shadow. Run the sparse walk alongside hardware triangle queries where procedural intersections are unavailable. Hold both scenes at the same drawn moment through the last view. These are renderer integration requirements. The lab probe does not change the game.

## Prior work

[NanoVDB HDDA](https://github.com/AcademySoftwareFoundation/openvdb/blob/master/nanovdb/nanovdb/math/HDDA.h) (Apache-2.0) motivates changing the step at a block boundary. [GigaVoxels](https://www-sop.inria.fr/reves/Basilic/2009/CNLE09/CNLE09.pdf) motivates demand from rays. [Brick maps](https://graphics.pixar.com/library/IrradianceAtlas/paper.pdf#page=1) show how to cache spatially local tiles. Here every step is a prefix of one array.

[Aokana](https://arxiv.org/abs/2505.02017) combines streaming voxel DAGs and meshes. [GPU SVDAG Editing](https://github.com/mathijs727/GPU-SVDAG-Editing) (MIT) and [Cubiquity](https://github.com/DavidWilliams81/cubiquity) (CC0 core) are useful implementation references. The world already shares equal bands by digest. A second editable DAG would need separate lifetime and invalidation rules. The Rust and WGSL walks here are original implementations.
