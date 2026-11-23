# Water rendering

Water draws after opaque terrain, models and foliage and before the viewmodel.
The pass preserves HDR direct light, ambient light, normals and ray distance, then uses
their depth difference for Beer-Lambert transmission (extinction per metre:
red 0.48, green 0.095, blue 0.045). Refraction offsets point samples by the
procedural surface normal, rejecting samples in front of the water. Deep water
converges on blue-green scattering. Schlick Fresnel uses F0 0.02, sky-view
radiance and a sun glint with base roughness 0.08. Filtered wave slopes
widen the glint and soften reflected sky radiance over the pixel footprint.

Games on `oxel-app` set `Snapshot::water` to `Some(Arc<WaterScene>)`, sharing
the same value until resident water or its looks change. Both runners draw
those bodies in play, replay and headless, including after load. An empty
set clears all water geometry and submersion. `None` uses terrain water
and any bodies registered directly with the renderer. Games rebuild the
snapshot from their loaded simulation and resident chunks.

`WaterScene` holds the simulation `Water` plus `looks`, a table indexed by
body order. Missing entries use `WaterLook::default()`, with linear scattering
colour [0.004, 0.018, 0.028], absorption per metre [0.48, 0.095, 0.045],
foam contact depth 0.3 m and strength 0.8. Override those fields to give
each body its own optics. Set `WaterLook::waves` to a `WaterWaves` profile and
amplitude in metres to enable displacement on an authored body. An explicit
zero amplitude gives calm geometry. The optics and wave settings affect
rendering only.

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
A single sea surface starts at the coast and extends to 1000 km. The coast
and horizon share geometry, shading and the same world-space texel lattice.
Within the generated world grid, the sea covers the interpolation cells
with an ocean sample at a corner. The terrain cuts the visible shoreline.
Beyond the grid the sea continues to the horizon. The same coverage applies
to the displaced near-plane map and the eye-medium query, so low inland
river beds, lakes and dry depressions keep their own medium.

Use `WorldField::with_water_looks(sea, lake, river)` to set the generated
palette and profiles by kind at every distance. A supplied look with an
absent wave profile inherits the field's profile. A custom terrain wrapper can
set individual generated draw bodies' looks and should forward
`TerrainField::water_geometry`, `sea_look` and `ocean_domain` from the
wrapped field. A custom coastal field can supply its own `OceanDomain`
coverage grid.
Custom fields can provide flat water through their sampled fallback.
`Renderer::set_water` also accepts authored rivers and rectangular or
simple concave polygon pools.

The ocean sums three directional components, roughly 25, 15 and 10 m long,
with crests sharper than troughs. Default amplitude scale is 0.56 m. Lakes
use oblique 3.5–5.5 m wind chop at 0.065 m. Rivers use 3–6 m ripples at 0.085 m,
travelling downstream at the course speed. Heights and slopes fade over
28–112 m, 12–42 m and 14–48 m respectively, measured horizontally from the
eye. Smaller normal ripples fade as their footprint grows. The ocean uses
stitched, morphing grid rings with a flat horizon. Each grid filters the
fundamental and crest harmonic separately before sampling, including the
parent grid in a morph. Ocean shading blends out its position snap as fine
ripples fade so broad swell stays continuous across coarse cells. The lake
rectangles share tessellation along their borders and the river mesh
subdivides the original ribbon triangles without moving their xz coverage.
River shading uses the interpolated course tangent to rotate its snapped
texel offsets and wave slopes into world space. Width changes and tight
bends can shear adjacent triangles by different amounts, so using their UV
derivatives to rotate slopes can leave straight colour steps in the water.
When an inside bank doubles back at a tight turn, the incoming and outgoing
bank edges join at their intersection. The intervening sections share that
bank vertex. Its height fits the local fan within the incoming and outgoing
edge heights. All other bank heights follow the original course. The fan
shares a shading normal that interpolates to the adjacent course normals.
Rendering and height queries use the same trimmed ribbon.
The above-water pass blends between successive texel spacings on calm and
wavy water. On rivers and wavy water, broad slopes and view directions
transition toward continuous surface coordinates as the footprint grows.
Calm pools retain snapped positions for lighting stability during turns.
The sun lobe includes the slope variance lost to footprint and distance
filtering. Reflections on a lake retain resolved chop even where smaller
capillary waves blur the sky.

