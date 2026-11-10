---
id: WP-0040
title: Build terrain patches off the render thread
milestone: M3
lane: world
status: todo
depends_on: [WP-0037]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, SPEC.md, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
Build terrain mesh patches asynchronously on worker threads so that streaming new LOD levels or moving through the world never hitches the render thread, while preserving bit-identical deterministic headless screenshots.

## Context
- WP-0037 ("Draw generated terrain to the horizon with blended scanned materials") implemented terrain LODs by sampling an immutable `TerrainField` at each level, but generated patch meshes synchronously on the render thread. When entering new chunks or switching LOD bands, this caused a 64 to 125 ms hitch on the render thread.
- The orchestrator approved sampling the field directly instead of waiting on render-only chunk streaming. SPEC 5.5 (around line 205) must be updated to describe this: terrain mesh generation queries the immutable `TerrainField` (or `Arc<World>`) rather than routing through render-only chunks in `Chunks`.
- Concurrency follows SPEC rules: no external scheduler or runtime; use standard `std::thread` worker threads and `std::sync::mpsc` channels.
- When a fine patch is requested, a worker thread generates the mesh (positions, normals, material blend weights, indices). Until the fine patch is ready and uploaded to the GPU, the renderer draws the coarser parent LOD patch (already resident), preventing visual holes and eliminating frame stalls.
- Frame budget: Fast flight over the world before and after must be measured and recorded in `docs/performance.md`: record p95 frame time and worst-case frame hitch (target: worst frame <= 16.7 ms on dev machine, no multi-frame stall).
- Determinism in headless mode: Headless runner (`oxel-demo headless`) rendering offscreen must remain deterministic. In headless mode, the runner waits for all in-flight terrain patches for the required view before capturing the frame, ensuring byte-identical screenshot goldens across runs.

## Deliverables
- Asynchronous terrain patch mesh generation on worker threads (`std::thread`, `std::sync::mpsc`).
- Fallback coarse-patch rendering while fine patches build in background.
- Update to `SPEC.md` section 5.5 explaining `TerrainField` sampling and worker thread mesh generation.
- Benchmark measurements in `docs/performance.md` (fast flight p95 and worst frame).
- Headless synchronization mode for deterministic captures and goldens.

## Steps
- [ ] Update SPEC 5.5 to describe sampling `TerrainField` and off-thread patch generation.
- [ ] Implement worker thread pool and channels for terrain patch mesh construction.
- [ ] Implement hierarchical LOD fallback rendering (draw coarse ancestor patch until fine child is ready).
- [ ] Implement headless synchronization barrier so captures wait for pending patches.
- [ ] Measure flight benchmark p95 and worst frame before and after; record in `docs/performance.md`.

## Acceptance criteria
1. During a fast camera flight over terrain, no frame blocks on patch generation; the worst-case frame time is under 20 ms on the dev machine (down from 125 ms).
2. Until a fine patch is uploaded, its enclosing coarser LOD patch is rendered; no visual holes or missing geometry occur.
3. Headless tests with terrain render byte-identical screenshots across multiple runs.
4. SPEC.md 5.5 is updated to reflect `TerrainField` sampling and off-thread patch building.
5. `docs/performance.md` records p95 and worst-case frame times before and after.
6. Dumps are unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-terrain
cargo test -p oxel-demo
```

## Out of scope
- Foliage generation and rendering (WP-0041).
- Water surface rendering (WP-0042).

## Progress log

## Review

## Try it

## Handoff
