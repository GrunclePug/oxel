# Performance: against the frame budget

## Policy since 2026-11-20

Frame budgets are judged on the development machine's RTX 4080, presenting at 2560x1440, at 1x (384x216) and 2x (768x432) canvas: 4.0 ms CPU and 8.0 ms GPU per frame at the 95th percentile (SPEC 2, provisional until confirmed). Lavapipe is for correctness only: goldens, exact dumps and replays. The lavapipe sections below, including the 40 ms budget, the island tour's 52 ms exception and the quiet-window acceptance records (WP-0061, WP-0119), are kept as history and no longer gate any work. Each visual feature adds its RTX 4080 cost at 1x and 2x here.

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
allows 15 ms added mean CPU frame time, holds each complete island replay
to 52.0 ms under the SPEC 2 exception (40 ms remains the goal), and holds the
720-tick gallery to 40 ms. It requires a coordinator-reserved window:
`make -C games/demo foliage-tour QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=<unique>`.
`make -C games/demo foliage-report-full` measures GPU cost for
600 slow-turn and 300 medium-turn frames, including the first frame;
each turn must average at most 40 ms. Measurements require a quiet machine
and are unadjusted. Paired tour profiles are written under
`target/island-profile/<run>-acceptance/`; full rotation profiles use
`target/foliage-full/`.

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

### Island frame-budget guard (WP-0061)

WP-0061 introduced a guard that independently rejected each complete moving-island lavapipe replay
mean over 50.0 ms under the narrow SPEC 2 exception, foliage
overhead over 15 ms and gallery means over 40 ms. Its unit tests pin the
WP-0062 measurements above (53.385 / 49.162 / 34.476 ms): the old guard
accepted them, while the extended guard rejects the island overrun.
The 40 ms island goal remains. The original boundary tests covered
50.0 ms passing, above 50.0 ms failing in either pair position despite a
passing pooled mean, and the independent 15 ms overhead and 40 ms gallery
limits. Both saved round-7 pairs pass individually.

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
tour and stability measurements. The 40 ms island goal remains unmet;
the accepted round-7 evidence under the exception is recorded below.

### Island route profiling preparation (WP-0061 round 3)

No new timing evidence is claimed here. Before reserving a quiet window,
`make -C games/demo island-profile-build` builds the diagnostic test executable
without running it. Once the coordinator has reserved that window, run:

```
make -C games/demo island-profile QUIET_WINDOW=reserved PROFILE_POLICY=reserved-2026-11-17 PROFILE_RUN=baseline
make -C games/demo island-profile-components QUIET_WINDOW=reserved PROFILE_POLICY=reserved-2026-11-17 PROFILE_RUN=baseline
```

The first target declares bare/full/bare/full (water retained), then four
gallery replays. The second declares full/omitted/full/omitted for each of
fine terrain (levels 0–2), far terrain (3 and above), foliage meshes, tree
impostors and water draws: 8 and 20 serial replays respectively. Both clear
`LP_NUM_THREADS` and invoke already-built executables without Cargo. Before
every replay a fresh one-second CPU sample, all three load averages and the
top 15 processes by lifetime CPU percentage are recorded. The default policy
rejects more than 5% busy CPU or one-minute load above one quarter of CPUs.
The explicit `reserved-2026-11-17` policy permits at most 10% busy and load 8
only between 01:28 and 08:00 on that date (UTC−07), as authorized for the
owner's steady background processes. It rejects expired reservations. Neither
policy creates a reservation. No render should run alongside another render.
The original 03:30 expiry was extended to about 05:30, 07:30 and then 08:00 by the
coordinator while barrow remained idle; load, CPU, cooldown and paired-run rules remain
unchanged. Earlier runs retain the original policy snapshot in their hashes.

Under coordinator ruling 2, the dated policy waits for post-build load to
decay: polls sleep 30 seconds apart for up to five minutes, retaining every
load, fresh CPU sample and process report in `preflight.txt`. A replay starts
only at load at most 8 and fresh CPU activity at most 10%. Persistent busy
CPU rejects the run; lagging load with quiet CPU defers it without claiming
contention. Expiry stops the cooldown. The default quiet policy remains
unchanged. Mocked tests cover decay, exact limits, persistent busy and quiet
samples, and expiry during the wait.

Each `target/island-profile/<run>-routes/` or `<run>-components/` preserves
executable copies and SHA-256 identities, script hashes, source revision and
diff, and the declared order. Existing output roots are rejected. Each
`pair-<pair>-<ordinal>-<variant>/` contains `preflight.txt`, `run.txt`,
`frames.csv`, `summary.csv` and `state.ron`; island variants also capture ticks
0, 240, 420, 540, 780 and 1200. Every island variant checks the final dump
against the committed island dump. The CSV records every tick (including the
cold frame), camera position/yaw, frame and simulation-tick time, CPU stages,
GPU shadows/world/composite, selected/visible patch counts by level, terrain
caster counts per cascade, total submitted triangle counts, cascade redraw
count and anchor changes. Counts describe the original selected workload even
when a diagnostic omits drawing part of it. Cascade terrain levels remain
0/1/2/3 as SPEC 7.11 requires.

`foliage-tour` uses the same driver and fresh preflight for every acceptance
replay, including bare and gallery; `foliage-baseline` and `foliage-gallery`
invoke that complete paired guard. Build the CLI with `make build` and test
executables with `island-profile-build` before reserving the window. Pass the
same policy and a unique `PROFILE_RUN`; outputs use `<run>-acceptance`.
Each unadjusted island mean must pass 52.0 ms under SPEC 2's narrow
moving-island lavapipe exception, every gallery mean 40 ms and each paired
foliage overhead must pass 15 ms. Retain misses; no background subtraction
is permitted. Diagnostic CSV means do not establish acceptance compliance.

For a production candidate, rebuild the diagnostic executable first, then
use the preserved unoptimized executable in serial island and gallery ABAB
pairs (eight replays total):

```
make -C games/demo island-profile-compare QUIET_WINDOW=reserved PROFILE_POLICY=reserved-2026-11-17 PROFILE_RUN=candidate PROFILE_BASELINE=../../target/island-profile/round7-baseline-routes/diagnostic.bin
```

The comparison records both executable hashes and copies in
`<run>-comparison/`. Within each four-run route, ordinals 1 and 3 use the
preserved baseline, and 2 and 4 use the current candidate. The same preflight,
exact dump checks, route length and immutable output rules apply.

Round 6 (2026-11-17 01:40): the updated driver declared eight baseline
replays, but its first preflight rejected load 18.374 / 9.674 / 4.686 on
32 CPUs despite fresh CPU activity of 4.48%. The selected dated policy
requires one-minute load at most 8. No render started and no timing result
was collected. The owner's background processes were present: the saved
top-process report includes Steam's web helper, T3, Syncthing, river and the
browser. `target/island-profile/round6-baseline-routes/identity.json` records
the executable SHA-256, input hashes and planned order;
`pair-1-1-bare/preflight.txt` records all host evidence. Measurement stopped
without retrying. All eleven Python route, policy/driver and budget tests
pass, and both test executable builds pass; runtime validation and measured
before/after attribution remain outstanding. No renderer optimization or
absolute budget claim is based on this rejected preflight.

Round 7 (2026-11-17): workspace lint, all workspace tests and doc tests,
release CLI and both diagnostic test builds passed before sampling. The
cooldown retained three initial polls: loads 14.638 / 8.664 / 7.609,
8.938 / 7.851 / 7.371, then 5.649 / 7.148 / 7.151; the final sample was
0.53% busy and passed. See the retained `preflight.txt` for exact poll values.
No replay ran on a rejected sample. The unchanged integrated full-look
renderer retains SSAO and corrected attachments. Declared order was
bare/full/bare/full followed by four gallery runs, all serial. Every final
dump matched the committed dump exactly. Bare tick 420 and full tick 240
captures were inspected. These are diagnostic timings, not acceptance means.
The owner's background processes were present throughout: Steam web helper,
browser, river, T3, Syncthing and Discord appear in the retained process
reports (some polls also record idle task clients). No background deduction
is applied.

| Run in declared order | Load 1 / 5 / 15 | Fresh busy % | Frame ms | Shadows ms | World ms | Composite ms | CPU instances ms |
|---|---|---:|---:|---:|---:|---:|---:|
| bare 1 | 5.649 / 7.148 / 7.151 | 0.53 | 48.697 | 10.269 | 34.575 | 2.347 | 0.440 |
| full 1 | 3.536 / 6.313 / 6.866 | 1.25 | 57.130 | 11.101 | 36.939 | 2.364 | 5.197 |
| bare 2 | 3.303 / 5.588 / 6.564 | 0.56 | 49.021 | 10.346 | 34.783 | 2.368 | 0.447 |
| full 2 | 4.395 / 5.421 / 6.440 | 0.53 | 57.278 | 11.150 | 37.039 | 2.379 | 5.189 |
| gallery 1 | 5.389 / 5.298 / 6.307 | 0.53 | 37.503 | 17.769 | 15.762 | 2.714 | 0.591 |
| gallery 2 | 3.783 / 4.917 / 6.147 | 0.59 | 37.497 | 17.779 | 15.755 | 2.718 | 0.588 |
| gallery 3 | 4.380 / 4.917 / 6.099 | 0.47 | 37.701 | 17.962 | 15.760 | 2.734 | 0.587 |
| gallery 4 | 3.945 / 4.764 / 6.009 | 0.50 | 37.460 | 17.732 | 15.748 | 2.727 | 0.586 |

Immutable executable/input identities, raw per-frame CSVs, route summaries,
captures and host evidence are under
`target/island-profile/round7-baseline-routes/`. World rendering dominates
the island at about 37 ms, followed by 11 ms of shadows; instance preparation
costs 5.2 ms with foliage versus 0.44 ms bare. Terrain selection/build CPU
averages 0.168 ms and foliage selection CPU 0.376 ms for the first full run.
The paired full-minus-bare diagnostic differences are 8.433 and 8.257 ms.
The first full replay's route breakdown is below; its host evidence is the
full-1 row above. The raw CSV retains each frame, camera position, workload
counts and cascade redraws. The cold frame remains included in the overall
mean. Total frame time is measured directly rather than estimated by adding
the partial CPU and GPU stage measurements.

| Section (ticks) | Frames | Frame mean ms | Frame p95 ms | Shadows ms | World ms | Composite ms | CPU prepare ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| Cold (0) | 1 | 275.875 | 275.875 | 20.269 | 76.564 | 5.091 | 89.047 |
| Idle (1–9) | 9 | 66.700 | 68.909 | 11.756 | 44.980 | 2.330 | 6.780 |
| Outbound sprint (10–479) | 470 | 63.675 | 67.526 | 11.266 | 43.338 | 2.309 | 5.930 |
| Outbound walk (480–509) | 30 | 58.929 | 61.252 | 10.893 | 39.936 | 2.043 | 5.263 |
| Turn (510–569) | 60 | 57.584 | 61.234 | 10.596 | 38.943 | 1.942 | 5.300 |
| Return (570–1200) | 631 | 51.643 | 55.009 | 11.012 | 31.662 | 2.457 | 5.688 |

All five unchanged component ABAB series completed with exact final dumps.
The two full-minus-omitted frame reductions (ms) were: fine terrain
8.288 / 8.417; far terrain 4.059 / 4.366; foliage meshes 7.903 / 7.653;
impostors 0.533 / 0.874; water 9.602 / 9.899. Component measurements retain
the original selection workload; omitted terrain does not remove its shadow
casters. Foliage mesh omission reduced CPU instance preparation from about
5.2 to 0.46 ms, GPU world from about 37.2 to 35.1 ms, and shadows from
11.1 to 10.3 ms. Water omission reduced GPU world to about 27.5 ms while
shadows stayed about 11.2 ms. Fine and far terrain omissions reduced GPU
world to about 28.8 and 32.8 ms respectively. These differences are not
additive because omissions can change coverage and work behind surfaces.
The largest measured GPU costs are terrain shading and water; the largest
measured CPU cost is foliage mesh instance preparation. No production
optimization preceded this baseline. Complete per-run loads and stage data
remain in `target/island-profile/round7-baseline-components/` alongside the
preserved executable, identities, captures, route summaries and raw CSVs.
Each row below is in declared ABAB order. Loads are 1/5/15 minute averages;
every run used the same original full-look executable and input identity.
The owner's background processes remained present; all individual process
lists are retained in each run's `preflight.txt`.

| Component series / run | Load 1 / 5 / 15 | Busy % | Frame ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|
| fine / full A1 | 2.034 / 4.131 / 5.728 | 1.22 | 57.298 | 11.123 | 37.084 | 2.374 |
| fine / omit B1 | 3.936 / 4.254 / 5.645 | 1.62 | 49.011 | 11.297 | 28.899 | 2.087 |
| fine / full A2 | 4.876 / 4.395 / 5.601 | 0.47 | 57.277 | 11.114 | 37.084 | 2.379 |
| fine / omit B2 | 7.604 / 5.301 / 5.819 | 0.56 | 48.860 | 11.405 | 28.738 | 2.086 |
| far / full A1 | 3.598 / 4.576 / 5.531 | 0.53 | 57.293 | 11.148 | 37.055 | 2.381 |
| far / omit B1 | 4.024 / 4.502 / 5.434 | 0.62 | 53.235 | 11.182 | 32.943 | 2.368 |
| far / full A2 | 4.845 / 4.793 / 5.475 | 0.62 | 57.286 | 11.121 | 37.078 | 2.372 |
| far / omit B2 | 5.888 / 5.111 / 5.530 | 0.44 | 52.919 | 11.172 | 32.756 | 2.364 |
| meshes / full A1 | 7.573 / 5.609 / 5.664 | 0.53 | 57.403 | 11.122 | 37.208 | 2.378 |
| meshes / omit B1 | 5.338 / 5.159 / 5.490 | 0.47 | 49.500 | 10.301 | 34.941 | 2.372 |
| meshes / full A2 | 3.231 / 4.605 / 5.277 | 0.53 | 57.407 | 11.127 | 37.123 | 2.394 |
| meshes / omit B2 | 4.882 / 4.643 / 5.226 | 1.59 | 49.754 | 10.315 | 35.187 | 2.369 |
| impostors / full A1 | 2.942 / 4.157 / 5.020 | 0.47 | 57.398 | 11.117 | 37.172 | 2.382 |
| impostors / omit B1 | 4.069 / 4.225 / 4.980 | 0.47 | 56.866 | 11.137 | 36.670 | 2.377 |
| impostors / full A2 | 4.602 / 4.323 / 4.951 | 0.59 | 57.462 | 11.183 | 37.096 | 2.393 |
| impostors / omit B2 | 4.204 / 4.245 / 4.871 | 1.00 | 56.588 | 11.090 | 36.479 | 2.381 |
| water / full A1 | 4.054 / 4.217 / 4.815 | 0.53 | 57.268 | 11.133 | 37.041 | 2.384 |
| water / omit B1 | 5.472 / 4.600 / 4.897 | 0.50 | 47.666 | 11.174 | 27.481 | 2.450 |
| water / full A2 | 2.978 / 4.059 / 4.693 | 0.50 | 57.796 | 11.267 | 37.298 | 2.406 |
| water / omit B2 | 3.329 / 3.964 / 4.610 | 0.44 | 47.897 | 11.236 | 27.579 | 2.450 |

