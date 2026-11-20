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
those bodies in play, replay and headless, including after load. An empty
set clears all water geometry and submersion. `None` uses terrain water
and any bodies registered directly with the renderer. Games rebuild the
snapshot from their loaded simulation and resident chunks.

`WaterScene` holds the simulation `Water` plus `looks`, a table indexed by
body order. Missing entries use `WaterLook::default()`: linear scattering
colour [0.004, 0.018, 0.028], absorption per metre [0.48, 0.095, 0.045],
foam contact depth 0.3 m and strength 0.8. Override those fields to give
each body its own optics. These values never affect simulation queries.

Place an authored river with `River::new(points, speed)`, where the
`RiverPoint`s give the surface elevation and half-width in downstream order.
`River::straight(from, to, half_width, speed)` creates a straight course.
The course rounds joins with tangent-continuous quadratic curves, eases
widths and clamps uphill control heights. The renderer and simulation
share the ribbon triangles. Queries interpolate height and horizontal
current within the triangles. Ribbon UVs measure arc length from the start
and signed metres across the course, so flow moves along the bends.

`WorldField` supplies the generated river ribbons and lake draw domains
independently of resident simulation chunks or the terrain's LOD. A lake's
domain extends under its banks. Opaque, interpolated terrain clips the
visible shoreline. The simulation keeps resident pool rectangles, and
solid terrain prevents swimmers from reaching the parts under the banks.
A single sea plane starts at the coast and extends to 1000 km. The coast
and horizon share geometry, shading and the same world-space texel lattice.

Use `WorldField::with_water_looks(sea, lake, river)` to set the generated
palette at every distance. A custom terrain wrapper should forward
`TerrainField::water_geometry` and `sea_look` from the wrapped field.
Custom fields can provide flat water through their sampled fallback.
`Renderer::set_water` also accepts authored rivers and rectangular or
simple concave polygon pools.

Waves change normals only. Their coordinates advect by current times simulation
seconds (`Frame::sample_tick / 60`). Foam covers contact depths
below 0.3 m and is shaded as a white diffuse layer (albedo 0.75) under sky
irradiance and the shadowed direct sun. Its texel-snapped texture stays at
55–100% of the contact band strength at close range, with smoothly blended
irregular half-metre cells. The modulation fades as the footprint grows.
Caustics project the bottom point toward the sun, add focused sunlight below
5 m and respect terrain shadows in the surface pass. This projection is folded
into transmission rather than an additional fullscreen pass. The underwater
composite also adds shallow caustic contrast to opaque surfaces.

Camera depth comes from the shared ribbon, the authored pools, or the terrain
water and ground surfaces. Underwater, air fog is replaced
by wavelength-dependent extinction and fog starting at zero, with 95% visibility
distance closing from 30 to 15 m. Ambient and direct light attenuate with depth.
The surface is two-sided; below it, directions outside the 48.6 degree critical
angle reflect the lower scene, leaving Snell's window toward the sky. The
approximation reads preserved opaque colour for reflected directions inside
the canvas with an opaque hit. The remaining directions use body scattering.

Procedural effects use world-aligned texel centres with whole distance-based
levels and footprint filtering. The four-metre wave and caustic period divides
terrain patch origins. The foam hash wraps every 32,768 m. Eye phase is reduced
in f64 before conversion, preserving detail far from the origin. No temporal
history or simulation feedback is involved.

The renderer test fixtures cover a lake with a shallow shelf, a sloped river,
an ocean coast and a submerged view. Their lavapipe goldens are in
`crates/oxel-render/tests/golden/water-*.png`:

```sh
cargo test -p oxel-render --test water -- --nocapture
```

The demo fixes six cameras at a wide bend from the bank and above, a lake
shore, the ocean horizon, a lake surface from below and a view across the
lakebed. The 384×216 and 768×432 lavapipe goldens are in
`games/demo/tests/golden/water-*.png`. The capture target uses the RTX 4080
and saves both the internal canvas and the 2560×1440 display image under
`target/water/water-captures/<resolution>/<frame>/`.
At both scales, the shoreline probe compares foam-enabled and foam-disabled
frames and allows up to three consecutive missing canvas texels. It measured
zero over 288 columns at 1x and 576 columns at 2x on the bend and lake banks.
The probe also compares local foam contrast with the old checker pattern.
The underside frame bounds pixel noise inside Snell's window and checks the
colour where reflected rays leave the canvas.

```sh
cargo test -p oxel-demo --test terrain continuous_water_frames_match_goldens
make -C games/demo water-captures
make -C games/demo water-profile
```

The depth test measures RGB at 0.5, 2 and 8 m; the rotation test holds simulation
time fixed and measures the standard 600-frame slow and 300-frame medium yaw
paths, including re-anchors. See `docs/stability.md` for measured values.