`WaterWaves::displacement` evaluates the height field in metres at a
fractional 60 Hz tick. `WaterBody::visual_height` resolves an authored body's
base height and course coordinates before applying the wave function.
The lavapipe parity test allows 0.020 mm between the f64 and f32 functions.
Rasterized heights interpolate that function over mesh triangles. On the
ocean they also include the filter and transition to coarser samples. The wave clock
uses wrapping per-tick phase steps and a fractional remainder.

River, lake and sea crests can rise above ground on a nearly level dry
bank. The water pass samples a top-down height map of the drawn terrain
patches, with the same morph as the opaque pass. It rejects crests where
the terrain directly under the fragment is above the base water level.
Terrain depth still occludes water along the view ray. Crests over wet
ground remain visible against figures and banks farther along that ray.
The displaced surface determines foam depth. Foam covers contact depths
below 0.3 m and is shaded as a white diffuse layer (albedo 0.75) under sky
irradiance and the shadowed direct sun. Its texel-snapped texture stays at
55–100% of the contact band strength at close range, with smoothly blended
irregular half-metre cells. The modulation fades as the footprint grows.
Caustics project the bottom point toward the sun, add focused sunlight below
5 m and respect terrain shadows in the surface pass. This projection is folded
into transmission rather than an additional fullscreen pass. The underwater
composite also adds shallow caustic contrast to opaque surfaces.
The bed's opaque lighting and the caustic projection both use the sun's
cascades. Each cascade covers the same light-space depth range, and near
the lateral edge its filtered visibility blends with the next cascade.

Swimming and breath use the base height of the pool or river. Near the drawn
interface, a 64×64 top-down map covers the half metre around the eye.
Nearby body bounds enable the map even when the eye column misses the water.
The map stores height and slope from the displaced draw triangles and clears
dry terrain and uncovered points. Both the surface and the composite check
the ray's near-plane point against that map. When the eye is not near water,
the surface uses its triangle's facing side. This places air and water on the
appropriate sides when the interface crosses the near plane.
The last 8 cm of surface shading before clipping blend into the optical
medium on the far side, using the preserved opaque canvas.

Underwater, wavelength-dependent extinction closes 95% visibility from
30 to 15 m with depth. The water pass uses the dielectric Fresnel term
for the water-to-air index ratio 1.333. Within Snell's window, the normal
and the incident ray determine the refracted direction. Unresolved
wave slopes soften the transition around the 48.6° critical angle.
The reflected and refracted rays start at the visible surface and
march against the opaque canvas's radial depth. Four colour taps,
weighted by their reconstructed depth planes and which side of the
surface they occupy, filter a hit near object edges. The hit fades out
near the edge of the canvas or the search range. The march continues past
foreground depth crossings that fail the plane-contact check. Near the
interface, a steep ray must enter the source plane within its texel
footprint. Its taps fade in over a band sized by their angular distance
from the interface. Isolated steep taps also lose coverage, which reduces
streaks around a figure crossing the interface. A nearby reflected texel
widens the validation band based on its projected size in the canvas.
When a foreground object hides the in-canvas reflection, two lateral rays
fill available background coverage. With the eye under or near water, the
opaque pass preserves a second layer after drawing the terrain. The same
terrain depth is available as the camera pitches or models enter view.
The primary refraction trace uses all opaque geometry. The same ray can
recover a bank from the terrain layer wherever it supplies extra coverage.
That layer also identifies foreground reflection taps for the footprint
check at the interface.
Near the critical angle, a second shallower ray samples the transmitting
part of the unresolved slope band. This recovers low terrain that the mean
refraction ray passes above. The two samples blend by their Fresnel
transmittance, with the shallow sample fading out toward the window centre.
At grazing incidence the undersurface
filters short ripple slopes into the broad normal. Where a bank's sampling
footprint straddles the interface, a depth plane can support the reflection
if the ray meets its submerged portion within that footprint. Only support
added by that plane shifts the reflected leg's travel distance. At bank contact
the reflected path tends to zero and the same caustics and underwater light
extinction shade the reflected and directly seen bank. Missing transmission
uses sky radiance in the refracted direction. Missing reflection and
underwater pixels without scene geometry use the same scattering colour.
Absorption acts along the reflected leg in the water pass and along the eye
leg in the composite. The direct eye leg uses the shaded texel centre,
bounded to within one texel footprint of the opaque hit. For an elongated
UV texel, its narrow axis limits the footprint so a collapsed UV island
cannot pull the optical path far beyond the hit.
Fog on the underside uses the snapped water texel centre. The nearby-body
gate supplies an optical look to rays that enter a pool within the near
plane. The eye depth comes from the eye's own column.