Acceptance remains outstanding.

The first candidate skipped near terrain maps once the far fade reached one,
and water procedural evaluations with zero weights. It was removed: the
island paired differences were +0.028 ms and −0.016 ms, showing no useful
gain. All six captures in its first island pair were byte-identical and all
eight final dumps matched. Its evidence remains in
`target/island-profile/round7-zero-weight-comparison/`; no result was dropped.
Background processes were present under the same reserved policy.

| Route / executable order | Load 1 / 5 / 15 | Busy % | Frame ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|
| island / baseline A1 | 6.140 / 7.695 / 6.080 | 0.56 | 56.951 | 11.065 | 36.788 | 2.372 |
| island / candidate B1 | 4.706 / 7.053 / 5.988 | 0.47 | 56.923 | 11.108 | 36.760 | 2.372 |
| island / baseline A2 | 4.551 / 6.556 / 5.893 | 0.56 | 57.160 | 11.091 | 36.964 | 2.374 |
| island / candidate B2 | 4.814 / 6.078 / 5.769 | 0.47 | 57.176 | 11.087 | 36.983 | 2.369 |
| gallery / baseline A1 | 3.907 / 5.504 / 5.588 | 0.41 | 38.194 | 18.025 | 16.069 | 2.793 |
| gallery / candidate B1 | 5.350 / 5.982 / 5.769 | 0.47 | 37.369 | 17.705 | 15.697 | 2.722 |
| gallery / baseline A2 | 6.833 / 6.260 / 5.866 | 2.40 | 37.357 | 17.697 | 15.700 | 2.718 |
| gallery / candidate B2 | 4.884 / 6.084 / 5.849 | 0.50 | 37.232 | 17.585 | 15.665 | 2.725 |

The second candidate evaluated the same 16 Vogel shadow offsets as shader
constants instead of per-fragment trigonometry. It regressed both island
pairs and was removed too, including its temporary shader-source hash pin.
All eight dumps matched; the first pair's six island captures were again
byte-identical and tick 240 was inspected. Water goldens passed. The initial
library check reported 100 passes and one source-hash failure for the
intentional shader edit; updating that temporary pin gave 101 passes with
2 ignored. No golden image was changed. Full evidence is retained in
`target/island-profile/round7-shadow-disk-comparison/`. All valid timings,
including the first candidate cold frame at 696.532 ms, remain included.
The owner's background processes remained present under the reserved policy.

| Route / executable order | Load 1 / 5 / 15 | Busy % | Frame ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|
| island / baseline A1 | 5.573 / 7.806 / 6.689 | 0.47 | 56.788 | 11.037 | 36.715 | 2.359 |
| island / candidate B1 | 3.236 / 6.540 / 6.329 | 0.37 | 58.890 | 11.217 | 38.563 | 2.384 |
| island / baseline A2 | 3.267 / 5.704 / 6.045 | 0.50 | 57.330 | 11.110 | 37.044 | 2.392 |
| island / candidate B2 | 4.831 / 5.717 / 6.024 | 0.44 | 57.962 | 11.143 | 37.716 | 2.380 |
| gallery / baseline A1 | 6.308 / 5.957 / 6.080 | 1.43 | 37.431 | 17.750 | 15.717 | 2.722 |
| gallery / candidate B1 | 6.588 / 6.095 / 6.124 | 1.09 | 38.175 | 17.678 | 16.536 | 2.715 |
| gallery / baseline A2 | 7.614 / 6.390 / 6.221 | 0.53 | 37.453 | 17.736 | 15.746 | 2.724 |
| gallery / candidate B2 | 5.305 / 6.189 / 6.177 | 2.56 | 38.415 | 17.900 | 16.575 | 2.707 |

After these two attempts, production rendering was restored to the original
integrated renderer for the initial absolute guard. Neither attempt
establishes 40 ms island compliance.

The initial absolute guard completed all eight declared runs, with exact
dumps, and failed the island criterion: full means 57.179 and 57.178 ms,
bare means 48.946 and 49.005 ms, foliage overhead 8.233 and 8.173 ms.
All four gallery means passed 40 ms. These are unadjusted complete-tour
means with the owner's background processes present. No allowance or
background subtraction was applied. The command failed with
`island exceeds the 40 ms frame budget` for both island pairs. Evidence is
retained in `target/island-profile/round7-acceptance-acceptance/`.

| Acceptance run | Load 1 / 5 / 15 | Busy % | Frame ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|
| bare A1 | 4.662 / 7.800 / 6.991 | 0.78 | 48.946 | 10.242 | 34.729 | 2.352 |
| full B1 | 3.403 / 6.899 / 6.734 | 0.56 | 57.179 | 11.115 | 36.896 | 2.379 |
| bare A2 | 6.924 / 7.179 / 6.841 | 0.62 | 49.005 | 10.312 | 34.700 | 2.365 |
| full B2 | 5.258 / 6.736 / 6.723 | 0.84 | 57.178 | 11.055 | 36.864 | 2.371 |
| gallery 1 | 4.255 / 6.237 / 6.556 | 1.25 | 37.371 | 17.647 | 15.740 | 2.698 |
| gallery 2 | 4.419 / 6.027 / 6.472 | 0.47 | 37.413 | 17.651 | 15.739 | 2.725 |
| gallery 3 | 3.703 / 5.717 / 6.354 | 0.59 | 37.520 | 17.740 | 15.768 | 2.717 |
| gallery 4 | 3.406 / 5.442 / 6.242 | 0.53 | 37.609 | 17.789 | 15.779 | 2.727 |

The retained CPU optimization rejects foliage proxies from sun cascades 2
and 3 before constructing their matrices and transformed part bounds; the
existing batcher already discarded those proxies from those cascades. It
also builds eye-relative matrices only for visible model instances, after
shadow-only and projected-size rejections. Ordinary snapshot casters still
use all four cascades, and point-light behavior is unchanged. A boundary
test pins that distinction. Both paired island runs reduced instance CPU
preparation from about 5.2 to 0.66 ms. All eight dumps matched and all six
first-pair island captures were byte-identical. Source and executable
identities are in `target/island-profile/round7-foliage-cpu-comparison/`.
These remain diagnostic means, above the 40 ms island criterion. The same
background processes were present, with no adjustment to the numbers.

| Route / executable order | Load 1 / 5 / 15 | Busy % | Frame ms | CPU instances ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| island / baseline A1 | 5.863 / 8.064 / 7.266 | 0.66 | 56.886 | 5.161 | 11.050 | 36.796 | 2.358 |
| island / candidate B1 | 4.526 / 7.152 / 7.007 | 0.53 | 52.696 | 0.655 | 11.085 | 37.155 | 2.375 |
| island / baseline A2 | 3.065 / 6.213 / 6.692 | 0.50 | 57.330 | 5.240 | 11.110 | 37.063 | 2.384 |
| island / candidate B2 | 3.581 / 5.720 / 6.485 | 0.62 | 52.706 | 0.659 | 11.107 | 37.136 | 2.375 |
| gallery / baseline A1 | 2.953 / 5.077 / 6.204 | 2.21 | 37.374 | 0.583 | 17.712 | 15.716 | 2.707 |
| gallery / candidate B1 | 3.719 / 5.028 / 6.149 | 0.62 | 37.455 | 0.590 | 17.727 | 15.756 | 2.723 |
| gallery / baseline A2 | 3.882 / 4.917 / 6.069 | 0.69 | 37.410 | 0.591 | 17.697 | 15.738 | 2.725 |
| gallery / candidate B2 | 6.886 / 5.890 / 6.348 | 0.47 | 37.226 | 0.587 | 17.617 | 15.664 | 2.708 |

Terrain world batching was rejected. It preserved original vertex bytes,
indices, triangle order and the first pair's six PNGs, but packing/uploading
the frame's mesh raised preparation to about 2.47 ms without lowering GPU
world time. Both island means regressed relative to the CPU-only candidate.
All eight dumps matched. The batch and its temporary equivalence test were
removed; the retained evidence is in
`target/island-profile/round7-terrain-batch-comparison/`. Background processes
were present, as for every series in this reservation.

| Route / executable order | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| island / baseline A1 | 7.326 / 8.768 / 7.510 | 1.09 | 57.107 | 5.761 | 11.128 | 36.970 | 2.357 |
| island / candidate B1 | 3.957 / 7.500 / 7.163 | 0.59 | 54.618 | 2.475 | 11.082 | 37.241 | 2.389 |
| island / baseline A2 | 5.204 / 7.215 / 7.095 | 1.53 | 57.202 | 5.765 | 11.115 | 37.062 | 2.371 |
| island / candidate B2 | 4.538 / 6.565 / 6.874 | 1.03 | 54.350 | 2.471 | 11.048 | 37.050 | 2.371 |
| gallery / baseline A1 | 3.923 / 6.039 / 6.672 | 0.59 | 37.366 | 0.595 | 17.702 | 15.693 | 2.730 |
| gallery / candidate B1 | 2.771 / 5.556 / 6.490 | 0.53 | 37.484 | 0.608 | 17.716 | 15.780 | 2.732 |
| gallery / baseline A2 | 5.455 / 5.779 / 6.521 | 0.78 | 37.578 | 0.597 | 17.820 | 15.779 | 2.732 |
| gallery / candidate B2 | 5.009 / 5.640 / 6.451 | 1.12 | 37.447 | 0.601 | 17.736 | 15.740 | 2.726 |

Conservative shadow-quadrant culling retains the 0/1/2/3 caster levels,
400 m reach and original triangles, skipping only quadrants whose complete
height/target/skirt bounds lie outside a cascade. A 2 cm rounding margin is
included. A regression checks every rejected vertex against the original
f32 clip planes. The first frame submitted 99,913 shadow triangles instead
of 167,497, and mean GPU shadows fell to about 10.45 ms; the index packing
adds about 0.15 ms of CPU preparation. All dumps and first-pair PNGs matched.
The evidence is under `target/island-profile/round7-shadow-cull-comparison/`.
All reported preflights passed the selected limits, including the 7.81%
busy first candidate sample; no valid result was dropped.

| Route / executable order | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| island / baseline A1 | 5.795 / 8.001 / 7.327 | 0.50 | 57.112 | 5.817 | 11.117 | 36.915 | 2.367 |
| island / candidate B1 | 3.429 / 6.805 / 6.961 | 7.81 | 52.665 | 1.457 | 10.466 | 37.474 | 2.395 |
| island / baseline A2 | 4.831 / 6.581 / 6.873 | 0.50 | 57.275 | 5.831 | 11.121 | 37.049 | 2.378 |
| island / candidate B2 | 5.372 / 6.156 / 6.689 | 0.94 | 52.224 | 1.441 | 10.444 | 37.108 | 2.374 |
| gallery / baseline A1 | 3.050 / 5.287 / 6.349 | 0.66 | 37.272 | 0.599 | 17.625 | 15.698 | 2.710 |
| gallery / candidate B1 | 4.111 / 5.340 / 6.329 | 0.47 | 37.532 | 0.600 | 17.715 | 15.805 | 2.759 |
| gallery / baseline A2 | 6.800 / 5.765 / 6.433 | 0.75 | 37.416 | 0.599 | 17.691 | 15.766 | 2.716 |
| gallery / candidate B2 | 4.973 / 5.562 / 6.328 | 4.11 | 37.710 | 0.608 | 17.864 | 15.821 | 2.740 |

Static cascade layers are now cached separately from skinned body overlays.
Their key retains the existing light direction, snapped grid, terrain
generation/keys and static caster signatures; the full key still includes
body pose signatures. On a body-only change, cached R32 distances and depth
are copied before rendering its current overlay. This uses another 8 MiB
for four static color/depth layers and changes no simulation or shadow
filter settings. The invalidation regression pins the original full-key
protocol and checks body movement/removal versus static/light/grid changes.
All eight dumps and the first pair's six island PNGs matched exactly;
terrain and foliage goldens passed. Evidence is retained under
`target/island-profile/round7-static-shadows-comparison/`.
The original background processes remained present, with no timing deduction.

| Route / executable order | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| island / baseline A1 | 6.115 / 8.446 / 7.482 | 1.00 | 57.012 | 5.816 | 11.083 | 36.864 | 2.362 |
| island / candidate B1 | 5.054 / 7.521 / 7.228 | 0.56 | 48.854 | 1.425 | 7.155 | 37.021 | 2.367 |
| island / baseline A2 | 2.809 / 6.411 / 6.861 | 0.66 | 57.264 | 5.856 | 11.111 | 37.034 | 2.372 |
| island / candidate B2 | 2.751 / 5.628 / 6.554 | 2.40 | 49.032 | 1.431 | 7.191 | 37.126 | 2.393 |
| gallery / baseline A1 | 3.254 / 5.290 / 6.377 | 1.12 | 37.554 | 0.597 | 17.786 | 15.795 | 2.724 |
| gallery / candidate B1 | 3.041 / 5.039 / 6.258 | 0.59 | 37.454 | 0.590 | 17.778 | 15.726 | 2.723 |
| gallery / baseline A2 | 6.759 / 5.623 / 6.407 | 0.84 | 37.573 | 0.595 | 17.785 | 15.836 | 2.712 |
| gallery / candidate B2 | 6.046 / 5.633 / 6.384 | 0.47 | 37.476 | 0.594 | 17.828 | 15.698 | 2.715 |

