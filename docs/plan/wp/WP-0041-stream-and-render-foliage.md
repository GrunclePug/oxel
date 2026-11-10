---
id: WP-0041
title: Stream and render foliage with dithered cutout and impostors
milestone: M3
lane: world
status: todo
depends_on: [WP-0040]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-terrain/**, crates/oxel-asset/**, games/demo/**, SPEC.md, docs/performance.md, docs/stability.md]
delegate: none
mode: single
skills: []
---

## Goal
Populate generated terrain with trees, bushes and grass derived deterministically from generator biome and moisture masks, rendered with dithered cutout, mesh LOD and far impostors, maintaining pixel stability while turning and fitting within the headless budget.

## Context
- Follows WP-0037 (terrain rendering) and WP-0040 (asynchronous terrain mesh generation). SPEC 13 M3 outlines: "foliage with dithered cutout, mesh LOD at range".
- **Placement and streaming**: Driven by `oxel-terrain` biome and moisture masks (WP-0025). Chunk columns stream foliage instances deterministically: Poisson-disk or blue-noise scattering within chunk cells, parameterized by density per biome (dense forests, grassy plains, sparse alpine shrubs). A seeded hash per chunk ensures instances are bit-identical across runs and independent of thread scheduling.
- **Assets**: Hand-authored or CC0 scanned/modeled tree, bush and grass assets with committed recipes and `SOURCES.txt` (following the discipline of WP-0021 and WP-0035). Bark material map sets and leaf/branch cutout textures.
- **Shading and dithered cutout**: SPEC 7.6 step 5 transparency rules: dithered cutout using a 4x4 Bayer threshold matrix indexed by texel coordinates so the pattern stays locked to the surface when turning, preventing screen-space dither swim. Two-sided leaf/branch cards with subsurface transmission approximation.
- **LOD and impostors**:
  - Near (LOD 0): Full 3D branch and foliage card meshes.
  - Mid (LOD 1): Simplified branch geometry with reduced card count.
  - Far (LOD 2 / Impostor): 8-angle billboard impostors generated at build time (or startup), fading in with texel-space dither crossfade.
- **Shadows**: Foliage receives sun cascades and casts soft shadows into near cascades (trees cast shadows on terrain and each other).
- **Pixel stability & Performance**: Pixel-stable while turning (SPEC 8.6 targets hold). Headless rendering cost must stay within the 40 ms lavapipe budget (SPEC 2); distant foliage culls cleanly.

## Deliverables
- Deterministic foliage scattering in `oxel-terrain` from biome/moisture masks.
- Foliage asset pipeline: models, materials, `SOURCES.txt`, and build validation in `oxel-asset`.
- Dithered cutout rendering with texel-space Bayer threshold and billboard impostor pipeline in `oxel-render`.
- Sun cascade shadow casting and reception for foliage instances.
- Golden images and crawl stability benchmarks on a forested terrain path.
- SPEC 5.19 and 7 updates.

## Steps
- [ ] Implement deterministic scatter generator based on terrain biome and moisture masks.
- [ ] Create foliage models and CC0 leaf/bark materials with `SOURCES.txt`.
- [ ] Implement dithered cutout shading and billboard impostor pipeline in `oxel-render`.
- [ ] Integrate foliage instances with chunk streaming and frustum/LOD culling.
- [ ] Add foliage golden image tests and verify stability targets and frame budgets.

## Acceptance criteria
1. Dense forest, woodland and grassland biomes show appropriate tree, shrub and grass distributions matching the generator's masks.
2. Leaf cards and grass blades use texel-space dithered cutout; turning the camera produces no swimming dither patterns (SPEC 8.6 rotation targets hold).
3. Distant trees transition smoothly to impostors without sudden geometry pops.
4. Trees cast shadows into sun cascades and receive terrain shadows.
5. Headless tour on lavapipe with foliage stays within the 40 ms mean frame budget (SPEC 2).
6. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-terrain
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- Dynamic wind vertex oscillation.
- Complex interactive foliage deformation / grass trampling physics.

## Progress log

## Review

## Try it

## Handoff