Procedural effects use world-aligned texel lattices at power-of-two
spacings with footprint filtering. Across rivers the lattice is in the two
course coordinates. The four-metre micro-ripple and caustic period divides
terrain patch origins. Displacement wavelengths repeat over 128 m and the
foam hash wraps every 32,768 m. Eye phase is reduced in f64 before conversion.

The renderer test fixtures cover a lake with a shallow shelf, a sloped river,
an ocean coast and a submerged view. Their lavapipe goldens are in
`crates/oxel-render/tests/golden/water-*.png`:

```sh
cargo test -p oxel-render --test water -- --nocapture
```

The demo fixes cameras at a wide river bend, a lake shore, a beach and the
ocean horizon. A bank camera looks down 30° at a figure at the water's edge,
while mid-channel and downstream cameras frame the bend. Calm controls
cover both reaches and the grazing lake surface. The low-bank camera is
1 m above the river beside the figure and looks 30° down, with matching
calm and wavy views. The shallow bend looks across the figure's legs to
the far bank. A second camera looks 3° down to isolate crests against
the far bank. A raised-bank view looks
across the bend from behind the figure at midday and bounds the contrast
of spoke-like streaks. The lake has a grazing
surface view, a view from below and a view across the lakebed. The close
lake bank frames a figure's feet from 30° above the surface. A camera
10 m back looks down 20° across the chop. Two midday views frame a figure and
shadowed lamp from under the lake, at a grazing angle and level at 8 cm
below calm water. W5 adds a 30° upward view and a stronger shadowed lamp
next to a figure at the waterline, seen from 8.5 cm below. The calm lake and
the ocean swell paths each cross the line twice. They sample ticks 0, 15,
30, 45 and 60. The chopped waterline fixture samples the same phases from
a fixed eye 8.5 cm below the base lake with 0.12 m chop, a shadowed lamp,
and a figure. The swimmer-head fixture looks up 40° at the interface.
The default-chop phase sweep puts a level camera 8 cm below a shallow lake
shelf and the swimmer 3 m ahead, lit by a shadowed point lamp. It samples
ticks 0, 30, 60, 80 and 105. The test compares the near-plane medium to
the displaced grid triangles and estimates direct transmittance from the
green channel and the separately rendered opaque hit distance. The 40°
head-contact fixtures put the interface at 1, 3 and 6 m and compare
water pixels around the head with the same view without the swimmer. The
probe includes the silhouette's contact band and checks the adjacent bank
for pixels that incorrectly show sky. At 40°, the window's open-sky wing
follows a narrow range of ray elevations both with and without the swimmer.
A level-pitch probe compares reflection coverage at −1° and +1° and with
a figure entering at the edge of the canvas.
The `river-snell-bank` fixture puts the eye 1.35 m below the base river
surface and 19 cm above the bed. It looks up by 0.7 radians at a vertical
field of view of 60°. A low, tree-lined bank rises at the left about 10–13 m
from the eye, and a figure stands 1.6 m ahead at the waterline. The inland
capture target compares ordinary shading at tick 10 with the diagnostic
modes at both canvas sizes on lavapipe and the RTX 4080. The material probe
compares grass with snow on the upper bank, with reflection disabled.
The above-water wave sequences sample ticks 0, 30 and 60.
The two shallows views also sample tick 45 as the crest reaches the legs.
The 384×216 and 768×432 lavapipe goldens are in
`games/demo/tests/golden/water-*.png`. The capture target uses the RTX 4080
and saves both the internal canvas and the 2560×1440 display image under
`target/water/water-captures/<resolution>/<frame>/`.
At both scales, the shoreline probe compares foam-enabled and foam-disabled
frames and allows up to three consecutive missing canvas texels. It measured
zero over 288 columns at 1x and 576 columns at 2x on the bend and lake banks.
The probe also compares local foam contrast with the old checker pattern.
The underwater frames bound isolated RGB outliers and coherent horizontal
stripes over the underside mask. The lamp's speckle count excludes the
reflected figure's striped clothing. A separate probe follows dark RGB
seams across rows where the underside meets the submerged bank, and a
synthetic drifting dip checks its sensitivity.
The grazing view also measures the
bed contrast across the swimmer's occlusion column. The steep view bounds
the colour where reflected rays leave the canvas. A separate fixture
checks both ray branches with an opaque marker and compares the near-plane
split to `WaterBody::visual_height` on calm water and a wave crest. The
pool-edge test interpolates the displaced draw triangles independently and
compares their medium with the surface mask and direct-view fog at both
resolutions. The swimmer-head test measures narrow RGB changes above the head.
The downstream and low-bank views bound coherent colour steps in the
water. The radial probe follows distance bands on calm and wavy surfaces.
Its calm lake control omits opaque terrain and the shore height pass to
measure the water's own lattice transitions. The dry-bank probe
requires measured water and shoreline coverage in each view and checks the
terrain under each sampled water hit. The shallow bend probes count crest
pixels against the legs at ticks 45 and 60 and against the far bank in the
grazing view at tick 45. The open sea
and lake probes bound the contrast of long glossy bands.