The whole-mip texel-load and skinned coverage-prepass experiment regressed the retained static-cache renderer to 53.491/53.893 ms. Both changes were removed, including the temporary sampler equivalence probe and source pin. All eight exact dumps passed; the first island pair had byte-identical captures.

Immutable evidence: `target/island-profile/round7-world-pass-comparison/`. The original owner background remained present in every run; no timing deduction was applied. All three loads and fresh busy percentages follow, with complete process lists and cooldown polls retained in each preflight.

| Replay in declared order | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| pair-1-1-full | 1.465 / 10.025 / 11.204 | 0.59 | 56.808 | 5.783 | 11.085 | 36.696 | 2.355 |
| pair-1-2-full | 4.298 / 8.923 / 10.718 | 0.47 | 53.491 | 1.419 | 7.176 | 41.591 | 2.414 |
| pair-1-3-full | 4.955 / 8.002 / 10.257 | 0.56 | 57.275 | 5.823 | 11.105 | 37.085 | 2.374 |
| pair-1-4-full | 5.475 / 7.388 / 9.859 | 1.03 | 53.893 | 1.441 | 7.265 | 41.870 | 2.422 |
| pair-2-1-gallery | 6.647 / 7.372 / 9.688 | 0.62 | 37.391 | 0.599 | 17.699 | 15.717 | 2.729 |
| pair-2-2-gallery | 6.634 / 7.371 / 9.606 | 0.66 | 38.906 | 0.609 | 17.746 | 17.146 | 2.745 |
| pair-2-3-gallery | 6.082 / 7.305 / 9.456 | 0.44 | 37.339 | 0.594 | 17.706 | 15.681 | 2.712 |
| pair-2-4-gallery | 5.126 / 6.950 / 9.257 | 0.81 | 38.768 | 0.604 | 17.750 | 17.028 | 2.727 |

Precomposing instance transforms into the uploaded skin palettes gave no material improvement over the retained cache renderer (48.649/49.075 ms). It also changed the tick-1200 capture through floating-point operation order. Both original and candidate tick-1200 images were inspected; the small body-shading difference was rejected. The implementation and its temporary matrix-product test were removed. All exact dumps passed; no committed golden changed.

Immutable evidence: `target/island-profile/round7-world-palette-comparison/`. The original owner background remained present in every run; no timing deduction was applied. All three loads and fresh busy percentages follow, with complete process lists and cooldown polls retained in each preflight.

| Replay in declared order | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| pair-1-1-full | 5.752 / 7.698 / 7.676 | 0.50 | 57.195 | 5.864 | 11.072 | 36.995 | 2.369 |
| pair-1-2-full | 4.150 / 6.773 / 7.352 | 1.09 | 48.649 | 1.443 | 7.162 | 36.797 | 2.367 |
| pair-1-3-full | 7.534 / 7.145 / 7.436 | 0.37 | 57.173 | 5.810 | 11.127 | 36.971 | 2.374 |
| pair-1-4-full | 5.952 / 6.869 / 7.324 | 4.48 | 49.075 | 1.444 | 7.268 | 37.081 | 2.390 |
| pair-2-1-gallery | 6.185 / 6.677 / 7.220 | 0.53 | 37.466 | 0.595 | 17.769 | 15.740 | 2.717 |
| pair-2-2-gallery | 6.444 / 6.880 / 7.267 | 1.18 | 37.153 | 0.602 | 17.741 | 15.424 | 2.733 |
| pair-2-3-gallery | 5.583 / 6.635 / 7.173 | 0.53 | 37.980 | 0.614 | 17.972 | 15.945 | 2.756 |
| pair-2-4-gallery | 6.121 / 6.709 / 7.180 | 0.59 | 37.055 | 0.595 | 17.693 | 15.415 | 2.706 |

The retained renderer was then measured full/no-bodies/full/no-bodies. Removing skinned bodies reduced the frame mean by 6.698/6.618 ms, split between shadow overlays and world rendering. The omitted-body tick-240 capture was inspected and every final dump matched. This omission remains diagnostic only and does not establish acceptance compliance.

Immutable evidence: `target/island-profile/round7-residual-bodies/`. The original owner background remained present in every run; no timing deduction was applied. All three loads and fresh busy percentages follow, with complete process lists and cooldown polls retained in each preflight.

| Replay in declared order | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| pair-1-1-full | 4.880 / 7.117 / 6.914 | 0.47 | 48.691 | 1.449 | 7.140 | 36.860 | 2.357 |
| pair-1-2-no-bodies | 6.963 / 7.320 / 6.996 | 0.56 | 41.993 | 1.228 | 3.356 | 34.261 | 2.353 |
| pair-1-3-full | 4.908 / 6.838 / 6.859 | 4.23 | 48.790 | 1.443 | 7.167 | 36.924 | 2.372 |
| pair-1-4-no-bodies | 3.883 / 6.208 / 6.641 | 0.90 | 42.172 | 1.234 | 3.355 | 34.430 | 2.360 |

Explicit terrain material registers plus bounded static-shadow color restoration produced 48.755/48.963 ms, no useful improvement over the retained renderer. Both were removed. Depth restoration remained full-sized because wgpu prohibits partial depth texture copies. Every final dump matched. These four declared runs used the full 1201-frame island route; no gallery or absolute compliance claim follows from them.

Immutable evidence: `target/island-profile/round7-material-registers-comparison/`. The original owner background remained present in every run; no timing deduction was applied. All three loads and fresh busy percentages follow, with complete process lists and cooldown polls retained in each preflight.

| Replay in declared order | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| pair-1-1-full | 1.724 / 6.428 / 6.653 | 1.99 | 57.143 | 5.907 | 11.081 | 36.866 | 2.381 |
| pair-1-2-full | 4.296 / 6.151 / 6.533 | 0.78 | 48.755 | 1.423 | 6.992 | 37.095 | 2.366 |
| pair-1-3-full | 3.905 / 5.646 / 6.330 | 0.59 | 57.141 | 5.855 | 11.118 | 36.885 | 2.380 |
| pair-1-4-full | 3.599 / 5.174 / 6.111 | 0.69 | 48.963 | 1.426 | 7.014 | 37.265 | 2.376 |

The optional inside-pass timer then measured the retained renderer in four
full/no-bodies/full/no-bodies replays. It is enabled only by
`island-profile-bodies PROFILE_PARTS_ARGS=--world-parts`; normal diagnostic
comparisons and every acceptance run leave it disabled. The extra queries
introduce barriers and raise these frame means, so they are attribution
evidence rather than acceptance or a performance comparison with earlier
runs. Coverage includes the world-pass clears; water includes opaque scene
copies. The model column contains static models and lit foliage cards.
All final dumps matched exactly. Immutable identities, captures, CSVs,
route summaries and all preflight polls are in
`target/island-profile/round7-world-parts-bodies/`. The owner's background
processes were present in every run and no deduction was applied.

| Replay | Load 1 / 5 / 15 | Busy % | Frame ms | Shadows ms | Coverage ms | Terrain ms | Models ms | Bodies ms | Copies/water ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| full A1 | 7.792 / 6.122 / 5.519 | 0.47 | 51.736 | 7.211 | 12.437 | 11.299 | 1.789 | 1.924 | 12.318 |
| no bodies B1 | 5.991 / 5.809 / 5.443 | 0.37 | 43.779 | 3.301 | 12.497 | 11.206 | 1.214 | 0.060 | 11.080 |
| full A2 | 4.425 / 5.438 / 5.341 | 4.27 | 51.861 | 7.266 | 12.383 | 11.426 | 1.755 | 1.925 | 12.329 |
| no bodies B2 | 3.713 / 5.153 / 5.255 | 1.50 | 44.161 | 3.308 | 12.647 | 11.221 | 1.201 | 0.058 | 11.315 |

The first full run's outbound sprint spends 10.875/16.590/0.474/2.145/20.325
ms in coverage/terrain/models/bodies/copies-water, versus
14.274/6.247/2.956/1.709/6.475 ms on return. This separates expensive
coverage and water work from body shading and motivates testing a dedicated
depth-only foliage coverage pass. No budget claim follows from substage sums.

The depth-only foliage coverage experiment was removed after eight ABAB
runs. It moved coverage to a separate pass without color attachments, but
raised the retained renderer's world cost to about 38.10 ms and island
frame mean to 50.005/49.969 ms. All exact dumps and all six first-pair
captures matched byte-for-byte; no golden changed. Evidence is in
`target/island-profile/round7-depth-only-comparison/`. The owner's background
processes were present throughout, with all process lists and cooldown
polls preserved. The optional substage timer was disabled for these runs.

| Replay | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| island baseline A1 | 5.422 / 9.723 / 7.744 | 0.50 | 56.947 | 5.793 | 11.044 | 36.848 | 2.366 |
| island candidate B1 | 4.475 / 8.517 / 7.467 | 0.47 | 50.005 | 1.435 | 7.178 | 38.098 | 2.394 |
| island baseline A2 | 4.008 / 7.578 / 7.210 | 0.50 | 57.148 | 5.823 | 11.118 | 36.938 | 2.375 |
| island candidate B2 | 4.433 / 7.094 / 7.079 | 0.47 | 49.969 | 1.437 | 7.155 | 38.099 | 2.382 |
| gallery baseline A1 | 3.743 / 6.406 / 6.842 | 0.50 | 38.267 | 0.613 | 18.105 | 16.048 | 2.819 |
| gallery candidate B1 | 3.857 / 6.189 / 6.756 | 5.68 | 37.759 | 0.608 | 17.799 | 15.932 | 2.749 |
| gallery baseline A2 | 5.233 / 6.350 / 6.793 | 0.53 | 37.652 | 0.609 | 17.788 | 15.847 | 2.748 |
| gallery candidate B2 | 5.306 / 6.296 / 6.750 | 0.50 | 38.148 | 0.619 | 18.003 | 16.071 | 2.756 |

The conservative PCSS minimum hierarchy was also removed. It computed a
padded minimum relative to a horizontal receiver plane, compensating other
slopes, lookup quantization and float rounding, and returned early only when
the original blocker search was provably empty. The GPU oracle and existing
goldens passed, and the first pair's six captures were byte-identical. But
world time remained about 37 ms while building the bounds raised shadows
to about 8 ms. Island means were 49.857/49.716 ms, slower than the retained
cache renderer. All eight exact dumps passed. The extra texture, compute
passes, bindings, shader edit, source pin and temporary oracle were removed.
The experiment's exact source is preserved under its `inputs/` directory.

Evidence: `target/island-profile/round7-pcss-bounds-comparison/`. Every
preflight passed after any recorded cooldown, with the owner's background
processes present; no deduction was applied. The original shaders are now
restored. The three latest optimization attempts (material registers and
bounded copies, depth-only coverage, PCSS minima) failed to advance the
retained result. Further optimization needs finer shader/CPU sampling
attribution rather than another algebraic rewrite. The perf executable is
absent from PATH, but gprofng is installed. No system packages were changed.
An optimization-only `--cpu-samples` wrapper is prepared to use its
10 ms process-local clock samples in full-route ABAB runs. The driver
records sampler identity and preserves each experiment as `cpu.er`;
sampling overhead prevents these frame means from establishing acceptance.
Pass `PROFILE_COMPARE_ARGS="--island-only --cpu-samples"` to
`island-profile-compare` for four complete sampled island replays with the
preserved baseline alternating against the current candidate. Analyze the
experiments only after all replays finish, so report generation does not
compete with a render.
All three diagnostic flags (`--cpu-samples`, `--world-parts`, `--island-only`)
are rejected for acceptance before output creation or process launch.

| Replay | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| island baseline A1 | 4.946 / 9.282 / 8.361 | 0.50 | 57.100 | 5.815 | 11.071 | 36.970 | 2.357 |
| island candidate B1 | 3.625 / 8.029 / 7.994 | 0.75 | 49.857 | 1.432 | 8.015 | 37.086 | 2.385 |
| island baseline A2 | 3.932 / 7.246 / 7.723 | 4.14 | 57.306 | 5.877 | 11.131 | 37.015 | 2.383 |
| island candidate B2 | 3.748 / 6.403 / 7.386 | 1.12 | 49.716 | 1.428 | 7.994 | 36.981 | 2.377 |
| gallery baseline A1 | 6.935 / 6.640 / 7.390 | 0.47 | 37.602 | 0.603 | 17.795 | 15.804 | 2.747 |
| gallery candidate B1 | 5.445 / 6.320 / 7.260 | 0.53 | 37.367 | 0.598 | 17.710 | 15.679 | 2.740 |
| gallery baseline A2 | 5.140 / 6.149 / 7.172 | 0.53 | 37.539 | 0.599 | 17.730 | 15.838 | 2.723 |
| gallery candidate B2 | 5.468 / 6.167 / 7.143 | 0.56 | 37.460 | 0.598 | 17.728 | 15.752 | 2.738 |

Full terrain and forest rotations then passed on the final retained code.
Terrain combined crawl/shimmer was valley 0.927%/0.148%, ridge
0.899%/0.183%, and street 3.172%/1.220%; forest was 0.492%/0.247%.
Every turn had zero crawl between re-anchors; near-band pins passed.
No golden changed. Forest, valley and beach-sea captures were inspected.
The original combined-path method and street exception are unchanged.
Evidence, including exact executable/source/input snapshots, is under
`target/island-profile/round7-retained-final-rotation/`. The owner's
background processes were present in both preflights. These are fixture
GPU measurements and stability checks, not full-tour budget compliance.

