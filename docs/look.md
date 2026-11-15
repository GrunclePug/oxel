# Look prototype

A prototype of Oxel drawn as high-quality 3D in a pixel-art style: full colour, physically based
light, scanned or procedural material maps, soft shadows, ambient occlusion and height fog, at
384x216 on the anchored canvas (SPEC 8.3).

**Adopted (2026-11-09).** The gate passed with the scanned set (the left panel of each sheet), and
WP-0021 made this the only renderer path: world, skinned bodies, viewmodel and previews (SPEC 7.6 to
7.8, 9.3, decision 10). The palette path ("retro" in the sheets and tables below) is removed, so
`oxel look` now renders only the scanned and procedural sets; the sheets and numbers below are the
record of the gate. The world shader is now `shaders/world.wgsl` (and `world_skin.wgsl`), and the
composite `shaders/composite.wgsl`. `RenderConfig::look` is a `Look`, which each game sets; the
demo's scanned materials live in `games/demo/assets/material/` with their `SOURCES.txt`.

```
make look        # every view in both sets, the slow-turn crawl, frame times, two runs compared
make look-bake   # rebake the procedural set in Blender (byte-identical on rerun)
make look-maps   # rebuild the scanned set from target/look-src (fetched by tools/look/fetch_scanned.py)
```

## What was built

* **Scene** (`crates/oxel-tool/src/look.rs`): an 8 x 8 m stone chamber, 3.5 m high, built from engine boxes.
  It has rough stone walls, a flagstone floor, wooden ceiling beams, a door and a chest, an iron grate
  in the floor, and an iron wall torch with a flame. The demo's woman (`games/demo/assets/body/woman`)
  carries the lantern with the demo's carry constants, and a doorway leads into a darker corridor.
* **World pass** (`crates/oxel-render/src/shaders/look.wgsl`): Lambert diffuse and GGX specular with
  height-correlated Smith visibility and Schlick Fresnel. It reads albedo, normal, roughness, metallic
  and AO maps. Shading is evaluated at the texel centre from that texel's own normal, roughness and
  metalness (SPEC 7.6 step 2), so light is constant across a texel. The output is HDR (`Rgba16Float`):
  direct light, indirect light kept apart for AO, plus normal and distance.
* **Soft shadows**: PCSS on the existing cube shadow maps. A blocker search sizes the penumbra from
  the emitter's radius (`light_size`). Then a fixed 16-tap Vogel disk is filtered in direction space,
  and each tap looks up its own cube face, so face seams don't show. The taps are the same everywhere
  and evaluated at the texel centre, so a texel's shadow depends only on where it is. It does not
  crawl inside a texel.
* **Ambient occlusion**: the material's AO map multiplies all light. A screen-space term (a fixed
  spiral of 16 neighbours, `ssao_radius` metres) darkens the indirect light only. It is evaluated on
  the anchored canvas, so it moves rigidly with the canvas between re-anchors.
* **Height fog** (`look_composite.wgsl`): exponential fog with height falloff, using the closed-form
  optical depth along each ray. In-scattering adds a closed-form integral of each light's
  inverse-square light along the ray, which gives halos around the torch and lantern. Nothing is
  accumulated over frames.
* **Tone map**: AgX (ACES is the alternative), then an optional saturation and contrast grade. There
  is no palette LUT, no toon bands and no dither.
* **Materials** (`crates/oxel-asset/src/pbr.rs`): 512x512 maps in a texture array, with a standard
  linear-light box-filtered mip chain. Roughness widens with the normals' spread in each mip, so
  specular stays put at a distance. Sampling uses a whole mip level and point sampling, as today. The
  committed layout is two PNGs per surface. `<surface>.base.png` holds sRGB albedo with AO in alpha.
  `<surface>.surface.png` holds normal x, normal y, roughness and metallic.

### Defaults (`Look::default`)

