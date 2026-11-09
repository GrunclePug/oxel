---
id: WP-0020
title: Prototype the rich pixel look (a gate)
milestone: M2
lane: look
status: done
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
- [x] HDR target, tone map, physically based lights with material maps, linear mips; the prototype scene with placeholder materials.
- [x] Soft shadows, ambient occlusion, fog with height falloff and in-scattering.
- [x] Fetch the scanned set (approval for the network run); bake the procedural set in Blender.
- [x] Render views; contact sheets; crawl metric; frame times; `docs/look.md`.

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
- 2026-11-09 00:18 [runner] round 1 started for builder code-hard
- 2026-11-09 00:25 [builder claude-opus-medium] Read renderer, shaders, asset texture and mesh code, crawl tool and demo carry; wrote tools/look/fetch_scanned.py and asked approval WP-0020-A1 for its network run; no engine code changed yet; next: oxel-asset pbr module, renderer look mode, oxel look command
- 2026-11-09 00:25 [runner] builder session ran on claude-opus-medium
- 2026-11-09 00:25 [runner] builder session handed off (your context reached 186,044 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 00:25 [runner] round 1 started for builder code-hard
- 2026-11-09 00:32 [builder claude-opus-medium] Session 2: oxel-asset pbr module (MaterialMaps, MaterialArray, linear mips, roughness widening, FLAG_PBR) with tests; oxel-render look.rs (Look settings, material upload, composite pass, AgX and ACES); ran approved fetch A1: all four surfaces fetched (only ambientcg PavingStones115 404). Next: look.wgsl, look_composite.wgsl, renderer wiring
- 2026-11-09 00:34 [builder claude-opus-medium] Wrote look.wgsl and look_composite.wgsl; renderer: RenderConfig.look, Renderer::with_materials, look bind entries 6-8, 5-target world pipeline, LookPath built; compiles, look tone map tests pass. render() not yet wired for look attachments and composite. Next: render() wiring, render tests, oxel look tool
- 2026-11-09 00:35 [runner] builder session ran on claude-opus-medium
- 2026-11-09 00:35 [runner] builder session handed off (your context reached 180,837 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 00:35 [runner] round 1 started for builder code-hard
- 2026-11-09 00:46 [builder claude-opus-medium] Session 3: look path wired into Renderer::render, tests/look.rs (3 pass), all oxel-render tests pass; oxel look and oxel look-maps in crates/oxel-tool/src/look.rs; scanned maps converted; procedural set baked by prototypes/look/bake_procedural.py; first renders of all views. Next: tune look, rerun bake twice for byte identity, Makefile look targets, crawl and times, docs/look.md
- 2026-11-09 00:47 [runner] builder session ran on claude-opus-medium
- 2026-11-09 00:47 [runner] builder session handed off (your context reached 180,559 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 00:47 [runner] round 1 started for builder code-hard
- 2026-11-09 00:54 [builder claude-opus-medium] Session 4: views tuned, bake rerun byte identical, Makefile look targets, make look twice identical, crawl and frame times on lavapipe and RTX 4080, docs/look.md with sheets, reference sheet in target/look-ref; make lint and make test pass; waiting for approval of the look
- 2026-11-09 00:54 [builder claude-opus-medium] Steps 3 and 4 done
- 2026-11-09 00:54 [builder claude-opus-medium] docs/look.md written
- 2026-11-09 00:56 [runner] builder session ran on claude-opus-medium
- 2026-11-09 00:56 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 01:02 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 01:02 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 01:02)
No finding blocks the work package. All five acceptance criteria are met, the Try it commands exist and run, and the README and Cargo.lock rules hold. Six findings are non-blocking: five are wrong statements in the docs or comments, and one is an untested explanation of why the turn crawl misses its target.

**What I checked against code or output:**
- **Lint and tests:** `make lint` is clean. `make test` passes with no failures, so the existing tests and goldens are unchanged.
- **Crawl and colour numbers:** the table and colour counts in `docs/look.md` match `target/look/report.txt` exactly (0.603 / 4.390 / 0.576 / 4.129 / 0.184 / 1.126 % crawl, with 8 and 29 re-anchors). Lavapipe times are within run-to-run noise (report 8.15 ms against the doc's 8.08 ms). The RTX 4080 times match `target/look-gpu/report.txt`.
- **Criterion 2:** the look path has no palette lookup, toon bands or dithered fog. It has HDR with AgX or ACES, GGX lighting with normal and roughness maps, soft shadows, screen-space and map AO, and height fog. The contact sheets show the claimed relief, penumbra, falloff and haze.
- **Retro path unchanged:** the renderer change keeps the same layouts, targets and clear colour when `look` is `None`.
- **Shader structs:** `GpuComp`, `GpuShade` and `GpuFogLight` match their WGSL twins in size and order.
- **Licences:** `SOURCES.txt` records CC0-1.0, the URL and the SHA-256 for every fetched file.
- **Try it:** `--adapter auto`, `--times`, `--out` and `--reference` all exist. `~/barrow-graphics-goals` holds two PNGs, and `target/look-ref/reference.png` exists.
- **README:** one line added, documenting `make look` (allowed). Cargo.lock is untouched.

**Not checked:** I couldn't rerun the Blender bake (`blender` isn't on the allowed list), so the byte-identical bake rests on the builder's Handoff. Nothing in the script is obviously nondeterministic: it pins the seed, uses 1 sample, no denoising, and its own PNG writer.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/shaders/look_composite.wgsl:173
  Basis: The WP Context requires that "texel snapping (SPEC 7.6 step 2) still holds, so lighting is constant per texel", and asks for a screen-space AO term only "if it holds still on the canvas". `docs/look.md:155-163` blames all re-anchor crawl and shimmer on continuous-tone texels, but it never isolates the AO term.
  Problem: The screen-space AO runs once per canvas pixel. It uses the pixel's own position (`dir * dist`) and samples on a fixed screen-pixel spiral, so it varies inside a texel. On every re-anchor it therefore adds its own changes, on top of the texel resampling the doc describes. The claim that "the PBR shading, soft shadows, SSAO and fog in-scatter add no crawl of their own" is true only between re-anchors, where a pure turn leaves the canvas untouched anyway. Part of the 0.26% and 1.95% shimmer may come from this term.
  Fix: Measure the turn with `ssao: 0` and report the difference in `docs/look.md`, or evaluate the AO at the texel centre (distance `nd.w` instead of `dist`).

FINDING R1-F2 NON-BLOCKING docs/look.md:176
  Basis: The review prompt asks for every claim in changed docs to be checked against the code. This one describes how the gate's frame-time numbers were measured.
  Problem: The doc says the times are taken "over the slow turn" and "on lavapipe the times come from the yaw-slow crawl run". In the code, `times()` (`crates/oxel-tool/src/look.rs:604-633`) times 30 frames of each of the five still views after a warm-up. `turn()` measures no time at all. The "worst" column is the slowest frame across those still views.
  Fix: Change the sentence to "median and worst over 30 frames of each of the five views".

FINDING R1-F3 NON-BLOCKING docs/look.md:126
  Basis: The doc's description of the fog view, checked against the scene code.
  Problem: The doc says "The corridor beyond the doorway is lit only by fog in-scattering". The scene places a point light, `FAR`, in the corridor at (0.5, 2.2, -13.5) with radius 6 (`crates/oxel-tool/src/look.rs:375-381`). It lights the corridor walls and floor directly, which is the bluish light in `docs/look/door.png`.
  Fix: Say the corridor is lit by a dim cool light, and that the fog and falloff show against it.

FINDING R1-F4 NON-BLOCKING docs/look.md:33
  Basis: The doc's description of ambient occlusion, checked against the shader.
  Problem: The doc says "the material's AO map multiplies all light". The shader applies `map_ao` only to the indirect term (`crates/oxel-render/src/shaders/look.wgsl:349`). Direct light ignores it.
  Fix: Change the doc to say the AO map (like the screen-space term) darkens indirect light only.

FINDING R1-F5 NON-BLOCKING tools/look/fetch_scanned.py:9
  Basis: This is the committed text recipe for the scanned set, so it should point at where the choice is actually made.
  Problem: The docstring says each surface's candidate and tile size "is chosen in prototypes/look/scanned.ron". That file doesn't exist; the choice is the `SCANNED` constant in `crates/oxel-tool/src/look.rs:41`. That constant's own doc comment (`look.rs:37-40`) also promises "how many source pixels make one material texel", which the tuple doesn't hold.
  Fix: Point the docstring at `SCANNED` and trim its doc comment.

FINDING R1-F6 NON-BLOCKING crates/oxel-asset/src/pbr.rs:28
  Basis: The texel-density rationale the WP asks for has two versions that disagree.
  Problem: The `MATERIAL_DENSITY` comment says mip 0 is used "closer than about 1.4 m" and that 512 per metre "would only show closer than 0.37 m". `docs/look.md:63-66` says 1:1 at about 0.75 m and about 0.4 m. With 187 px/m at 1 m and the shader's `floor(log2(rho)+0.5)`, mip 0 is chosen below about 1.03 m. Separately, `Look::light_size` says "0 gives hard shadows" (`crates/oxel-render/src/look.rs`). The shader still filters 16 taps across one shadow texel's angle (`look.wgsl` `soft_shadow`, radius clamped to `texel_angle`), so the edge is slightly soft.
  Fix: Make the two density explanations agree (mip 0 below about 1 m, 1:1 at about 0.73 m), and say `light_size: 0` gives the narrowest filter rather than hard shadows.

VERDICT: PASS

## Try it
```
make look
# Look at docs/look/{wide,wall,third,first,door}.png: scanned | procedural | retro at 2x.
# Read docs/look.md for the crawl table, frame times and why the turn numbers miss SPEC 8.6.
target/release/oxel look --adapter auto --times --out target/look-gpu
target/release/oxel look --reference ~/barrow-graphics-goals --out target/look-ref
# target/look-ref/reference.png: your reference images beside the wide and third-person renders (local only).
```

## Handoff
- Built: the look mode in oxel-render (`RenderConfig::look`, `look.wgsl`, `look_composite.wgsl`, `look.rs`), `oxel-asset` pbr maps, `oxel look` and `oxel look-maps`, the prototype chamber, the scanned set (CC0, `prototypes/look/materials/scanned/SOURCES.txt` with URL and SHA-256) and the procedural Blender bake. The bake was run twice, and all 8 PNGs had the same SHA-256 both times. Makefile targets: `look`, `look-maps`, `look-bake`. README lists `make look`.
- `make look` passed: two runs gave identical PNGs. `make lint` is clean. `cargo test -p oxel-render --test look` passes 3 of 3. Retro goldens are unchanged.
- Crawl (docs/look.md): no crawl in any frame without a re-anchor. yaw-slow crawl 0.60% meets the 1.6% bound. yaw-medium crawl is 4.39%, and shimmer is 0.26% (yaw-slow) and 1.95% (yaw-medium), so both miss SPEC 8.6. The doc explains it: all of it happens on re-anchor frames, where continuous-tone texels rarely repeat an exact colour. It lists the levers: a larger theta, a coarser mip while turning, or a metric tolerance, which is a SPEC change.
- Frame time: 8.1 ms on lavapipe (retro 3.2 ms), 0.06 ms on the RTX 4080.
- Local reference comparison: `target/look-ref/reference.png`, not committed.
- Waiting for the user's approval of the look.
