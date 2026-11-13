# Water rendering

Water draws after opaque terrain, models and foliage and before the viewmodel.
The pass preserves HDR direct light, ambient light, normals and ray distance, then uses
their depth difference for Beer-Lambert transmission (extinction per metre:
red 0.48, green 0.095, blue 0.045). Refraction offsets point samples by the
procedural surface normal, rejecting samples in front of the water. Deep water
converges on blue-green scattering. Schlick Fresnel uses F0 0.02, sky-view
radiance and the sun glint with roughness 0.08.

Games on `oxel-app` set `Snapshot::water` to `Some(Arc<WaterScene>)`, sharing
the same value until resident water or its looks change. Both runners draw
that exact set in play, replay and headless, including after load. An empty
set clears water, including sampled surfaces, the sea apron and sampled
submersion; `None` keeps the original fallback described below. Games rebuild
the snapshot from their loaded simulation and resident chunks.

`WaterScene` holds the simulation `Water` plus `looks`, a table indexed by
body order. Missing entries use `WaterLook::default()`: linear scattering
colour [0.004, 0.018, 0.028], absorption per metre [0.48, 0.095, 0.045],
foam contact depth 0.3 m and strength 0.8. Override those fields to give
each body its own optics. These values never affect simulation queries.

For direct rendering, `Renderer::set_water(Water)` accepts the simulation bodies. Rectangular and
simple concave polygon pools are triangulated; rivers are sloped ribbons whose
horizontal current is the centreline direction times `River::speed`. Supplying
bodies replaces sampled terrain water in patches intersecting each body's bounds
rounded out to 64 m columns; other sampled patches and the distant sea apron remain.
With no explicit bodies, terrain water continues to use the sampled surface.
Sampled terrain has no current channel; use `set_water` for flowing rivers.

Waves change normals only. Their coordinates advect by current times simulation
seconds (`Frame::sample_tick / 60`), never wall time. Foam covers contact depths
below 0.3 m and is shaded as a white diffuse layer (albedo 0.75) under sky
irradiance and the shadowed direct sun, so surf is as bright as the sand beside
it. Caustics project the bottom point toward the sun, add focused
sunlight below 5 m and respect terrain shadows in the surface pass. This
projection is folded into transmission rather than an additional fullscreen
pass. The underwater composite also adds shallow caustic contrast.

Camera depth comes from the same `Water` query as swimming, or from the terrain
field when no explicit body covers the camera. Underwater, air fog is replaced
by wavelength-dependent extinction and fog starting at zero, with 95% visibility
distance closing from 30 to 15 m. Ambient and direct light attenuate with depth.
The surface is two-sided; below it, directions outside the 48.6 degree critical
angle reflect the lower scene, leaving Snell's window toward the sky. Reflection
of the lower scene is an approximation using the preserved opaque colour; it
does not trace offscreen geometry.

Procedural effects use world-aligned texel centres with whole distance-based
levels and footprint filtering. Their four-metre period divides terrain patch
origins. Eye phase is reduced in f64 before conversion, preserving detail far
from the origin. No temporal history or simulation feedback is involved.

The renderer test fixtures cover a lake with a shallow shelf, a sloped river,
an ocean coast and a submerged view. Their lavapipe goldens are in
`crates/oxel-render/tests/golden/water-*.png`:

```sh
cargo test -p oxel-render --test water -- --nocapture
```

The depth test measures RGB at 0.5, 2 and 8 m; the rotation test holds simulation
time fixed and measures the standard 600-frame slow and 300-frame medium yaw
paths, including re-anchors. See `docs/stability.md` for measured values.