| Setting | Value | Why |
|---|---|---|
| tone map | AgX | Highlights near the torch roll off to warm white instead of clipping to yellow |
| exposure, saturation, contrast | 1.0, 1.0, 1.0 | No grade: the materials carry the colour |
| sky / ground ambient | (0.02, 0.022, 0.03) / (0.012, 0.01, 0.009) | Dim cool fill from above, warm from below |
| bounce | 0.08 | A cheap one-bounce stand-in that lifts unshadowed areas |
| light size | 0.08 m | Penumbrae a few texels wide at 1 to 3 m |
| SSAO strength / radius | 0.8 / 0.35 m | Darkens corners and creases without halos |
| fog density / falloff / scatter | 0.06 per m / 0.35 per m / 0.6 | Haze that reads in the corridor, not in the room |
| light intensity | torch 6x the retro value, lantern 3x | |

### Texel density: 256 texels per metre

At 384x216 with the camera's vertical field of view, a wall 3 m away spans about 62 canvas pixels per
metre. At 256 texels per metre that wall samples mip 2 (64 per metre), and the full 512 map is used
1:1 at about 0.75 m, which is about as close as the camera gets to a wall. At 512 per metre the files
would be four times larger, and the extra mip would only show at about 0.4 m. Each 512 px map tiles
2 m.

## Materials

The same four surfaces come in two sets.

* **Scanned** (`prototypes/look/materials/scanned/`): stone `polyhaven/medieval_blocks_02`, floor
  `ambientcg/PavingStones070`, wood `polyhaven/brown_planks_03`, metal `polyhaven/rusty_metal_02`. All
  are CC0-1.0. `tools/look/fetch_scanned.py` fetched the 1K PNGs of these and of the other candidates
  it considered. `SOURCES.txt` records each file's page, URL, licence and SHA-256.
  `oxel look-maps` box-filters them to 512 and packs them.
* **Procedural** (`prototypes/look/materials/procedural/`): `prototypes/look/bake_procedural.py`
  builds each surface from Blender shader nodes on a 4D torus, so the maps tile. It bakes at 1024 and
  box-filters to 512. Normals and AO are derived from the baked height in numpy, and it writes its own
  deterministic PNGs. Two runs gave byte-identical files (SHA-256 of all 8 PNGs checked).

The scanned set is the richer one: 13,000 to 16,000 colours in a room view (11,000 to 17,400 since
WP-0022 changed the mip rule), against 2,000 to 5,600 for
the procedural set. The scans have more detail at every scale. The procedural stone reads as clean
cut blocks, the scanned stone as rough rubble. The procedural set is cheaper to vary and has no
licence trail. A likely mix is scanned bases with procedural variants and trims.

## Views

Each sheet shows scanned, procedural and today's retro path, left to right, at 2x
(`docs/look/<view>.png`).

### wide: tone map, soft shadows, fog in-scattering

![wide](look/wide.png)

The torch's highlight rolls off through the AgX shoulder. The woman and the chest cast soft shadows
on the floor, and the torch has a faint in-scattered halo.

### wall: normal and roughness maps, soft shadow

![wall](look/wall.png)

The torch rakes across the wall, so its normal map shows as relief: lit on the side facing the flame,
dark under each stone. The bracket's shadow runs down the wall with a penumbra that widens away from
it.

### third: ambient occlusion

![third](look/third.png)

The wall-floor and wall-ceiling corners and the crease under the beam darken from SSAO plus the map
AO. Compare the retro path, which has no occlusion term.

### first: carried light, first person

![first](look/first.png)

The lantern lights the near floor and the viewmodel arm. The wall ahead falls off with inverse-square
distance.

### door: height fog and falloff

![door](look/door.png)

The corridor beyond the doorway is lit only by fog in-scattering and fades into the haze with
distance. The scanned set's door frame shows the wood's grain and roughness.

## Pixel stability

The SPEC 8.4 metric runs on a turn in place from the middle of the chamber, on the
anchored canvas with the default re-anchor angle, on lavapipe. It uses `yaw-slow` (0.05 degrees per frame, 600 frames) and
`yaw-medium` (0.4 degrees per frame, 300 frames).