| Fixture report | Load 1 / 5 / 15 | Busy % | GPU measurement ms |
|---|---|---:|---|
| Terrain, lavapipe, original 6000 m view | 6.389 / 6.751 / 6.878 | 1.00 | median 32.13, worst 56.09 |
| Terrain, RTX 4080, original 12000 m view | 6.389 / 6.751 / 6.878 | 1.00 | median 1.39, worst 2.10 |
| Forest slow, 600 frames | 1.742 / 4.549 / 6.011 | 3.87 | mean 35.58; shadow/world/composite 0.085/32.829/2.663 |
| Forest medium, 300 frames | 1.742 / 4.549 / 6.011 | 3.87 | mean 39.37; shadow/world/composite 0.094/36.359/2.913 |

The original round-7 WPO acceptance guard completed all eight replays on the retained
renderer. The owner's background processes were present, all fresh
preflights passed, all complete final dumps matched exactly, and the
executable/source/input snapshots match their recorded hashes. The island
still fails 40 ms: 48.623/49.033 ms, or 8.623/9.033 ms over budget.
Foliage overhead passes at 3.431/3.370 ms; every gallery mean passes 40 ms.
No background deduction or WP-0071 allowance was applied. Evidence is in
`target/island-profile/verify-acceptance/`. WPO verification exits 1 because
this guard exits 2; workspace lint, all-target tests, doc tests, formatting
and dependent-package Clippy checks pass. A focused release rerun of the
cache-history regression also passes after correcting its explicit tree
fixture to carry `CASTS_SHADOW`. All 20 Python tests passed with the 08:00 policy.

The subsequent coordinator decision accepts each full mean under the fixed
50.0 ms moving-island lavapipe exception in SPEC 2. The 40 ms goal remains
unmet; WP-0118 owns the foliage-fusion experiment, closing that gap and
removing the exception. This applies only to the moving-island replay,
not other workloads or SPEC 2's four-vCPU CI runner. The recorded host has
32 CPUs and owner background activity was present, with no deduction.
Gallery remains at most 40 ms and paired foliage overhead at most 15 ms.
Look, SSAO, corrected attachments, resolution, distance, stability, goldens
and exact dumps are unchanged.

`make -C games/demo foliage-budget-evidence` applies the updated guard to
both original bare/full pairs and all four gallery replays independently.
It validates the durable dated record below: 1,201/721 frame counts,
per-pass means, original passing preflights and process lists, archived
executable/input SHA-256 identities and matching final/golden dump hashes.
The record was extracted only after validating the original binaries,
input snapshots and exact dumps. Checking it needs neither `target/` nor
the current renderer sources, so clean, sweep and later renderer work do
not invalidate this historical result. It does not certify later code:
WP-0118 and subsequent renderer work must remeasure in their own reserved
windows. No build, render, current host sampling or evidence rewrite occurs.
The new WPO verification log records the passing guard
separately; the original failed 40 ms log and all original reports remain
intact. The expired reservation is not renewed by checking saved evidence.

| Acceptance replay | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| bare A1 | 1.788 / 2.562 / 2.881 | 2.74 | 45.192 | 0.892 | 6.598 | 34.378 | 2.340 |
| full B1 | 3.831 / 2.865 / 2.958 | 0.53 | 48.623 | 1.413 | 7.106 | 36.727 | 2.371 |
| bare A2 | 3.809 / 2.970 / 2.982 | 0.50 | 45.663 | 0.898 | 6.650 | 34.749 | 2.370 |
| full B2 | 3.662 / 3.153 / 3.049 | 1.00 | 49.033 | 1.442 | 7.168 | 37.018 | 2.397 |
| gallery A1 | 3.489 / 3.187 / 3.065 | 0.59 | 37.493 | 0.611 | 17.689 | 15.757 | 2.735 |
| gallery B1 | 5.772 / 3.735 / 3.250 | 0.62 | 37.601 | 0.605 | 17.746 | 15.834 | 2.725 |
| gallery A2 | 5.518 / 3.871 / 3.311 | 0.47 | 37.622 | 0.609 | 17.755 | 15.835 | 2.731 |
| gallery B2 | 4.691 / 3.846 / 3.322 | 0.47 | 37.744 | 0.607 | 17.830 | 15.872 | 2.734 |

Only the total headless frame has a 40 ms allocation; individual headless
passes have no separate approved limits. Holding other work fixed, the
world pass must fall from 36.727/37.018 to at most 28.104/27.985 ms to close
the measured gap. Shadows, composite or CPU preparation alone cannot save
8.623–9.033 ms even if eliminated. Frame-minus-GPU-stage residuals are
2.419/2.450 ms; these include CPU/profiler/other overhead and are not an
independently measured CPU stage. The bare island also misses 40 ms, so
removing foliage alone cannot meet the criterion.

After verification finished, the authorized four complete CPU-sampled
island replays ran original/retained/original/retained, without overlap.
GNU gprofng 2.47 collected 10 ms process-local clock samples, with sampler
SHA-256 and version in `identity.json`. All four preflights and exact dumps
passed; both pairs' six captures were byte-identical. Executable and input
snapshot hashes were audited successfully. The original owner background
remained present, with no timing deduction. Sampling overhead means these
frame values are diagnostic; the normal acceptance values above decide
the budget result. No further production optimization was made.

Evidence: `target/island-profile/round7-cpu-samples-comparison/`, with
`cpu.er` in each replay, plus `cpu-functions.txt` and `cpu-calltree.txt`
generated after all renders finished. The sampler was found locally;
no package installation or system configuration change was needed.

| Sampled replay | Load 1 / 5 / 15 | Busy % | Frame ms | CPU prepare ms | Shadows ms | World ms | Composite ms |
|---|---|---:|---:|---:|---:|---:|---:|
| original A1 | 7.751 / 4.198 / 3.467 | 0.53 | 57.590 | 5.768 | 11.208 | 37.306 | 2.415 |
| retained B1 | 5.039 / 4.093 / 3.484 | 0.53 | 49.136 | 1.439 | 7.267 | 37.116 | 2.423 |
| original A2 | 2.718 / 3.603 / 3.354 | 1.28 | 57.825 | 5.876 | 11.236 | 37.391 | 2.418 |
| retained B2 | 2.476 / 3.392 / 3.303 | 0.62 | 49.290 | 1.444 | 7.245 | 37.303 | 2.413 |

| Replay | Aggregate sampled CPU seconds | Unresolved exclusive CPU % | Main executable exclusive CPU % |
|---|---:|---:|---:|
| original A1 | 281.810 | 67.04 | 3.14 |
| retained B1 | 252.820 | 72.02 | 2.10 |
| original A2 | 283.390 | 66.81 | 3.09 |
| retained B2 | 253.050 | 72.61 | 2.06 |

CPU seconds aggregate multiple threads and include initialization/captures;
they cannot be substituted for GPU-pass wall milliseconds. Most retained
samples are `<Unknown>`, with call paths through unsymbolized lavapipe
groups. JIT shader work is a plausible interpretation, not a resolved shader
attribution. The installed stripped driver and executable do not identify
the individual hot shader from these reports. The samples therefore do
not establish a source-level change guaranteed to save 9.033 ms.

**WP-0118 follow-up.** No tested, permitted change has closed the 40 ms gap.
The smallest concrete next candidate is to fuse foliage coverage and lit
drawing into one draw per batch before terrain, retaining cutout, dither,
fade, surface locking and discard-aware depth writes. This targets repeated
rasterization/alpha work in the approximately 12.4 ms instrumented coverage
stage. It must save at least 9.033 ms net in normal profiling (world at most
27.985 ms with other work fixed); merely shifting work to terrain or lit
overdraw does not close the gap. Extra timestamp barriers inflate the
substage numbers, so that gross cost is not a promised saving. Draw ordering
and coplanar ties also need image/rotation validation. This candidate is
unimplemented and unmeasured; claiming it would certainly meet 40 ms would
be unsupported. The coordinator assigned that experiment and the 40 ms
goal to WP-0118, while accepting WP-0061 under the narrow 50.0 ms SPEC 2
exception above. No further optimization belongs to this completion.

A standalone plot of the final acceptance pass breakdown and required
world-pass reduction is `target/island-profile/round7-pass-gap.png` (also
SVG). It uses the normal guard data, not the sampled frame means.

**WP-0118 preparation (2026-11-17).** The disabled
`RenderConfig::experimental_foliage_fusion` switch draws visual foliage with
the existing world shader before terrain and skips its subsequent lit draw.
It uses the ordinary discard-aware depth state, without forced early tests;
cutout, mip selection, surface locking, angular coverage and distance fade
still use the unchanged shader. Normal rendering retains the two draws.

Before editing production rendering, an untimed lavapipe run captured island
ticks 0, 240, 420, 540, 780 and 1200, stepping every simulation tick but
rendering only those six views. The candidate matched all six RGBA images
exactly; both final dumps matched the committed island-1200 golden. All six
views were inspected. Evidence is `target/wp118-parity/{baseline,candidate}/`.
These sparse checks do not establish full-replay or rotation parity and
provide no performance measurement. The recorded baseline PNG SHA-256 values,
in tick order, are:

```text
0     04e043f9cf76bd92af1a103f938bb76c5c6b3641a03345b20191dc2b9a2c1761
240   bd29a8d12d9d9f65fe37921c6a85366064ee72e5f1881d193aaf2bc3fd671d99
420   35844169bde2e5da26439e0bbbfd6dab5f06e74d874ceb7fb1249b28916ff31f
540   2bbf311d340f583f57afad11937c3ffe048da6e478b827c5a07d46a997647aa7
780   53baef4364b9c8874c14ef34384630c67be4ae69694ef1bd766fb2d7e89d1816
1200  54267c76558a53a27bcc78243b915f0d59ddb832108b84fa315fbfcf601d4c55
dump  c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea
```

**WP-0118 measurement (2026-11-18, reserved window 01:23–05:30 UTC−07).**
The coordinator reserved the window (preflight `quiet`, 01:22 UTC−07). After
the release build, the 1-minute load fell from 20.7 to 6.8 before timing
began at 01:27. The declared order was eight replays: four complete island
replays and then four gallery replays, alternating A (the same diagnostic
executable with fusion off, preserved as
`target/wp118-baseline/island_profile-fusion-off.bin`, SHA-256 `bf79c8b5…`,
HEAD `f466a48`) and B (fusion on). Every replay rendered every tick under
normal profiling. Every per-replay preflight passed the `quiet` policy, with
1-minute load 4.4–7.3 and fresh CPU busy 0.78–2.40%. The owner's desktop
(river, browser, Discord, t3code and `ahwoo_client`, the largest at 9.2%
CPU) ran as recorded background. No result was
dropped or adjusted. Evidence: `target/island-profile/wp118-r3-comparison/`.

```text
replay             fusion  frame   shadows  world   composite  prepare  (ms, mean)
island A1          off     49.96   7.49     37.50   2.60       1.47
island B1          on      48.72   7.49     36.28   2.59       1.47
island A2          off     50.14   7.51     37.65   2.60       1.47
island B2          on      48.68   7.49     36.22   2.60       1.47
gallery A1         off     38.82   18.43    16.11   2.97       0.63
gallery B1         on      38.79   18.39    16.11   2.99       0.62
gallery A2         off     38.91   18.51    16.11   2.98       0.63
gallery B2         on      38.93   18.47    16.14   2.99       0.62
```

Fusion saved 1.22 and 1.43 ms of island world time in the two pairs. Both
candidate island replays (48.72 and 48.68 ms) missed 40 ms. Gallery means
ranged from 38.79 to 38.93 ms. All four island replays wrote byte-identical
captures at ticks 0, 240, 420, 540, 780 and 1200. Every replay matched its
committed final dump. Both configurations produced the same differences
from the sparse-render captures at ticks 780 and 1200. Those views depend on
render history (every tick rendered here, six in the parity run). The full
revert made candidate rotation validation inapplicable.

The second baseline replay failed the 50.0 ms guard in effect at the time
with a mean of 50.14 ms. The cause remains unresolved.

**Outcome.** WP-0118 reverted the switch, driver flag, parity test and its
make target, and test-only hooks. Shading foliage once before
terrain removes the second foliage pass's vertex and coverage work. The
lit fragment work stays, and so does terrain's own fill under the canopy.
The remaining gap of about 8.7 ms needs a different approach.

### Provisional moving-island guard (WP-0119)

SPEC 2 sets a provisional 52.0 ms cap on each complete 1,201-frame moving
island replay on lavapipe. The four observed baseline means (48.62, 49.03,
49.96 and 50.14 ms) span 1.52 ms, and the new cap leaves 1.86 ms above the
slowest observation. Every replay includes the cold frame and is judged
on its own unadjusted mean. Gallery and paired foliage overhead limits
remain 40 ms and 15 ms. Boundary tests accept 52.0 ms and reject 52.001 ms
in either position, including a pair whose pooled mean would pass.
The 40 ms island goal still applies. Remove the exception only when every
valid complete acceptance replay meets 40.0 ms with the existing visual,
stability, golden and exact-dump checks passing.

**Acceptance (2026-11-19, reserved window 03:45–07:30 UTC−07).**
The coordinator authorized the prepared `0.128.0` checkout (`c1966248`) as
representative of master (`36c69304`) for this tour. The intervening changes
affect stepping turns, which neither replay script requests. The 32-CPU
host ran bare/full/bare/full followed by four 721-frame gallery replays,
with diagnostic world timestamps off throughout. Each mean includes the
cold frame and uses the measured time without adjustment. The owner’s
background processes, including river, the browser, Discord, Steam and
Syncthing, appear in the saved preflights.

| Replay | Preflight (UTC−07) | Load 1 / 5 / 15 | Fresh busy % | Frames | Mean frame ms |
|---|---|---|---:|---:|---:|
| Bare 1 | 03:45:32 | 0.583 / 1.694 / 2.457 | 0.41 | 1,201 | 46.512 |
| Full 1 | 03:46:32 | 6.110 / 2.994 / 2.851 | 0.31 | 1,201 | 49.986 |
| Bare 2 | 03:47:37 | 5.346 / 3.502 / 3.043 | 0.47 | 1,201 | 46.709 |
| Full 2 | 03:48:37 | 3.166 / 3.270 / 2.995 | 0.28 | 1,201 | 50.073 |
| Gallery 1 | 03:49:42 | 3.275 / 3.313 / 3.029 | 0.31 | 721 | 38.271 |
| Gallery 2 | 03:57:12 | 0.042 / 1.258 / 2.260 | 0.31 | 721 | 38.055 |
| Gallery 3 | 03:57:44 | 1.376 / 1.483 / 2.304 | 0.62 | 721 | 38.229 |
| Gallery 4 | 03:58:16 | 1.128 / 1.412 / 2.248 | 0.28 | 721 | 38.259 |

