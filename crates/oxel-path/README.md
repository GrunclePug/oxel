# oxel-path

Trace direct diffuse light and one bounce into a linear HDR image. The
renderer supplies the ray scene, materials and motion for the same draw.

## In the lab

**Drawing / ray traced light** defaults to off. On a ray-query adapter it
enables the scene, one live sample, reuse and filtering together. The lab
keeps diagnostic overrides available to replays. For a frozen reference
after 24 live draws, use

```json
[{"tick":0,"set":{"drawing/ray traced light":true}},
 {"tick":24,"set":{"picture/bounce samples":256}}]
```

Higher sample counts integrate one pose independently, without the cache,
filter or history. They enumerate the local lights. Set **picture / reuse
bounce** to false for a raw sample or **picture / filter bounce** to false
for the smaller history. Zero samples selects the older ray shadows alone.

The natural material reserves the diffuse part of near, opaque receivers.
Nearby paint, glass and wet ground trace one reflection before the usual
sky fallback. Leaves, skin and distant surfaces keep their own shading.
When a diffuse ray hits a leaf, the leaf can reflect light from its near
side or transmit light from its far side. Both the live and reference
integrators sample one side in proportion to its luminance and weight the
result by the reciprocal probability. The leaf's paint, transmission
ratio and tint come from the same coat and controls used to draw it.
Reflection and transmission together cannot exceed one in any channel.
The lab measures how much light falls on a level surface
and four upright walls from the same sky you see in reflections. A cloud
can hide the solar disc while still lighting the ground and water. Local
lights include both vehicle beams and flame clusters, with the same
positions, intensities, spread and range as the forward shader.
Visibility stops at a local source. Rays can receive light from the water
chart. Rays pass through glass. Mirror rays run in a deferred compute pass
over visible opaque pixels (with single-ray raster fallback only on
transparent panes and 4x MSAA actor coverage), testing leaves against
the finest cutout page. Reflections include terrain behind the eye and
a selection of distant trees. These extra trees use their coarsest
geometry with bark colour and leaf cutouts. They have a separate upload
budget and stay out of shadow and diffuse rays. Grass colours a reflected
ground hit up to eight metres from the eye using the topmost blades in
the current shadow list. This misses blades seen edge-on or against the
sky. Diffuse rays skip grass.

## How the samples travel

The solar disc, sky and local emitters have separate sampling domains.
The live pass rechecks the visible lamps selected by reprojected and
neighbouring reservoirs. It draws a fresh lamp from the remaining sources
in proportion to incident luminance. The next reservoir selects among these
contributions after visibility, without double counting a shared lamp. Uniform
disc and cosine hemisphere parameters travel with the same reservoirs.
A rotating writer stores one record per 4×4 group. Every receiver tests
visibility in the current scene. Mixed visibility on the solar disc raises the budget from two rays to
eight on the next draw. Within sixteen radii of an
emitter the shader tests each local source separately to resolve nearby
blockers. Direct light bypasses the diffuse filter.

A cosine-weighted continuation checks sun, sky and local sources at a hit.
A world-space cache averages sun and sky over up to four observations.
It keys cells by position, scale and normal. The previous table is immutable.
One writer claims a slot per draw. A collision, origin change, missed draw
or old stamp falls back to fresh light. Local lights are evaluated at their
new positions. See [NOTICE](NOTICE) for the Bevy Solari sources.