```sh
cargo test -p oxel-demo --test terrain continuous_water_frames_match_goldens
cargo test -p oxel-demo --test terrain near_surface_frames_match_goldens
cargo test -p oxel-demo --test terrain -- lake_phase_sweep_uses_opaque_distance direct_water_uses_the_hit_on_a_grazing_triangle head_contact_frames_match_goldens
cargo test -p oxel-demo --test terrain river_bank_frames_match_goldens
cargo test -p oxel-demo --test terrain lake_reflection_meets_the_submerged_bank -- --nocapture
make -C games/demo water-captures
make -C games/demo water-profile
cargo test -p oxel-demo --test terrain snell_bank_frames_match_goldens
cargo test -p oxel-demo --test terrain snell_window_transmits_the_rising_bank_material
make -C games/demo water-inland-captures WATER_INLAND_FRAMES=river-snell-bank WATER_INLAND_OUT=../../target/water/snell-bank
```

The depth test measures RGB at 0.5, 2 and 8 m; the rotation test holds simulation
time fixed and measures the standard 600-frame slow and 300-frame medium yaw
paths, including re-anchors. See `docs/stability.md` for measured values.

## Diagnostics

Set `RenderConfig::water_debug` or call `Renderer::set_water_debug` to select a
mode. `headless`, `play` and `replay` all accept `--water-debug <mode>`. Modes
apply to rendering only. Compare captures at the same camera, tick and resolution.

| Mode | Effect |
|------|--------|
| `off` | Regular water shading. This is the default. |
| `no-bed-colour` | Substitute neutral linear grey (0.18) for the refracted opaque bed colour above water. Absorption, scattering and caustics still operate. |
| `no-transmission` | Remove bed radiance and its caustics above water and the refracted branch below. This leaves scattering and the reflection terms in place. |
| `no-depth-absorption` | Bypass Beer–Lambert absorption, including both legs below water. Geometric depths still drive contact foam, refraction offsets, caustics and ray tracing. |
| `no-reflected-sky` | Remove the above-water Fresnel sky lobe. Diffuse sky irradiance and the sun glint still light the water. |
| `no-foam` | Remove the contact foam layer. |
| `no-lattice-snap` | Use continuous coordinates in the surface shader, including the caustic projection. The anchored canvas and wave mesh still operate. |
| `no-course-frame` | Interpret the river's shading slopes and texel offsets along world XZ axes and use a vertical base normal. Physical displacement and downstream advection still use the course. |
| `no-refraction-offset` | Sample above-water transmission at the original screen pixel. The underwater Snell ray still operates. |
| `no-shadows` | Use full visibility for direct water lighting and caustics. Render a copy of the opaque scene without sun or point shadows for water rays to sample. The visible opaque scene retains its shadows. |
| `no-caustics` | Remove caustics in above-water transmission and underwater composite lighting. |
| `no-shore-height` | Skip the top-down height guard in both the surface pass and the near-plane map. Opaque depth still occludes water. |
| `no-reflection-trace` | Skip the W5 underwater reflection trace and use its in-water scattering fallback. The refracted branch still operates. |
| `domain` | Replace visible water shading with a world-space source and boundary overlay. |
| `shadow-cascades` | Tint the water surface and refracted bed by sun cascade and draw their shadow texel grids. |
| `sun-casters` | Colour sun-shadow blockers on opaque receivers and on the bed sampled by refraction. |
| `sun-coverage` | Show lateral coverage of the fine sun map and which cascade supplies the shadow beyond it. |
| `foliage-columns` | Show resident draw columns in blue, resident shadow-only columns in purple, and pending columns in amber. Green marks the share of the receiver's shadow filter taps blocked by foliage. |
| `no-sun-casters-terrain` | Remove terrain surfaces and skirts from all sun cascades. |
| `no-sun-casters-water` | Placeholder: built-in water never enters the sun cascades, so this matches `off` unless a game submits water as an opaque model. |
| `no-sun-casters-models` | Remove static and skinned models from all sun cascades. |
| `no-sun-casters-foliage` | Remove streamed foliage proxies from the sun cascades where they cast. |

