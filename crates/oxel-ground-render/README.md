# oxel-ground-render

`wgpu` renderer for `oxel-ground`'s ground, water, sky, airborne matter, and application-owned actors, with replaceable WGSL visual styles.

## What it computes

- **Light and sky**: Clear-sky and spherical-planet Rayleigh, aerosol, and ozone scattering (Henyey-Greenstein phase, Schueler's fit to Chapman's function), overcast attenuation (Kasten & Czeplak 1980), octahedral diffuse irradiance moments, and optional moving sky tables, and clouds as volumes that a thread lets live (`oxel_ground::sky::billows`), lit through several turns of the light (Wrenninge et al. 2013). Rain hangs below them in shafts (Marshall and Palmer 1948), with a bow across from the sun (Descartes 1637).
- **Opaque surfaces**: Reversed-Z rendering (`NEAR = 0.01` m to `FAR = 8192` m), 4-sample opaque coverage resolve or optional 1-sample G-buffer (motion, depth, world normal, albedo/roughness), 4-cascade shadow maps, optional baked SH2 ambient-occluder volumes, isotropic GGX / height-correlated Smith BRDF with pre-integrated VNDF reflectance LUT and Schlick Fresnel, scanned ground with relief/imprint parallax, blended by height, and AgX tone mapping.
- **Water and underwater**: Snell refraction and Fresnel reflection, screen-space reflection march, Young-Laplace meniscus, wakes, swells, churned foam, Beer-Lambert and two-stream Kubelka-Munk absorption/backscattering (Pope & Fry 1997, Morel 1974, Kirk 1984, Babin et al. 2003, Petzold), refractive sun caustics, underwater silt/bubble clouds, and split-lens above/below water compositing.
- **Airborne matter, weather, flames, and globe**: Froxel volumetric haze with multi-scattering approximation; instanced clods, crumbs, and thrown water sheets/drops/veils (Marshall-Palmer / Villermaux drop distributions, Culick sheet retraction); precipitation streaks and flakes (frame-rate invariant from 15 to 240 steps/s, with flow interpolation tested from 30 to 250 Hz); raymarched jets (`Flame`); and cube-sphere planet patches (`Globe`, `Skin`).

## Starting points

- `Gpu`: requests a high-performance `wgpu` adapter/device and reads back textures (`Gpu::new`, `Gpu::screenshot`, `Gpu::read_pixels`).
- `Renderer`: owns pipelines, shadow maps, and targets (`Renderer::new`, `Renderer::draw`, `Renderer::set_style`, `Renderer::set_sun`, `Renderer::follow`, `Renderer::targets`).
- `Scene` and `Settings`: per-frame inputs (mesh, particles, imprints, foam, swell, wakes, churns, flames, globe, lens, quality, debug views, and G-buffer toggle).
- `Picture`: numbers of the picture that a player can turn, in `Settings`. Shaders read them by name as `frame.picture.finish_contrast`. Among them is how far the ground keeps real depth.
- `picture/upscale` defaults to `off` (four coverage samples). `calm` accumulates full-size pictures. `ultra quality`, `quality`, `balanced` and `performance` draw at 77, 67, 59 and 50 percent per side. Choose it per game, world or scene. Supply the output-size lens. The renderer selects a single-sample motion pass, sets jitter and reconstructs before tone mapping through [oxel-path](../oxel-path). Debug views stay at native resolution. At the waterline, the underwater portion of a split view has no separate motion field and is composited without temporal history.
- `Style`: ten replaceable WGSL shader hooks, optional square power-of-two texture layers, and `tuning` parameters; start from `Style::natural()`.
- `Actors`: trait for custom scene objects sharing the same light and shadows, with built-in `Solids` and `Crowd`.
- `camera::Orbit` and `camera::Lens`: local-frame camera, reversed-Z projection, and terrain ray intersection.

## Running tests and examples

```sh
cargo test -p oxel-ground-render
cargo run --release -p oxel-ground-render --example island -- island.png
cargo run --release -p oxel-ground-render --example prints -- target/captures/prints
```

GPU tests in `tests/draw.rs`, `tests/crowd.rs`, and `src/haze/` draw with the fastest driver they find and fail without one. Mesa's lavapipe will do. Those about rays end early on a driver that cannot trace them.

With `OXEL_SHADERS=crates/oxel-ground-render/shaders` the renderer reads the shaders of its styles from that folder at the start, so that a change shows without a build.

## Dependencies and data

Requires `oxel-ground` (mesh, vertices, particles, imprints, foam, swell, precipitation, sky) and `oxel-hydro` (`bubble` geometry/oscillation helpers); `oxel_ground::divide` is a dev-dependency for `tests/draw.rs`. `assets/ground` holds six scans of real ground (gravel, sand, loam, mud, rock, asphalt; CC0, 13 MB, sources in `ATTRIBUTION.md`), which take 200 MB on the graphics card. They hold colour over their mean colour, so `MINERALS` alone says how bright ground is. `tools/ground/scans.py` makes them. All lookup tables (reflectance LUT, 3D gradient noise, daylight and irradiance tables) are generated.

## Limits

- Requires a `wgpu` adapter supporting `max_sampled_textures_per_shader_stage >= 27` (Vulkan, Metal, Direct3D 12, above base WebGPU's 16) and `max_color_attachment_bytes_per_sample >= 40`. Ray queries require 29 sampled textures and 10 storage buffers per stage for the leaf, grass and deferred mirror maps. When that limit is unavailable the renderer uses shadow maps.
- `Meter` requires `Features::TIMESTAMP_QUERY`; deep-print early-Z optimization uses `Features::SHADER_EARLY_DEPTH_TEST` when available.
- Volumetric haze froxels cover 0.8 m to 140 m from the eye. Clouds come from a repeating box of 12.8 km with 100 m cells. The direct view draws them at half resolution per axis. The globe from afar has none.
- Water and gloss share a 1536 × 1536 map of the upper sky. It uses the direct cloud march with a fixed sample phase. A rolling update covers the whole map in 0.2 s. A cubic spline gives magnified clouds a continuous slope. Camera and wind motion shift the lookup between updates using a single cloud height. Rough surfaces sample wider filtered levels. Each material adds its own sun glint.
- Water can reflect and refract objects visible in the opaque picture. Reflections beyond it use the sky. When the refracted ray loses sight of the bed, the renderer shades a sample of the bed there. A cut through a tank shows the water in section. A spill shows an accelerating, aerated sheet on the surface mesh.
- Fixed per-frame slot caps: 4 `WAKES`, 2 `CHURNS`, 5 `OCCLUDERS`; `Crowd` allows up to 256 coats and 4 detail levels per shape.
