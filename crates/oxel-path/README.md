# oxel-path

Trace one diffuse bounce into the renderer’s linear HDR image. The renderer
owns the acceleration structures, primary lighting, sky, glass and water.

## In the lab

Enable **drawing / ray traced light** and set **picture / bounce samples**
to 1. Both default to off. Turn **picture / reuse bounce** off to see the
raw sample. Higher sample counts always integrate a single frozen pose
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

One pixel per 2×2 tile stores incident radiance each frame. The writer
rotates. Reuse up to seven previous samples and four neighbouring means
where depth, normal, albedo and roughness agree. Neighbours never feed
back into history. See NOTICE for the parts inspired by Bevy Solari.

Keep one pass per view and submit before writing the next view uniform.
Drop the pass when disabled. Recreate it on a change to bound resources.
Use `Budget` for independent dirty patches and `Builds` for actor meshes.
Keep deferred edits dirty. Use raster lighting until the whole scene is
ready, with transforms from the current draw.
