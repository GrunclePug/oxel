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

## What profiling found

During M1 the first profile of a game scene had one stage far over budget. A tick took 6 to 9 ms while the player was wedged between a wall and a lathed prop, because the character controller is expensive against triangle-mesh colliders. Non-box parts now collide as their convex hulls (SPEC 5.9), and the same squeeze costs under 1 ms.

During M3 the physically based look took the lavapipe tour over its budget, almost all of it in shadow maps redrawn whole for one moving body. Per-face caching with posed body slices (above) brought it back to about 30 ms.

## Not measured here

* **The windowed present on the RTX 4080.** The offscreen present above runs the same pass at the same size. Only the swapchain itself is left out, and `oxel-demo play --profile profile.txt` measures it on any machine.
* **The CI runner.** SPEC 2 allows 40 ms a frame on a 4-vCPU runner with lavapipe. It hasn't been measured yet.

Budgets are checked by hand at the end of each milestone; CI doesn't gate on timings.
