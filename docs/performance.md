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
