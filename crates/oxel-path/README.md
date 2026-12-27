# oxel-path

Trace one diffuse bounce into the renderer’s linear HDR image. The renderer
owns the acceleration structures, primary lighting, sky, glass and water.

## In the lab

Enable **drawing / ray traced light** and set **picture / bounce samples**
to 1. Both default to off. The live path filters incident light before
multiplying by albedo. Turn **picture / filter bounce** off for the smaller
history or **picture / reuse bounce** off to see the raw sample. Higher
sample counts always integrate a single frozen pose
without reuse. For example, use this replay with a headless capture on a
ray-query adapter.

```json
[{"tick":0,"set":{"drawing/ray traced light":true,"picture/bounce samples":1}},
 {"tick":24,"set":{"picture/bounce samples":256}}]
```

A sample follows one cosine-weighted direction. At a hit it checks the
sun and the sky, including holes in leaf textures. Sky radiance is uniform
above the horizon. The bounce replaces the near diffuse ambient term.
It omits glossy reflections, local lights and participating media.

At a narrow seam in an opaque actor, one centre sample can see through
a crack that none of the four raster samples see. Resolve mixed coverage
from those samples at the same pixel. Elsewhere start the ray on the
shaded side of a local plane, avoiding depth discontinuities.

## In another renderer

Build the TLAS after deforming meshes, before drawing. Give each instance
a material key. Supply the lookup and mask functions documented on
`Bounce::new`. Use `Lighting::Diffuse` for direct and indirect light, or
`Lighting::Indirect` to add just the indirect term. In the latter mode
normal.w holds the share to add, including material and air transmission.

`Bounce::guided` adds packed mesh materials and coverage. A negative
normal.w encodes a solid actor with share `-1 - normal.w`. When supplied,
motion must be current minus previous position in unjittered output pixels
from consecutive draws, including deformation. Call `frame` with the
previous camera, jitter in render pixels and the render to output ratio.
Use no previous camera on a cut, and call `forget` after a skipped draw.

With filtering off, one pixel per 2×2 tile stores incident radiance each
frame. The writer
rotates. Reuse up to seven previous samples and four neighbouring means
where depth, normal, albedo and roughness agree. Neighbours never feed
back into history. See NOTICE for the parts inspired by Bevy Solari.

For filtered reuse, check `Filter::fits` before creating `Bounce::filtered`.
Supply motion and a spare RGBA16F render target with texture binding.
Write `Filter::geometry()` in place of the opaque normal. Store octahedral
world normal in xy, reverse depth of the previous vertex in z (zero if
unknown), and actor slot 1–15 plus half the retained light share in w.
Negate w for actors with coverage, and write zero for sky. Assign different
slots to adjacent moving actors where possible.

Record `Bounce::frame` with one sample in `Filter::begin`. It restores
the normal target with last depth in w. Draw `Filter::stages` in order,
one pass each, loading the existing colour on the last pass. Skip all
of this when disabled. Two full histories and two temporary images use
48 bytes per render pixel. The spare target is available again afterwards.

The filter uses luminance moments and a three-scale wavelet transform
after [Schied et al. (2017)](https://doi.org/10.1145/3105762.3105770).
On stationary, unjittered surfaces, one observation per 4×4 group repeats
the previous random sequence to detect changing light, following
[Schied et al. (2018)](https://momentsingraphics.de/HPG2018.html).

Keep one pass per view and submit before writing the next view uniform.
Drop the pass when disabled. Recreate it on a change to bound resources.
Use `Budget` for independent dirty patches and `Builds` for actor meshes.
Keep deferred edits dirty. Use raster lighting until the whole scene is
ready, with transforms from the current draw.
