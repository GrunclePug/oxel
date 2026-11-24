# Ray tracing

The plan for oxel's ray-traced lighting tier, approved on 2026-11-23 after
seven rounds of review, and the measurements of its spike (step 1). The tier is optional: the raster
lighting of SPEC 7.5 to 7.8 stays the default and the shipping path for GPUs
without ray queries.

## Scope

An additive **RT tier** over today's raster lighting, which stays the shipping path for GPUs without ray query. In the RT tier: ray-traced sun/moon shadows near the eye, and ray-traced ambient occlusion. Cut to later plans: point-light ray shadows, indirect light (probe grid), reflections and water, alpha-tested card traversal, compute skinning.

## Rules that hold throughout

- **Tier is an explicit setting**, `Raster` (default, and the default headless) or `Rt`. Nothing switches on by detection alone. Forcing `Rt` where it's unavailable fails loudly at startup. The game may offer `Rt` as a player setting when the device supports it (a later barrow decision). The tier is passed into `Gpu::open` (which creates the device before `Renderer::new` sees `RenderConfig`), defaulting to `Raster`; `Renderer::new` rejects an `Rt` config on a `Raster` device.
- **Goldens:** the existing raster goldens are never re-rendered by this work; the raster tier stays bit-identical (any shared change, such as the depth prepass, is RT-tier only). Only a new forced-RT fixture is pinned.
- **Device:** `unsafe { wgpu::ExperimentalFeatures::enabled() }` lives in a tiny crate of its own (own lint table, `// SAFETY:` comment, documented in the project's instructions and SPEC); every other crate keeps `forbid`. Only in the `Rt` tier the device requests `EXPERIMENTAL_RAY_QUERY` with `Limits::using_acceleration_structure_values(adapter limits)`, requiring at least 2 acceleration structures per shader stage; if the adapter can't, `Rt` is unavailable.
- **wgpu 30 facts:** no refit, so BLASes and TLASes always rebuild, all builds batched in one call per frame; BLAS inputs carry `BLAS_INPUT`; static BLASes are compacted asynchronously (`ALLOW_COMPACTION`, `Blas::prepare_compaction_async`, poll, then `Queue::compact_blas`).
- **Coordinates:** the static TLAS is anchored to a coarsely snapped `f64` origin; shaders get `eye - tlas_origin` in `f32`. Moving the origin is a signature change.
- **Budgets (SPEC):** 4 ms CPU and 8 ms GPU at p95, 16.7 ms GPU maximum after warm-up, at 2x canvas with stabilizer margins, measured as the whole frame (cascades still drawn, prepass, rays, builds).

## Steps

**1. Spike and go/no-go gate.** The device crate and RT tier switch; one static TLAS over compacted model BLASes; a debug view of hit distance; the forced-RT fixture. Measure and record: per-pixel query counts and full-frame cost on the 4080 at 1x and 2x (with the depth prepass, streaming, and moving-body rebuilds); one combined TLAS rebuilt every frame versus static plus dynamic TLASes (two traversals per ray); the look of fixed-pattern banding (sun-disk sets of 8 and 12, AO of 16) on the GPU at 1x and 2x; a low-angle sun and moon, a terrain streaming handoff, overlapping near and far casters across the cutoff plane, and self-intersection on curved bodies, concave corners and parallax surfaces; lavapipe time for the fixture; whether CI's Ubuntu 24.04 lavapipe executes ray query. The forced-RT fixture must run in CI: if that Mesa can't, CI gets a newer Mesa; skipping it in CI is the owner's call, not a default. Go only within the budgets above with acceptable banding.

**2. Ray-traced sun and moon shadows (RT tier).**
- **Depth prepass, RT tier only:** depth and cutout coverage in one pass, then shading with `Equal` depth and `@early_depth_test(force)` (as foliage already does), so each pixel is shaded and traced once. Both passes share each mesh kind's vertex entry point (clip position `@invariant`), so `Equal` holds for every mesh kind.
- **Sampling:** every eligible receiver traces the full fixed world-frame sun-disk pattern (size chosen in the spike); no centre-ray trigger.
- **Radius and handoff:** RT shadows only for receivers within the unmorphed level-0 terrain ring (about 60 m, `MORPH_START * 32 m`). Over a band at the edge, the RT term blends smoothly into the cascade term by the same 2D eye distance `terrain_morph` uses (a continuous weight, no dither, so no seam pixels to crawl); beyond it, cascades only.
- **[v4] Traced caster volume and far casters:** the TLAS holds the casters that intersect the caster volume: the ring swept a fixed reach up-light, widened to enclose every biased disk ray of the sun or moon up to its cutoff plane (the same conservative envelope used for caster selection, cap checks and terrain coverage), (the volume the spike sizes), at the levels below. Shadows from casters beyond it come from the cascades: the RT term is multiplied by a far-caster cascade term, the existing cascade filter with blockers nearer along the light than the traced reach ignored, so no caster is counted twice. The reach defines one cutoff plane per receiver, perpendicular to the light at the reach from the receiver: each disk ray's `t_max` is computed to that plane from its own biased origin and direction, and the far-caster filter uses the same plane in both its blocker search and its visibility filter, overlapping the traced range by the cascade bias (a sliver counted twice is harmless; a gap would leak a line). The cascade keeps the depth nearest the light, so a traced near caster never hides a far one; the spike tests overlapping near and far casters.
- **[v6] No gaps, and caps that ease:** a caster enters the TLAS the frame it is first drawn by the camera or the shadow pass, or first intersects the caster volume (built uncompacted in that frame's batch, compacted later), and terrain is traced as the patches drawn (parents while children stream), so drawn casters are never missing. Caps never cut inside the traced volume and no caster, body or otherwise, is ever dropped: the ring's target radius is the largest whose caster volume stays under a soft threshold below the caps, taken from the scene (not from what the current ring holds, so it can't hunt), and the radius eases toward it over a fixed number of ticks, the handoff band moving with it. Caps are checked on the CPU before builds are submitted; only a hard cap exceeded within a tick shrinks the ring at once, and if no radius fits, that frame uses full cascades and SSAO. Either is logged, the spike records how often, and step 2's gate includes such a frame.
- **[v7] Terrain reach:** terrain is selected out to its `view_distance`, so the ring plus the reach is clamped inside it; a receiver whose rays could cross terrain beyond the selection before the cutoff plane uses the full cascade term.
- **Receivers that stay on cascades:** water and wet beds (`SUN_WATER`, `SUN_BED`), and foliage cards (they sit inside their own opaque proxies). The viewmodel traces nothing: as today, it takes no sun shadows and no AO (SPEC 7.7).
- **Casters:** models at the level they're drawn, or off camera by the eye-distance level rule the renderer already applies without frustum culling (never by cascade), so turning the camera can't flip a level; terrain as the patches the renderer actually draws (its `select_available` selection, parents included while children stream; part of the static signature), taken with its quadrant masks before camera culling and intersected with the caster volume, so turning the camera never removes an off-screen caster; quads only, no skirts; foliage as the existing opaque proxies; bodies from the posed vertices of the level they're drawn at, or, off camera and in first person (`SHADOW_ONLY`), of the same eye-distance level, with cutout parts (hair, lashes) left out, rebuilt when their pose signature or level changes, like every caster within the ring (above). A static TLAS rebuilt on signature change plus a dynamic one for bodies and moving props, or one combined TLAS, per the spike. Caps on instances, resident bytes and build scratch.
- **[v4] Origin:** `P_c` is texel-snapped and may be parallax-shifted, and the stored normal is the smooth vertex normal, so the offset uses the flat triangle normal (from the position derivatives) and is bounded by the texel's size and the material's parallax depth, with a matching ray `t_min`; tested in the spike as listed.

**3. Ray-traced ambient occlusion (RT tier).** Traced in the RT tier's shading pass (once per pixel after the prepass), at `P_c` with step 2's origin rule (derivatives from the unsnapped position before any `discard`): a fixed world-frame 16-ray pattern of about 1 m. The result goes as a scalar to an RT-tier-only target, and `composite.wgsl`, where SSAO runs today, uses it in place of SSAO. Only where the traced volume covers the whole 1 m neighbourhood: within the ring less 1 m, blending into SSAO over the same band as the shadows, and SSAO wherever coverage is incomplete. Foliage cards stay on SSAO, through a new foliage bit in the mask texture written in the RT tier only (the raster tier's mask is unchanged).

**Gates for steps 2 and 3, each separately:** crawl and shimmer parity with the raster tier on turns, re-anchors and translation (SPEC 8.4), including across the handoff band; the budgets above; same-driver repeatability; cross-driver tolerance written into SPEC 8. Step 2's gate also looks at third-person body shadows with hair left out of the casters (today's cascades cast hair as solid), so her shadow doesn't read bald.

**4. Finish:** pin the forced-RT fixture; SPEC 7.5, 7.8 and 8 describe the RT tier.

## Spike results

`oxel rt-spike --assets games/demo/assets scene/village` (crates/oxel-tool/src/rt_spike.rs) opens an `Rt` device and traces a scene: the scene's models, and with `--world R --trees N --bodies K` a synthetic open world around them (level-0 terrain patches to R metres, N tree proxies, K bodies at full detail whose bottom levels are rebuilt every frame). Static bottom levels are compacted. Bodies go into the one top level, rebuilt every frame, or with `--split` into a second top level of their own. Per pixel it traces a camera ray, then from the hit, about the hit triangle's own normal (read from one shared geometry store), 8 sun-disk shadow rays and 16 one-metre AO rays, all fixed patterns. It writes `rt-spike.png` and `rt-spike.txt`.

Measured on 2026-11-23 at the 2x canvas with margins (940x528), unless noted:

| Measure | RTX 4080 (NVIDIA 620.73) | lavapipe (Mesa 26.3.1), 1x (470x264) |
|---|---|---|
| Ray queries through wgpu 30, compaction | work | work |
| Acceleration structures per stage | 524288 | 126952 |
| Village alone (7 models, 4264 triangles): trace, 7.6M rays | 0.41 ms | (not run) |
| Open world (160 m of terrain, 205k triangles; 3000 trees; 3108 static instances): static bottom levels, once | 10 ms | 937 ms |
| Static top level rebuild (a signature change) | 0.25 ms CPU, 0.63 ms with GPU | 103 ms |
| Per frame, one top level rebuilt, 8 bodies (20648 triangles each) rebuilt | 0.24 ms CPU, 0.51 ms GPU | 67 ms GPU |
| Per frame, bodies in a second top level | 0.07 ms CPU, 0.40 ms GPU | (not run) |
| 32 bodies: one top level / second top level | 0.39 / 0.21 ms CPU, 1.09 / 1.15 ms GPU | (not run) |
| Trace, 8.1M rays (16 a pixel): one top level / two | 0.59 / 0.69 ms | 45 ms (2.0M rays) |
| Trace with the sun at 5 degrees, two top levels | 0.72 ms | (not run) |
| Top-level rebuild, CPU, village copies (1k / 10k / 40k instances) | 0.06 / 0.53 / 2.1 ms | |

CI's runner (Ubuntu 24.04, `mesa-vulkan-drivers` 25.2.8, LLVM 20) exposes `VK_KHR_ray_query` and `VK_KHR_acceleration_structure` on lavapipe, checked in an Ubuntu 24.04 container; CI itself doesn't run (the repository's Actions are off), so the forced-RT fixture runs in the local nightly suite.

**Gate: go.** The whole traced cost of a frame, bodies' rebuilds and the trace together, is about 1.1 to 1.8 ms of GPU and under 0.4 ms of CPU at 2x, well inside the 8 ms GPU and 4 ms CPU budgets; on lavapipe a frame of the open world costs about 110 ms, so a forced-RT fixture of a few frames is cheap. **One top level, rebuilt every frame,** is the choice: it traces about 15% faster than two (each ray traverses one structure), and rebuilding all 3108 static instances costs a quarter of a millisecond of CPU; a second top level is kept in reserve for scenes whose instance counts make the rebuild expensive (the CPU cost grows about 0.05 ms per thousand instances). Fixed patterns read as smooth gradients in the debug images, without grain.

Left for step 2, which needs the renderer: banding judged on real shading at 1x and 2x, self-intersection from texel-snapped and parallax-shifted origins, a streaming handoff, and posed (rather than resting) bodies, whose rebuild costs the same.
