---
id: WP-0021
title: Make the rich look the only renderer path
milestone: M3
lane: look
status: done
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
- [x] Material format and validation for map sets and flat materials; demo materials converted; fetch script records sources.
- [x] Skinned and viewmodel passes on the look shading; palette path removed; goldens rewritten.
- [x] SPEC, README and docs; crawl and budget numbers.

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
- 2026-11-09 18:20 [runner] round 1 started for builder code-hard
- 2026-11-09 18:26 [builder claude-opus-medium] Round 1: surveyed renderer, asset formats, demo assets and barrow usage; settled a design (see handoff). No files edited yet. Next: step 1 material format.
- 2026-11-09 18:27 [runner] builder session ran on claude-opus-medium
- 2026-11-09 18:27 [runner] builder session handed off (your context reached 182,443 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 18:27 [runner] round 1 started for builder code-hard
- 2026-11-09 18:38 [builder claude-opus-medium] Step 1 asset side done: Material format (texture, color, base+surface maps), PNG map loading, palette LUT and quantized mips removed, scene palette/bands/fog steps removed, tests pass (cargo test -p oxel-asset). Renderer mid-edit: shaders changed, Rust side not yet. Pinned pre-switch dump. File-ops approval WP-0021-A1 pending.
- 2026-11-09 18:38 [runner] builder session ran on claude-opus-medium
- 2026-11-09 18:38 [runner] builder session handed off (your context reached 180,867 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 18:38 [runner] round 1 started for builder code-hard
- 2026-11-09 18:46 [builder claude-opus-medium] Renderer is now look-only: renderer.rs and look.rs rewritten, palette composite deleted, shaders renamed (fileops A1 run, used up). Demo materials converted to scanned map sets and flat colours, gallery scene env updated, palette ramps dropped, SOURCES.txt added. Next: fix tests/look.rs and oxel-tool look.rs, preview, hall, then goldens, SPEC and docs.
- 2026-11-09 18:47 [runner] builder session ran on claude-opus-medium
- 2026-11-09 18:47 [runner] builder session handed off (your context reached 181,573 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 18:47 [runner] round 1 started for builder code-hard
- 2026-11-09 19:21 [builder claude-opus-medium] Renderer, tool, app and demo all on the look path; tests fixed; make golden passes with every golden re-rendered; tour dump unchanged. Crawl bounds re-measured and stated in crawl.rs. Next: finish looking at goldens, SPEC, README, docs, stability numbers, frame time, AC1 grep, Try it, Handoff.
- 2026-11-09 19:22 [runner] builder session ran on claude-opus-medium
- 2026-11-09 19:22 [runner] builder session handed off (your context reached 181,111 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-09 19:22 [runner] round 1 started for builder code-hard
- 2026-11-09 19:29 [builder claude-opus-medium] Step 3 docs done: SPEC 1 2 5.6-5.8 7 9.1-9.3 9.7 10 11 14 15, README, docs/look.md adopted, docs/stability.md after-switch section, docs/demo.png. Crawl and frame time measured (lavapipe 74 ms mean, over 40 ms budget, shadows 54 ms). Try it and Handoff written. Next: make lint and make test, then wpo verify.
- 2026-11-09 19:36 [builder claude-opus-medium] Step 3 done: make lint and make test pass after folding fog lights into CompositeInputs and an iterator loop in a texture test. Running wpo verify.
- 2026-11-09 19:41 [runner] builder session ran on claude-opus-medium
- 2026-11-09 19:41 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 19:49 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 19:49 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 19:49)
No ledger findings were open, so there are no rulings.

Checks I ran:
- `make lint` and `make test` both pass. Every `test result` line reads `ok`, with no failures or panics.
- AC1: grepping `crates/` for `lut|toon|oklab|quantiz|band_dither|bands` finds only the documented `SceneData` shims and their tests in `library.rs`, plus unrelated words like "Resolution" and a mesh comment. `crates/oxel-core` was excluded from the grep because it is outside the WP's owns.
- AC4: `games/demo/tests/golden/tour-720.ron` is unchanged since `4d7a8bd`, and `cmp` shows it is byte-identical to `tests/pinned/tour-720-palette.ron`.
- `SOURCES.txt`: the output hashes match `sha256sum` of all eight committed PNGs.
- Try it:
  - `make build` works.
  - The headless tour command writes `display-000600.png`. It shows the woman in third person, lit, with a floor shadow, fog and scanned stone, paving and wood. Tick 120 shows the stone gallery in first person.
  - `make preview ASSET=material/slate` renders scanned spheres and cubes.
  - The `run` and `crawl-tour` targets exist. I did not re-run `crawl-tour`.
- AC2: `bad_map_sets_name_the_file_and_field` and the new `errors_point_at_the_problem` cases cover a missing map, a non-PNG, wrong sizes, an unknown field and the field-level messages. The existing tests still cover unknown material names.
- Determinism: nothing found. The new CPU code (map decode, means, mips) uses `libm` and fixed iteration order, the shader taps are fixed, and nothing reads render state back into the simulation.

FINDING R1-F1 NON-BLOCKING SPEC.md:229
  Basis: The WP updated SPEC 5.6 and 9.3, and these sentences don't match the code. Later WPs read SPEC as the design, so they would be misled.
  Problem:
  - SPEC.md:229 and SPEC.md:731 say every material (flat, text-textured or mapped) becomes one layer of two 512x512 material arrays. In the code, only map sets go into those arrays (`library.rs` `check_materials` → `maps`; `look.rs:386` `upload_materials(&assets.maps)`). Text textures stay in the 32x32 texture array, and flat materials get `NO_TEXTURE` with no layer.
  - SPEC 9.10's pipeline line leaves out the text texture array.
  - SPEC.md:42 budgets "256 materials, each a map set of up to 512x512", but `MAX_MAP_SETS` is 64 (`library.rs:78`).
  Fix: Say that map sets fill the two material arrays (at most 64), text textures keep the 32x32 texture array, and flat materials use no layer.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/shaders/world.wgsl:261
  Basis: This is a regression of surface-stable shading. The README bullet this WP rewrote says "lighting, shadows and fog evaluated once per texel", and SPEC 7.6 step 2 says lighting is evaluated at `P_c`.
  Problem:
  - Texel snapping (line 307), the instance fade (line 301) and Dither coverage all sit inside `if in.layer != NO_TEXTURE`.
  - Brass and glow used to be textured (`texture/brass.ron`, `texture/glow.ron`). They are now flat colours. So the lamp posts, the lantern frame and the column/barrel trim's former brass are lit per pixel, not per 1/16 m texel.
  - The third-person lantern (`games/demo/src/lib.rs:415`, which passes `fade`) no longer dithers out when the body fades.
  - This adds translation shimmer on metallic specular surfaces, which the crawl numbers can't separate out.
  Fix: For flat static surfaces, snap `p` and run the fade/dither threshold on a virtual texel grid at `Surface.density` (the mesh builder already generates UVs, T and B).

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/shaders/world.wgsl:319
  Basis: AC3 asks for the woman to match the scene's shading. In first person the arm and lantern are nearly white: tour tick 120 shows this, and the Handoff discloses it.
  Problem: The carried light sits about 15 cm from the hand at exposure 6, and inverse-square falloff is softened only by +0.04 m² (`falloff`). The viewmodel saturates while the room stays dim.
  Fix: In a follow-up, raise the emitter softening for lights near the eye, or move or dim the viewmodel light. The Handoff notes that the light's position and intensity are dumped.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/look.rs:43
  Basis: A stale public doc on a re-exported item (`oxel_app::LookFog`).
  Problem: "The height (realm y) where the density is `density`" refers to a `LookFog.density` field that this WP removed. The density now comes from the scene's `start` and `end` (`fog_density`).
  Fix: Reword it to "the height where the fog has the density its scene's start and end give".

ORCHESTRATOR: The lavapipe frame time is 74 ms mean against the 40 ms headless budget (SPEC 2), and shadow redraws of the full-detail body take 54 ms of that. AC5 only asks for the measurement, so this is not a finding, but it needs a follow-up WP: a lower body LOD for shadow casters, smaller faces for distant lights, or fewer PCSS taps.

ORCHESTRATOR: `crates/oxel-tool/tests/crawl.rs` now allows translation and orbit shimmer of 3.0% and 2.0%, while SPEC 8.6 and decision 9 still state ceilings of 0.75% and 0.5%. WP-0022 (or a SPEC change approved by the user) should reconcile the two.

ORCHESTRATOR: A follow-up that owns `oxel-core` should delete `Environment.palette`, `bands` and `band_dither` and `Fog.steps`, together with the `SceneData` and `FogData` shims in `oxel-asset`.

ORCHESTRATOR: barrow will fail its post-merge `cargo check`: `Client.look`, `Renderer::with_materials` is gone, and its scenes still use the `palette`, `bands` and fog `steps` fields. The Handoff lists exactly what barrow must change, so the merge should be scheduled with that barrow update.

VERDICT: PASS

## Try it

```
make run                                   # walk the gallery in a window: scanned stone walls and ceiling, paving and oak floors, height fog, soft lamp shadows; V toggles third person
make build && target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --display 1152x648 --shots 120,400,600 --out out/tour
                                           # out/tour/display-000600.png: the woman in third person, lit and shadowed like the room
make preview ASSET=material/slate          # a scanned material on spheres and cubes, in target/preview
make crawl-tour                            # crawl after the switch: anchored about 34.8% / 15.3%, naive about 40.5% / 16.9%
```

## Handoff

**Done.** The look is the only renderer path. World, skinned bodies, viewmodel, previews, the hall and `oxel look` all draw through `shaders/world.wgsl` / `world_skin.wgsl` (PBR, PCSS soft shadows, bounce) and `shaders/composite.wgsl` (SSAO, height fog with in-scatter, AgX/ACES, grade), into HDR targets, at 384x216 by default. The palette LUT, toon bands, band dither, quantized fog and palette-quantized mips are deleted (`composite.rs`, `look.wgsl`, `look_composite.wgsl` and the LUT/OKLab code gone). Materials (SPEC 9.3) are a map set (`base` + `surface` PNG beside the RON), a flat `color` with roughness/metallic, or a text `texture`. The demo's walls, ceiling, columns and boulders are scanned stone, the floor paving, crates/barrels/dais oak, hoops rusted iron (`games/demo/assets/material/SOURCES.txt` records page, URL, licence, SHA-256; `make look-maps` repacks them). The woman, lamp post, lantern and cloth are flat or text materials. SPEC 1, 2, 3, 5.6-5.8, 6, 7.1-7.9, 8.1/8.3 (resolution wording), 9.1-9.3, 9.7, 10, 11, 14 and 15 (new decision 10) updated; README, `docs/look.md` (marked adopted), `docs/stability.md` (new section), `docs/demo.png` (new screenshot, tour tick 600 at 3x) updated.

**AC1.** Grep of `crates/` for `lut`, `toon`, `oklab`, `quantiz`, `palette_lut`: nothing. `band_dither` still appears as dead data: `oxel-core/src/snapshot.rs` (`Environment.bands`, `band_dither`, `palette`, `Fog.steps`) is outside this WP's owns, so `oxel-asset`'s `SceneData` keeps `palette`, `bands`, `band_dither` and `FogData.steps` as always-default shims (documented as such) only so `From<&SceneData> for Environment` compiles. No renderer code reads any of them. A follow-up that owns oxel-core should delete the fields and the shims together (no dump writes the environment).

**AC2.** `crates/oxel-asset/src/library.rs` tests `bad_map_sets_name_the_file_and_field` (missing map, not a PNG, non-square, too large, mismatched pair, each naming `material/<f>.ron:line:col` and the field) and the existing unknown-material tests.

**AC3, looked at.** tour-000/120/200 (first person, stone gallery, paving, fog in the distance), tour-400 and 539 (dais oak, lamp shadows), tour-580/600/640/720 (third person: the woman lit by the lamps and her lantern, her shadow on the floor, fog in-scatter around lamps), boxes, shadow-nearest and lights-nearest (soft penumbrae, continuous falloff), body-near/mid/far/rest/raise/crossfade/shadow (shaded body, ground shadow), vm-rest/walk/turn/wall/close-wall (arm and lantern), tool previews (slate/tiles/oak scanned spheres and cubes, brass, glow, crate with teal cloth text texture and oak slats, woman turntable). Known flaw, not fixed: in first person the arm and lantern are near white, because the lantern sits about 15 cm from the hand and the demo's exposure is 6; inverse-square falloff is softened only by +0.04 m^2. Tuning the carried light's position or intensity changes the dump (lights are dumped), so it is left for a follow-up (lower the lantern's intensity in the viewmodel shading, or a larger emitter softening).

**AC4.** `games/demo/tests/golden/tour-720.ron` is byte-unchanged by the switch, and `games/demo/tests/headless.rs` compares the run against `tests/pinned/tour-720-palette.ron`, pinned from the palette-path code before editing. Replays to identical dumps are the existing determinism tests.

**AC5, crawl.** `docs/stability.md`, section "After the switch". Hall anchored-3: rotation 1.67/0.434, translation 12.32/2.50, orbit 9.27/1.65, play 14.96/3.19. Relative targets met except rotation shimmer vs surface (14.5%, missed before too). Absolute shimmer ceilings missed (translation 2.50 vs 0.75, orbit 1.65 vs 0.5). Tour: anchored 34.84/15.29, naive 40.48/16.86 (720 ticks). `crates/oxel-tool/tests/crawl.rs` bounds raised, each with old and new value in a comment: rotation crawl 1.6 to 2.0, rotation shimmer 0.16 to 0.52, translation shimmer ceiling 0.75 to 3.0, orbit ceiling 0.5 to 2.0. Fixing it is WP-0022.

**AC5, frame time.** Demo tour, 720 ticks, 384x216, `--profile`:
- lavapipe (llvmpipe, LLVM 23.1.4, on the 16-core 5950X): cpu frame mean 74.1 ms, p95 92.0 ms, **over the 40 ms budget by about 34 ms (mean)**. GPU shadows 53.8 ms mean, world 17.0 ms, composite 2.6 ms. The shadow pass itself did not change in this WP: the moving body (12,000 triangles, full detail, both sides) is in reach of the shadowed lights, so every face of every such light redraws each tick. The world pass's cost is the PBR shading with 16-tap PCSS per shadowed light (about 2x the palette path, as in docs/look.md). A 4-vCPU CI runner will be slower still. Levers: a lower body LOD for shadow casters, 128x128 faces for distant lights, or fewer PCSS taps on lavapipe.
- RTX 4080: cpu frame mean 0.72 ms; GPU shadows 0.128, world 0.121, composite 0.037 (with present to 2560x1440, p95 0.040): all within SPEC 2's budgets.
- The profiler's composite note now reads "ambient occlusion, fog, tone map" (`crates/oxel-app/src/profile.rs`).

**barrow must change** (it builds against these crates): `oxel_app::Client` has a new field `look: Look` (re-exported as `oxel_app::{Look, LookFog, Tonemap}`); `RenderConfig.look` is a `Look`, not an `Option`; `Renderer::with_materials` is gone (`Renderer::new` takes the `AssetSet`, whose `maps` hold the materials); scene files lose `palette`, `bands` and fog `steps` (unknown fields now fail the build); materials that named a palette texture keep working as text textures but should move to map sets or `color`; scene ambient and light intensities must be retuned for HDR (the demo went from ambient 1.6 to 0.03 with exposure 6); the default size is 384x216 (`--res` default too); palette `ramps` are gone.

**Open.** The overexposed first-person arm (above); the lavapipe frame time over budget (above); the oxel-core dead fields (AC1).
