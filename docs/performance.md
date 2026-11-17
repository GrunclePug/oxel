# Performance: against the frame budget

SPEC section 2 budgets 7.0 ms of a 16.7 ms frame on the development machine: an AMD Ryzen 9 5950X with an NVIDIA GeForce RTX 4080 on the proprietary driver (615.78.08). These numbers come from one run of `make profile`. It replays the demo's tour (720 ticks, `games/demo/tests/scripts/tour.input.ron`) headless with `--profile`, which times each CPU stage and reads GPU timestamps between passes. It also presents every frame to an offscreen 2560x1440 target (not a window). All times are in milliseconds, and repeated runs vary by a few hundredths.

| Stage | Budget | Mean | p95 | Max |
|-------|--------|------|-----|-----|
| Simulation tick, with its snapshot extract | 2.0 | 0.020 | 0.045 | 0.062 |
| Interpolate snapshots | 0.5 (with extract) | 0.001 | 0.001 | 0.007 |
| Stabilize, place lights, cull, choose LODs, pose shadow casters | 0.5 | 0.173 | 0.214 | 0.289 |
| Write buffers, encode, submit | 1.0 | 0.191 | 0.240 | 2.002 |
| GPU: shadow maps | 1.0 | 0.048 | 0.061 | 0.095 |
| GPU: world pass | 1.5 | 0.092 | 0.112 | 0.128 |
| GPU: ambient occlusion, fog, tone map and present at 2560x1440 | 0.5 | 0.036 | 0.038 | 0.069 |
| **CPU per frame, everything** | | 0.909 | 1.686 | 2.802 |

Every stage is within budget at the 95th percentile, and every one but encoding at its maximum.
* **The encode maximum (2.0 ms):** a rare spike over its budget. In this run 99% of frames encoded in under 0.33 ms.
* **CPU per frame:** this row includes the profiler's own wait for the GPU timestamps. The CPU stages themselves add up to about 0.39 ms a frame on average.
* **Preparing a frame** now poses each shadow-casting body's shadow level on the CPU (SPEC 7.5), about 0.15 ms of its 0.17 ms.
* **Shadow maps:** cached per face. A moving body redraws only the faces its posed slices reach into, drawing only those slices.

## Headless tour on lavapipe

SPEC 2 allows 40 ms a rendered frame on lavapipe. After the physically based look (WP-0021) the demo's tour took 74.1 ms a frame (p95 92), 53.8 ms of it in shadow maps: the moving 12,000-triangle body was in reach of the shadowed lights, so all six faces of each redrew every tick, each skinning the whole body on the GPU. WP-0034 cut it with:

1. **Per-face shadow caching.** Each face keeps the signature of the casters reaching into its frustum and is redrawn only when that changes.
2. **Body slices, posed on the CPU.** A body's triangles are sorted at load into eight height slices of the rest pose. Each frame its shadow level is posed on the CPU (as the skinning shader poses it), each slice bounded from its posed vertices, and a face draws only the slices reaching into it, from the posed positions: no GPU skinning per face.
3. **Shadow LOD by size in the face.** A caster is drawn in the faces at the level its LOD list picks for its size in shadow-face pixels.
4. **PCSS taps shared.** The blocker search takes the filter's eight even taps; where the penumbra is as wide as the search, they are reused and only the eight odd taps are added. Lights are skipped past their radius before any shadow work.

Measured with `target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --profile --out <dir>` on llvmpipe (Mesa 26.2.6, LLVM 23.1.4) on the development machine, three runs back to back on a quiet machine. The composite pass does the same work every frame and serves as a gauge of machine load: about 2.6 ms when quiet.

| Run | CPU frame mean | p50 | p95 | p99 | GPU shadows mean | GPU world mean | GPU composite mean |
|-----|----------------|-----|-----|-----|------------------|----------------|--------------------|
| 1 | 31.42 | 31.50 | 38.44 | 45.03 | 14.18 | 13.51 | 2.85 |
| 2 | 30.45 | 30.75 | 36.01 | 37.70 | 13.67 | 13.20 | 2.71 |
| 3 | 30.28 | 30.22 | 36.25 | 38.37 | 13.57 | 13.22 | 2.66 |

| Stage | Before (WP-0021) | After (run 3) | Budget |
|-------|------------------|---------------|--------|
| GPU: shadow maps | 53.8 mean | 13.57 mean (p95 16.27) | - |
| GPU: world pass | 17.0 mean | 13.22 mean (p95 17.68) | - |
| CPU per frame | 74.1 mean (p95 92) | 30.28 mean (p95 36.25) | 40 |

The machine is shared: under load the same build measured up to about 50 ms with the composite gauge at 4 to 6 ms. Compare runs only when the gauge is near its quiet value.

## Outdoors under the sun (WP-0026)

The yard's script (`games/demo/tests/scripts/yard.input.ron`, 600 ticks: Travel to the yard, a run, a turn, third person and a run past the columns, then 150 ticks of Hasten) run headless with `--profile`:

```
target/release/oxel-demo headless --adapter auto --script games/demo/tests/scripts/yard.input.ron --profile --display 2560x1440 --out <dir>
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/yard.input.ron --profile --out <dir>
```

| Stage | Budget | RTX 4080 mean / p95 / max | lavapipe mean / p95 |
|---|---|---|---|
| Simulation tick | 2.0 | 0.017 / 0.019 / 1.53 | 0.023 / 0.027 |
| Prepare (stabilize, lights, cascades, cull, LODs) | 0.5 | 0.567 / 1.506 / 16.8 | 0.636 / 1.491 |
| Encode | 1.0 | 0.191 / 0.209 / 1.66 | 0.156 / 0.185 |
| GPU: shadow maps and cascades | 1.0 | 0.055 / 0.068 / 0.11 | 15.25 / 18.50 |
| GPU: world pass | 1.5 | 0.047 / 0.059 / 0.09 | 8.08 / 11.27 |
| GPU: composite and present at 2560x1440 | 0.5 | 0.032 / 0.034 / 0.04 | 1.74 / 1.91 |
| CPU frame | | 0.978 / 1.900 / 18.9 | **26.11** / 31.12 |

