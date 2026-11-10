---
id: WP-0023
title: Give surfaces depth with parallax occlusion and self-shadowing
milestone: M3
lane: look
status: todo
depends_on: [WP-0022]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-tool/**, games/demo/**, tools/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/performance.md, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
Brick, stone, cobble and bark surfaces read as having real depth: mortar and cracks sink in, stones stand out and hide what's behind them at an angle, and light rakes across them, casting each stone's shadow into the gaps beside it, as heavily modded Skyrim's parallax does, still drawn as stable pixel art.

## Context
- **The user (2026-11-09):** "i really love modded ksp and skyrim with paralax and stuff. i love seeing a rock / brick wall actually have depth and shape for example, not just being a flat wall with textures." This WP is the in-surface depth; WP-0024 adds real geometry for silhouettes and corners.
- Material map sets (WP-0021; read its Handoff) carry albedo, normal, roughness, metallic and AO. Add a height map: Poly Haven ships `disp` / ambientCG `Displacement` for every scan already fetched; extend the fetch script (sources recorded with SHA-256 as now) and the Blender bake. A material declares its depth in metres (e.g. 0.03 for brick).
- **Technique:** parallax occlusion mapping (a ray march through the height field in tangent space, steps scaled by view angle, a final linear refinement), with a soft self-shadow march towards each light (the nearest shadowed lights and the sun when there is one). Depth-correct output (write the parallax depth) so props meet walls at the displaced surface, if it costs little; say whether you did.
- **Pixel stability:** the march decides which texel a pixel sees; snap that texel's uv to its centre after the march (SPEC 7.6's texel snapping) and shade at that texel, so each texel is constant inside itself. Parallax motion while translating is real geometric motion, like a box edge's, and is expected; rotation must still meet 8.6 (WP-0022). Measure both and report.
- Mips: the march must use the same whole mip level as shading; distant surfaces fade the depth out over a range so far walls don't alias.
- Cost on lavapipe and on the RTX 4080 (budget, SPEC 2): measure with and without.
- Look at contact sheets: grazing angles on walls and floor, a torch close to a wall (shadows in the mortar), the corridor in first person. Compare against the WP-0021 goldens side by side in `docs/look/`.

## Deliverables
- Height maps in material sets; POM with self-shadowing in the world pass; depth fade with distance; SPEC 7.6 and 9.3 updated; before/after sheets; crawl and cost numbers.

## Steps
- [ ] Height maps fetched and baked; material depth field validated.
- [ ] POM and self-shadow march; texel snap after the march; distance fade.
- [ ] Sheets, crawl, cost; SPEC and goldens.

## Acceptance criteria
1. A contact sheet in `docs/look/` shows the same wall, floor and torch shots without and with parallax; at grazing angles stones visibly occlude the mortar behind them, and a light near a wall casts stone shadows into the joints (described in the Handoff).
2. SPEC 8.6 rotation targets still hold (`make crawl` numbers in `docs/stability.md`); translation numbers are reported with and without parallax.
3. A unit test checks the march against a hand-computed height field (a step function) for the hit position.
4. The cost per frame with and without parallax on lavapipe is in the Handoff, and the gallery stays under the 40 ms headless budget.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
```

## Out of scope
- Mesh displacement and silhouettes (WP-0024), terrain materials.

## Progress log

## Review

## Try it

## Handoff
