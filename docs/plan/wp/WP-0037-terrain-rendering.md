---
id: WP-0037
title: Draw generated terrain to the horizon with blended scanned materials
milestone: M3
lane: world
status: todo
depends_on: [WP-0026, WP-0036]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-terrain/**, crates/oxel-asset/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, tools/**, SPEC.md, docs/terrain.md, docs/terrain/**, docs/look/**, docs/performance.md, docs/stability.md, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
Standing on a generated world, the player sees the land as it is: near ground in full detail with scanned grass, dirt, rock, scree, sand, snow, road and lava materials blended by the generator's masks, cliffs textured without stretching, and mountains, coast and sea reaching to the horizon under the sun and sky, without popping or cracks, pixel-stable while turning.

## Context
- Read the Handoffs of WP-0025, WP-0030, WP-0036 (terrain, streaming, roads and sites), WP-0026 (sun, sky, aerial perspective, cascades) and WP-0021/WP-0034 (the look path). SPEC 5.19, 7.
- **Geometry:** chunked LOD over the streamed chunks: near chunks at full sample spacing, coarser rings outward (a quadtree or nested rings over 64 m chunks), up to the whole world at the far ring (the coarse global grid serves far LODs); no cracks between LODs (skirts or edge stitching) and no visible popping (geomorph over a distance, deterministic, not temporal smearing: morph by distance, not time). Render-only chunks (`Chunks::want`, SPEC 5.5) feed far rings.
- **Materials:** a terrain material set (scanned CC0, fetched with sources like the demo's: grass/meadow, forest floor, dirt, rock face, scree, sand, snow, road cobble or packed earth, ash and lava rock) blended per sample by the masks with height-based blending (each material's height map decides which shows at transitions: stones poke through grass instead of a soft cross-fade); triplanar mapping on steep slopes so cliffs don't stretch; a macro variation texture to break tiling at distance. Texel snapping and whole-level mips as SPEC 7.6 for stability: say how blending and triplanar interact with snapping.
- **Water surfaces:** the sea, lakes and river surfaces from the generator, drawn with a simple physically based water surface for now (reflection of the sky, depth-tinted, Fresnel); a later WP does waves, refraction, caustics and underwater.
- **Shadows:** terrain receives sun cascades and casts into them (mountains shadow valleys at dusk).
- **Demo:** a demo mode or scene on a small generated world (a few km): walk from a beach up a valley to a ridge; third- and first-person shots at morning and dusk; a high overview shot. Barrow's own world comes in barrow.
- **Budgets:** lavapipe frame time with terrain on screen (headless tests must stay practical: if the full horizon blows the 40 ms budget, give headless tests a shorter view distance and say so), RTX 4080 frame time at full view distance; crawl numbers on the terrain walk.

## Deliverables
- Terrain LOD meshes and stitching; blended scanned materials with height blending and triplanar; water surfaces; shadows; demo terrain walk; goldens; SPEC 5.19 and 7; budgets and crawl.

## Steps
- [ ] LOD rings and stitching from streamed chunks; far rings from the global grid.
- [ ] Terrain materials: fetch, masks, height blend, triplanar, macro variation.
- [ ] Water surfaces; shadows; demo scene; goldens; budgets; SPEC.

## Acceptance criteria
1. A test renders LOD boundaries from above and finds no cracks (no background pixels inside the terrain's silhouette).
2. Goldens of the demo terrain walk (beach, valley, ridge, overview, dusk) are looked at and described in the Handoff: grass, rock and scree blend with stones showing through; cliffs aren't stretched; sea and lakes reflect the sky; mountains fade to the horizon.
3. Rotation crawl on the terrain walk meets SPEC 8.6 or is reported against it with the cause.
4. Frame times (lavapipe headless, RTX 4080 full distance) in the Handoff; dumps unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-terrain
cargo test -p oxel-demo
```

## Out of scope
- Foliage, waves and underwater rendering, buildings, roads as meshes (the road material on the terrain is in scope).

## Progress log

## Review

## Try it

## Handoff
