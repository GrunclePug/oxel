# oxel-path

This diffuse reference shares a renderer’s acceleration structures. It reads
the current opaque depth, world normal and linear albedo, then writes linear
RGB to the loaded HDR image. The renderer still draws the sky, glass, water
and final display curve. There is no history or denoising.

## In the lab

Enable **drawing / ray traced light** and set **picture / bounce samples**
to 1. Both default to off. Use 256 only for a still reference. The samples
share the exact same pose, surface buffers and exposure. For example, use
this replay event with a headless capture on a ray-query adapter.

```json
[{"tick":0,"set":{"drawing/ray traced light":true,"picture/bounce samples":1}},
 {"tick":24,"set":{"picture/bounce samples":256}}]
```

A sample follows one diffuse direction. At a hit it checks visibility
toward the sun and sky. Sky radiance is uniform above the horizon.
The lab keeps direct lighting, including shadows through leaves. It replaces
the nearby ambient contribution, fading back to normal lighting at distance.
The bounce omits glossy reflections, local lights and participating media.

## In another renderer

Build the TLAS after deforming meshes, before drawing. Give each instance
a material key. Supply the material lookup and mask functions documented
on `Bounce::new`. A material table can describe a hit outside the view.
Use `Lighting::Diffuse` for direct and indirect light, or `Lighting::Indirect`
to add just the indirect term. In the second mode normal.w holds the share
to add, including material and air transmission. The wall test covers both. Lab surfaces use grid vertex
colours and the visible G-buffer, with neutral grey for hidden actors.

Keep one pass per view and submit before writing the next view uniform.
Drop the pass when disabled. Recreate it if a bound resource is replaced.
Use `Budget` for independent dirty patches. Keep deferred patches dirty
and use raster lighting until all are present. The lab also has one bounded
group of 226 patches changing detail together. Deforming actors update in
the current draw outside this ground budget.
