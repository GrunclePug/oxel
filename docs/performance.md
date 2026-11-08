# Performance: M1 against the frame budget

SPEC section 2 budgets 7.0 ms of a 16.7 ms frame on the development machine: an AMD Ryzen 9 5950X with an NVIDIA GeForce RTX 4080 on the proprietary driver (615.78.08). These numbers come from one run of `make profile`. It replays the demo's tour (600 ticks, `games/demo/tests/scripts/tour.input.ron`) headless with `--profile`, which times each CPU stage and reads GPU timestamps between passes. It also presents every frame to an offscreen 2560x1440 target. All times are in milliseconds, and repeated runs vary by a few hundredths.

| Stage | Budget | Mean | p95 | Max |
|-------|--------|------|-----|-----|
| Simulation tick, with its snapshot extract | 2.0 | 0.019 | 0.041 | 0.081 |
| Interpolate snapshots | 0.5 (with extract) | 0.001 | 0.001 | 0.041 |
| Stabilize, place lights, cull, choose LODs | 0.5 | 0.011 | 0.015 | 0.146 |
| Write buffers, encode, submit | 1.0 | 0.180 | 0.307 | 1.748 |
| GPU: shadow maps | 1.0 | 0.055 | 0.082 | 0.116 |
| GPU: world pass | 1.5 | 0.014 | 0.015 | 0.028 |
| GPU: palette, fog and present at 2560x1440 | 0.5 | 0.020 | 0.023 | 0.052 |
| **CPU per frame, everything** | | 0.535 | 1.444 | 2.465 |

Every stage is within budget at the 95th percentile, and every one but encoding at its maximum.
* **The encode maximum (1.7 ms):** a rare spike over its budget. In this run 99% of frames encoded in under 0.42 ms.
* **CPU per frame:** this row includes the profiler's own wait for the GPU timestamps. The CPU stages themselves add up to about 0.2 ms a frame on average.
* **Shadow maps:** cached for static lights, but the player's body is a moving caster. So every map in reach of the player redraws each tick, which is the largest GPU cost here and still under 0.12 ms.

## What profiling found

During M1 the first profile of a game scene had one stage far over budget. A tick took 6 to 9 ms while the player was wedged between a wall and a lathed prop, because the character controller is expensive against triangle-mesh colliders. Non-box parts now collide as their convex hulls (SPEC 5.9), and the same squeeze costs under 1 ms.

## Not measured here

* **The windowed present on the RTX 4080.** The offscreen present above runs the same pass at the same size. Only the swapchain itself is left out, and `oxel-demo play --profile profile.txt` measures it on any machine.
* **The CI runner.** SPEC 2 allows 40 ms a frame on a 4-vCPU runner with lavapipe. It hasn't been measured yet.

Budgets are checked by hand at the end of each milestone; CI doesn't gate on timings.
