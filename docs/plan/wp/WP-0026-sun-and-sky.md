---
id: WP-0026
title: Light the outdoors with a sun, a physical sky and cascaded shadows
milestone: M3
lane: look
status: todo
depends_on: [WP-0023]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-core/src/snapshot.rs, crates/oxel-asset/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
Outdoor scenes have a sun and a sky: a directional light with soft cascaded shadows reaching a few hundred metres, a physically based sky and aerial perspective that change with time of day (dawn, noon, dusk, night with moonlight), and sky light filling the shade, so open-world landscapes look like day, not a dark room.

## Context
- Oxel targets open worlds now (towns, mountains, forests, water). Lighting today is point lights in rooms (SPEC 7.5, cube shadows, 8 lights) plus the look path's ambient (WP-0020, WP-0021).
- **Sun:** a directional light in the snapshot (the simulation owns time of day, so it's in the dump and replays; rendering never feeds back). Cascaded shadow maps (e.g. 3-4 cascades out to ~300 m), stabilized so shadow texels don't swim: snap each cascade's projection to its texel grid and keep cascade radii fixed (the standard bounding-sphere method), soft filtering (PCF or PCSS-lite) evaluated at the texel-snapped position like the point-light shadows (SPEC 7.5 and 7.6). Parallax self-shadowing (WP-0023) takes the sun too.
- **Sky:** a physically based atmosphere (Rayleigh + Mie + ozone; e.g. Hillaire 2020's transmittance and multiple-scattering LUTs, or a precomputed Bruneton-style table built on the CPU at startup), drawn behind everything, with a sun disc, stars and a moon at night. Aerial perspective: distant terrain fades into the sky's colour by its optical depth, combined with WP-0020's height fog.
- **Sky light:** diffuse ambient from the sky (spherical harmonics or a small irradiance cube, recomputed when the sun moves enough), shadowed by SSAO; specular from a sky reflection probe for metals and wet stone.
- **Exposure:** day and night differ by orders of magnitude; an exposure from time of day (not auto-exposure from the last frame: no temporal effects) keeps both readable.
- A test scene in the demo with open ground, a few boulders, columns and a crate under the sun, and a time-of-day sweep sheet (dawn, morning, noon, dusk, night) in `docs/look/`. Terrain isn't rendered yet (later WP); a big textured ground plane is enough.
- Stability: cascade texel snapping must keep rotation crawl within SPEC 8.6 (measure on a sunlit scene).
- Indoor scenes keep working (no sun: the gallery's goldens unchanged unless the shading change is intended; say).

## Deliverables
- Sun in the snapshot with time of day; cascaded soft shadows; sky and aerial perspective; sky light; SPEC 5.7, 7, 9 (scene settings) updated; demo outdoor scene; sweep sheet; crawl and cost.

## Steps
- [ ] Sun and time of day in the snapshot and scene format; cascades with snapping.
- [ ] Sky LUTs, aerial perspective, sky light, exposure.
- [ ] Demo scene, sheets, crawl and cost, SPEC.

## Acceptance criteria
1. The time-of-day sheet shows a blue noon sky, warm low sun at dawn and dusk with long shadows, and a dark blue moonlit night where shapes still read (described in the Handoff).
2. A unit test checks cascade projection snapping: moving the camera by less than a texel leaves the projection unchanged; by one texel it moves by exactly one.
3. Shadows from a column reach the ground at the expected place for a given sun direction (test against hand-computed geometry, or a golden).
4. SPEC 8.6 rotation targets hold on the sunlit scene; cost on lavapipe and RTX 4080 in the Handoff; headless budget holds.
5. Dumps carry time of day and replay exactly; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-core
```

## Out of scope
- Clouds and weather, terrain rendering, water, volumetric light shafts (later WPs).

## Progress log

## Review

## Try it

## Handoff