Both full island means pass 52.0 ms. Paired foliage overhead was 3.474
and 3.364 ms against the 15 ms limit. All four gallery replays passed
40 ms, and all eight final dumps matched their committed goldens byte for
byte. Across the two full island replays, world time was 37.467 / 37.575 ms,
shadows 7.486 / 7.447 ms and composite 2.574 / 2.568 ms. The first five
replays used `quiet`. At 03:50:14, `quiet` rejected
gallery 2 before rendering at load 8.500 / 4.499 / 3.428 and 0.44% fresh
CPU busy. The coordinator attributed the one-minute load to the preceding
replays and authorized the five-minute cooldown before each timing command
and replay. The remaining galleries used `reserved-2026-11-19`, with a
one-minute load limit of 8 and a fresh CPU limit of 10%. Each passed the
first poll and used the same preserved release executable and replay inputs.

The original five replays and rejected preflight are in
`target/island-profile/wp119-confirmation-acceptance/`. Galleries 2–4 are
in `target/island-profile/wp119-confirmation-resumed/`. The resumed
`identity.json` records the original manifest and updated preflight hashes.
Both directories retain profiles, final dumps, preflights, and variants.

The water diagnostic uses the same preflight and serial replay driver.
Build with `make -C games/demo island-profile-build` before the
coordinator-reserved window, then run:

```
make -C games/demo island-profile-water QUIET_WINDOW=reserved PROFILE_POLICY=quiet PROFILE_RUN=water-your-unique-run
```

It runs full / water draws omitted / full / water draws omitted. Both
variants time the four opaque scene copies and the water GPU pass separately
and retain the water pass's attachment loads and stores. The difference
between paired water-pass times estimates the cost of drawing water,
including vertex and fragment work. Each replay writes its settings to
`variant.json` and `run.txt`, requires an exact final dump, and retains the
complete frame CSV and route summary under
`target/island-profile/<run>-water/`. The `outbound-sprint` rows report
`scene_copy_ms` and `water_pass_ms` across ticks 10–479. Extra timestamps
can affect execution time, so these runs provide attribution only.

**Water attribution (2026-11-19, same reservation).** All four 1,201-frame
replays passed the first preflight poll and matched the exact island dump.
The outbound means cover 470 frames. The complete-replay means include the
cold frame. The complete frame CSVs, route summaries, process lists and
variant, executable and preflight-tool identities are in
`target/island-profile/wp119-attribution-water/`.

| Replay | Preflight (UTC−07) | Load 1 / 5 / 15 | Fresh busy % | Sprint copies ms | Sprint water pass ms | Full-route water pass ms | Full-route frame ms |
|---|---|---|---:|---:|---:|---:|---:|
| Full 1 | 03:58:56 | 2.363 / 1.800 / 2.349 | 0.28 | 0.377 | 20.119 | 12.201 | 53.065 |
| No water draws 1 | 04:00:05 | 2.469 / 2.004 / 2.385 | 0.34 | 0.372 | 0.119 | 0.117 | 41.332 |
| Full 2 | 04:00:59 | 4.854 / 2.618 / 2.564 | 0.44 | 0.380 | 19.979 | 12.150 | 53.109 |
| No water draws 2 | 04:02:07 | 5.215 / 3.027 / 2.701 | 0.22 | 0.373 | 0.116 | 0.116 | 41.452 |

Subtracting the omitted-draw pass within each pair gives 20.000 and
19.863 ms for the outbound water draws, and 12.084 and 12.034 ms over
the complete replays. The four scene copies cost 0.372–0.380 ms on the
sprint and 0.374–0.381 ms over the full route. The six full-render captures
were byte-identical across repeats. Five match the committed PNGs byte for
byte. At tick 1200, 22 of 82,944 pixels exceed the eight-level channel
tolerance (0.027%, within the 0.1% golden threshold). The inspected tick-240
omission removes visible water from the shoreline.

Even eliminating the full outbound water-draw cost would recover only
7.8 ms averaged over the route. Recovering about 10 ms from the water
draws alone would require removing roughly 83% of their full-route cost
while preserving their visible output. These measurements locate the cost in the water
draws but not what inside the water pass consumes it (vertex against fragment
work, drawn patch, quadrant and apron counts, overdraw), so whether an
image-preserving change of that scale exists is unmeasured, not ruled out.
WP-0127 profiles inside the water pass. No
optimization candidate advanced. The provisional 52.0 ms guard stays in
force and 40 ms remains the goal.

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
pixel equivalence were checked in the retained runs above;
no golden images were regenerated or changed during preparation.

Preparation validation passed: six Python tests, the renderer's profiling-only
omission unit test, diagnostic compile check, scoped renderer/demo Clippy,
and the release harness build (29.26 seconds). The post-build non-rendering
host preflight rejected the window: load 18.56 / 29.93 / 29.63, fresh CPU
45.36% busy on 32 CPUs. The coordinator must reserve a quiet window before
the first diagnostic replay. No new baseline or optimized timing is available.

### Dated WP-0061 acceptance record (2026-11-17)

This compact record preserves the original round-7 acceptance series on
the 32-CPU host with owner background present. Each stage is
`[sample count, mean milliseconds]`. Preflights include the original UTC
timestamps, all load averages, fresh CPU activity and background processes
(their CPU percentages are lifetime averages). SHA-256 identities describe
the measured executables and input snapshots, without comparing them to
future source trees. Dump hashes were checked against the exact original
goldens during extraction. The original failed 40 ms verification log and
raw local evidence remain unchanged; this record survives build cleanup.

