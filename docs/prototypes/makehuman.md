# Prototype: detail levels and shading on a female MakeHuman body

A female body from MakeHuman (MPFB2) at four detail levels, each rendered alone with flat and with smooth normals, headless through the real pipeline: 320x180 canvas, 4 toon bands, the demo palette, distance fog, one shadowed point light over a floor. Every tile uses the same scene, light and camera; only the mesh changes. Regenerate with `make proto-body`.

## Sheets

![flat](makehuman/sheet_flat.png)

![smooth](makehuman/sheet_smooth.png)

Columns: full, 12k, 6k, 3k triangles. Rows: front at 2 m, front at 8 m, third-person camera (boom 3 m, pivot 1.6 m, pitch -15 degrees, from behind). Each canvas is shown at 2x; every tile is labelled with level, shading and view.

![closeup](makehuman/closeup.png)

The front view at 2 m, the centre 80x180 canvas pixels at 4x, flat and smooth side by side for each level.

## The body

`prototypes/makehuman/make_body.py` builds it with MPFB2's `HumanService.create_human` in its rest pose (A-pose), bakes the macro targets, deletes the helper geometry, scales it to exactly 1.8 m with the feet at 0, exports OBJ (Y up, facing +Z), then exports three copies through Blender's Decimate (collapse) at ratios 12000, 6000 and 3000 over the full count. Slider values:

| Macro | Value |
|-------|-------|
| gender | 0.0 (female) |
| age | 0.5 |
| muscle | 0.5 |
| weight | 0.5 |
| proportions | 0.5 |
| height | 0.5 |
| cupsize | 0.5 |
| firmness | 0.5 |
| race | asian 0.33, caucasian 0.33, african 0.33 |

| Level | Triangles | Vertices | Height |
|-------|-----------|----------|--------|
| Full | 26,756 | 13,380 | 1.800 m |
| 12k | 12,000 | 6,002 | 1.800 m |
| 6k | 6,000 | 3,002 | 1.799 m |
| 3k | 3,000 | 1,502 | 1.800 m |

Shading: flat gives each triangle its face normal; smooth gives each vertex the angle-weighted average of the unit normals of the faces around it (computed in the example's OBJ loader; the world shader interpolates and renormalises). One skin colour (the palette's `skin_2`), no textures.

## Frame times

lavapipe (llvmpipe, LLVM 23.1.4, Mesa 26.2.6), median of 20 frames after 3 warm-up frames, render plus readback of the whole frame (floor and shadow included), in ms. F is flat, S smooth.

| View | Full F | Full S | 12k F | 12k S | 6k F | 6k S | 3k F | 3k S |
|------|--------|--------|-------|-------|------|------|------|------|
| front 2 m | 7.84 | 7.88 | 3.91 | 3.95 | 2.80 | 3.12 | 1.98 | 1.98 |
| front 8 m | 9.79 | 9.48 | 4.90 | 4.93 | 2.82 | 2.95 | 1.91 | 1.93 |
| third person | 8.22 | 7.90 | 4.53 | 4.35 | 2.87 | 2.76 | 1.94 | 1.83 |

Cost scales with triangle count, about 0.25 ms per thousand triangles on top of about 1.3 ms, whatever the size on screen; shading makes no difference (the same vertex count either way). The table is from one run; `makehuman/times.txt` holds the run committed beside it, `make proto-body` rewrites it, and runs vary by up to about 2 ms.

## Observations

* At 2 m (about 140 px tall) every level reads as the same woman: head, breasts, waist, hips, knees and hands. 12k is hard to tell from full; 6k loses some of the knee and collarbone modelling; 3k keeps the silhouette but the torso and legs turn into a few large flat bands.
* Flat shading speckles the top band with the palette's warm highlight on the shoulders, chest and face at every level, and breaks the legs into many small band patches. Smooth shading removes almost all of that: the bands become a few large, clean shapes following the form, and the faint highlight stays only on the lit shoulder.
* Smooth shading also hides decimation: 6k smooth looks closer to full flat than 12k flat does, and 3k smooth reads as a softer, simpler body rather than a faceted one. Smooth keeps more of the full mesh's form than flat at the same count.
* At 8 m (about 35 px) the levels and shadings are nearly indistinguishable; the limbs are one or two pixels wide.
* From the third-person camera the back is in shade, one or two tones; level and shading barely show.

## Licences

* MPFB2 base mesh and macro targets (the only assets used): CC0.
* The demo palette: the demo's own asset, proprietary under the repository's `LICENSE`.
* No clothes, hair, skins, eye materials or rigs.
