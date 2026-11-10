---
id: WP-0042
title: Render water surfaces, caustics and underwater atmosphere
milestone: M3
lane: world
status: todo
depends_on: [WP-0041]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, SPEC.md, docs/look/**, docs/look.md, docs/stability.md]
delegate: none
mode: single
skills: []
---

## Goal
Render natural water surfaces (ocean, lakes, rivers) with physically based depth extinction, refraction, sky and sun reflection, shoreline foam, and caustics; and implement an underwater view with depth light falloff and closing fog.

## Context
- Builds on WP-0025 (water body generation), WP-0030 (streaming water bodies), WP-0029 (swimming and diving mechanics), and WP-0037 (terrain rendering).
- WP-0037 rendered flat placeholder water surfaces. This WP delivers the complete, physically based water rendering.
- **Surface rendering**:
  - Water surfaces are generated from `WaterBody` data (`Pool` rectangles for lakes/sea, sloped segments for `River`s, SPEC 5.17).
  - Depth absorption: Shading calculates water depth from the distance between the water surface and the scene depth (`canvas_depth`). Light absorbs exponentially with depth: red wavelengths absorb rapidly, leaving natural emerald, cyan, and deep blue hues.
  - Reflections: Fresnel reflection blending water absorption with sky radiance from `sky_view` (WP-0026) and directional sun specular highlights.
  - Shoreline foam: Contact foam generated where water depth < 0.3 m against terrain, animated with procedural noise.
  - Caustics: Directional light projected onto underwater surfaces in shallow water (< 5 m), evaluated at texel centers.
  - River flow: Flow direction and velocity from `River::speed` drives UV animation along river ribbons.
- **Underwater view** (WP-0029 diving):
  - When the camera is submerged (`Swimmer::eyes_under`), switch to the underwater post-process pass:
  - Ambient light and directional sunlight diminish rapidly with camera depth.
  - Fog distance closes in (`start: 0.0`, `end` capped to 15-30 m based on water clarity).
  - The water surface viewed from below displays total internal reflection past the critical angle (Snell's window).
- **Pixel stability**: Evaluated at texel centers where applicable; reflections, foam, and caustics do not swim or crawl under camera rotation (SPEC 8.6 targets hold).

## Deliverables
- Water surface render pass in `oxel-render`.
- Depth absorption, Fresnel reflection, shoreline foam, and river current UV scrolling.
- Shallow water caustics projection pass.
- Underwater view mode (fog closure, depth extinction, Snell's window).
- Headless golden tests of lakes, rivers, ocean coast, and underwater diving.
- SPEC 5.17 and 7 updates.

## Steps
- [ ] Implement water surface geometry generation from `WaterBody` pools and river segments.
- [ ] Implement water surface shader: depth difference, absorption tint, Fresnel sky reflection.
- [ ] Add shoreline foam and river flow direction mapping.
- [ ] Implement shallow water caustics pass.
- [ ] Implement underwater view rendering (fog closure, light attenuation, internal reflection).
- [ ] Add demo water test scene and headless golden images; verify stability.

## Acceptance criteria
1. Deep water fades smoothly from shallow translucency to deep opaque blue/green based on terrain depth.
2. River surfaces scroll along their centerlines according to river velocity.
3. Shorelines display stable foam bands where terrain intersects water.
4. Diving below the water surface drops visibility distance and attenuates light with depth.
5. Water reflections and foam satisfy SPEC 8.6 rotation stability targets.
6. Headless golden tests pass on lavapipe.
7. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- Dynamic simulation waves / FFT ocean waves (simulation water is flat/sloped; surface waves are normal-map driven).
- Floating dynamic physics props (boats, floating barrels).

## Progress log

## Review

## Try it

## Handoff