<!-- WP-0061 acceptance record -->
```json
{
  "date": "2026-11-17",
  "owner_background_present": true,
  "identity": {
    "mode": "acceptance",
    "world_parts": false,
    "policy": "reserved-2026-11-17",
    "order": [
      [
        "bare",
        "full",
        "bare",
        "full"
      ],
      [
        "gallery",
        "gallery",
        "gallery",
        "gallery"
      ]
    ],
    "run_count": 8,
    "executables": {
      "diagnostic": {
        "source": "target/release/build/oxel-demo/df74ee2e6915a929/out/island_profile-df74ee2e6915a929",
        "sha256": "733df33e7e34d3c9fc7c5338370feeba49b4532ec6e3614944044d6003211f35"
      },
      "cli": {
        "source": "target/release/oxel-demo",
        "sha256": "6b74ab6f1ee20feb3313b9e726e3ad2c73bddea90ea8fb68a31861cabaa3647e"
      },
      "bare": {
        "source": "target/release/build/oxel-demo/c077e74502e21e01/out/foliage-c077e74502e21e01",
        "sha256": "39ffbce88037b8018d20fbc2cc3874a34ae5fce9404dd62420c2fa3aa6aed382"
      }
    },
    "inputs": {
      "crates/oxel-render/src/bobber.rs": "db695d32e289e2d0ddab1d7115b224baabe0905034b1265afe3b718e27b29968",
      "crates/oxel-render/src/crawl.rs": "a4ea773f7182ddb80bc758f319c3e614ed620e3302583389aecbe44ac0398ad4",
      "crates/oxel-render/src/foliage.rs": "e697a98485ace92dca3e9b48b544753d1d50b031c632a332f24d46bd21d38f87",
      "crates/oxel-render/src/frame.rs": "9a0db5355f40559562dd3f0f5ffa906d4f41eeee219765637703a5e63f9b08ca",
      "crates/oxel-render/src/gpu.rs": "949bfb84fb42a5ac4d06f4416742c7e10d8d79e333f193c67ff4a1f5e58a3872",
      "crates/oxel-render/src/image.rs": "5c3747adb43e66da177a5a2c98cfa8737c511623e45a35e7b424d78c3019c361",
      "crates/oxel-render/src/lib.rs": "226a75746ec1dcda6e56e32cbdd439c1dd56c2c5d000822494310770da431d75",
      "crates/oxel-render/src/look.rs": "87afbe66685987f7af53e7a2675a884a3f1526b765bf1060f89bf0d96c2c3c6c",
      "crates/oxel-render/src/renderer.rs": "3c6cd6aaae0bc20a1046bf0de7fd77c357a3e5ce733bea9ef8869fa3c9f3ebab",
      "crates/oxel-render/src/shaders/composite.wgsl": "808934d5ef2552910e61e726ca4c3a941bdbee74da54e063745f164b35577b50",
      "crates/oxel-render/src/shaders/pom.wgsl": "98ccf07c554174f76902669a2b9a56452144d6d08dd69af41c8a4285e8da4cc1",
      "crates/oxel-render/src/shaders/present.wgsl": "9e29e655caaa13284ea15e38c9e6d96fc1fbff4f78cabe8054e1a862f0364701",
      "crates/oxel-render/src/shaders/shadow.wgsl": "fd4a11355e1e65936e9a35fafe4680a8e871a261b2d212304d32eb28a62dab13",
      "crates/oxel-render/src/shaders/shadow_skin.wgsl": "83c8d5e3049fdcfd409b4bbdda3c9a9ac7115757c9dcc2ee0705766cf3e4e9e4",
      "crates/oxel-render/src/shaders/shadow_terrain.wgsl": "d7999c78669358b4c8bd3068308f579cc732aa7854b5f2e6095f65a5be41ea1c",
      "crates/oxel-render/src/shaders/skin.wgsl": "d32148c590a2ea267b9537e50ec7b1ffaae3ef21fa4a357a9b530d1435a65558",
      "crates/oxel-render/src/shaders/terrain.wgsl": "f97d24a852a00f59be472f4d6c23fe8b5d35cdba7be1c396fd1c20448a61919b",
      "crates/oxel-render/src/shaders/ui.wgsl": "36d6b95a477b506f916f87c3ac124997fee9c77792dd8dd6a5735e7c989f2006",
      "crates/oxel-render/src/shaders/world.wgsl": "49ba0dd458f975cd29b23becc00f4ede2316151f02b248ee04e83be37e6d99e3",
      "crates/oxel-render/src/shaders/world_skin.wgsl": "eaaf333a46506f429db8d8a23289281593fba53fdaa5b477c407fce3cdf5d4a2",
      "crates/oxel-render/src/shadow.rs": "591531562ff3a9c6343171822b8b4639d79900b7372020d29503891fbaefd182",
      "crates/oxel-render/src/sky.rs": "dfd4a1428e5429afe8ace3be335d4b6b5dc3e0c97ed6566eff916e318d034eaa",
      "crates/oxel-render/src/stabilize.rs": "4aeb6e4d79464edd950443017380a7d8280201077937571adac59bb6978b608d",
      "crates/oxel-render/src/state.rs": "5f5c2493efc222a5d65d041036ed04f7422042662fc1068e2332934ec44ad8bc",
      "crates/oxel-render/src/sun.rs": "2aaae4ec7ecb750aab5d4c924778da044206850a71e16d48bc43b7c40c2eef32",
      "crates/oxel-render/src/terrain/attribute_probe.rs": "d27927e1772fb6b0abce68e9f4676718038343277d4c41046533c0fd3aab0074",
      "crates/oxel-render/src/terrain.rs": "0ada1ea0028a45e4abcb19bdada71d0a86073249a77031a7990b570f07e5c118",
      "crates/oxel-render/src/timer.rs": "18f7a6d3fd073d849ab95acab88adbc2ad87084c7bb45e432859d1fb4e89d439",
      "crates/oxel-render/src/ui.rs": "99a8fd31b12b6afba8abf778c1f76413d84c983a2c01dfe1d70e4296fc691a15",
      "crates/oxel-render/src/water.rs": "a78c34341c716528ebc673113aaab980e5ea1be2e5e561c16e6937d6bdbcc3f2",
      "games/demo/tests/anims.rs": "98f9d767b8182f382a65f997a64803ff1393cf984eabd9d9c6bd02b56e2c60b3",
      "games/demo/tests/body_tables.rs": "6d2919478125ca6b4cc7579c85beb2b9bd86e3208dcd01a548702234976fb756",
      "games/demo/tests/building.rs": "6371294997751f56b8b5f33f26649e609f4320fe1e3b30fb5883610aad1d23a9",
      "games/demo/tests/carry.rs": "f413a4325340bdd25c88e8795523fbd4c96573dcbc9102d11ac513da326b7ffd",
      "games/demo/tests/crafting.rs": "1a110e2e327ea0e114d42a30b10b34356127cce1aeddd57e8dbb9fe62a2a32b4",
      "games/demo/tests/displacement.rs": "7c67c62da1e91646985dd34c47b21dc0e9ae1fb304bcff13fdd5dec5a1aa4ce5",
      "games/demo/tests/fishing.rs": "3eca5ac21f757754dc16ef2f3f403df900cb730185014da32ef97d513c227291",
      "games/demo/tests/foliage.rs": "9fb6ac8bb00af2a581220a57c1856d63b89d89d7a499ccb8ae7a3fcf33e4cdbe",
      "games/demo/tests/gather.rs": "f71dfc3bd59de436b953993550a6c385626b5bd6f4b2953327a371e73da7bd08",
      "games/demo/tests/grounding.rs": "98d40a8b26a503d99a1340cc842245844ea4a59b828f1e042761f863c39c2f60",
      "games/demo/tests/grounding_comparison.rs": "29007984ce6f785e8ab02bb3a35c5749be5b1d80a48a8260257a75f419c08a0a",
      "games/demo/tests/grounding_cost.rs": "34a52e308a4783db52eeab46e478d1d8d47a4ad21cc5df83a09d714bea88b48f",
      "games/demo/tests/grounding_lod.rs": "9c102024248558827a044dee80cb851aa7325cb353fd367238ebd96e20541fcf",
      "games/demo/tests/grounding_model.rs": "25d43178a5da203cc61e8353c5deb0ab79420b4d52b9f4f5608251cc67ba79c5",
      "games/demo/tests/grounding_recovery.rs": "6c42ff3f5440e38a6e844931349ecde2f3e116b7ac7aff107c1905e0178cd65d",
      "games/demo/tests/grounding_solver.rs": "02ce6618ba9ef8bdc0224527639779d65a0029fa7f023d61303561250e318352",
      "games/demo/tests/headless.rs": "5a61376ad27a7c1a8b331bdd8368970ac269b719e34aad9436eab45e44738e12",
      "games/demo/tests/hostile_positions.rs": "74a06d5e0fe598e7232996b853120e7876d41a60941deac3325506c64501e1f7",
      "games/demo/tests/island.rs": "fefd62f6c88f61621346c98a55b170d8ef0779b81c7db1d7f9a2e60743c715eb",
      "games/demo/tests/island_profile.rs": "209d6fa3f146a3172fd0d1fdf9fe278802f0dec66ad86be6474435bbe96f4090",
      "games/demo/tests/island_world.rs": "f706f247b4c922efb3500d8867502f9c300261ee061cd000bc8bc17679a0efdb",
      "games/demo/tests/jump.rs": "a488170489c1abf1199f9956db086577280f1e891a701454491c373598cecdb4",
      "games/demo/tests/legacy_conventional.rs": "040d787bf5c3fa6155e4a6fa9d60dc1e05f735885fa1b08b719badfdb67b18a8",
      "games/demo/tests/legacy_motion.rs": "37ad201fc4ececd30b78de8cd4c9e6d5fd6be9bf8277b1b680dc86e195ac8368",
      "games/demo/tests/outfit.rs": "03359b9b49150a2b8ebf9c3816c6496c19a89e4dee1b4f9b68ec7c7ff5c378e7",
      "games/demo/tests/record.rs": "ff110fab21a92e59d9001930ab24d1e223e6c56ca82afbf6a574edd6f144cae2",
      "games/demo/tests/save_session.rs": "3dcb47eed4a03cf05c9c3a35ac741f29aa3cd14cd7d683b662f79c8b5bfbf229",
      "games/demo/tests/scenes.rs": "08749251cd499a0ebbb07372168e938e6ce705157bba25123b7ef12aa166a249",
      "games/demo/tests/scripts/creature.input.ron": "e461bfbe9a66d235a30629af550f0ca3ae65aa60132bceb7d0192724369d80a6",
      "games/demo/tests/scripts/dress.input.ron": "fa32fbc9e3e3da221701c405f9b8bbfc2b9641540a8d098ddffeb3c73cfcdff2",
      "games/demo/tests/scripts/hall.input.ron": "1bdb8b1bf59748b167089ca8676a4a537d2ec5e7aea636813eb3a210a2de2e90",
      "games/demo/tests/scripts/hostiles.input.ron": "87039bbce9fc05df4c524ed93a94d966218f528d34b82f4362a6be234243e493",
      "games/demo/tests/scripts/island.input.ron": "a295e31eebbb31ae02a3a9da9e698ee54313d33175273f6b9df29a9a4bfca6e4",
      "games/demo/tests/scripts/jump-climb.input.ron": "9886658ec3f8eb50be00b88951e43b844c6186cd9e0f2a1eb6395c5da621b8cf",
      "games/demo/tests/scripts/ranged.input.ron": "cbf6c49e8a4898cecf84b2560c256d83d1206d28cb0ecbe8c1a9a0dbd6a7e27f",
      "games/demo/tests/scripts/sounds.input.ron": "79546aac64e18c1962aa782593e7d61ef126c9719c31329aeb3f64bc0e54a255",
      "games/demo/tests/scripts/stairs-14.input.ron": "f878e89c61ff348ebcc771c3989fb75fe85ddfd00ede736d993724f7871868d6",
      "games/demo/tests/scripts/stairs-18-tap.input.ron": "39e337adfd77bc8974cfd01615f07f39b615c32eddd7a58ccaca1f2d9e6950e6",
      "games/demo/tests/scripts/stairs-18.input.ron": "16bdb6844cf6fddc27e85223d95df31426fc32b1bb255da25b4b4e06259dbbfc",
      "games/demo/tests/scripts/stairs-21-blip.input.ron": "6b9331be7f3aef007bdb1c2b0a6f38fee4876564f8b331a1dc385be71e124de8",
      "games/demo/tests/scripts/stairs-21-restart.input.ron": "ea3f861e7ad333594db7c988882372b85d553060f69d3c9d2e0361051f7f0991",
      "games/demo/tests/scripts/stairs-21.input.ron": "2dc281694c73aec0f64f04c517a88e102d5a359f6bd6dc7abe0981019e6fc2d5",
      "games/demo/tests/scripts/story.input.ron": "6f5c5e017c423912d7e07819a3277f37683ce00a55cdb27b92d7f2eca245e302",
      "games/demo/tests/scripts/tour.input.ron": "4dade2718a0f9ba3b85f6578e9187531c4b57ba6e8275058b05c228f8ffe3a5b",
      "games/demo/tests/scripts/turning.input.ron": "181dd557f1c393d9cdac800c33ae3b80cb509d99d552a59fd05f4571600694c6",
      "games/demo/tests/scripts/village.input.ron": "9a6ab8166edd339a21b731d8ad542f64574dbc2d01750a80f0efd0b13db75640",
      "games/demo/tests/scripts/yard.input.ron": "50d08b75b1ddf38ad2150bbfbed89522fec075b380555db9c5c21e70d46a8ac9",
      "games/demo/tests/sounds.rs": "ffee794696a24464e4396d49e8eac056bdecf03f9bf9118bb06a47787db85222",
      "games/demo/tests/stairs.rs": "0e6b8ce02e79b2f08e2a0b3d26a339ef9cf1ab8e00b790fd6ab2f39f7cfd44ea",
      "games/demo/tests/terrain.rs": "6514832dda28fe7af2c950d7b8a08c4cfa919cae2a253af554ee5c4a5b15225b",
      "games/demo/tests/test_hook.rs": "651c777d859dfe56067fda7c5552294054369ab291805a78435a4b65b397b39c",
      "games/demo/tests/ui.rs": "852147ebb384b019dc413325817e5219732350052e1618eb3379d205ccff3c7f",
      "games/demo/tools/check_foliage_budget.py": "74e5ead7421592111fbe5fd185a5e47962fcee1524c8dad1edaf7907be985e2a",
      "games/demo/tools/foliage.py": "db2b7b45e8736411cc22a9063e68b8a797c26df04f19d30cc57cd8126aa2569e",
      "games/demo/tools/guarded_rotation.py": "d925ce1ad82254fa256dde9ae4429197eff3caa24140bfc0231faa282d6a1ca1",
      "games/demo/tools/paired_island_profile.py": "c06e532f477efa378b356381ea2f97462ac544f3f06d14ec7f4c8a213992446d",
      "games/demo/tools/quiet_profile.py": "5c3ea8899fdfa96cc4b1a5a334870d05e0aeb93bff97512977632322c99fa8ff",
      "games/demo/tools/summarize_island_profile.py": "a1775cfee22ba2484ebbdc7f2967444b2e805ba5f67706f7837ba03474c0d73b",
      "games/demo/tools/test_foliage_budget.py": "74a704130077ef47eec5a456ad9736f28bfbd3385a7240bd6089860aadbe2c15",
      "games/demo/tools/test_island_profile.py": "4d035a323787b53a682dc6ed61d55720c3e47d6a3fa3a71cc83f98723d4502ba",
      "games/demo/tools/test_quiet_profile.py": "0f43e417c8b03509db63ae1d04d2f284ff40573b0a6174a7753228920ac30b86"
    },
    "head": "d6b4cc527846d7b8136ccf032fdfb6c7a6ec3dc1"
  },
  "runs": [
    {
      "name": "pair-1-1-bare",
      "stages": {
        "tick": [
          1200,
          0.127
        ],
        "interpolate": [
          1201,
          0.001
        ],
        "prepare": [
          1201,
          0.892
        ],
        "encode": [
          1201,
          0.404
        ],
        "gpu shadows": [
          1201,
          6.598
        ],
        "gpu world": [
          1201,
          34.378
        ],
        "gpu composite": [
          1201,
          2.34
        ],
        "cpu frame": [
          1201,
          45.192
        ]
      },
      "settings": {
        "ticks": 1200,
        "resolution": "384x216",
        "adapter": "llvmpipe",
        "stabilize": "on",
        "seed": 0,
        "subframes": 1
      },
      "preflight": "poll: 1; time: 2026-11-17T14:11:30.036299+00:00; policy: reserved-2026-11-17; passed: True\nload (1/5/15): (1.7880859375, 2.56201171875, 2.880859375); fresh CPU busy: 2.74%; CPUs: 32\nBackground processes (ps lifetime CPU percentage):\n    PID COMMAND         %CPU\n1771196 ps               100\n1771149 python          11.2\n 338533 steamwebhelper   7.5\n1770212 claude           7.3\n1770398 claude           6.3\n1770465 claude           4.9\n 336734 Isolated Web Co  4.8\n2929120 t3code           4.7\n   1134 river            4.6\n   1087 syncthing        3.0\n 356019 Isolated Web Co  2.9\n 336082 zen-bin          2.7\n 344263 Discord          2.0\n2929083 t3code           1.8\n    792 openrgb          1.6\n",
      "dump_sha256": "c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea",
      "golden_sha256": "c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea"
    },
    {
      "name": "pair-1-2-full",
      "stages": {
        "tick": [
          1200,
          0.13
        ],
        "interpolate": [
          1201,
          0.002
        ],
        "prepare": [
          1201,
          1.413
        ],
        "encode": [
          1201,
          0.406
        ],
        "gpu shadows": [
          1201,
          7.106
        ],
        "gpu world": [
          1201,
          36.727
        ],
        "gpu composite": [
          1201,
          2.371
        ],
        "cpu frame": [
          1201,
          48.623
        ]
      },
      "settings": {
        "ticks": 1200,
        "resolution": "384x216",
        "adapter": "llvmpipe",
        "stabilize": "on",
        "seed": 0,
        "subframes": 1
      },
      "preflight": "poll: 1; time: 2026-11-17T14:12:28.741053+00:00; policy: reserved-2026-11-17; passed: True\nload (1/5/15): (3.8310546875, 2.865234375, 2.9580078125); fresh CPU busy: 0.53%; CPUs: 32\nBackground processes (ps lifetime CPU percentage):\n    PID COMMAND         %CPU\n 338533 steamwebhelper   7.5\n 336734 Isolated Web Co  4.8\n2929120 t3code           4.7\n   1134 river            4.6\n   1087 syncthing        3.0\n1770212 claude           2.9\n 356019 Isolated Web Co  2.9\n 336082 zen-bin          2.7\n1770398 claude           2.6\n1770465 claude           2.2\n 344263 Discord          2.0\n2929083 t3code           1.8\n    792 openrgb          1.6\n3191836 Isolated Web Co  1.4\n 338150 steam            1.2\n",
      "dump_sha256": "c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea",
      "golden_sha256": "c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea"
    },
    {
      "name": "pair-1-3-bare",
      "stages": {
        "tick": [
          1200,
          0.128
        ],
        "interpolate": [
          1201,
          0.002
        ],
        "prepare": [
          1201,
          0.898
        ],
        "encode": [
          1201,
          0.408
        ],
        "gpu shadows": [
          1201,
          6.65
        ],
        "gpu world": [
          1201,
          34.749
        ],
        "gpu composite": [
          1201,
          2.37
        ],
        "cpu frame": [
          1201,
          45.663
        ]
      },
      "settings": {
        "ticks": 1200,
        "resolution": "384x216",
        "adapter": "llvmpipe",
        "stabilize": "on",
        "seed": 0,
        "subframes": 1
      },
      "preflight": "poll: 1; time: 2026-11-17T14:13:31.551311+00:00; policy: reserved-2026-11-17; passed: True\nload (1/5/15): (3.80859375, 2.9697265625, 2.982421875); fresh CPU busy: 0.50%; CPUs: 32\nBackground processes (ps lifetime CPU percentage):\n    PID COMMAND         %CPU\n 338533 steamwebhelper   7.5\n 336734 Isolated Web Co  4.8\n2929120 t3code           4.7\n   1134 river            4.6\n   1087 syncthing        3.0\n 356019 Isolated Web Co  2.9\n 336082 zen-bin          2.7\n 344263 Discord          2.0\n1770212 claude           1.9\n2929083 t3code           1.8\n1770398 claude           1.8\n    792 openrgb          1.6\n3191836 Isolated Web Co  1.4\n1770465 claude           1.4\n 338150 steam            1.2\n",
      "dump_sha256": "c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea",
      "golden_sha256": "c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea"
    },
    {
      "name": "pair-1-4-full",
      "stages": {
        "tick": [
          1200,
          0.129
        ],
        "interpolate": [
          1201,
          0.001
        ],
        "prepare": [
          1201,
          1.442
        ],
        "encode": [
          1201,
          0.411
        ],
        "gpu shadows": [
          1201,
          7.168
        ],
        "gpu world": [
          1201,
          37.018
        ],
        "gpu composite": [
          1201,
          2.397
        ],
        "cpu frame": [
          1201,
          49.033
        ]
      },
      "settings": {
        "ticks": 1200,
        "resolution": "384x216",
        "adapter": "llvmpipe",
        "stabilize": "on",
        "seed": 0,
        "subframes": 1
      },
      "preflight": "poll: 1; time: 2026-11-17T14:14:30.832727+00:00; policy: reserved-2026-11-17; passed: True\nload (1/5/15): (3.66162109375, 3.1533203125, 3.04931640625); fresh CPU busy: 1.00%; CPUs: 32\nBackground processes (ps lifetime CPU percentage):\n    PID COMMAND         %CPU\n 338533 steamwebhelper   7.5\n 336734 Isolated Web Co  4.8\n2929120 t3code           4.7\n   1134 river            4.6\n   1087 syncthing        3.0\n 356019 Isolated Web Co  2.9\n 336082 zen-bin          2.7\n 344263 Discord          2.0\n2929083 t3code           1.8\n    792 openrgb          1.6\n3191836 Isolated Web Co  1.4\n1770212 claude           1.4\n1770398 claude           1.3\n 338150 steam            1.2\n 344121 Discord          1.1\n",
      "dump_sha256": "c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea",
      "golden_sha256": "c722f8c5492dbe0a839b8d35b8cc002309a08cdf1f825127dd3fed8d127620ea"
    },
    {
      "name": "pair-2-1-gallery",
      "stages": {
        "tick": [
          720,
          0.051
        ],
        "interpolate": [
          721,
          0.004
        ],
        "prepare": [
          721,
          0.611
        ],
        "encode": [
          721,
          0.358
        ],
        "gpu shadows": [
          721,
          17.689
        ],
        "gpu world": [
          721,
          15.757
        ],
        "gpu composite": [
          721,
          2.735
        ],
        "cpu frame": [
          721,
          37.493
        ]
      },
      "settings": {
        "ticks": 720,
        "resolution": "384x216",
        "adapter": "llvmpipe",
        "stabilize": "on",
        "seed": 0,
        "subframes": 1
      },
      "preflight": "poll: 1; time: 2026-11-17T14:15:34.160225+00:00; policy: reserved-2026-11-17; passed: True\nload (1/5/15): (3.48876953125, 3.18701171875, 3.0654296875); fresh CPU busy: 0.59%; CPUs: 32\nBackground processes (ps lifetime CPU percentage):\n    PID COMMAND         %CPU\n 338533 steamwebhelper   7.5\n 336734 Isolated Web Co  4.8\n2929120 t3code           4.7\n   1134 river            4.6\n   1087 syncthing        3.0\n 356019 Isolated Web Co  2.9\n 336082 zen-bin          2.7\n 344263 Discord          2.0\n2929083 t3code           1.8\n    792 openrgb          1.6\n3191836 Isolated Web Co  1.4\n 338150 steam            1.2\n1770212 claude           1.1\n 344121 Discord          1.1\n1770398 claude           1.1\n",
      "dump_sha256": "efb47ccd7be3f6d6fc6010492419558ff0d89e4a9ee67513c1ae750c54a20373",
      "golden_sha256": "efb47ccd7be3f6d6fc6010492419558ff0d89e4a9ee67513c1ae750c54a20373"
    },
    {
      "name": "pair-2-2-gallery",
      "stages": {
        "tick": [
          720,
          0.049
        ],
        "interpolate": [
          721,
          0.003
        ],
        "prepare": [
          721,
          0.605
        ],
        "encode": [
          721,
          0.355
        ],
        "gpu shadows": [
          721,
          17.746
        ],
        "gpu world": [
          721,
          15.834
        ],
        "gpu composite": [
          721,
          2.725
        ],
        "cpu frame": [
          721,
          37.601
        ]
      },
      "settings": {
        "ticks": 720,
        "resolution": "384x216",
        "adapter": "llvmpipe",
        "stabilize": "on",
        "seed": 0,
        "subframes": 1
      },
      "preflight": "poll: 1; time: 2026-11-17T14:16:05.587107+00:00; policy: reserved-2026-11-17; passed: True\nload (1/5/15): (5.77197265625, 3.7353515625, 3.25048828125); fresh CPU busy: 0.62%; CPUs: 32\nBackground processes (ps lifetime CPU percentage):\n    PID COMMAND         %CPU\n 338533 steamwebhelper   7.5\n 336734 Isolated Web Co  4.8\n2929120 t3code           4.7\n   1134 river            4.6\n   1087 syncthing        3.0\n 356019 Isolated Web Co  2.9\n 336082 zen-bin          2.7\n 344263 Discord          2.0\n2929083 t3code           1.8\n    792 openrgb          1.6\n3191836 Isolated Web Co  1.4\n1770212 claude           1.2\n 338150 steam            1.2\n 344121 Discord          1.1\n1770398 claude           1.0\n",
      "dump_sha256": "efb47ccd7be3f6d6fc6010492419558ff0d89e4a9ee67513c1ae750c54a20373",
      "golden_sha256": "efb47ccd7be3f6d6fc6010492419558ff0d89e4a9ee67513c1ae750c54a20373"
    },
    {
      "name": "pair-2-3-gallery",
      "stages": {
        "tick": [
          720,
          0.051
        ],
        "interpolate": [
          721,
          0.004
        ],
        "prepare": [
          721,
          0.609
        ],
        "encode": [
          721,
          0.351
        ],
        "gpu shadows": [
          721,
          17.755
        ],
        "gpu world": [
          721,
          15.835
        ],
        "gpu composite": [
          721,
          2.731
        ],
        "cpu frame": [
          721,
          37.622
        ]
      },
      "settings": {
        "ticks": 720,
        "resolution": "384x216",
        "adapter": "llvmpipe",
        "stabilize": "on",
        "seed": 0,
        "subframes": 1
      },
      "preflight": "poll: 1; time: 2026-11-17T14:16:37.077622+00:00; policy: reserved-2026-11-17; passed: True\nload (1/5/15): (5.51806640625, 3.87060546875, 3.31103515625); fresh CPU busy: 0.47%; CPUs: 32\nBackground processes (ps lifetime CPU percentage):\n    PID COMMAND         %CPU\n 338533 steamwebhelper   7.5\n 336734 Isolated Web Co  4.8\n2929120 t3code           4.7\n   1134 river            4.6\n   1087 syncthing        3.0\n 356019 Isolated Web Co  2.9\n 336082 zen-bin          2.7\n 344263 Discord          2.0\n2929083 t3code           1.8\n    792 openrgb          1.6\n3191836 Isolated Web Co  1.4\n 338150 steam            1.2\n1770212 claude           1.1\n 344121 Discord          1.1\n1770398 claude           0.9\n",
      "dump_sha256": "efb47ccd7be3f6d6fc6010492419558ff0d89e4a9ee67513c1ae750c54a20373",
      "golden_sha256": "efb47ccd7be3f6d6fc6010492419558ff0d89e4a9ee67513c1ae750c54a20373"
    },
    {
      "name": "pair-2-4-gallery",
      "stages": {
        "tick": [
          720,
          0.052
        ],
        "interpolate": [
          721,
          0.004
        ],
        "prepare": [
          721,
          0.607
        ],
        "encode": [
          721,
          0.359
        ],
        "gpu shadows": [
          721,
          17.83
        ],
        "gpu world": [
          721,
          15.872
        ],
        "gpu composite": [
          721,
          2.734
        ],
        "cpu frame": [
          721,
          37.744
        ]
      },
      "settings": {
        "ticks": 720,
        "resolution": "384x216",
        "adapter": "llvmpipe",
        "stabilize": "on",
        "seed": 0,
        "subframes": 1
      },
      "preflight": "poll: 1; time: 2026-11-17T14:17:08.591535+00:00; policy: reserved-2026-11-17; passed: True\nload (1/5/15): (4.69091796875, 3.84619140625, 3.32177734375); fresh CPU busy: 0.47%; CPUs: 32\nBackground processes (ps lifetime CPU percentage):\n    PID COMMAND         %CPU\n 338533 steamwebhelper   7.5\n 336734 Isolated Web Co  4.8\n2929120 t3code           4.7\n   1134 river            4.6\n   1087 syncthing        3.0\n 356019 Isolated Web Co  2.9\n 336082 zen-bin          2.7\n1775119 Web Content      2.2\n 344263 Discord          2.0\n2929083 t3code           1.8\n    792 openrgb          1.6\n3191836 Isolated Web Co  1.4\n 338150 steam            1.2\n 344121 Discord          1.1\n1770212 claude           1.1\n",
      "dump_sha256": "efb47ccd7be3f6d6fc6010492419558ff0d89e4a9ee67513c1ae750c54a20373",
      "golden_sha256": "efb47ccd7be3f6d6fc6010492419558ff0d89e4a9ee67513c1ae750c54a20373"
    }
  ]
}
```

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

