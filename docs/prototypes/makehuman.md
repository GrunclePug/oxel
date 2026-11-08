# Prototype: a MakeHuman body in the pixel pipeline

A side-by-side look at a smooth human body from MakeHuman (MPFB2) against the demo's box figure, rendered headless through the real pipeline: 320x180 canvas, 4 toon bands, the demo palette, distance fog, one shadowed point light over a floor. Regenerate with `make proto-body`.

## Sheet

![sheet](makehuman/sheet.png)

Left to right in the front views: full body, reduced body, box figure. The third-person view looks from behind, so it is mirrored: box figure, reduced body, full body. Rows: front at 2 m and 4 m; front at 8 m and 16 m; third-person camera (boom 3 m and pivot 1.6 m as in the demo, but centred on the middle figure with no shoulder offset, and pitched -15 degrees for this sheet). Each canvas is shown at 3x.

![zoom](makehuman/zoom.png)

The centre 96x72 canvas pixels of the four front views at 6x (2, 4, 8, 16 m). The 1x canvases are `makehuman/front_*.png` and `makehuman/third_person.png`.

## The body

`prototypes/makehuman/make_body.py` builds it with MPFB2's `HumanService.create_human` in its rest pose (A-pose), bakes the macro targets, deletes the helper geometry (everything outside the `body` vertex group), scales it to exactly 1.8 m with the feet at 0, and exports OBJ (Y up, facing +Z). Slider values:

| Macro | Value |
|-------|-------|
| gender | 1.0 (male) |
| age | 0.5 |
| muscle | 0.5 |
| weight | 0.5 |
| proportions | 0.5 |
| height | 0.5 |
| cupsize | 0.5 |
| firmness | 0.5 |
| race | asian 0.33, caucasian 0.33, african 0.33 |

The reduced copy is Blender's Decimate (collapse) at ratio 1500/26756.

| Mesh | Triangles | Height |
|------|-----------|--------|
| Full body | 26,756 (13,380 vertices) | 1.800 m |
| Reduced body | 1,500 | 1.798 m |
| Box figure (`games/demo/assets/model/figure.ron`) | 72 | 1.68 m, shown at scale 1.0714 = 1.8 m |

The bodies are flat-shaded in one colour (the palette's `skin_2`); the box figure keeps its demo textures.

## Frame times

lavapipe (llvmpipe, LLVM 23.1.4, Mesa 26.2.6), median of 20 frames after 3 warm-up frames, render plus readback of the whole frame (floor and shadow included), in ms. "All three" is the view as shown; the other columns render that figure alone.

| View | All three | Full | Reduced | Box |
|------|-----------|------|---------|-----|
| front 2 m | 8.85 | 9.47 | 1.50 | 1.00 |
| front 4 m | 10.07 | 9.23 | 1.38 | 0.96 |
| front 8 m | 9.46 | 8.77 | 1.34 | 0.92 |
| front 16 m | 9.74 | 8.75 | 1.37 | 0.90 |
| third person | 7.84 | 7.51 | 1.42 | 0.99 |

The full body costs about 8 ms per frame on lavapipe whatever its size on screen (vertex work plus the shadow pass, with no LOD); the reduced body about 0.4 ms more than the box. The table is from one run; every `make proto-body` rewrites `makehuman/times.txt` with fresh numbers, which vary by up to about 2 ms between runs.

## Observations

* Heights on screen: about 140 px at 2 m, 70 px at 4 m, 35 px at 8 m and 17 px at 16 m.
* At 2 m and 4 m the bodies read as human figures: the head, shoulders, knees and hands are clear, and the four bands give some form. The full body's flat triangles break the top band into speckles of the palette's warm highlight colour on the shoulders and chest; the reduced body shows fewer of them.
* From 4 m on, the full and reduced bodies are hard to tell apart. At 1,500 triangles the decimated body loses nothing visible at this canvas size.
* At 8 m and 16 m the bodies become thin, one- or two-pixel limbs; the arms flicker in and out of single pixels. The box figure stays a solid block with a readable head and tunic, but reads as a block rather than a person.
* In the third-person view the bodies' backs are smooth and plain in one tone; without textures or clothes they read less than the textured box.
* The A-pose arms make the bodies twice the width of the box figure; a game pose would bring them in.

## Licences

* MPFB2 base mesh and macro targets (the only assets used): CC0.
* The box figure and the demo palette and textures: the demo's own assets, proprietary under the repository's `LICENSE`.
* No clothes, hair, skins, eye materials or rigs.