| Path | Set | Crawl | Shimmer | Re-anchors | Crawling frames without a re-anchor |
|---|---|---|---|---|---|
| yaw-slow | scanned | 0.603% | 0.263% | 8 | 0 |
| yaw-slow | procedural | 0.576% | 0.235% | 8 | 0 |
| yaw-slow | retro | 0.184% | 0.011% | 8 | 0 |
| yaw-medium | scanned | 4.390% | 1.954% | 29 | 0 |
| yaw-medium | procedural | 4.129% | 1.720% | 29 | 0 |
| yaw-medium | retro | 1.126% | 0.048% | 29 | 0 |

Against SPEC 8.6:

* **Frames without a re-anchor: crawl 0. Met** by both sets. Between re-anchors the look is
  perfectly rigid. The PBR shading, soft shadows, SSAO and fog in-scatter add no crawl of their own.
* **Rotation crawl at most 1.6%.** yaw-slow meets it (0.60%). yaw-medium misses it by 2.8 points
  (4.39%, about 2.7x the bound).
* **Rotation shimmer at most 0.16%.** This is missed: yaw-slow by 1.6x (0.263%), yaw-medium by 12x
  (1.95%).
* The relative targets (a percentage of `raw`) were not measured: this scene has no raw baseline.
  Against today's path in the same scene, crawl is 3.3x (yaw-slow) and 3.9x (yaw-medium).

**Why it misses.** All the crawl and shimmer happen on re-anchor frames. A re-anchor changes the
projection, so every pixel resamples the scene. The metric counts a pixel when its colour differs
exactly from the colour at the same world point in the previous frame. In the retro path, a
pixel's neighbouring texels usually share one of about 50 palette colours, so a resampled pixel
often keeps its colour. In the look, almost every neighbouring texel differs (7,000 to 16,000
colours), so almost every resampled pixel counts. Shimmer, which requires a match with one of the
four pixels around the reprojected point, is hit hardest. The misses come from the richer image
meeting an exact-equality metric. Nothing in the look moves between re-anchors. The same rate
rises with turn speed because the canvas re-anchors more often.

**Levers**, if the gate wants the numbers inside today's bounds:

* Re-anchor less often (a larger `theta`).
* Bias the mip level one step coarser while turning.
* Give the metric a perceptual tolerance (for example 2/255 per channel) for continuous-tone
  images.

**After WP-0022.** None of the three levers was needed. Two parts of the look did change on
re-anchor frames, beyond plain resampling: the mip level came from screen derivatives, which change
with the anchor, and SSAO was evaluated per canvas pixel. Both now depend on the eye and the
surface alone, and the mip is biased a quarter level coarser before rounding to nearest
(`docs/stability.md` has the cause, the frame pairs and the bias sweep). The same turns, measured with
`oxel look --crawl` on lavapipe (the retro set is gone since WP-0021):

| Path | Set | Crawl before | Shimmer before | Crawl after | Shimmer after |
|---|---|---|---|---|---|
| yaw-slow | scanned | 0.632% | 0.305% | 0.342% | 0.033% |
| yaw-slow | procedural | 0.611% | 0.281% | 0.332% | 0.031% |
| yaw-medium | scanned | 4.584% | 2.220% | 2.525% | 0.163% |
| yaw-medium | procedural | 4.401% | 2.029% | 2.427% | 0.155% |
| both turns | scanned | 1.961% | 0.949% | **1.076%** | **0.077%** |

"Before" is the tree at the start of WP-0022: the table above was measured on an earlier build,
and the chamber has changed a little since. Over both turns together, as SPEC 8.6 counts rotation,
the scanned set now meets both targets (1.6% and 0.16%). Re-anchors still crawl, as resampling
must; between them nothing changes. The mips from the eye and the surface cost some colours: the
wide view has 14,519 distinct colours instead of 21,045, the far floor reading as larger texels.
Rounding the level up instead (a half-level bias) would have cut it to 13,016 and softened the
stones, so it wasn't used.

