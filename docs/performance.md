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

## What profiling found

During M1 the first profile of a game scene had one stage far over budget. A tick took 6 to 9 ms while the player was wedged between a wall and a lathed prop, because the character controller is expensive against triangle-mesh colliders. Non-box parts now collide as their convex hulls (SPEC 5.9), and the same squeeze costs under 1 ms.

During M3 the physically based look took the lavapipe tour over its budget, almost all of it in shadow maps redrawn whole for one moving body. Per-face caching with posed body slices (above) brought it back to about 30 ms.

## Not measured here

* **The windowed present on the RTX 4080.** The offscreen present above runs the same pass at the same size. Only the swapchain itself is left out, and `oxel-demo play --profile profile.txt` measures it on any machine.
* **The CI runner.** SPEC 2 allows 40 ms a frame on a 4-vCPU runner with lavapipe. It hasn't been measured yet.

Budgets are checked by hand at the end of each milestone; CI doesn't gate on timings.
