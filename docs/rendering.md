# Rendering

A game extracts a [snapshot](../crates/oxel-core/src/snapshot.rs) of its visible state. The renderer interpolates between ticks and draws models, lights, terrain, water and UI. Position the camera and objects in `f64` world coordinates. Subtract the camera position before converting positions to `f32` for the GPU.

## Pixel stability

The default canvas is 384 × 216. As the camera turns, the [stabilizer](../crates/oxel-render/src/stabilize.rs) holds the projection steady and the [present pass](../crates/oxel-render/src/shaders/present.wgsl) samples the canvas from the current view. Once the turn exceeds the anchor's limits, the renderer chooses another orientation.

Compare the same camera motion with and without stabilization. For each visible point on static geometry, [the comparison](../crates/oxel-render/src/crawl.rs) finds its position in the previous frame. Crawl counts pixels whose colour changed at that position. Shimmer counts pixels whose colour matches none of the four surrounding pixels in the previous frame.

```sh
make crawl
make crawl-tour
```

## Lighting and water

The [world pass](../crates/oxel-render/src/shaders/world.wgsl) shades surfaces with point lights, sunlight and sky light. The [composite pass](../crates/oxel-render/src/shaders/composite.wgsl) applies occlusion, fog and tone mapping. Keep the Rust buffer layouts and WGSL declarations in sync. Compile-time checks pin each host structure's size and field offsets.

Use `make look` to compare scanned and procedural materials, or `make -C games/demo water-captures` for fixed water views. The [demo options](demo.md#configuration) include debug modes for reflections, absorption, shadows and waves.

## Ray tracing

Raster lighting is the default. On an adapter that supports ray queries, pass `--tier rt` to the demo. Nearby casters use the [ray-traced scene](../crates/oxel-render/src/rt.rs). Cascaded shadows cover more distant geometry. The renderer reduces the traced area to fit the adapter's limits.

The [experimental opt-in](../crates/oxel-experimental/src/lib.rs) isolates the workspace's single unsafe call. Check wgpu's feature and limit requirements when upgrading. Use the raster tier for software-rendered reference images.