The third changes SPEC 8.4 and needs the user's decision.

## Frame times

GPU time per frame at 384x216, median and worst over the slow turn. On lavapipe the times come from
the yaw-slow crawl run; on the RTX 4080 from `oxel look --adapter auto --times`.

| Adapter | Set | Median | Shadows | World | Composite | Worst |
|---|---|---|---|---|---|---|
| lavapipe (llvmpipe, LLVM 23.1.4) | scanned | 8.08 ms | 0.04 | 5.44 | 2.55 | 11.09 ms |
| lavapipe | procedural | 8.14 ms | 0.04 | 5.42 | 2.50 | 11.13 ms |
| lavapipe | retro | 3.17 ms | 0.04 | 2.65 | 0.49 | 6.00 ms |
| NVIDIA GeForce RTX 4080 | scanned | 0.06 ms | 0.00 | 0.04 | 0.02 | 0.10 ms |
| NVIDIA GeForce RTX 4080 | procedural | 0.06 ms | 0.00 | 0.04 | 0.02 | 0.10 ms |
| NVIDIA GeForce RTX 4080 | retro | 0.02 ms | 0.00 | 0.01 | 0.00 | 0.06 ms |

The look costs about 2.5x today's path on lavapipe and is negligible on a real GPU at this resolution.

## Sun and sky (WP-0026)

Outdoors a scene names an open sky (SPEC 9.7), the simulation keeps the hour (SPEC 5.7), and the renderer draws a sun or moon with cascaded soft shadows, a physically based sky, aerial perspective and sky light (SPEC 7.5, 7.6, 7.8). The demo's yard (`games/demo/assets/scene/meadow.ron`, press `T` in the demo; `H` hastens the clock) is a paved square 160 m across with a ruined colonnade, crates, a barrel, boulders and a lamp post. `oxel sky` renders it through the day:

```
target/release/oxel sky --adapter software --sheets docs/look --crawl --times --out target/sky
```

![The yard at dawn, morning, noon, dusk and night, from two views](look/sky.png)

Columns, left to right: dawn (5.8 h, sun 5 degrees up), morning (8 h, 28 degrees), noon (12.5 h, 54 degrees), dusk (18.2 h, 5 degrees), night (23 h, sun 33 degrees down). The yard's latitude is 45 degrees and the sun's declination 10.

* **Noon** has a deep blue zenith paling to a hazy white-blue horizon; shadows are short and dark under the columns, and the stone reads at its own colour.
* **Dawn and dusk** have a warm, low sun: the sky is orange at the horizon under a pale blue top, the paving is lit gold, and the columns throw shadows tens of metres long across the square (the low view at dawn looks into the sun, whose disc sits above the horizon). The far ground fades into the horizon's colour by aerial perspective.
* **Night** is dark blue: a navy sky with stars, the ground and columns lit cold blue-grey by the full moon, whose cascaded shadows still fall from the columns and the woman, and the lamp post's warm pool by the crates. Every shape reads.

**Choices.**

* **Exposure from the hour.** Day and night differ by orders of magnitude at the ground. Outdoors the exposure is `(2 / E)^0.75` of the horizontal illuminance `E` from the key light and sky, clamped to 0.05 to 40, and replaces the game's `Look.exposure` (the demo's 6 is for its indoor lamps, which are given at a sixth of their strength). The power below 1 keeps night darker than day. It never reads the last frame.
* **A bright moon.** The moon lights at 0.004 of the sun, about 1600 times nature's, tinted blue, so night is a dark blue scene rather than black.
* **Aerial perspective at 12 times the physical air** (`Look.aerial`): at the physical rate a few hundred metres barely fade; at 12 the yard's far edge and the horizon fade into the sky's colour.
* **The sky steps once a game minute.** `Sky::at` rounds the hour to the nearest game minute, and the renderer rebuilds the drawn sky (its tables, the sun direction and so the cascades) only when the snapshot's sky changes, so the picture depends on the snapshot alone (a loaded save draws the same sky) and shadows step a whole minute at a time instead of creeping a little every frame. At the yard's 24-minute day that is once a real second, a step of a quarter degree.
* **Sky light** is the sky's irradiance as order-2 spherical harmonics, plus its radiance in the mirror direction for specular, both through the AO map and SSAO. It fills the shade blue and leaves `ambient` a trace.

