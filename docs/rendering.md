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

### Ray Reconstruction in the ground renderer

The [lab build instructions](../games/lab/README.md#dlss-ray-reconstruction) cover the optional `dlss` feature. The default build needs no NVIDIA SDK. See the [SDK license](https://github.com/NVIDIA/DLSS/blob/v310.9.1/LICENSE.txt) and [dlss_wgpu packaging instructions](https://github.com/bevyengine/dlss_wgpu#distributing-your-app) before distributing a build with NVIDIA libraries.

Create the surface with `Driver::instance` and open it with `Driver::open` so the Vulkan instance and device use matching extensions. `Gpu::new` still accepts a caller's ordinary wgpu instance. `Gpu::supports_ray_reconstruction` reports device support. `Renderer::reconstructs_rays` reports actual use by this view.

Ray Reconstruction consumes jittered HDR light before tone mapping. Its [guides](../crates/oxel-ground-render/shaders/dlss.wgsl) describe the opaque surface. They include motion, world normals, roughness, diffuse and specular albedo and the first reflected hit distance. Both albedos come from the material alone, with the clear coat and the metal share in the low bits beside the roughness. The mirror pass stores that distance in the unused alpha channel of its scratch image. A second colour input captures the scene before water, windows and particles. These layers are composed at render resolution. The separate opaque colour helps the denoiser distinguish a window reflection from the surface behind the window.

The native history and spatial filter are disabled while the [NVIDIA denoiser](../crates/oxel-ground-render/src/dlss.rs) is active. Each render pixel then traces an indirect ray of its own, whatever `picture/half-resolution bounce` says. NVIDIA's guide asks for noise without any correlation between pixels or pictures: a ray shared by neighbours, a pattern over the screen or a blur ahead of the denoiser comes out as a grid or as flashing.

During reconstruction, `Renderer::draw` submits the incoming encoder and NVIDIA's commands together. It leaves a new encoder for the remaining passes, including the HUD. Submit that encoder normally. A camera cut resets sampling and history. Resizing or choosing a different mode replaces the per-view context. The [vendored wrapper](../vendor/dlss_wgpu) waits for its work through wgpu then, so other threads may go on submitting.