## Continuous water bodies (WP-0128)

Measured 2026-11-20 on the Ryzen 9 5950X and RTX 4080 with NVIDIA
620.70.06. The release demo used `--adapter auto --profile --display
2560x1440`. Each fixed camera ran for 180 ticks. The moving island ran
the 1200-tick `island.input.ron` route. All entries are in milliseconds.
CPU frame totals exclude the timestamp readback wait and include the tick
and headless presentation preparation. GPU totals include offscreen
present. GPU water measures the water pass after the opaque scene copies.

| Camera or route | Canvas | CPU frame p95 | GPU frame p95 | CPU water p95 | GPU water p95 | GPU frame max after 1 s |
|---|---|---:|---:|---:|---:|---:|
| Bend, bank | 384×216 | 1.185 | 0.187 | 0.012 | 0.014 | 0.191 |
| Bend, above | 384×216 | 0.876 | 0.166 | 0.012 | 0.012 | 0.169 |
| Lake shore | 384×216 | 0.898 | 0.190 | 0.011 | 0.011 | 0.207 |
| Ocean horizon | 384×216 | 0.675 | 0.156 | 0.009 | 0.011 | 0.158 |
| Moving island | 384×216 | 2.805 | 0.233 | 0.009 | 0.013 | 0.253 |
| Bend, bank | 768×432 | 0.957 | 0.350 | 0.010 | 0.022 | 0.353 |
| Bend, above | 768×432 | 0.830 | 0.333 | 0.011 | 0.018 | 0.284 |
| Lake shore | 768×432 | 1.012 | 0.413 | 0.011 | 0.015 | 0.417 |
| Ocean horizon | 768×432 | 0.834 | 0.346 | 0.011 | 0.023 | 0.310 |
| Moving island | 768×432 | 2.949 | 0.439 | 0.010 | 0.027 | 0.470 |

All runs meet the provisional 4.0 ms CPU and 8.0 ms GPU p95 budgets.
The first frame includes synchronous terrain preparation in headless
mode. The moving island's CPU maximum was 72.112 ms at 1x and 76.318 ms
at 2x, with preparation peaking at 71.341 ms at 1x and 75.082 ms at 2x.
The moving island's preparation p95 was 2.026 ms at 1x and 2.219 ms at
2x, above the profiler's 0.5 ms preparation stage budget.

```sh
make -C games/demo water-profile
```

Raw reports are in `target/water/water-profile/<resolution>/<frame>/profile.txt`,
with `island` as the frame directory for the moving route.

## Lake underside and shallows (WP-0129)

The release demo ran the three fixed lake views for 180 ticks and the moving
island route for 1,200 ticks on the RTX 4080 with NVIDIA 620.70.06, presenting
offscreen at 2560×1440. All times are p95 in milliseconds.

| Camera or route | Canvas | CPU frame | GPU frame | GPU water |
|---|---|---:|---:|---:|
| Lake shore | 384×216 | 0.900 | 0.239 | 0.013 |
| Lake underside | 384×216 | 0.868 | 0.141 | 0.022 |
| Lakebed | 384×216 | 0.907 | 0.206 | 0.015 |
| Moving island | 384×216 | 2.974 | 0.286 | 0.015 |
| Lake shore | 768×432 | 0.932 | 0.513 | 0.018 |
| Lake underside | 768×432 | 0.921 | 0.240 | 0.046 |
| Lakebed | 768×432 | 1.024 | 0.432 | 0.027 |
| Moving island | 768×432 | 3.449 | 0.564 | 0.028 |

The runs meet the provisional 4.0 ms CPU and 8.0 ms GPU frame budgets. The
first frame includes synchronous terrain preparation. Matching driver
libraries from the local package cache were supplied via `WATER_RUNNER`.

```sh
make -C games/demo water-profile WATER_FRAMES='lake-shore lake-under lake-bed'
```

## Displaced water (WP-0130)

Measured 2026-11-20 on the Ryzen 9 5950X and RTX 4080, with NVIDIA
620.70.06 and 2560×1440 offscreen presentation. The fixed cameras ran
for 180 ticks each and the island tour for 1,200. Times are in milliseconds.
CPU frame times exclude timestamp readback. Water GPU time covers the draw
pass after the opaque scene copies.

| Camera or route | Canvas | p95 CPU frame | p95 GPU frame | p95 CPU water | p95 GPU water | Max GPU after 1 s |
|---|---:|---:|---:|---:|---:|---:|
| River bank | 384×216 | 0.880 | 0.237 | 0.012 | 0.043 | 0.232 |
| Lake shore | 384×216 | 0.762 | 0.190 | 0.009 | 0.027 | 0.204 |
| Ocean horizon | 384×216 | 0.874 | 0.200 | 0.009 | 0.030 | 0.209 |
| Moving island | 384×216 | 3.549 | 0.254 | 0.012 | 0.025 | 0.276 |
| River bank | 768×432 | 0.767 | 0.340 | 0.010 | 0.047 | 0.338 |
| Lake shore | 768×432 | 0.785 | 0.447 | 0.013 | 0.038 | 0.444 |
| Ocean horizon | 768×432 | 0.902 | 0.391 | 0.010 | 0.052 | 0.377 |
| Moving island | 768×432 | 2.439 | 0.437 | 0.010 | 0.050 | 0.468 |

All eight runs met SPEC 2's provisional 4.0 ms CPU and 8.0 ms GPU p95
budgets and 16.7 ms GPU maximum after the first second. Including warm-up,
the largest CPU frame was 68.183 ms at the 1x river bank. The first frame
includes synchronous terrain preparation. The river-bank water preparation
peaked at 4.184 ms at 1x while building the local ribbon mesh.

```sh
make -C games/demo water-profile WATER_FRAMES='bend-bank lake-shore ocean-horizon'
```

Raw reports are in `target/water/water-profile/<resolution>/<frame>/profile.txt`.

The matching 620.70.06 userspace libraries came from the local package cache
and were passed through `WATER_RUNNER`, as in WP-0129.

## River banks and filtered water (WP-0135)

Matched fixed-camera runs on the RTX 4080 with NVIDIA 620.73.04 used
180 ticks and offscreen presentation at 2560×1440. The before and after
reports are in `target/water-before/matched-profile/` and
`target/water/water-profile/`. Timing is p95 in milliseconds.

