---
id: WP-0138
title: Explain and fix the RTX 4080 profile's first-second gap, so budgets use steady frames
milestone: M5
lane: water
status: todo
depends_on: [WP-0139]
builder: code-hard
reviewer: review
owns: [crates/oxel-app/**, crates/oxel-render/**, games/demo/Makefile, games/demo/tools/**, docs/performance.md, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
GPU frame times from `--profile` on the RTX 4080 describe steady play, and the gap between a run's p95 and its frames after the first second is explained. SPEC 2's provisional budget can then be confirmed on trustworthy numbers.

## Context
- **What WP-0133's review found (W5):** the 2x underwater lamp scene reports "GPU frame after first second: max 0.794 ms" against a whole-run p95 of 6.733 ms. The same scene at 1x stays near 3 ms throughout (max after the first second 2.985 ms). So 2x steady frames came out cheaper than 1x, which can't be the shader.
  - **Suspects:**
    - GPU clocks ramping up during the first second;
    - pipeline or shader compilation in early frames;
    - how timestamps are written, resolved or read, for example a stale or partial query or a missing pass;
    - the frame count of short runs (the water profiles run 180 ticks).
- **Read first:**
  - SPEC 2 (the provisional budget: 4.0 ms CPU and 8.0 ms GPU at p95 at 2x, presenting at 2560x1440, with no frame over 16.7 ms after the first second);
  - `crates/oxel-app/src/profile.rs`;
  - `docs/performance.md`, the WP-0128 to WP-0133 water timing sections;
  - `make -C games/demo water-profile`.
- **Policy.** Measure on the development machine's RTX 4080 with nothing else using the GPU. If another WP is measuring at the same time, wait for it. Lavapipe timings are not budget evidence.

## Deliverables
- The cause of the gap, shown by measurement, for example with:
  - clocks pinned or warmed;
  - pipelines pre-built;
  - per-pass timestamps checked against wall time;
  - longer runs.
- A profiler fix, if the timestamps are wrong.
- A documented warm-up rule, if the cause is warm-up, so budget numbers use steady frames. For example: a warm-up period excluded from p95, with the first-second maximum still reported separately.
- The water and island profiles re-measured at 1x and 2x under the corrected method, recorded in `docs/performance.md`.
- SPEC 2's measurement wording updated if the method changes. The budget values stay as they are: the owner confirms them.

## Steps
- [ ] Reproduce the gap on the 2x lamp scene and one other, and isolate the cause.
- [ ] Fix the profiler or the method, re-measure, and record the results.
- [ ] Run format, lint and workspace tests.

## Acceptance criteria
1. The cause of the first-second gap is named and shown by measurement.
2. Reported p95 and maxima for steady frames agree with each other and scale plausibly from 1x to 2x, on the water frames and the island tour.
3. `docs/performance.md` holds the re-measured table, and SPEC 2 describes the method.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- Changing the budget values.
- Optimising shaders.

## Progress log

## Review

## Try it

## Handoff