* **Headless budget:** 26.1 ms a frame on lavapipe against SPEC 2's 40. **Met.**
* **GPU on the RTX 4080:** every pass is far inside its budget.
* **Prepare** is over its 0.5 ms at the 95th percentile. The cause is the sky: whenever the drawn sky changes (once a game minute, so once a real second at the yard's 24-minute day, and every other tick under Hasten) the renderer rebuilds the sky-view table, its harmonics and the exposure on the CPU, about 1.1 ms on this machine with the table's rows across eight threads (4 ms on one thread, measured before the split; the split gives byte-identical images). The p95 here is Hasten's 150 ticks. In normal play it is a 1 ms step once a second. The first frame outdoors also builds the atmosphere's fixed tables, about 16 ms once per haze (the max).
* **Cascades** are cached like the cube faces. From `oxel sky --times` (the yard's two views, 30 frames each):

| Adapter | Hour | Cached: total (shadows, world, composite) | Every cascade redrawn |
|---|---|---|---|
| lavapipe | noon | 7.36 ms (0.03, 5.73, 1.70) | 13.30 ms (5.74, 5.78, 1.78) |
| lavapipe | night | 7.52 ms (0.03, 5.99, 1.75) | 12.92 ms (5.46, 5.92, 1.72) |
| NVIDIA GeForce RTX 4080 | noon | 0.49 ms (0.00, 0.33, 0.16) | 0.74 ms (0.24, 0.33, 0.16) |
| NVIDIA GeForce RTX 4080 | night | 0.50 ms (0.00, 0.33, 0.17) | 0.71 ms (0.21, 0.33, 0.17) |

Redrawing all four cascades costs about 0.24 ms on the RTX 4080, inside the 1.0 ms shadow budget even every frame. Walking redraws the 8 m cascade often (its texels are 3 cm), the larger ones rarely.

## Parallax occlusion (WP-0023)

Parallax works only in the world pass: a height march per pixel of a material with depth, and up to 16 shadow steps towards each shadowed light that reaches it. GPU milliseconds per frame, median over 30 frames of each view, without and then with parallax (`oxel look --parallax --times` in the look chamber with the demo's map sets; `oxel sky --scene gallery --times`, with and without `--no-parallax`):

| Adapter | Scene | Without: total (world) | With: total (world) |
|---|---|---|---|
| lavapipe | look chamber | 8.90 (5.98) | 8.98 (6.17) |
| lavapipe | gallery, noon | 5.11 (3.52) | 4.95 (3.59) |
| lavapipe | gallery, night | 5.04 (3.59) | 4.77 (3.45) |
| RTX 4080 | look chamber | 0.76 (0.41) | 0.82 (0.46) |

On lavapipe the cost is within the noise between runs, at most 0.2 ms of world pass. On the RTX 4080 it is 0.05 ms, inside the world pass's 1.5 ms. The march takes one step per texel crossed at the shading mip, and the depth fades out where it spans under a pixel, so distant and face-on surfaces cost almost nothing.

**The tour with parallax** (always on in the demo), the same commands as above:

| Adapter | CPU frame mean / p95 | GPU shadows | GPU world | GPU composite |
|---|---|---|---|---|
| RTX 4080, presenting at 2560x1440 | 1.21 / 1.81 | 0.057 | 0.115 (before 0.092) | 0.050 |
| lavapipe | 42.33 / 61.68 | 19.83 | 17.24 | 4.01 |

The lavapipe run was taken on a loaded machine. The composite gauge read 4.01 ms against its quiet 2.66, and the shadow pass, which parallax doesn't touch, read 19.83 against its quiet 13.57: both about 1.5x. Scaled by that factor, the world pass is about 11.8 ms against 13.22 before, and the frame about 29 ms against SPEC 2's 40. A run on a quiet machine should confirm this. The gallery itself renders in about 5 ms a frame on lavapipe, either way. The RTX run's prepare stage (0.60 ms mean, against 0.17 before) is CPU work that parallax doesn't change. It reflects the same load.

## Terrain patch generation off the render thread (WP-0040)

Before WP-0040 every frame built the patches it selected that weren't resident, on scoped threads, before it drew. Now a pool of worker threads (`available_parallelism`, 2 to 16) builds them (SPEC 5.5):

* **In a window** (a `Gpu` opened for a surface, so `RenderConfig::terrain_sync` defaults to asynchronous), a frame never waits. It requests each selected patch and every coarser ancestor it lacks, coarse levels first, draws the nearest resident ancestor in place of a patch still building (the 4096 m top-level patches stay resident), uploads at most 8 finished patches, and workers skip requests the view has moved past.
* **Offscreen** (headless runs, tools and tests), each frame waits for every patch it selects, as before, so goldens stay byte-identical.

The flight benchmark (`crates/oxel-render/tests/flight.rs`, ignored by default because it times by the wall clock) flies over the demo's island (`crates/oxel-terrain/recipes/small.ron`, sampled from the generator the way `WorldField` does, with a simplified material mapping): 300 frames at 10 m a frame (600 m/s at 60 frames a second), diagonally from (-1500, -1500) to about (621, 621), 400 m up, looking ahead and down, sun at 45 degrees so all four cascades take terrain casters, 3 km view distance. A frame is timed from `render` until the GPU has drawn it.

```
make flight
```

"Before" is the code at 2b23a22: its `crates/oxel-render/src/terrain.rs` and `renderer.rs` were written over the current ones for one run, with the `terrain_sync: Some(sync), // MODE` line removed from `tests/flight.rs` (2b23a22 has one mode, so both of that run's rows were the same and one is shown). Release build, 2026-11-10, one run each; the numbers vary from run to run with machine load (a later rerun of the current code gave RTX 4080 sync worst 13.77 ms and async p95 2.30 ms, worst 6.42 ms):

| Adapter | Code | Prepare p95 | Prepare worst | Frame p50 | Frame p95 | Frame worst | Frames over 16.7 ms |
|---|---|---|---|---|---|---|---|
| RTX 4080 | before (2b23a22) | 5.77 ms | 8.42 ms | 3.77 ms | 6.11 ms | 8.72 ms | 0/300 |
| RTX 4080 | after, synchronous (offscreen) | 3.48 ms | 5.44 ms | 1.62 ms | 3.82 ms | 5.74 ms | 0/300 |
| RTX 4080 | after, asynchronous (window) | 0.29 ms | 4.17 ms | 0.53 ms | 0.68 ms | 4.47 ms | 0/300 |
| lavapipe | before (2b23a22) | 6.19 ms | 7.72 ms | 28.98 ms | 39.43 ms | 44.40 ms | 300/300 |
| lavapipe | after, synchronous | 3.55 ms | 4.99 ms | 26.29 ms | 36.14 ms | 42.79 ms | 300/300 |
| lavapipe | after, asynchronous | 0.77 ms | 2.27 ms | 38.03 ms | 52.61 ms | 59.28 ms | 292/300 |

On this flight the pre-WP code never stalled for long: its worst frame was 8.72 ms, not the 64 to 125 ms first reported for WP-0037, which this benchmark doesn't reproduce. Asynchronous building takes patch work off the frame entirely (prepare p95 0.29 ms against 5.77) and its worst frame is 4.47 ms, half the old worst. The asynchronous frames draw about 45 patches against 48, the difference being coarser ancestors standing in for patches still building.

On lavapipe the frame is software rasterization, over 16.7 ms in every version. There the workers share the CPU with lavapipe's own threads, so the whole frame doesn't reliably improve (this run had async slower, a rerun had it faster: p50 36.99 ms against 41.33); prepare still drops from 7.72 ms worst to 2.27. A first run with at most 8 workers made synchronous mode worse than before (29.73 ms worst on the RTX 4080), which is why the pool now goes to 16 like the old scoped build.

## Displaced geometry (WP-0024)

Slate stays at `displace: 0.4`, walls get their depth from parallax, and the boulder demonstrates material-shaped outlines. No near-field silhouette cut is used. Static shadow meshes use up to 32 spatial ranges with conservative final-vertex box bounds; each light face or sun cascade selects its own LOD independently of the eye. All-LOD model bounds and opaque alpha-read skipping also remain.

Restored-input measurements (2026-11-12), 384x216:

| Scene / adapter | Flat | Displaced | Composite flat / displaced |
|---|---:|---:|---:|
| Chamber, lavapipe GPU median (loaded) | 12.06 ms | 12.59 ms | 3.89 / 3.91 ms |
| Chamber, RTX 4080 GPU median | 0.82 ms | 0.86 ms | 0.35 / 0.35 ms |

The chamber has 474 / 4,288 full-detail triangles flat / displaced; maximum visible submissions are 21,270 / 25,084 and shadow submissions 10,980 / 19,384. Model triangle counts (full / medium / flat) are boulder 180 / 42 / 42, gallery 3,518 / 896 / 120, meadow 3,956 / 884 / 36, village 1,886 / 596 / 132. The column retains its declared levels: 1,636 / 596 / 140 / 252 / 0.

The per-tick tour regression reports maxima of 29,960 visible and 177,942 submitted shadow triangles; every tick is below 100,000 visible. The first restored-input full tour was loaded by concurrent software rendering: CPU mean 72.459 ms, p50 72.720, p95 91.842, p99 97.856; GPU shadows 36.948, world 26.023, composite 6.678 ms. This overrun is diagnostic, not a passing budget measurement. Its final state dump matches the committed tour dump exactly. Earlier higher-amplitude and outline-focused measurements are historical and do not establish the restored inputs' budget.

A second full tour after the golden refresh, without concurrent work in this checkout, remained loaded: CPU mean 78.880 ms, p50 60.989, p95 257.400, p99 334.671; GPU shadows 35.429, world 32.632, composite 8.119 ms. The final dump again matches exactly. Neither restored-input run establishes the 40 ms budget.

A third full tour after all workspace checks: CPU mean 48.119 ms, p50 47.105, p95 58.685, p99 75.261; GPU shadows 24.285, world 18.607, composite 3.601 ms. Other software-rendering jobs remained active in other checkouts. The final dump matches exactly, but this run also exceeds 40 ms. A quiet current-input measurement remains outstanding; no load-normalized estimate is counted as passing.

Two shadow-pass changes followed (2026-11-12, SPEC 7.5). A point light now drops caster ranges and body slices whose bounds lie wholly beyond its radius, and a static range with no cutout or dithered texel, of an instance that isn't fading, draws with the fragment stage that never discards, so depth is tested before shading. The stored distances are unchanged; `make test` passed with every golden unblessed. Over the tour, 87.0M shadow triangles are submitted in all, about 18.3M of them static and the rest posed bodies, which this work package doesn't change. Loaded full tours with these changes:

| Run | CPU mean | p50 | p95 | p99 | GPU shadows | world | composite |
|---|---:|---:|---:|---:|---:|---:|---:|
| Before the changes | 49.617 | 49.436 | 66.069 | 71.226 | 25.392 | 18.897 | 3.520 |
| Reach culling only | 45.469 | 44.187 | 61.131 | 64.471 | 22.711 | 17.960 | 3.277 |
| Both changes | 47.054 | 46.268 | 59.553 | 65.259 | 21.762 | 19.529 | 4.017 |

At a heavier gauge (4.02 against 3.52 ms), the shadow pass fell from 25.4 to 21.8 ms. All final dumps match `tour-720.ron` exactly. None of these runs is quiet, and none passes 40 ms; the quiet measurement remains outstanding.

## What profiling found

During M1 the first profile of a game scene had one stage far over budget. A tick took 6 to 9 ms while the player was wedged between a wall and a lathed prop, because the character controller is expensive against triangle-mesh colliders. Non-box parts now collide as their convex hulls (SPEC 5.9), and the same squeeze costs under 1 ms.

During M3 the physically based look took the lavapipe tour over its budget, almost all of it in shadow maps redrawn whole for one moving body. Per-face caching with posed body slices (above) brought it back to about 30 ms.

## Not measured here

* **The windowed present on the RTX 4080.** The offscreen present above runs the same pass at the same size. Only the swapchain itself is left out, and `oxel-demo play --profile profile.txt` measures it on any machine.
* **The CI runner.** SPEC 2 allows 40 ms a frame on a 4-vCPU runner with lavapipe. It hasn't been measured yet.

Budgets are checked by hand at the end of each milestone; CI doesn't gate on timings.

## Forest foliage measurement (WP-0041)

WP-0062 moves the renderer's 225 resident foliage columns to the existing
terrain worker pool. A one-column crossing reuses 210 and requests 15 new
columns; a thread-identity regression test rejects placement on the render
thread. Headless frames wait for wanted columns, while windowed frames poll
completed columns. Simulation chunks no longer build unused placements.

Timings need a quiet machine: rounds 1-4 of WP-0062 were deferred or
discarded because other work packages' builds and tests were loading the host.
The foliage timing targets print `/proc/loadavg` before each serial island,
bare-island and gallery measurement, and before the forest report, so the
measurement log retains the host load alongside its timings.

The timing targets also clear `LP_NUM_THREADS`, so lavapipe uses its default
of one rendering thread per CPU, the setting every budget here was measured
at. A caller that caps lavapipe threads for parallel checks would otherwise
slow the measurement. WPO's machine configuration set `LP_NUM_THREADS=2` for
every command it runs from 2026-11-13. Under it, the same release binary
(identical SHA-256) measured the gallery at 97.6-97.8 ms instead of 34.0 ms,
and the forest at about 70 ms instead of 36 / 40 ms. The renderer ran
8 threads at about 185% CPU, against 68 threads at about 900% directly.
Crawl and shimmer were identical, because only the timing changes.
With the variable cleared, the gallery measures 34.0 ms even when the caller
sets `LP_NUM_THREADS=2`.

`make -C games/demo foliage-tour` profiles the same 1,200-tick island
replay with and without foliage, serially on lavapipe at 384x216. Its guard
allows 15 ms added mean CPU frame time and holds both the island and the
720-tick gallery to 40 ms. `make -C games/demo foliage-report-full` measures GPU cost for
600 slow-turn and 300 medium-turn frames, including the first frame;
each turn must average at most 40 ms. Measurements require a quiet machine
and are unadjusted. Profiles are written under `target/foliage-tour/`,
`target/foliage-bare-tour/`, `target/foliage-gallery/` and `target/foliage-full/`.

Quiet measurements after WP-0062 (2026-11-13: worker-built columns,
angular impostor blending, shipped 4 / 8 texel densities, and the water and
terrain culling below). Fresh one-second vmstat samples were 100% idle
before each run:

| Run | Frames | Mean frame time | Limit | Load (1/5/15 min) |
|-----|--------|-----------------|-------|-------------------|
| Island with foliage (CPU) | 1201 | 53.385 ms | Matched overhead | 5.38 / 10.93 / 11.67 |
| Same island without foliage (CPU) | 1201 | 49.162 ms | Reference | 3.62 / 9.38 / 11.09 |
| Foliage overhead | | 4.223 ms | 15 ms | |
| Gallery (CPU) | 721 | 34.476 ms | 40 ms | 6.42 / 9.31 / 10.94 |
| Forest slow turn (GPU) | 600 | 35.55 ms | 40 ms | 6.74 / 9.11 / 10.82 |
| Forest medium turn (GPU) | 300 | 39.18 ms | 40 ms | same run |

Before the culling, the medium turn measured 39.92, 39.96 and 40.04 ms in
quiet runs, and 40.00 ms as this round's baseline: at its limit. Angular blending is not the cause:
with it disabled the report measured 36.42 / 39.79 ms. Knocking out one part
of the world pass at a time showed that the patch water drawn since WP-0042
cost about 4.6 ms in the forest, while changing almost no pixels: coarse
patches drew the sea under every finer patch, which the ground never does.
Three exact changes recover it:

* **Water by quadrant**: water indices are grouped by quadrant, and a patch
  draws water only in the quadrants its ground draws (37.2 to 36.5 ms of
  world time).
* **Caustic shadow**: `fs_water` skips the caustics' sun-shadow lookup where
  the caustic term is zero, over far or deep water (36.9 ms).
* **Quadrant frustum culling**: each drawn quadrant of a patch is also culled
  against the frustum, which saves vertex work on kilometre-wide coarse
  patches (36.2 ms).

The island and gallery screenshots at every 60th tick (34 images) are
byte-identical before and after these changes, and the forest's crawl and
shimmer are unchanged. Repeated runs of the medium turn measured 39.03 to
39.18 ms. Some runs land about 2 ms faster in every pass, composite included
(for example 37.47 ms), so a single run is not a measurement. The foliage
overhead is 4.2 ms against 3.8 ms before the culling; both are well within
15 ms. A 16 texel per metre leaf and bark trial (load 6.06 / 7.24 / 7.09)
measured 36.29 / 40.07 ms and failed the forest report; see [look](look.md).

WP-0041 quiet measurements (2026-11-12), for comparison:

| Run | Frames | Mean frame time | Limit |
|-----|--------|-----------------|-------|
| Island with foliage (CPU) | 1201 | 47.013 ms | Matched overhead |
| Same island without foliage (CPU) | 1201 | 41.466 ms | Reference |
| Foliage overhead | | 5.547 ms | 15 ms |
| Gallery (CPU) | 721 | 33.702 ms | 40 ms |
| Forest slow turn (GPU) | 600 | 34.64 ms | 40 ms |
| Forest medium turn (GPU) | 300 | 35.29 ms | 40 ms |

Terrain caster comparison, measured on the same island replay:

| Terrain caster levels | CPU mean | GPU shadows |
|-----------------------|----------|-------------|
| Original (0, 0, 1, 2) | 70.712 ms | 32.972 ms |
| Coarser (0, 1, 2, 3) | 47.091 ms | 10.989 ms |

The coarse-caster measurement also includes the subsequent restriction of
foliage casting to the two near cascades (8 m and 24 m). This comparison
does not isolate the caster-level change alone. The nearest terrain
cascade retains full precision. The changed cliff shadow edge was
inspected without new acne, detached shadows or holes; terrain goldens,
crack checks and strict cached-cascade tests pass. Foliage receives all
four cascades. A separate work package will bring the island tour itself
to 40 ms. Terrain's existing ridge shimmer miss remains unresolved; see
[stability](stability.md).

### Island frame-budget guard (WP-0061, in progress)

The guard now independently rejects island means over 40 ms, foliage
overhead over 15 ms and gallery means over 40 ms. Its unit tests pin the
WP-0062 measurements above (53.385 / 49.162 / 34.476 ms): the old guard
accepted them, while the extended guard rejects the island overrun.
`make -C games/demo foliage-budget-test` passes all three tests.

Baseline profiling on 2026-11-13 was deferred because the machine was
busy: load averages were 26.62 / 16.88 / 17.50 initially and
37.32 / 19.70 / 18.41 after a fresh one-second `vmstat` sample showed
86% user, 13% system and 1% idle CPU. Round 2, before rebuilding,
remained loaded: 69.01 / 42.65 / 27.73, with a fresh one-second sample
of 87% user, 9% system and 4% idle CPU. After the release rebuild finished,
load was 81.63 / 53.24 / 32.91, with 71% user, 5% system and 24% idle
in a fresh sample. No render timing was collected.
A coordinator-reserved quiet window is required for the per-pass and
route baseline before renderer optimization, and for the final matched
tour and stability measurements. The 40 ms island criterion remains unmet.

### Island route profiling preparation (WP-0061 round 3)

No new timing evidence is claimed here. Before reserving a quiet window,
`make -C games/demo island-profile-build` builds the diagnostic test executable
without running it. Once the coordinator has reserved that window, run:

```
make -C games/demo island-profile QUIET_WINDOW=reserved
make -C games/demo island-profile-components QUIET_WINDOW=reserved
```

The first target serially replays the full island, bare island (water retained)
and gallery. The second serially omits fine terrain (levels 0–2), far terrain
(3 and above), foliage meshes, tree impostors, then water draws. Both targets
clear `LP_NUM_THREADS`. Each replay samples CPU activity for one second after
initialization and records load averages before rendering. The preflight
rejects more than 5% busy CPU or one-minute load above one quarter of the CPU
count. These conservative scheduling checks do not replace the coordinator's
reservation. No diagnostic render should run alongside any other render job.

Each `target/island-profile/<variant>/` contains `preflight.txt`, `run.txt`,
`frames.csv`, `summary.csv` and `state.ron`; island variants also capture ticks
0, 240, 420, 540, 780 and 1200. Every island variant checks the final dump
against the committed island dump. The CSV records every tick (including the
cold frame), camera position/yaw, frame and simulation-tick time, CPU stages,
GPU shadows/world/composite, selected/visible patch counts by level, terrain
caster counts per cascade, total submitted triangle counts, cascade redraw
count and anchor changes. Counts describe the original selected workload even
when a diagnostic omits drawing part of it. Cascade terrain levels remain
0/1/2/3 as SPEC 7.11 requires.

The route report separates tick 0, idle 1–9, outbound sprint 10–479,
outbound walk 480–509, turn 510–569 and return 570–1200, with mean, nearest-rank
p95 and maximum per stage, as well as the full replay mean. The gallery has
its own cold/moving groups. Raw per-frame positions allow further attribution
within these input sections. CPU foliage includes stabilization and visible
instance assembly; terrain includes selection/streaming/cascade signatures;
instances includes culling, posing, batching and shadow mesh preparation.
These are nested portions of CPU preparation, not additional frame costs;
light placement between foliage and terrain remains in the parent prepare
stage. GPU shadow cost is measured directly, with caster counts and redraws
identifying route-dependent workload.

Component differences are diagnostic marginal costs, not additive timings:
removing an occluder exposes more surfaces. Model omissions also remove their
casters; terrain omissions retain shadow casters and water; water omissions
retain scene copies, CPU mesh construction and underwater optical state.
The full baseline omits nothing. Normal rendering defaults are unchanged and
omissions are ignored when profiling is disabled. The diagnostic CSV frame
time measures rendering and timestamp wait, while `tick_ms` is separate;
the existing `foliage-tour` runner remains the acceptance measurement.

`make -C games/demo island-profile-test` checks route boundaries, missing-frame
rejection and summaries with pinned synthetic values. The renderer has a unit
test for ignoring omissions outside profiling. Diagnostic render outputs and
pixel equivalence remain to be checked during the reserved quiet window;
no golden images were regenerated or changed during preparation.

Preparation validation passed: six Python tests, the renderer's profiling-only
omission unit test, diagnostic compile check, scoped renderer/demo Clippy,
and the release harness build (29.26 seconds). The post-build non-rendering
host preflight rejected the window: load 18.56 / 29.93 / 29.63, fresh CPU
45.36% busy on 32 CPUs. The coordinator must reserve a quiet window before
the first diagnostic replay. No new baseline or optimized timing is available.

## Grounded character simulation (WP-0057)

### Conventional grounding (round 10, active path)

The approved fallback replaced runtime planning with per-foot probes,
renderer-side two-bone IK and fixed eight-tick transitions. Every walker
uses this path. The planner figures below are retained as historical
diagnostics; its work budget and detail policy are not active.

Serial release measurements on the unchanged workloads:

| Workload | Earlier planner p95 (ms) | Conventional p95 (ms) | p99 (ms) | Maximum (ms) |
| --- | ---: | ---: | ---: | ---: |
| Player alone, 240-tick 20 degree stress path | 1.071582 | 0.008917 | 0.011783 | 0.095150 |
| Full 1200-tick island, player plus four walkers | 1.625591 | 0.591493 | 0.732711 | 7.304513 |
| Two walkers cancelling together, all 660 cases | not previously measured | 0.034286 | 0.039074 | 0.065955 |

The worst individual cancellation case has p95 0.045997 ms. All three
2.0 ms p95 assertions pass; the island retains five sloped walkers and
the complete streaming/water script. The planner work peak is inapplicable:
there is no runtime solver or projection. Original contact, absolute-motion
and save/load checks pass separately at all sizes. An additional preflight during the later capture build
measured load 29.67 on 32 logical CPUs and 99.9 percent activity;
this is recorded as busy, without a quiet-machine claim. Timing was serial,
with no concurrent correctness tests or builds during its tick samples.

Commands: `make -C games/demo grounding-single-budget`,
`grounding-island-budget` and `grounding-cancellation-budget`. The
supplementary four-walker guard keeps its fresh quiet preflight. Logs are
under `.orchestration/tasks/r10-final`. Later tables describe earlier
planner implementations and are not current engine costs.


The final runtime passes both required release p95 guards. The single-walker
test retains its original 240-tick 20-degree path, standing start, crossfades,
pause/restart and full-planner accuracy assertions. The island test runs the
complete 1,200-tick streamed-world script with the player and four additional
walkers, including snapshot extraction. All five exercise slope correction.
Measurements ran serially, without concurrent builds or accuracy tests.

| Workload | Mean ms | p50 ms | p95 ms | p99 ms | Maximum ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Single stress walker, restored predecessor | 6.272845 | 3.240997 | 19.812943 | 20.794936 | 21.618918 |
| Single stress walker, final planner | 0.236008 | 0.192836 | 0.754623 | 1.439084 | 5.675692 |
| Original one-character island `--profile` | 18.182 | 17.909 | 26.458 | 34.354 | 197.662 |
| Final one-character island `--profile` | 0.387 | 0.294 | 0.912 | 1.172 | 6.900 |
| Five-character island, initial N=4 integration | 1.913639 | 1.901353 | 2.820649 | 3.187296 | 10.478990 |
| Five-character island, final N=1 policy | 1.010002 | 0.983979 | 1.568891 | 1.804167 | 7.696871 |
| Four stress walkers, final budgeted policy | 0.475708 | 0.444094 | 1.645927 | 1.943502 | 2.096813 |

The planner now keeps motion balls in its convex subproblem, detects
infeasible linearizations with a separating dual certificate, and retains
causal forecast preparation. Requested movement is recorded by both the
walker and the swimmer's walking branch. Forecast and current-prefix
feasibility are reported separately. The complete diagnosis, slow tick
numbers, rejected prototypes and reproducible CPU capture are in
[grounding-solver](grounding-solver.md).

The policy always gives the player priority. Its defaults allow one additional
nearest walker within 24 m, with 2 m range hysteresis, eight-tick rank dwell,
32-tick correction transitions and 128 deterministic work units per tick.
Other walkers receive cheap ground probes plus a bounded transition filter.
The five-character island run spends 854 ticks with every selected walker
fully planned; all five characters receive slope correction. Selection uses
simulation positions and a simulation-owned focus, never renderer visibility.
Policy, scheduling, contact history, transitions and prepared controls persist
through saves. Timing never decides simulation work.

A serial twelve-point policy calibration used the same complete island
workload. Table entries are p95 milliseconds:

| Additional planned walkers | Budget 64 | Budget 128 | Budget 256 |
| --- | ---: | ---: | ---: |
| 0 | 1.008254 | 1.001392 | 0.992945 |
| 1 | 1.405529 | 1.406140 | 1.391653 |
| 2 | 1.862175 | 1.875111 | 1.859661 |
| 4 | 2.699706 | 2.861393 | 2.879287 |

One additional planned walker leaves useful headroom below 2 ms; games can
raise the count. The original unbudgeted four-full-planner diagnostic remains
available and still misses its 2 ms assertion (2.569411 ms p95). It deliberately
bypasses selection and budgeting; it is not the complete island guard.

The budgeted four-walker target is supplementary evidence. Before measuring,
it samples `/proc/stat` for one second and reads the one-minute load average.
It enforces 2 ms p95 only with at most 25% CPU activity and load at most one
quarter of the logical CPU count. Otherwise it prints the load, CPU activity
and measured timings and skips the assertion. The single-walker and complete
island acceptance guards retain their assertions and should run serially on
a quiet machine.

The R3-F1 turn-transition recheck on 2026-11-14 measured the following serial
release runs. The four-walker preflight reported load 82.32 on 32 logical
CPUs and 84.8% CPU activity, so this was a busy-machine observation:

| Workload | Mean (ms) | p95 (ms) | Result |
| --- | ---: | ---: | --- |
| One walker, unchanged stress path | 0.356336 | 1.071582 | Pass |
| Four walkers, budgeted policy | 0.609765 | 2.001426 | Evidence; assertion skipped by busy preflight |
| Complete island, player plus four walkers | 1.433028 | 2.376638 | Timing assertion failed |

The full-island guard retains its 2 ms assertion. This failed busy run is not
a quiet-machine criterion-7 measurement. Exact output and command exit codes
are in `.orchestration/tasks/turnslope-r3/`.

After the uninterrupted workspace tests completed, a fresh sample reported
load 11.54 on 32 CPUs and 38.9% activity, still above the supplementary
guard's strict quiet thresholds. The same full-island guard then passed:
mean 1.024627 ms, p50 0.992137, p95 1.625591, p99 1.897458 and maximum
7.646009. All selected walkers were fully planned for 854 ticks and all five
walkers exercised slopes. This rerun is recorded separately in
`island-retiming.log`; the earlier busy failure is retained.

```sh
make -C games/demo grounding-single-budget
make -C games/demo grounding-budget
make -C games/demo grounding-island-budget
make -C games/demo grounding-solver-diagnosis
```

The raw full-planner diagnostic is `grounding-full-budget`; the calibration
grid was retired with the legacy grounding policy (WP-0113). Evidence is retained under
`.orchestration/tasks/round7/grounding-final-causal-gates.log` and
`grounding-island-policy-grid.log`. Original and restart accuracy maxima are
0.026219 m sole error, 0.028960 m correction motion and 0.116235 m absolute
motion. LOD switches retain the same 3/3/15 cm limits at every body size.
The actual swim script's maximum correction is 0.025987748 m; grounding
becomes neutral for 269 swimming ticks.

Final retiming followed the complete 635-pass workspace run and used the
same final runtime source. The four-walker evidence measures mean
0.051351 ms, p95 0.061447 ms, p99 0.069482 ms and maximum 0.170864 ms.
Its fresh preflight measured load 42.70 on 32 CPUs and 66.8 percent CPU
activity, so its supplementary assertion was skipped as specified. The
three acceptance assertions above are unconditional and all passed under
the observed load. Each final preflight and timing log is retained under
`r10-final`; no quiet-machine result is claimed.

### Earlier measurements and rejected designs

The following records describe earlier candidates, before the final solver
and policy above. Their failures are retained as evidence.

The owner's first gate for the 2026-11-14 continuation measures one walker
alone on the four-walker stress trajectory, before introducing grounding
level of detail. `make -C games/demo grounding-single-budget` runs the same
240 ticks, 20 degree collider, animation crossfades, walk start, pause and
restart as the four-walker guard, with a single walker at its original
position. It times movement and grounding together using the profiler's
millisecond mean/percentile convention. Rendering, pose sampling and
snapshot extraction are excluded, so this is a lower bound on a complete
simulation tick.

| Single walker, stress path | Mean | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: | ---: |
| Before further planner changes | 5.819025 | 2.848832 | 17.654845 | 18.788014 | 20.726960 |
| Final restored-source check | 6.272845 | 3.240997 | 19.812943 | 20.794936 | 21.618918 |

The release test fails its unchanged 2.0 ms p95 budget (Cargo exit 101;
Make exit 2). The island profile below does not cover this harder path.
The planner itself must become cheaper before proceeding to the owner's
level-of-detail step; reducing the number of planned walkers cannot make
this one-walker result meet the budget. These are unadjusted local timings;
no additional build or measurement ran concurrently in this session.

One structural alternative replaces repeated minimum-norm QP subproblems
with direct nonlinear inequality projections over the complete forecast,
alternating forward and backward sweeps. The original and pause/restart
slope tests retain every assertion and all three body sizes. A single sweep
grid gives:

| Projection sweeps | Single-walker mean | p95 | Original slope | Pause/restart |
| ---: | ---: | ---: | --- | --- |
| 64 | 1.755785 | 3.235304 | fails: 3.1320 cm sole error | fails: 3.1977 cm correction |
| 256 | 6.180164 | 12.025312 | fails: 3.8086 cm correction | fails: 3.8405 cm correction |
| 1,024 | 13.813597 | 29.832699 | passes all sizes | passes all sizes |

These candidates were rejected and the original source restored. At 1,024
sweeps the worst combined sole, correction and absolute-motion results are
0.027083 / 0.028650 / 0.113577 m, but timing still fails. The 64-sweep
restart failure is the small body's `ball_r` at tick 171; the 256-sweep
restart failure is the tall body's `ball_r` at tick 220. Raw evidence and
the restoring experiment script use the `.orchestration/tasks/grounding-projection-`
prefix. None of these results changes an acceptance bound or an image.

Saving and shifting the feasible projection trajectory, while retaining full
feasibility checks and the original solver as fallback, also fails: mean
1.898983 ms, p50 0.128804, p95 16.769820, p99 32.715608 and maximum
35.690560. The tall body reaches 0.031232 m correction in the original
script at tick 181 (`calf_r`), and 0.031230 m at restart tick 223.
The experimental cache, save fields and solver are discarded; the complete
measurement is in `.orchestration/tasks/grounding-projection-cache.log`.

Relaxing only the original nonlinear solver's stopping residual also fails
the first gate. The 80-step outer limit and 256-sweep inner solve are
unchanged; this tests numerical precision rather than an iteration cap.

| Stopping residual | Single-walker mean | p95 | Original slope | Pause/restart |
| ---: | ---: | ---: | --- | --- |
| `1e-6` | 6.729543 | 20.870116 | passes all sizes | passes all sizes |
| `1e-4` | 4.073873 | 13.709637 | passes all sizes | passes all sizes |
| `1e-3` | 3.860451 | 12.970055 | passes all sizes | passes all sizes |
| `1e-2` | 2.647719 | 9.444440 | fails: 3.5859 cm sole error | fails: 3.5859 cm sole error |

Even a centimetre of residual does not meet the timing gate and breaks
accuracy. All four variants were discarded and the original `1e-7`
termination restored. Logs are `.orchestration/tasks/grounding-residual-*.log`.

Reducing the inner QP work while retaining all 80 outer iterations gives a
separate result from the earlier outer-iteration grid:

| Inner QP sweeps | Single-walker mean | p95 | Original slope | Pause/restart |
| ---: | ---: | ---: | --- | --- |
| 8 | 0.661033 | 2.375976 | fails: 3.6450 cm sole error | fails: 3.6451 cm sole error |
| 32 | 1.587452 | 5.205742 | fails: 3.5880 cm correction | fails: 3.1832 cm correction |
| 128 | 4.493411 | 14.211370 | passes all sizes | passes all sizes |

All three are rejected. The 32-sweep original-script failure is the tall
body at tick 177 (`ball_l`); the restart failure is the normal body at tick
171 (`ball_l`). The original 256-sweep limit is restored. Logs are
`.orchestration/tasks/grounding-inner-*.log`.

A saved, shifted forecast with the original full 80-iteration/256-sweep
solver and a tighter 24 mm response guard passes both all-size accuracy
scripts, but costs mean 2.708988 ms, p50 0.203887, p95 22.691671, p99
41.651406 and maximum 42.697951. Its worst sole, correction and absolute
motion are 0.027163 / 0.027610 / 0.111918 m. This is separate from the
earlier 2/4/8-iteration warm grid: no solver work cap was reduced. The
candidate is rejected and restored; its raw log is
`.orchestration/tasks/grounding-complete-warm.log`.

An independent controller check reproduces the existing forecast-model
finding on this slope too: repeating the last observed movement through
the controller drifts 0.046900639 m over 16 ticks, while repeating the
requested movement matches the actual next positions within 1 nanometre.
The controller resolves collisions a second time when it receives observed
movement. Raw evidence is `grounding-intent-model.log` under
`.orchestration/tasks/`.

Using requested movement and per-tick controller forecasts with the full
saved solver passes both all-size accuracy scripts: worst sole 0.027162 m,
correction 0.027593 m and absolute motion 0.112527 m. Timing remains over
budget: mean 1.564594 ms, p50 0.166505, p95 12.770388, p99 21.994440 and
maximum 22.041650. This candidate is also rejected and restored; its log is
`.orchestration/tasks/grounding-intent-warm.log`.

Keeping the saved guess through clip changes, with the same requested
movement, full solve and 24 mm guard, also passes both all-size scripts but
fails timing: mean 1.832097 ms, p50 0.192956, p95 11.287946, p99 28.642418
and maximum 37.528259. Worst sole/correction/absolute motion are
0.027082 / 0.028573 / 0.107477 m. Its log is
`.orchestration/tasks/grounding-continuous-warm.log`. It is discarded too.

No candidate above meets the single-walker gate, so no solver, cache,
forecast, save-state or image change from these experiments is retained.
Grounding level of detail remains pending under the owner's first-gate
instruction. These failed searches establish a remaining implementation
cost; they do not establish infeasibility or a necessary SPEC change.

The final restored-source run reports two passed accuracy tests and one
failed timing test, exit 101, in 19.70 s. Both original and pause/restart
scripts retain every bound at 1.4, 1.8 and 2.1 m; combined sole, correction
and absolute maxima are 0.027096 / 0.028323 / 0.113658 m. A byte comparison
confirms that runtime source matches the pre-experiment source. Formatting,
scoped grounding Clippy and diff whitespace checks pass. No new full
workspace, rendering or WPO verification pass is claimed. Final log:
`.orchestration/tasks/grounding-round6-restored.log`.

The first slope planner passed its pose checks but exceeded the simulation
budget. On 2026-11-13 the review measured island ticks at 16.279 ms mean,
22.591 ms p95 and 185.620 ms maximum. Repeating the untouched release build
on this machine gave 18.182 / 26.458 / 197.662 ms. The review also measured
the pre-grounding base at 0.072 / 0.122 / 5.899 ms. These are complete
simulation ticks, including snapshot extraction, over the same 1,200-tick
island script; they exclude rendering. The GPU was the RTX 4080.

The retained planner differentiates baked leg geometry analytically, caches
the constant geometry per forecast, and uses sparse dual coordinate updates
for its constrained step. Two signed inequalities express each absolute
bound, preserving its feasible set at a zero-width swing bound. The old
dense solver remains only as an independent unit-test reference.
Contact geometry and support retain all 17 samples of the 16-tick horizon;
four capsule queries supply interpolated forecast origins. The forecast
repeats observed travel and known clip clocks without reading future input.
The renderer still receives only the original 128-byte current ground shape;
forecast working arrays remain transient.

The final release island measurement, using `make -C games/demo
grounding-profile` on the same script and machine:

| Island simulation tick | Mean | p50 | p95 | p99 | Maximum |
| --- | ---: | ---: | ---: | ---: | ---: |
| Before this optimization | 18.182 | 17.909 | 26.458 | 34.354 | 197.662 |
| Retained optimization | 0.533 | 0.451 | 1.123 | 1.882 | 12.651 |

The final island p95 is within the 2 ms budget. These are unadjusted
measurements on a shared machine, not a CI timing gate. The four-walker
stress case below remains over budget, so this is partial progress on R2-F1.

```sh
make -C games/demo grounding-profile
make -C games/demo grounding-budget
```

The manual `four_walkers_grounding_cost` test measures movement and grounding
for four independent walkers on the actual 20 degree slope, including idle,
walk start, pause and restart. It deliberately excludes CPU pose sampling
and rendering. Its 2 ms p95 assertion is ignored in normal test runs because
wall-clock timing requires a quiet development machine. Before bounding
solver work, it failed at 19.684 ms mean and 60.317 ms p95, even though the
optimized single-island run was already within budget. The original contact
and motion tests remain separate assertions, with unchanged bounds and rigs.

Rejected optimization variants:

* Capping a cold solve at 2/4/8/16 outer iterations fails the original slope
  assertions. At 16, tall-body correction reaches 0.037450 m; four-walker
  p95 is still 17.032 ms. The coupled solve retains its original limit.
* A saved, shifted forecast warm start improves typical cost, but none of a
  12-point grid (2/4/8 outer steps, 0.9/1.0 seed decay and 24/26 mm internal
  motion limits) passes both accuracy and the four-walker timing guard.
  With eight steps, no decay and 26 mm, tall restart correction is
  0.030979 m and four-walker p95 is 3.687 ms. The cache and its save fields
  were removed, retaining the existing save and snapshot schema.
* Repairing a newly introduced terminal forecast sample does not solve that
  conflict. A separate current-tick projection cannot recover missed swing
  preparation either: it reaches 0.112809 m correction when a swing weight
  becomes zero. Both changes were discarded. No acceptance assertion or
  image reference changed during these experiments.
* An active-set QP, interior targets for linearized motion inequalities,
  full-step backtracking, and a conservative signed angular model preserve
  slope accuracy but do not resolve the stress cost. The latter three give
  four-walker p95 49.908 / 42.713 / 51.438 ms. They were discarded under
  the work package execution rule against repeating unproductive experiments.

On the final retained solver, the unchanged original and pause/restart
slope tests pass all three sizes. Their worst sole error is 0.027096 m,
absolute motion 0.113658 m/tick and correction motion 0.028323 m/tick.
The four-walker timing guard still fails: mean 21.432 ms, p50 11.135 ms,
p95 64.747 ms and maximum 72.278 ms. R2-F1 remains open; the cost of several
characters has not been solved. No impossibility or necessary spec change is
claimed from these rejected searches.

The experiment logs are under `.orchestration/tasks/grounding-iteration-*.log`,
`grounding-warm-*.log`, `grounding-perf-terminal.log` and
`grounding-perf-current.log`. Final evidence is
`grounding-perf-final-profile.log`, `grounding-perf-restored.log` and
`grounding-perf-final-checks.log` in the same directory.

## Moving collision query maintenance (WP-0116)

Measured 2026-11-16 on the development Ryzen 9 5950X, release builds, RTX 4080
with driver 620.70.06. Runs were serial. `make profile` covers the gallery;
the other runs used `target/release/oxel-demo headless --profile --script`
with `games/demo/tests/scripts/{village,hostiles,island}.input.ron`, adding
`--island` for the last. The island has no hostile encounter: the hostile
script visits the village and spawns two fighters. No demo behaviour was changed.

The full tick stage includes snapshot extraction. All times below are ms.
The initial village load and island terrain generation account for large tick
maxima; these are not query rebuild times.

| Script | Ticks | Tick mean before / after | Tick p95 before / after | Tick max before / after |
|---|---:|---:|---:|---:|
| Gallery (`make profile`) | 720 | 0.027 / 0.025 | 0.051 / 0.049 | 0.094 / 0.080 |
| Village door | 480 | 0.113 / 0.090 | 0.138 / 0.085 | 21.668 / 18.660 |
| Village hostiles | 1100 | 0.407 / 0.208 | 0.548 / 0.301 | 24.300 / 18.635 |
| Island tour | 1200 | 0.131 / 0.121 | 0.212 / 0.188 | 6.879 / 5.955 |

Temporary timing around `rebuild_queries` (removed from production code) isolated
query work. The timer ended before printing. Counts include initial construction
and travel; per-tick means divide the total rebuild time by script ticks.
Per-call maxima are not per-tick bounds when several bodies move.

| Script | Rebuilds | Collider range | Query ms/tick before / after | Per-call max before / after |
|---|---:|---:|---:|---:|
| Gallery | 1 | 68 | 0.000036 / 0.000032 | 0.026249 / 0.022744 |
| Door | 32 | 68–156 | 0.004600 / 0.001215 | 0.104929 / 0.048161 |
| Hostiles | 3313 | 68–159 | 0.206051 / 0.057269 | 0.388308 / 0.077848 |
| Island | 3 | 9 | 0.000016 / 0.000015 | 0.008777 / 0.007474 |

A second changed-code capture delimited ticks at the game's explicit
`Physics::step`, excluding calls made internally by query sync (identical
stepping work). Summing all rebuilds between those markers gives a door maximum
of **0.071596 ms/tick**, p95 0.024036, and a hostile maximum of **0.170705
ms/tick**, p95 0.112835. The latter includes up to four rebuilds per tick.
Both captures include one initial-construction bucket as well as all script
ticks. Raw traces are `target/wp116-{door,hostiles}-ticks.log`. All temporary
instrumentation was removed before verification.

The focused, retained measurement runs 120 warm-up ticks followed by 1,200
measured ticks at 64, 256 and 1,024 touching static boxes. It compares a stationary
world, a door changing pose each tick, and a door plus seven moving hit capsules.
Each moving collider forces its own sync, conservatively modelling interleaved
movement and queries. The timer sums every rebuild in that tick; a separate tick
timer also includes collider updates and Rapier steps (without controller or
grounding work). The independent WP-0115 full rebuild is retained in test code,
so the before path remains reproducible. The first measurement was recorded
before changing the production rebuild: at 256 boxes/eight movers it averaged
0.493084 ms, p95 0.515119, max 0.719326.

| 256 static boxes | Query mean before / after | Query p95 before / after | Query max before / after | Tick mean before / after |
|---|---:|---:|---:|---:|
| Stationary | 0 / 0 | 0 / 0 | 0 / 0 | 0.000230 / 0.000235 |
| Moving door | 0.061390 / 0.007934 | 0.066246 / 0.007996 | 0.094269 / 0.022483 | 0.062495 / 0.009027 |
| Door and seven capsules | 0.511138 / 0.074717 | 0.546147 / 0.088028 | 0.953103 / 0.159794 | 0.517107 / 0.080260 |

The measured bound is 0.25 ms for up to 256 static boxes with eight sequential
moving-collider syncs, above the demo's 159 colliders and two hostiles. The manual
test asserts the maximum for that envelope; timing is not gated in normal CI.
This is not a bound for arbitrary world sizes or insertion histories: at 1,024
boxes/eight movers the exploratory run still costs 0.255207 ms mean, 0.460536 max
(before: 2.486150 mean, 3.383260 max). Cache validation and cloning remain linear
in the static prefix; static colliders inserted after the first moving slot
remain in the rebuilt suffix to preserve exact contact order.

The implementation caches that static insertion prefix, then clones it and
inserts the suffix in the original collider slot order. It also omits unused
broad-phase pair generation. This preserves the existing query traversal rather
than introducing a different contact merge order. See `stair-save-determinism.md`
for cache invalidation and continuation checks. No dump or golden was changed.

Reproduce the release measurement and ordering regression:

```sh
cargo test --release -p oxel-physics moving_query_tree_cost --lib -- --ignored --nocapture
cargo test -p oxel-physics cached_prefix_preserves_fresh_query_order --lib
```

Raw local evidence: `target/wp116-{profile,door,hostiles,island}{,-after}.log`,
`target/wp116-query-cost.log`, `target/wp116-query-cost-final.log`, and the
corresponding headless output directories. These are generated artifacts.

Validation: workspace lint and full `make test` (all targets and doctests) pass,
as does `make build`. Existing exact moving-door forecasts, complete demo stair
saves, pre-retirement continuation pins and goldens pass without fixture changes.
The final manual budget-guard run measured a 0.091824 ms maximum for the
256-box/eight-mover workload. Timing variation does not affect simulation work.
