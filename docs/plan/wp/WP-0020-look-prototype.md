---
id: WP-0020
title: Prototype the rich pixel look (a gate)
milestone: M2
lane: look
status: todo
depends_on: [WP-0019]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-app/**, crates/oxel-tool/**, docs/look.md, docs/look/**, prototypes/look/**, tools/**, Makefile, .gitignore]
delegate: none
mode: single
skills: []
---

## Goal
A prototype shows what Oxel looks like as high-quality 3D drawn as pixel art: full colour, physically based light, detailed scanned or procedural materials, soft shadows, ambient occlusion and atmosphere, at about 384x216, still pixel-stable while turning. It renders one stone chamber two ways, with scanned CC0 materials and with Blender-procedural ones, and stops for the user's approval before anything is built on it, like the M1 stability gate (SPEC 8.7).

## Context
- **The user's decision (2026-11-09).** The target is not retro graphics: it is high-quality graphics in a pixel-art style. Their reference images (kept outside the repository, at `~/barrow-graphics-goals/`; never commit them, they are someone else's work) render at about 400x225 effective pixels with 30,000 to 40,000 colours: no small palette, no dithering, realistic shading with specular highlights on metal and wet stone, soft shadows, ambient occlusion in creases, depth haze and fog, and detailed textures and models. The difference from Oxel today is not resolution; it is everything inside the pixels. The user approved: a look prototype as a gate; physically based lighting with normal and roughness maps; HDR with tone mapping; soft shadows; ambient occlusion; depth fog and haze; about 384x216; no palette LUT and no toon bands; no temporal effects that smear pixels (still a non-goal); and content from CC0 scanned materials (ambientCG, Poly Haven) as a base plus Blender-scripted procedural materials, settled by this prototype's side-by-side.
- **What stays.** The anchored canvas (SPEC 8.3) and its crawl metric (8.4, 8.6), point-sampled upscaling to the display, determinism, the headless runner on lavapipe, skinned bodies, animation, the viewmodel and carried light. Pixel stability while turning is the reason the canvas exists; richer shading must not lose it.
- **What it replaces (only after approval).** SPEC 1 "A specific look" (palette-limited), 7.6 step 3 toon lighting and steps 1 and 6 (palette-requantized mips, quantized dithered fog), 7.8 palette LUT, 9.1 to 9.3 (palettes, 32x32 text textures, materials), and the "everything is text" rule for materials. Do not change SPEC.md in this WP. Build the prototype beside the current path so every existing golden and test stays as it is: a separate look mode in `RenderConfig` (or a prototype renderer path), selected by the prototype only.
- **Prototype scene.** Like the M1 crawl hall, built from engine primitives and a few models, under `prototypes/look/`: a stone chamber (rough stone walls, a flagstone floor, wooden beams or a door, a metal fitting such as a bracket or grate), one wall torch, the demo's woman (`games/demo/assets/body/woman`) standing in it carrying the lantern (WP-0013 to WP-0016), and a doorway to a darker space so fog and falloff read. Render it at 384x216 (a whole 5x to 1920x1080) from a few views: wide, close on a wall, her in third person, first person with the lantern, and a slow turn for the crawl metric.
- **Shading to build** (choose the techniques; keep them deterministic and pixel-stable on the canvas):
  - Physically based direct light (Lambert diffuse, GGX specular) with albedo, normal, roughness, metallic and AO maps; texel snapping (SPEC 7.6 step 2) still holds, so lighting is constant per texel.
  - HDR target and a tone map (ACES or AgX), then an optional gentle colour grade; no palette.
  - Soft shadows from the cube maps (filtered in a way that doesn't crawl inside a texel).
  - Ambient occlusion (from the material's AO map, plus a screen-space or baked term if it holds still on the canvas).
  - Depth fog with height falloff and light in-scattering near lights (a cheap volumetric approximation, no temporal accumulation).
  - Standard linear-light mip chains (not palette-requantized), still sampled at an integer level and point-sampled.
- **Materials, two sets of the same surfaces** (stone wall, floor, wood, metal):
  - **Scanned:** CC0 materials from ambientCG or Poly Haven, fetched by a text script in `tools/` that records each one's URL, licence (CC0) and SHA-256, and resizes to the prototype's texel density (pick it: 256 or 512 px per metre, and say why, given that a wall 3 m away spans about 70 pixels). The script's network run needs approval (ask with `wpo ask-approval`, giving the URLs).
  - **Procedural:** a Blender script (Blender is on the PC, `blender -b`) that builds each surface from shader nodes and bakes the same maps at the same size. Deterministic: rerunning it gives identical files.
  - Binary maps are committed beside a text recipe (the fetch script or the Blender script), as skinned bodies are (SPEC 9.6). Keep them small.
- **Output for the gate.** `docs/look.md`: what was built, the chosen defaults, and for each view a contact sheet comparing scanned and procedural side by side at display scale (`docs/look/*.png`), plus the same views in today's retro path for contrast; the crawl numbers (8.4 metric on the slow turn) for both sets against today's path; GPU frame time on lavapipe and on the PC's GPU. Build a local-only comparison sheet that puts a reference image beside the renders (written under `target/`, never committed), and say in the Handoff where it is. Then stop: set the Handoff's last line to "Waiting for the user's approval of the look."

## Deliverables
- The look mode in the renderer (beside the current path), the prototype scene and its runner target (`make look`).
- Both material sets with their recipes and licence records.
- `docs/look.md` with contact sheets, crawl numbers and frame times; the local reference comparison.

## Steps
- [ ] HDR target, tone map, physically based lights with material maps, linear mips; the prototype scene with placeholder materials.
- [ ] Soft shadows, ambient occlusion, fog with height falloff and in-scattering.
- [ ] Fetch the scanned set (approval for the network run); bake the procedural set in Blender.
- [ ] Render views; contact sheets; crawl metric; frame times; `docs/look.md`.

## Acceptance criteria
1. `make look` renders every view of the prototype in both material sets, deterministically (two runs produce identical PNGs), on lavapipe.
2. The look mode uses no palette LUT, no toon bands and no dithered fog, and has HDR with a tone map, physically based lights with normal and roughness maps, soft shadows, ambient occlusion and height fog; each is visible in a named view in `docs/look.md`.
3. The slow-turn crawl numbers of both sets are in `docs/look.md` next to today's path's; anchored crawl stays within SPEC 8.6's targets, or the doc says by how much it misses and why.
4. Every existing test and golden passes unchanged (`make test`); `make lint` passes; scanned materials are CC0 with their URL and SHA-256 recorded; the procedural bake is byte-identical when rerun.
5. The Handoff ends with "Waiting for the user's approval of the look."

## Verify
```
cargo test -p oxel-render
make look
```

## Out of scope
- Changing SPEC.md, the demo's look, or barrow; models beyond the prototype's primitives and a few simple props; clothes, hair and skin textures on the body (a follow-up after approval); performance tuning beyond measuring.

## Progress log

## Review

## Try it

## Handoff