The domain hues are blue for authored bodies, green for generated river
ribbons, violet for generated pool domains, orange for terrain-sampled water,
and cyan for the continuous ocean. Brightness varies by body index within its
source, by column coordinates (XZ), and by the chunk's vertical index (Y).
Bright lines mark the 64 m column edges, which coincide with the vertical faces
of chunks. Dark lines mark the horizontal faces where the ribbon or sampled
surface crosses them. The overlay uses the same depth and shore tests as normal
water.

The shadow cascade view uses red, green, blue and amber from finest to
coarsest. Dark lines mark the refracted bed's shadow texel edges, and bright
lines mark the water surface's edges. The bed's position follows the same
opaque pixel selected by refraction. Within an overlap, both tint and grid
blend with the same weights as the shadow. Use `--water-frame river-bed-shadow`
for the demo's below-sea river viewed from a 3 m third-person boom.

In `sun-casters`, grey is full light, orange is terrain, magenta is a terrain
skirt, red is a model and green is foliage. Blue and purple identify water
and other casters if present. The filter mixes these colours in penumbrae and
between cascades. In `sun-coverage`, the four cascades are cyan, green, purple
and amber in order. Grey means full light beyond the maps. The colours are
dim inside the fine map's physical XY square and bright outside it, even
where the shader starts using a coarser map before that boundary. Charcoal
means the scene has no active sun shadows. Above water these views use the
same refracted bed sample as normal transmission and show the surface where
that sample has no opaque hit. The knockouts preserve geometry and point-light
shadow casters. `--water-frame river-sun-casters` shows an inland bed with
a terrain rise, a model and a foliage proxy casting onto it.
The `river-foliage-shadow` fixture shows the shadow of an off-camera row of
trees continuing through a column boundary on the far bank and river bed.
The RTX 4080 caster captures show foliage in green. On 0.151.0 the green
shadow stops where the 24 m cascade gives way to the 80 m cascade. The
second pair shows the tree shadows continuing through that transition.
The `river-wide-foliage-shadow` fixture places two adjacent canopy proxies
up-light of the river. The second is rooted outside the draw ring and its
canopy reaches beyond the default root margin. In `foliage-columns`, the
green shadow extends across the z = 64 m join on the dry bank.

| Canvas | 0.151.0 | Receiver-based selection |
|---|---|---|
| 384×216 | [Baseline](river-foliage-shadow/0.151.0-384x216.png) | [Updated](river-foliage-shadow/receiver-coverage-384x216.png) |
| 768×432 | [Baseline](river-foliage-shadow/0.151.0-768x432.png) | [Updated](river-foliage-shadow/receiver-coverage-768x432.png) |

Capture the wide inland river fixture at both canvas sizes with the complete
knockout set and the two yaw controls.

```sh
make -C games/demo water-seam-captures TARGET_MAX=60
```

`WATER_SEAM_ADAPTERS=software` runs the software captures on machines without
the RTX adapter. Find the native canvas, 2560×1440 display and state dump in
`target/water/river-seam/<adapter>/<resolution>/<mode>/`.

The inland bend and basin diagnostics use a river bed and a dry depression
below sea level. The submerged view places a figure and a shadowed lamp
in the river, with the eye 6.5 cm below the ribbon. It captures ticks 0
through 240 every 30 ticks to sample the ocean swell.

```sh
make -C games/demo water-inland-captures TARGET_MAX=60
make -C games/demo water-inland-profile TARGET_MAX=60
```

Captures appear in
`target/water/below-sea/<adapter>/<resolution>/<frame>/<mode>/`. Set `WATER_INLAND_ADAPTERS=software` on machines without the RTX adapter.
The profiles use the RTX 4080 and appear in
`target/water/below-sea/profile/<resolution>/<frame>/`.
