---
id: WP-0021
title: Make the rich look the only renderer path
milestone: M3
lane: look
status: todo
depends_on: [WP-0020]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-app/**, crates/oxel-tool/**, crates/oxel-anim/**, games/demo/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/demo.png, docs/performance.md, tools/**, prototypes/**, Makefile, .gitignore, .github/**]
delegate: none
mode: single
skills: []
---

## Goal
Every scene Oxel draws (static models, skinned bodies, the viewmodel, previews) goes through the look path WP-0020 prototyped: physically based light on scanned material maps, HDR, a tone map, soft shadows, ambient occlusion and height fog, at 384x216 by default. The palette path (LUT, toon bands, dithered fog, palette-quantized mips) is removed, and the demo's gallery is drawn with scanned CC0 materials.

## Context
- **The user's decision (2026-11-09).** They looked at the five sheets in `docs/look/` and chose the scanned set (the left panels): "i think the left most image on each looks best". They also said it is still not as modern as they want; surface depth (parallax, displacement) is the next WPs (WP-0023, WP-0024), so keep this one to adopting what was prototyped. Oxel's target is now open-world games (towns, wilderness, water) at high quality drawn as pixel art, not retro: SPEC 1's "A specific look" goal, section 7 and section 9's palette, texture and material formats must say so. The CLAUDE.md "Look" bullet calls WP-0020 a gate; that gate is passed.
- Read WP-0020's Handoff and `docs/look.md`. The path today is `RenderConfig::look: Option<Look>` (`crates/oxel-render/src/look.rs`, `shaders/look.wgsl`, `look_composite.wgsl`), used only by `oxel look` on the prototype chamber. Static models only? Check: skinned bodies (`world_skin.wgsl`) and the viewmodel pass must get the same shading, shadows and fog, or the woman will look pasted in.
- **Materials.** SPEC 9.3's `Material(texture: ..)` points at a 32x32 palette texture (9.2). Make a material name a map set instead: scanned maps fetched by a committed script that records URL, licence and SHA-256 (as `tools/look/fetch_scanned.py` and `prototypes/look/materials/scanned/SOURCES.txt` do), or baked by a Blender script, with the packed PNGs committed beside the recipe (oxel CLAUDE.md, "Everything is text": both are allowed exceptions). A flat-colour material (albedo, roughness, metallic, no maps) stays possible as text, for glow, brass trim and simple props. Text textures (9.2) may stay as a way to author small albedo maps if it's cheap; if they go, say so in the SPEC. Validation and typed IDs stay build-time (5.6).
- **The demo's gallery** (`games/demo/assets/`) must look like the prototype: scanned stone, paving, wood and metal on its walls, floor, crates, barrels and columns; the woman, lamp post and lantern with flat or simple materials until bodies get skin and clothes (a later WP). Keep the demo independent of barrow (CLAUDE.md).
- **Resolution.** 384x216 by default (`RenderConfig` width/height stay configurable; games pick). It is 5x at 1920x1080; 2560x1440 letterboxes at 6x (2304x1296). Keep SPEC 2's statement honest. The anchored canvas, texel snapping and determinism rules stay; no temporal effects.
- **Crawl.** The yaw-medium rotation miss on detailed materials is WP-0022's; here, record `make crawl` / `make crawl-tour` numbers after the switch in `docs/stability.md` without trying to fix them, and adjust the crawl tests' expectations only as far as the switch requires, stating each change.
- **Budgets.** Measure lavapipe frame time for the gallery and the headless 40 ms budget (SPEC 2). If over, say by how much and what costs it.
- barrow (`../barrow`) builds against these crates (post-merge hook runs its `cargo check`): keep public APIs it uses compiling, or note in the Handoff exactly what barrow must change (it uses `RenderConfig`, materials and palettes). Don't edit barrow.

## Deliverables
- One renderer path (look) for world, skinned and viewmodel passes; palette path removed.
- Material format with map sets and flat materials; build-time validation; SPEC 1, 2, 7, 9.1-9.3, 10, 11, 15 updated.
- Demo gallery on scanned materials; all goldens rewritten and looked at; crawl and frame-time numbers.

## Steps
- [ ] Material format and validation for map sets and flat materials; demo materials converted; fetch script records sources.
- [ ] Skinned and viewmodel passes on the look shading; palette path removed; goldens rewritten.
- [ ] SPEC, README and docs; crawl and budget numbers.

## Acceptance criteria
1. No palette LUT, toon band or palette-quantized mip code remains in `crates/` (grep shows none), and SPEC sections 1, 7 and 9 describe the physically based path as the only one.
2. Invalid materials (a missing map file, a map of the wrong size, an unknown material name in a model) fail the build with the file and field named, covered by tests.
3. The demo gallery's goldens and walkthrough screenshots show scanned stone, paving and wood, a lit, shadowed woman matching the scene's shading, and fog; the Handoff describes each shot looked at.
4. Dumps are unchanged by the switch (rendering never feeds back), and every scripted run replays to identical dumps.
5. `docs/stability.md` has the crawl numbers after the switch; the Handoff has the gallery's lavapipe frame time against the 40 ms budget.
6. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- Parallax, displacement, sun and sky, terrain, skin and clothes textures, fixing the yaw-medium crawl.

## Progress log

## Review

## Try it

## Handoff