| View | Canvas | CPU frame before → after | GPU frame before → after | GPU water before → after |
|---|---|---:|---:|---:|
| River bank | 384×216 | 0.724 → 0.511 | 0.835 → 1.602 | 0.138 → 0.312 |
| River bank | 768×432 | 0.565 → 0.556 | 2.528 → 2.096 | 0.293 → 0.292 |
| Grazing lake | 384×216 | 0.719 → 0.563 | 0.945 → 1.265 | 0.138 → 0.213 |
| Grazing lake | 768×432 | 0.558 → 0.602 | 2.292 → 2.181 | 0.275 → 0.293 |
| Ocean from beach | 384×216 | 0.507 → 0.539 | 0.963 → 0.803 | 0.093 → 0.106 |
| Ocean from beach | 768×432 | 0.790 → 0.586 | 1.755 → 2.465 | 0.097 → 0.197 |
| Ocean horizon | 384×216 | 0.505 → 0.517 | 1.125 → 1.041 | 0.150 → 0.167 |
| Ocean horizon | 768×432 | 0.481 → 0.508 | 2.250 → 1.908 | 0.282 → 0.281 |

The largest measured water-pass increase was 0.174 ms at the 1x river
bank. The final runs stayed within the 4.0 ms CPU and 8.0 ms GPU p95
provisional frame budgets. The matched runs overlapped lavapipe golden
generation.

## Shore heights and calm water (WP-0136)

On 2026-11-20, paired release runs on the RTX 4080 with NVIDIA 620.73.04
used 180 ticks for the fixed views and the 1,200-tick script for the island
tour. They presented offscreen at 2560×1440 and overlapped lavapipe
golden generation. The figures are p95 milliseconds. CPU time excludes the
profiler's timestamp wait. The water pass includes the terrain height map.

| View | Canvas | CPU frame before → after | GPU frame before → after | GPU water before → after |
|---|---|---:|---:|---:|
| Bend channel | 384×216 | 0.654 → 0.579 | 0.959 → 1.333 | 0.184 → 0.287 |
| Bend channel | 768×432 | 0.675 → 0.688 | 2.052 → 1.837 | 0.339 → 0.328 |
| Lake shore | 384×216 | 0.584 → 0.674 | 1.241 → 1.063 | 0.223 → 0.193 |
| Lake shore | 768×432 | 0.765 → 0.853 | 2.842 → 2.816 | 0.359 → 0.334 |
| Ocean beach | 384×216 | 0.632 → 0.864 | 0.826 → 1.141 | 0.110 → 0.164 |
| Ocean beach | 768×432 | 0.800 → 0.815 | 2.454 → 2.477 | 0.193 → 0.213 |
| Island tour | 384×216 | 2.509 → 2.459 | 0.871 → 0.732 | 0.111 → 0.100 |
| Island tour | 768×432 | 1.999 → 1.839 | 1.901 → 0.644 | 0.138 → 0.097 |

The largest paired water-pass increase was 0.103 ms on the 1x bend.
All eight final runs met the provisional frame budgets. The largest
final GPU frame after the first second was 2.822 ms. Paired raw reports
are under `target/wp136-matched/{before,after}/`.

## Water from below (WP-0133)

Release runs on 2026-11-21 used the RTX 4080 with NVIDIA 620.73.04,
offscreen presentation at 2560×1440, and 180 ticks per water view. The
moving island used its 1,200-tick script. Lavapipe tests overlapped these
runs. CPU frame times exclude the timestamp wait. The water time is part
of the world pass and includes the local waterline map and shore map when
they are drawn. Times are in milliseconds.

| View | Canvas | CPU p95 | GPU p95 | World p95 | Water p95 | Composite and present p95 | Max GPU after 1 s |
|---|---|---:|---:|---:|---:|---:|---:|
| Lake, steep upward | 384×216 | 0.746 | 0.506 | 0.373 | 0.216 | 0.132 | 0.511 |
| Lake, steep upward | 768×432 | 0.666 | 0.908 | 0.717 | 0.457 | 0.191 | 0.975 |
| Lake, 30° upward | 384×216 | 1.361 | 3.815 | 2.839 | 1.654 | 0.346 | 2.351 |
| Lake, 30° upward | 768×432 | 1.171 | 5.758 | 4.943 | 2.971 | 0.449 | 0.702 |
| Lakebed | 384×216 | 0.586 | 2.359 | 2.064 | 1.554 | 0.291 | 1.710 |
| Lakebed | 768×432 | 0.595 | 3.080 | 2.672 | 1.774 | 0.408 | 3.141 |
| Grazing lake | 384×216 | 1.671 | 3.680 | 2.995 | 1.569 | 0.356 | 2.331 |
| Grazing lake | 768×432 | 1.244 | 5.941 | 5.211 | 2.670 | 0.479 | 0.957 |
| Calm lake waterline | 384×216 | 1.531 | 2.699 | 2.149 | 0.983 | 0.279 | 2.421 |
| Calm lake waterline | 768×432 | 1.265 | 5.610 | 4.788 | 1.977 | 0.535 | 0.779 |
| Grazing lake, bright lamp | 384×216 | 1.357 | 3.045 | 2.392 | 1.099 | 0.306 | 2.985 |
| Grazing lake, bright lamp | 768×432 | 1.284 | 6.733 | 5.700 | 2.355 | 0.623 | 0.794 |
| Calm lake crossing | 384×216 | 1.293 | 3.800 | 2.943 | 1.339 | 0.437 | 4.735 |
| Calm lake crossing | 768×432 | 1.310 | 5.229 | 4.412 | 1.818 | 0.570 | 5.975 |
| Ocean crossing | 384×216 | 0.758 | 1.829 | 1.400 | 0.428 | 0.323 | 2.025 |
| Ocean crossing | 768×432 | 0.604 | 2.794 | 2.329 | 0.673 | 0.423 | 3.512 |
| Island tour | 384×216 | 1.825 | 0.635 | 0.499 | 0.344 | 0.087 | 0.715 |
| Island tour | 768×432 | 2.034 | 0.836 | 0.689 | 0.457 | 0.119 | 2.182 |

All runs met the provisional CPU and GPU frame budgets. The largest GPU
frame was 9.245 ms including startup and 5.975 ms after the first
second. The 2x bright-lamp view recorded the highest GPU frame p95 at
6.733 ms, with a world-pass p95 of 5.700 ms including 2.355 ms in water.
The 2x oblique view registered the highest water-pass p95, 2.971 ms.
The water pass includes screen-space reflection and refraction, including
lateral recovery of foreground occlusions and footprint tests at the bank.

The p95 column includes the first 60 frames. When the maximum after
that interval is below the full-run p95, the slowest samples occurred
during that first second. These reports retain those samples in the p95
comparison against the budget.

Raw reports are in `target/water/water-profile/<resolution>/<frame>/profile.txt`.

## Chopped waterline and swimmer head (WP-0139)

Release capture on 2026-11-21 used the RTX 4080 with NVIDIA 620.73.04.
The fixed views ran for 180 ticks and the island used its 1,200-tick script.
All views presented offscreen at 2560×1440. CPU p95 excludes the timestamp
wait. Times are in milliseconds.

| View | Canvas | CPU p95 | GPU p95 | Water p95 | Max GPU |
|---|---|---:|---:|---:|---:|
| Chopped waterline | 384×216 | 1.878 | 0.463 | 0.162 | 0.513 |
| Chopped waterline | 768×432 | 1.785 | 0.809 | 0.255 | 0.852 |
| Swimmer head | 384×216 | 1.636 | 0.344 | 0.133 | 0.369 |
| Swimmer head | 768×432 | 1.849 | 0.549 | 0.234 | 0.588 |
| Island tour | 384×216 | 2.518 | 0.330 | 0.111 | 1.490 |
| Island tour | 768×432 | 3.012 | 0.547 | 0.142 | 0.721 |

All six runs met the provisional p95 CPU and GPU budgets. The first
2x island run overlapped lavapipe tests and recorded 8.198 ms CPU p95.
The repeat is in the table. Raw reports are in
`target/water/water-profile/<resolution>/<frame>/profile.txt`.

## Shallow lake and head contact (WP-0141)

Release profiles on 2026-11-21 used the RTX 4080 with NVIDIA 620.73.04.
Each view ran for 180 ticks with 2560×1440 offscreen presentation.
CPU p95 excludes the timestamp wait. Times are in milliseconds.

| View | Canvas | CPU p95 | GPU p95 | Water p95 | Max GPU |
|---|---|---:|---:|---:|---:|
| Default-chop phase sweep | 384×216 | 2.118 | 0.430 | 0.182 | 0.435 |
| Default-chop phase sweep | 768×432 | 2.084 | 0.606 | 0.254 | 0.879 |
| Head contact at 1 m | 384×216 | 2.105 | 0.372 | 0.143 | 0.388 |
| Head contact at 1 m | 768×432 | 1.932 | 0.581 | 0.254 | 0.792 |

All four views met the provisional p95 CPU and GPU budgets. The GPU
frame totals include the opaque pass split and terrain copy in the
upward head-contact views. Raw reports are in
`target/wp-0141-round2/profile/<resolution>/<frame>/profile.txt`.

## Underwater contact gating (WP-0144)

On 2026-11-22, the 1 m head-contact view ran for 180 ticks on the
RTX 4080 (NVIDIA 620.73.04) with 2560×1440 offscreen presentation.
Times are in milliseconds. CPU p95 excludes the timestamp wait.

| Canvas | CPU p95 | GPU p95 | Water p95 | Max GPU |
|---|---:|---:|---:|---:|
| 384×216 | 1.765 | 0.598 | 0.253 | 0.835 |
| 768×432 | 2.275 | 0.994 | 0.463 | 2.767 |

Both runs met the provisional 4 ms CPU and 8 ms GPU p95 budgets.
Reports are in `target/wp-0144-profile/<resolution>/profile.txt`.

## Snell's window beside a river bank (WP-0146)

On 2026-11-22, release profiles ran on the RTX 4080 with NVIDIA
620.73.04 and 2560×1440 offscreen presentation. The fixed-camera river
fixture ran for 180 ticks. CPU p95 excludes the timestamp wait.

| View | Canvas | CPU p95 (ms) | GPU p95 (ms) | Water p95 (ms) | Max GPU after 1 s (ms) |
|---|---|---:|---:|---:|---:|
| River, baseline | 384×216 | 1.281 | 0.430 | 0.241 | 0.437 |
| River, shallow sample | 384×216 | 1.259 | 0.453 | 0.291 | 0.485 |
| River, baseline repeat | 384×216 | 1.269 | 0.431 | 0.243 | 0.420 |
| River, baseline | 768×432 | 1.355 | 0.648 | 0.396 | 0.543 |
| River, shallow sample | 768×432 | 1.447 | 0.795 | 0.539 | 0.726 |
| River, baseline repeat | 768×432 | 1.293 | 0.636 | 0.383 | 0.556 |
| Moving island, shallow sample | 384×216 | 3.088 | 0.358 | 0.122 | 0.468 |
| Moving island, shallow sample | 768×432 | 3.069 | 0.611 | 0.155 | 0.726 |

All runs met the provisional frame budgets. The profiler flagged the
0.5 ms preparation stage target in every run, including both river
baselines. Reports are in `target/wp-0146/profile/`.

## Foliage sun caster coverage (WP-0147)

Release profiles on 2026-11-22 used the RTX 4080 with NVIDIA 620.73.04
and 2560×1440 offscreen presentation. The fixed
`river-foliage-shadow` view ran for 180 ticks. The moving island tour
used all 1,200 ticks in `island.input.ron`. CPU times exclude the wait
for GPU timestamps. Times are in milliseconds.

| View | Canvas | CPU p95 before → after | GPU p95 before → after | Shadow pass p95 before → after | GPU max after first second |
|---|---|---:|---:|---:|---:|
| River foliage | 384×216 | 1.010 → 1.016 | 0.207 → 0.178 | 0.002 → 0.002 | 0.196 |
| River foliage | 768×432 | 1.043 → 1.034 | 0.356 → 0.361 | 0.001 → 0.001 | 0.331 |
| Island tour | 384×216 | 2.821 → 3.164 | 0.354 → 0.430 | 0.072 → 0.202 | 0.604 |
| Island tour | 768×432 | 2.899 → 3.246 | 0.584 → 0.630 | 0.073 → 0.203 | 0.818 |

All four runs met the provisional 4 ms CPU and 8 ms GPU p95 budgets.
The island tour draws foliage into more cascades as their snapped
volumes move. The fixed fixture reuses the static shadow layers after
its first frame. The renderer keeps the caster batches for each snapped
volume and skips uploading their transforms while its static layer is
cached. Raw profiles are under `target/wp-0147` in `before/profile`
for the island baseline, `before-wide/profile` for the fixture baseline
and `verified/profile` for the updated release build.

## Foliage sun caster follow-ups (WP-0148)

Paired release runs on 2026-11-22 replayed all 1,200 ticks of
`island.input.ron` on the RTX 4080 with NVIDIA 620.73.04 and 2560×1440
offscreen presentation. Each pair ran the 0.152.0 renderer first. The
desktop and software verification workload were active. CPU time
excludes the wait for GPU timestamps. All times are p95 in ms.

| Canvas | CPU frame before → after | CPU prepare before → after | GPU frame before → after | GPU shadows before → after |
|---|---:|---:|---:|---:|
| 384×216 | 2.456 → 1.416 | 1.995 → 0.970 | 0.632 → 0.529 | 0.259 → 0.145 |
| 768×432 | 2.503 → 1.544 | 2.025 → 1.035 | 1.639 → 0.817 | 0.301 → 0.146 |

A fixed-view test adds a nonempty column in range of the 300 m
cascade and sees one geometry rebuild, with the three finer cascades
reused. While the eye stays in a snapped cell, a change to plant fade
reuses the selected meshes, transforms and signatures for proxies whose
fade is constant in that cell. The raw paired profiles are under
`target/wp-0148/tour-fixed-fades`.