The filter works on incident radiance before albedo, with luminance moments
and three wavelet scales after [Schied et al. (2017)](https://doi.org/10.1145/3105762.3105770).
On stationary, unjittered surfaces one observation per 4×4 group repeats
the previous path to detect changing illumination, following
[Schied et al. (2018)](https://momentsingraphics.de/HPG2018.html).
At narrow actor seams it resolves mixed coverage from four raster samples
within one pixel. If the actor fills the pixel and the mean depth is within
the front panel's 0.2% tolerance of the centre, the centre keeps its traced
lighting. This includes shallow folds between triangles. Partly covered
silhouettes retain the tighter planar test. Elsewhere rays start on the
shaded side of a local plane.

## In another renderer

Build the TLAS after deformation, before drawing. Give each instance a
material key. Supply the lookup and mask functions documented on
`Bounce::new`. Use `Lighting::Diffuse` for a standalone sun and sky
reference, or `Lighting::Indirect` to add just the indirect term.
`Bounce::guided` adds mesh materials and coverage. A negative normal.w
encodes a solid actor with share `-1 - normal.w`. With filtering off, one
pixel per 2×2 tile stores radiance each frame. The writer rotates.

For the full mode call `Bounce::combined` and update `illuminate` before
recording each frame. Supply unattenuated sunlight in `View::direct` and
mean cloud transmission for bounced sunlight in `Sources::clear`. Supply
at most eight emitters. The shader uses the absolute half-float bits of
the guide's w component as follows, reserving zero for sky.

```text
1024 + ((actor - 1) << 11) + (sun << 6) + share
```

Actor slots are 1–15. Use different slots for adjacent moving actors where
possible. Sun is local attenuation in 0–31. Share is material and air
transmission in 0–63. Negate the resulting float for four-sample coverage.
Reserve positive slot 11 for ground. Only in that slot of a combined
draw, write `(16 * min(127, floor(128 * roughness)) + round(15 * open)) / 2048`
to albedo alpha, where `open` is the visible fraction of sky in a hollow,
and encode solar attenuation `sun` (including porous backscatter up to 3)
in the five solar bits as `sqrt(sun / 3)`. This keeps roughness within 1/128
for the filter. Both paths apply the opening to diffuse indirect light alone,
after spatial filtering if used. Optional `Sources::sky_scale`, `sky_along`,
`sky_up` and `sky_across` give the hemispherical dipole of the sky relative
to `View::diffuse / pi`. A zero scale selects a uniform sky.
A material shader may also define `fn ground_underside(hit: RayIntersection) -> bool`
(checking `!hit.front_face` on coarse ground triangles) so rays starting in a relief
hollow or deep print below the coarse mesh step past its underside without
self-shadowing or skipping closer actors.
Raw draws carry world normals in xyz. For `Bounce::filtered` without
direct light, w keeps the simpler signed `actor + share / 2` convention,
where share is a fraction.

For filtered draws check `Filter::fits` and supply a spare RGBA16F texture
with render and sampling usage. Write octahedral normal in xy and the
previous vertex's reverse depth in z of `Filter::geometry()`. Zero depth
means unknown. Motion is current minus previous position in unjittered
output pixels including deformation. Call `frame` with the previous camera,
jitter in render pixels and ratio of render to output sizes. Use no previous
camera on a cut. Call `forget` after a skipped draw.

Record `frame` in `Filter::begin` with the existing colour target loaded.
Draw the stages in order. The normal target serves as scratch until the
last stage restores world normals and previous depth. The spare target
is available again afterwards. Two histories of 12 bytes per pixel, one
private image, two 16-byte reservoirs per 4×4 group and two 2 MiB cache
tables total 123.53 MiB at 2560×1440.

Keep one pass per view. Submit before writing the next view uniform.
Drop the pass when disabled and recreate it when bound resources change.
Use `Budget` for independent dirty patches and `Builds` for actor meshes.
Keep deferred edits dirty. Use raster lighting until the scene is complete.

## Reflections and water

The last reconstruction pass uses a 5×5 footprint at seven-pixel
intervals on opaque actors. Depth relative to the panel plane, actor
identity, roughness, normal and estimated noise bound each contribution.
The wider result stays out of history. Each 4×4 tile stratifies the
continuation directions even when motion cuts that history short.

The optional chart for `Bounce::combined` is a sampled 2D texture array.
Layer zero covers the near field and layer one covers a wider square.
Red holds surface height in metres relative to `Sources::pools[0][3]`.
Negative alpha marks dry ground. The two `pools` entries give the XZ
corner, reciprocal extent and height datum in the frame of the ray scene.
Set both extents to zero without water. Update the chart before shading,
including any displacement, and recreate the pass if its view changes.
The shader estimates a normal from wet neighbours. Descending rays test
the chart before the nearest solid and mix reflected sky with the light
from the bed. The bed material should include underwater absorption.

For mirrors the lab also draws two coarser charts of standing water.
Rays cross their cells in order out to the nearest solid or the end of the
reflection. The depth of water over the bed sets the strength of thin
films. A submerged object can show through the water without changing
that depth. The distant charts omit waves and can miss features smaller
than a cell (5 m on the inner chart and 25 m on the outer chart).

A renderer can use `RAY_MATERIAL` to decode the same triangle records,
`RAY_COVERAGE` to test the leaf pages and `RAY_WATER` for the same water
intersection in its deferred or glossy mirror shader. All operate on the
current draw and require no additional history.
