# What a load costs

## The order of one array

**At 100 km, a step of 64 picked 40,000 bytes out of 163,840,000.** Hierarchical Z order put those exact samples in the first ten 4 KiB pages. A strided row scan touched 700 pages. The sharded Zarr reader fetched 164,000,400 bytes. Integer lifting also fit ten pages, but the coarse values are filtered. Keep hierarchical order for exact samples. Offer filtering only where a law wants it.

| Step across 100 km | Useful B | Row mmap pages / µs | Hierarchical pages / µs | Integer Haar pages / µs | Zarr pages / µs |
|---:|---:|---:|---:|---:|---:|
| 1 | 163,840,000 | 40,000 / 36,249 | 40,000 / 40,215 | 40,000 / 133,722 | 40,100 / 492,658 |
| 4 | 10,240,000 | 11,200 / 6,951 | 2,500 / 2,624 | 2,500 / 7,766 | 40,100 / 250,329 |
| 16 | 640,000 | 2,800 / 1,271 | 157 / 180 | 157 / 342 | 40,100 / 133,750 |
| 64 | 40,000 | 700 / 166 | 10 / 20 | 10 / 10 | 40,100 / 132,034 |

[All 48 reads](measure/slices.csv) and [12 small writes](measure/edits.csv) include 1, 10 and 100 km at 15.625 m pitch, or 64, 640 and 6,400 samples per side. One synthetic signed i32 field, one full copy per method, 64² blocks. Input construction and verification are outside the timer. Reads reuse the final output allocation. For the ordered files, read one prefix straight into that buffer. The raw scan gathers rows from a mapping. Zarr uses [zarrs 0.23.15](https://docs.rs/zarrs/0.23.15/zarrs/array/struct.Array.html) with uncompressed 64² subchunks, grouped into shards up to 640². Every tested stride touches every subchunk. Fetch one shard at a time and stride in memory. Other codecs, shard sizes and partial decoders could change the outcome.

Pages count distinct file offsets covered, rounding each shard separately. Bytes count sample loads from mmap, prefix lengths or storage adapter traffic. Neither measures physical disk reads. One warm-up, five timed rounds rotating methods, min/median/max and an earlier median. Caches were warm. The two 100 km step-64 medians were 20.72 and 20.48 µs for ordered points, 132.59 and 165.76 µs for mmap. These are file layout measurements. A world read also follows hashes and verifies complete bounded cube bands. A clipped or mixed-stride request can touch several bands and loses the single-prefix advantage.

The [array probe](measure/array.rs) checks every sampled point. Six levels of reversible integer Haar overwrite the same slots with rounded averages and differences. Coarse error against a box average is checked within two integer units per level. The complete inverse must recover every value exactly, even after edits. Keep separate exact ledgers for amounts. A mean alone loses the rounding remainder.

A synthetic wheel changed 4 × 4 values inside one block. At 100 km raw and hierarchical files wrote 64 B across four and three pages respectively. Lifting read and rewrote 112 B on seven pages. Zarr read and rewrote a 1,640,004 B shard on 401 pages. The file probes call sync_data after each patch. The filesystem store synchronizes its writes too. Sync times varied enough to reverse rankings between runs. Batch dirty cells before saving.

## Where durability costs time

A separate [store probe](measure/store.rs) tried 64 pseudo-random updates of 512 B in 8,192 records. [Results](measure/store.csv) use R for a seekable region file, K for redb and Z for Zarr. Median batch times were 295 µs raw, 796 µs in one redb transaction with durability off, 35.86 ms in one durable redb transaction and 4.19 s for 64 individual synchronized Zarr updates. The earlier durable redb and Zarr medians were 27.48 ms and 5.14 s. Different sync counts dominate this experiment. For eight verified contiguous reads averaging 1,024 records each, median time per read was 203 / 345 / 1,964 µs for R / K / Z. Cases 1 and 2 reduce the total record count by eight per level and the read length by four. Use ordered bands inside redb for atomic updates across cubes. The raw file would need its own transaction and recovery protocol.

A [world writer](examples/commits.rs) changed the same 10, 100 or 1,000 cubes once every scheduled 50 ms. Each had one distinct 512 B replacement plane, with no optional live log. Forty measurements after one warm-up. A waiting thread wakes on publication, checks the head, reads the last changed band and acknowledges it. Times below are medians in milliseconds from [run one](measure/commits.csv), [two](measure/commits2.csv) and [three](measure/commits3.csv), in order.

| Cubes | Prepare tree and hash | Publish durably | Wake reader | End to end | Missed deadlines out of 40 |
|---:|---:|---:|---:|---:|---:|
| 10 | 0.183 / 0.133 / 0.138 | 60.6 / 122.9 / 35.2 | 0.148 / 0.099 / 0.081 | 61.2 / 123.3 / 35.5 | 40 / 40 / 19 |
| 100 | 0.874 / 0.798 / 1.128 | 89.6 / 131.2 / 88.3 | 0.091 / 0.102 / 0.033 | 90.9 / 132.3 / 89.5 | 40 / 40 / 40 |
| 1,000 | 9.669 / 8.902 / 12.394 | 175.0 / 231.0 / 191.9 | 0.105 / 0.101 / 0.099 | 189.2 / 242.3 / 205.6 | 40 / 40 / 40 |

Preparation includes parent reads, encoding, accounting and BLAKE3. Publication rechecks the head, checks or inserts objects and commits with [redb two-phase durability](https://docs.rs/redb/5.0.1/redb/struct.WriteTransaction.html). Wake is the interval to receiving the message. End to end includes verification. Deadlines stay on the original schedule, so a fast write can still be late. **One durable write per 20 Hz tick is untenable on this disk.** Coalesce edits on a worker. Distinguish live and durable acknowledgements, notify the host after five seconds of lag and keep playing. Merge pending changes per band and thin history first if memory is tight. Only confirmations that require durability wait.

After 41 commits, files occupied 1,097,728 / 8,912,896 / 71,307,264 B by file length. At a sustained 20 Hz with fresh values and all history retained, raw planes alone would add 0.369 / 3.686 / 36.864 GB per hour. Staged objects and metadata before database overhead or reuse would add 0.567 / 5.661 / 56.593 GB. These are extrapolations. The server workload determines real retention. Collection makes space reusable within the database. It can hold the writer while traversing all reachable objects. Schedule it outside a busy save period.

A separate run populated two million distinct cubes in 100 batches of 20,000, one 8 B value each. Build took 170.69 s and the file was 1,199,669,248 B. Clean open, head check and verified last value took 312 ms initially and 562, 372, 109, 70 and 197 ms thereafter. Median 197 ms. This excludes full integrity scans, cold boot and crash recovery. Tests cover abrupt exit after publication, simulated full disk, a lost final sync reply, a corrupted object, stale writers and a partial client cache. A real power cut was not tested.

## Current engine at 92306a6f

The [54 measurements](measure/baseline.csv) come from a disposable archive of the base with private constructors exposed to a probe. In that copy alone, expose ground's archive, atlas, shared and site modules and the Archive type. Call Site::tile, Patch::new, Patch::adapt, Archive::encode and Archive::restore directly. Use the small terrain recipe at (0,0), require and evict the origin through TerrainSource, and check its hash against World::chunk. For the allocator pass time the four System allocator operations in stats_alloc 0.1.10, accumulating nanoseconds across threads. No engine changes were needed in this branch. Each row is one operation, timed after setup and before dropping its result. After one warm batch take the median and range of five batch means. Each batch used 40 generations, 25 ground loads per level, 20 conversions per direction and level, 25 individual archives, 35 restores, eight activations or one whole-footprint operation. Other systems used 1 to 1,000 calls per batch depending on size. A second instrumented pass measured allocation and resize calls, signed net heap bytes and time inside allocator calls including frees. Counts are per operation. Allocator times sum across threads and include measurement overhead. Net heap excludes stack storage, earlier pools and transient peak memory. Never subtract separate medians to infer an exact wait or add worker times to wall time.

| System and fixture | Native work | 64 m footprint or closest available operation |
|---|---|---|
| Ground, Divide ProvingGround seed 42, tile [2,0] | 16² cells at 9/64 m, a 2.25 m tile. Generate 818 µs, load 1,004 µs and 155,912 B. Coarser loads 876 / 865 / 875 µs and 189,480 / 202,120 / 209,552 B with detail retained. | 29² tiles cover the square. Load 700 ms and 132,198,472 B. First coarsen 69.4 ms, refine 12.9 ms, drop 1.57 ms. |
| Ground archive | Add 2 cm water to one cell. Encode 1,095 µs for 198 payload bytes. Restore onto generated ground 1.84 µs. | One wet edit per tile costs 820 ms to archive and 2.01 ms to restore after generation. |
| Core and terrain, small recipe seed 1, origin | Empty require, release and evict 26.49 µs. A 17² terrain patch at ground pitch costs 345 µs and 10,404 B. | Generate a 65² chunk 4.66 ms, 152,100 B. Resample 33² at 2 m in 1.25 ms. Blocking require after eviction 4.78 ms including worker generation, hot 0.133 µs, evict 4.25 µs. |
| Water and hydro | Rectangular pool query 0.042 µs. Fill 16² shallow cells with 16 relief entries in 1.56 µs, 40,960 B. An 8² relief reduction / split takes 5.72 / 5.32 µs. | One pool costs 192 B and 0.047 µs to construct. Fill 456² shallow cells at ground pitch in 6.18 ms and 33,269,760 B. No conversion between the two solvers yet. |
| Whitewater, half ground pitch | Add one 8×8×16 tile cold 64.3 µs, 559,404 B. Reuse 3.17 µs, retire 0.199 µs. A 4×4 group spans a ground tile and costs 624 µs. | Deliberately filling 114² tiles costs 6.01 s and 4,590,710,424 B. Drop 239 ms. Keep volumes sparse around moving bodies. |
| Planet, seed 42, globe level 8 | Make a 128² level-9 patch on face 0 at (1,1) in 122 ms and 524,288 B. Cached lookup 0.119 µs. | Fine sampling after warm-up takes 5.25 ms at 16² ground pitch, 7.22 ms at 64² one-metre pitch. This is resampling. |
| Sky, default Billows, even forcing | Dense 128²×64 at 100 m pitch spans 12.8 km. Build 111 ms and 100,867,048 B. Recut to 64²×64 at 200 m in 37.9 ms, back in 152 ms. | A 64 m box is smaller than one horizontal cell. No smaller independent loader or archive exists here. |

Ground's first down/up transition costs 38.706 / 7.400 µs per 256 fine cells, or 151 / 29 µs per thousand. During instrumented down-conversion 7.68 of 40.46 µs was allocator time. During fine loading it was 2.49 of 823 µs. Generation dominates loading. Moving driver and observer together one tile per activation took 7.29 and 11.55 ms in two runs, with 1,142 allocations or resizes per move in the instrumented pass. This measures a boundary crossing, not an aircraft tick.

For an axis-aligned crossing, each square boundary of radius r tiles admits (2r+1) × speed / tile width tiles per second and retires as many. The inner rows are promotions, so do not sum them as new loads. On a diagonal substitute the sum of absolute horizontal velocity components. Half-widths are from the centre of the observer's tile. Foot speed is assumed to be 1.5 m/s.

| Boundary | Half-width m | Foot | 40 m/s | 300 m/s | 2,000 m/s |
|---|---:|---:|---:|---:|---:|
| Ground 0, r=3 | 7.875 | 4.7 | 124 | 933 | 6,222 |
| Ground 1, r=5 | 12.375 | 7.3 | 196 | 1,467 | 9,778 |
| Ground 2, r=7 | 16.875 | 10.0 | 267 | 2,000 | 13,333 |
| Ground 3, r=9 | 21.375 | 12.7 | 338 | 2,533 | 16,889 |
| Terrain collision, r=1 | 96 | 0.070 | 1.88 | 14.06 | 93.75 |

Held, dug and awake sites can extend demand. Pools are queried, hydro follows ground, whitewater follows moving bodies, planet patches are cached by request and Billows uses a whole domain. They have no independent fixed player ring to price. Missing load, conversion or save paths have no timing. Keep the 50 µs per thousand conversion goal, +1 ms worst tick over median at 300 m/s, no warm allocation and 10 km return with ruts intact as integration tests. Only the synthetic loader has passed the allocation test so far.

## Design sources and limits

- [Geometry clipmaps](https://hhoppe.com/geomclipmap.pdf) suggest refilling only newly exposed strips. [Nanite](https://dev.epicgames.com/documentation/unreal-engine/nanite-technical-details) and [Distant Horizons](https://modrinth.com/mod/distanthorizons/) motivate keeping a distant answer available. [Sodium's render section manager](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/RenderSectionManager.java) budgets work. Use those ideas for drawing. A player's camera cannot select another player's physics.
- [OpenVDB](https://www.openvdb.org/documentation/doxygen/overview.html) represents uniform areas compactly. [big_space](https://github.com/aevyrie/big_space) separates integer locations and nearby coordinates. [hecs](https://docs.rs/hecs/latest/hecs/struct.ArchetypeColumn.html) illustrates contiguous typed storage. Keep each law's native arrays. [Factorio](https://www.factorio.com/blog/post/fff-364) motivates sleeping work and [KSA's lunar terrain](https://ahwoo.com/news/1482717/kitten-space-agency/putting-rocks-on-the-moon) motivates generating details by place.
- [Berger and Colella (1989)](https://www.sciencedirect.com/science/article/pii/0021999189900351) and the [Clawpack adaptive mesh algorithm](https://www.clawpack.org/amr_algorithm.html) motivate accumulating fine transfers across the entire coarse boundary interval. Shared history alone cannot reconcile two different numerical fluxes.
- [Pascucci and Frank (2001)](https://pascucci.org/pdf-papers/Pascucci_SC2001.pdf) describe progressive hierarchical ordering. [OpenVisus](https://github.com/sci-visus/OpenVisus/blob/master/LICENSE) has a three-condition BSD-style licence. The index here was written from the idea. [Integer lifting](https://www.sciencedirect.com/science/article/pii/S1063520397902384) motivated the reversible alternative.
- [Scion](https://www.anthropic.com/engineering/redesigning-source-control) and the [independent specification](https://github.com/CarterT27/scion/blob/main/SPEC.md) suggest immutable objects, one checked parent and walking unequal hashes. The octree, sampling bands, numerical merge rules and live slice records are local. No source-control service or line merge is needed.

## Moving the demo in stages

1. Hold new callers at zero with [the import guard](tests/legacy.rs). The base has 32 Rust files mentioning ChunkCoord, CHUNK_SIZE or Chunks with a type parameter. The broader inventory also covers direct terrain users, manifests and aliases. Shrink it as callers leave.
2. Keep the running demo on its existing path until its generators and queries have adapters. Put terrain's continents, roads and settlements behind generation by address. Supply the collision fallback and map the old view and required set. At that point mark `oxel_core::chunk` and the whole `oxel-terrain` crate `#[deprecated]`, naming their replacements. Systems should sequence the switch with the owning crates.
3. Read old saves once. Preserve world and seed, map required 64 m coordinates (x,y,z) to [x,z,y] at the matching level, regenerate clean cubes and verify the resulting save before replacing anything. Keep the original. Migrate unrelated spatial keys separately. Compare the same demo inputs, collisions and save round trips, then remove the old loader, cache, stream and final compatibility code with their last callers.

## Repeating the probes

Linux worker, virtual Xeon E5-2680 at 2.70 GHz, Rust 1.101, four pinned logical CPUs for the timed probes, four ground and Rayon workers. CPU and virtual disk shared with other builds. Results describe this workload on warm caches. Absolute timing, particularly synchronized writes, needs confirmation on target hardware.

Run from the repository root. The comparison packages are isolated from the engine dependency graph. The restart fixture needs about 1.2 GB of scratch space. Apply the host's process and memory limits to each run.

```sh
for probe in array store
do
    d=$(mktemp -d)
    mkdir "$d/src"
    cp "crates/oxel-chunks/measure/$probe.toml" "$d/Cargo.toml"
    cp "crates/oxel-chunks/measure/$probe.rs" "$d/src/main.rs"
    RAYON_NUM_THREADS=4 cargo run --release --manifest-path "$d/Cargo.toml"
done
cargo run --locked --profile play -p oxel-chunks --features disk --example commits
cargo run --locked --profile play -p oxel-chunks --features disk --example commits -- restart
cargo nextest run --locked --profile sim --cargo-profile play -p oxel-chunks --all-features
```