Indoor scenes (no sky) render as before: the gallery's goldens and the look tests' images are unchanged.

## Parallax occlusion (WP-0023)

The demo's stone (`slate`, 0.04 m deep), cobbles (`tiles`, 0.03 m) and oak (`oak`, 0.008 m) carry a height map: the scan's displacement map (Poly Haven's `disp`, ambientCG's `Displacement`), fetched with the others (`tools/look/fetch_scanned.py` records its URL, licence and SHA-256) and resampled by `oxel look-maps` to `<map>.height.png`. Iron has no height map and stays flat. The world pass marches each pixel's view ray through the height field in tangent space (SPEC 7.6 step 2): one step per texel the ray crosses at the shading mip, so more at grazing angles (2 to 32), then a linear refinement between the last two samples. It snaps the texel it hits to its centre and shades that texel. Each shadowed point light and the sun then march from that texel towards the light, and the soft self-shadow darkens the joints. The depth fades out as the material's depth shrinks on screen, from full at one canvas pixel to none at a quarter pixel, so far walls go flat instead of aliasing. The march samples the same whole mip level as shading. Parallax doesn't write fragment depth: props meet the wall at its flat face, at most 4 cm off.

`oxel look --parallax` renders the look chamber with the demo's map sets, each view without parallax (left) and with it (right):

```
target/release/oxel look --parallax --crawl --times --adapter software --sheets docs/look --out target/pom
```

![Wall at a grazing angle](look/parallax-wall-graze.png)

**wall-graze**, along the left wall towards the sconce. Without parallax the stones are paint on a flat plane. With it the near stones stand out, and at this angle each one hides the mortar and pits behind it: the dark gaps show only on the side facing the eye, and the stone tops bunch together towards the far end.

![Floor at a grazing angle](look/parallax-floor-graze.png)

**floor-graze**, low over the cobbles. The cobbles rise and hide the grout behind them, which shows as thin dark lines along each cobble's far edge, narrowing towards the far wall, where the depth fades out.

![Torch close to a wall](look/parallax-torch.png)

**torch**, a sconce on the wall half a metre away. The light grazes the wall from the side, and each stone casts a dark shadow into the joint beside it, on the side away from the flame. Without parallax only the normal map shades them, and the joints are as bright as the stone.

![Corridor in first person](look/parallax-corridor.png)

**corridor**, in first person down the passage. The side walls at a slant gain depth near the eye, and the far end fades to flat.

The `wall` and `wide` views are also in `docs/look/` (`parallax-wall.png`, `parallax-wide.png`). Distinct colours without and with parallax: wall-graze 12,194 and 12,319, floor-graze 11,722 and 11,665, torch 11,827 and 12,192, corridor 14,468 and 14,615, wall 13,155 and 13,440, wide 14,519 and 14,615.

The tour's goldens (`games/demo/tests/golden/tour-*.png`) and the material and model previews in `crates/oxel-tool/tests/golden/` were re-rendered with parallax on. The WP-0021 versions are in git history. Pixel stability is in `docs/stability.md` ("Parallax occlusion"), and cost in `docs/performance.md`.

## Displaced geometry (WP-0024)

Faces whose material has a height map and nonzero `displace` are subdivided at build time and sunk inward by the map (SPEC 9.5). Longest-edge bisection targets 0.2 m edges, lengthened when needed to fit 4,000 displaced triangles per model; distant levels reduce detail and amplitude, then keep the base shape. Parallax (WP-0023) remains at full material depth.

`oxel look --displaced` builds the chamber twice, flat and displaced, with a stone pillar and the demo's boulder added and the doorway's wooden posts removed so its stone jambs show. Each sheet is flat on the left and displaced on the right:

```
target/release/oxel look --displaced --times --sheets docs/look --out target/look-displaced
```

![Wall corner before and after displacement](look/displaced-corner.png)

**corner**, grazing along the pillar to its far corner. Walls retain slate `displace: 0.4` for SPEC 8.6 stability; parallax supplies their depth at 384x216. The owner accepted this wall result under AC2 on 2026-11-11. The lintel contact stays closed.

![Doorway opening before and after displacement](look/displaced-doorway.png)

**doorway**, the left stone jamb against the corridor. Its geometric change remains subtle; the wall result is accepted under the owner's AC2 ruling. No extra near-field silhouette cut is used.

![Floor line before and after displacement](look/displaced-floor.png)

**floor**, grazing along the wall's foot. This comparison chamber deliberately rebuilds the floor from its height map with 3 cm displacement, bypassing the demo tiles' `displace: 0`. Demo floors keep their base geometry and use parallax for relief. The wall's foot is pinned at the contact plane, so no gap opens underneath. The same pinning closes inside corners and a lintel against the wall beside it.

![Boulder before and after displacement](look/displaced-boulder.png)

**boulder**, the demo's boulder close up. Flat, it is 42 facets with straight edges; displaced, its outline is uneven and its faces carry hollows. Its separate `rock` material uses `displace: 2.5`; sinking also makes it smaller. This is the clearest change of the four.

Scene brushes retain their model and colliders. Up to 32 bounded spatial ranges cull their shadow submissions per face and cascade; every range uses the light-selected LOD. Counts and timings are in `docs/performance.md`.

Known limits: parallax retains full material depth on displaced faces. The owner accepted the existing wall appearance under AC2: slate stays at 0.4, walls get their depth from parallax, and the boulder demonstrates material-shaped outlines. Oak and tiles use parallax alone. Physics retains the base shapes and state dumps remain unchanged.

## Determinism

`make look` renders every view twice, in separate processes, and compares the PNGs byte for byte.
They matched. `crates/oxel-render/tests/look.rs` also checks that two renderers give identical
images. It checks that the look has far more colours than the retro path, and that fog, SSAO, light
size and the tone map each change the image.

## Foliage follow-up evidence (WP-0062)

The near view at the shipped 4 leaf / 8 bark texels per metre is saved in
[`foliage-density-before.png`](../games/demo/tests/evidence/foliage-density-before.png).
The same camera at 16 texels per metre for both materials is saved in
[`foliage-density-16.png`](../games/demo/tests/evidence/foliage-density-16.png).
The denser trial reduces the conspicuous quarter-metre leaf blocks and gives
the foreground more detail. It also makes the repeated 8x8 cutout pattern
busier: at 16 texels per metre it repeats every half metre, and in motion
that pattern shimmers. Decision (2026-11-13): the shipped 4 leaf / 8 bark
densities are kept. On a quiet machine the 16 trial failed the forest
rotation report (combined shimmer 0.336% against SPEC 8.6's 0.25%, and the
medium turn at 40.07 ms against 40 ms), while the shipped densities passed
(0.216%, 39.92 ms); see [stability](stability.md) and
[performance](performance.md). Raising leaf density needs a larger leaf
texture with less regular cutouts, not a denser tiling of this one. The
impostor texture remains at 4 texels per metre, preserving its baked silhouette.

To reproduce the trial, run these commands from the repository root, restoring
the shipped recipe output afterwards:

```sh
python games/demo/tools/foliage.py --density 16
make -C games/demo foliage-density-shot
make -C games/demo foliage
```

The impostor golden now uses a single full-size tree on flat ground at 220 m,
with no nearer stand or ridge to hide it. Adjacent impostor views dither over
11.25 degrees around their former instant-swap boundaries. Turning the camera
in place changes neither the selected views nor their coverage.
