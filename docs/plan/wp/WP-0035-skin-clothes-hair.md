---
id: WP-0035
title: Dress skinned bodies: skin maps, eyes, hair and clothes
milestone: M3
lane: look
status: done
depends_on: [WP-0034]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-tool/**, games/demo/**, tools/**, SPEC.md, docs/look.md, docs/look/**, docs/bodies.md, docs/bodies/**, Makefile, .gitignore, crates/oxel-anim/src/tests.rs]
delegate: none
mode: single
skills: []
---

## Goal
The demo's woman looks like a person in a game, not a mannequin: textured skin with a normal map and subsurface-like softness, eyes, eyebrows, styled hair that moves with her head, and clothes (a tunic or dress, trousers or leggings, boots) that deform with her body, in first and third person, under the physically based light.

## Context
- Today bodies are one skinned mesh with a flat material (`docs/demo.png`: an unclothed, untextured figure). Oxel's games want characters at the level of modern RPGs, drawn as pixel art; clothes and armour must be swappable later (the item/equipment work, WP-0031, is in place).
- **Source assets (CC0 only):** MakeHuman's system assets ("makehuman system assets", CC0: skins, eyes, eyebrows, eyelashes, hair, clothes, as `.mhclo` proxies with textures), used through MPFB2 in Blender (already installed; its data dir has no system assets pack). A committed fetch script downloads the pack into a cache under `target/` (never into the user's Blender config; point MPFB at it from the export script, or load the `.mhclo`/textures directly), recording URL, licence and SHA-256 like `tools/look/fetch_scanned.py`. The export (`make bodies`, `tools/` Blender script) fits the clothes and hair to the body, transfers skin weights, and exports them with the body; the committed `.glb` and packed textures sit beside the text recipe (CLAUDE.md "Everything is text" exception for MPFB bodies). Check each chosen asset's licence file says CC0, list them in a SOURCES file.
- **Format (SPEC 9.6):** a body becomes several skinned meshes (body, eyes, brows, hair, each garment) sharing one skeleton, each with its own material (map set: albedo, normal, roughness, AO; hair and lashes need alpha cutout: use a stable texel-space dither or alpha-to-coverage-free cutout as SPEC 7.6 allows, no blending). Hidden-surface handling: body faces under clothes are deleted at export (MakeHuman's delete groups) to stop poke-through. Garments are selectable per body in the body RON (the game picks an outfit), so equipment can swap them later; render each as an attached skinned mesh on the same joint palette. LODs per mesh like the body's three levels.
- **Shading:** skin needs more than plain GGX to not look plastic at this resolution: a wrapped-diffuse or pre-integrated skin term, slightly lower specular; hair an anisotropic-ish highlight is optional; say what you chose and show it.
- **First person:** the viewmodel arms (5.15, 7.7) draw the sleeve and skin; the lantern glare fix (WP-0034) applies.
- **Look at it:** `oxel preview` turntables of the dressed body (front, side, back, close-up of face), third-person tour shots and first-person arm shots, compared with WP-0034's goldens, in `docs/bodies/` and the Handoff. Animation must not show clothes clipping badly during walk, run and sprint (frame strips).
- Budgets: triangles and lavapipe frame time with the dressed body (the headless budget).

## Deliverables
- Fetch script and SOURCES; export with skin, eyes, brows, lashes, hair and an outfit; multi-mesh body format with materials and outfits; skinned cutout; skin shading; previews; goldens; SPEC 9.6, 7.6, 10 updated; budgets.

## Steps
- [x] Fetch and licence-check the assets; export script dresses the demo's woman.
- [x] Multi-mesh bodies and outfits in the format and renderer; cutout hair.
- [x] Skin shading; previews, goldens, frame strips; budgets.

## Acceptance criteria
1. Every third-party file used is CC0, listed with URL, licence and SHA-256; the export is reproducible (two runs, identical `.glb`, or the differences explained).
2. Previews show a clothed woman with textured skin, eyes, brows and hair from four sides and a face close-up; the Handoff describes them.
3. Walk, run and sprint frame strips show no skin poking through clothes at the hips, knees, shoulders or elbows (describe any small cases left).
4. Invalid bodies (a garment with a missing texture, an unknown outfit) fail the build with locations.
5. The demo tour stays under the lavapipe budget set in WP-0034 (numbers); dumps unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- Cloth or hair simulation, facial animation, equipment swapping at runtime, armour.

## Progress log
- 2026-11-10 08:12 [runner] round 1 started for builder code-hard
- 2026-11-10 08:23 [builder claude-opus-medium] Step 1 mostly done: tools/bodies/fetch_makehuman.py (pinned SHA, make bodies runs it), games/demo/bodies/woman.py exports dressed multi-part glb plus woman_*.png map sets and body/SOURCES.txt. Committed glb restored to the old one until the loader accepts parts. Next: oxel-asset multi-part body format, renderer UVs/cutout/skin shading, previews, goldens, budgets.
- 2026-11-10 08:23 [runner] builder session ran on claude-opus-medium
- 2026-11-10 08:23 [runner] builder session handed off (your context reached 186,151 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 08:23 [runner] round 1 started for builder code-hard
- 2026-11-10 08:35 [builder claude-opus-medium] Step 2 done in code: oxel-asset multi-part bodies (PART.lodK meshes, outfits, outfit, garment covers, uvs, tangents, double-sided copies, read_body helper), FLAG_SKIN and map-set Cutout, renderer skinned vertex with uv tangent layer, world.wgsl cutout and skin wrap, woman material RONs and woman.ron, make bodies regenerated woman.glb (rig identical). oxel-anim demo_set patched (approved A1). Next: delete crates/oxel-asset/tests/rig_probe.rs, re-bless body goldens, previews, strips, budget, docs
- 2026-11-10 08:36 [runner] builder session ran on claude-opus-medium
- 2026-11-10 08:36 [runner] builder session handed off (your context reached 182,086 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 08:36 [runner] round 1 started for builder code-hard
- 2026-11-10 08:54 [builder claude-opus-medium] Steps 1 and 3 done: probe removed, face close-ups in body previews, goldens re-blessed after review, strips show no poke-through, tour 31.9 ms mean under 40, make bodies reproducible, SPEC and docs/bodies.md written; next verify
- 2026-11-10 08:54 [builder claude-opus-medium] Step 3 done
- 2026-11-10 08:56 [runner] builder session ran on claude-opus-medium
- 2026-11-10 08:56 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 09:00 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 09:00 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 09:00)
RULING: no findings were open in the ledger.

FINDING R1-F1 NON-BLOCKING crates/oxel-asset/src/library.rs:877 (the `Cutout` check removed from `check_materials`) and crates/oxel-render/src/shaders/shadow.wgsl:74
  Basis: Allowing `Cutout` on map sets opens a path the shadow pass can't handle. No current asset reaches it, because bodies use the discard-free `fs_solid` and every Cutout map set in the demo belongs to the woman. It matters as soon as a game puts a cutout map set (foliage, a grille) on a static model.
  Problem: The shadow pass's `fs_main` always samples the text-texture array `textures` at `in.layer`. For a map-set material, `layer` indexes `base_maps`, not `textures`. A static model with a `Cutout` map set would therefore cut its shadow by the alpha of an unrelated palette texture, or of a layer that doesn't exist. The world pass cuts by the base map's alpha, so the shadow and the surface disagree. The build used to reject this combination, and now it accepts it.
  Fix: In `shadow.wgsl` `fs_main`, sample `base_maps` at `center / MATERIAL_SIZE` when `SURFACE_PBR` is set, matching world.wgsl. Or keep rejecting `Cutout` map sets on models and allow them only through bodies.

FINDING R1-F2 NON-BLOCKING crates/oxel-asset/src/body.rs:767 (`mask |= 1 << bit` in `build_level`)
  Basis: SPEC 10 says "Validation is complete at build time". A bad body should come back as an error with its location, not crash the build script.
  Problem: When outfits wear more than `MAX_GARMENTS` (64) garments, `check_outfits` reports the problem but still returns every garment. `build_level` then runs anyway, and a tag naming garment 65 or later computes `1u64 << 64`. In a debug build-script run that panics, so the reported problem never prints. `dress` avoids this with `zip(0..64)`, but `build_level` has no such guard. This needs a body with 65 garments, so it is hypothetical.
  Fix: Return early before `build_level` once `check_outfits` has pushed a problem, or skip the bit when `bit >= MAX_GARMENTS`.

FINDING R1-F3 NON-BLOCKING crates/oxel-asset/src/body.rs:513 (`derive_tangents`)
  Basis: It is a robustness gap. world.wgsl normalises `in.tangent` and `in.bitangent` for every textured map-set pixel.
  Problem: If every triangle using a vertex has zero UV area, that vertex keeps T = B = 0, and `normalize(0)` gives NaN in `n`. Those pixels would light black or NaN. The committed previews show no such pixels, so the woman's export doesn't seem to hit this. A future export with a collapsed UV island would, and nothing in the build rejects it.
  Fix: When a vertex's sum count is 0, fall back to a frame built from its normal, or report the triangle at build time.

FINDING R1-F4 NON-BLOCKING docs/bodies.md:36 ("four sides at two elevations")
  Basis: A claim in a changed doc that doesn't match the image it describes.
  Problem: `docs/bodies/body-woman.png` shows eight yaw steps per elevation row, as the Handoff and the Try it line correctly say ("8 sides at 2 elevations").
  Fix: Change "four sides" to "eight sides".

FINDING R1-F5 NON-BLOCKING SPEC.md:334 ("Every vertex carries `TEXCOORD_0`")
  Basis: The spec and the code disagree. Accepted uses still work.
  Problem: The loader (`read_mesh`, body.rs:1066) accepts primitives without `TEXCOORD_0` and fills in zeros. It errors only when the primitive's material is textured, and the second half of the same SPEC sentence describes exactly that.
  Fix: Change it to "Every vertex of a textured material carries `TEXCOORD_0`; …".

ORCHESTRATOR: The WP's Context says "body faces under clothes are deleted at export (MakeHuman's delete groups)". The build instead tags them `skin~<garments>` and drops them at load, per outfit, so one glTF serves every outfit. SPEC 9.6 records this, and it meets criterion 3. If this design is accepted, the Context line could be changed to match it.

Checks I ran or confirmed:
* **Criterion 1:** the SHA-256 of `woman.glb` and of all 16 `woman_*` map PNGs match `SOURCES.txt`. All 94 licence entries in the fetched pack index are "CC0". `braid01`'s `.mhclo`, `.mhmat` and `.obj` headers say "released as CC0". I could not re-run the reproducibility check (`make bodies` needs Blender and isn't on the allowed list).
* **Criteria 2 and 3:** I looked at `docs/bodies/body-woman.png` (dressed from every side, face close-ups with eyes, brows and hair), `anim-sprint.png` (I saw no skin through the clothes at hips, knees, shoulders or elbows) and the two tour shots (sleeved arm with the lantern, dressed woman in the room).
* **Criterion 4:** covered by the new rows in `every_check_names_the_file_and_place`. `cargo test -p oxel-asset` passed (57 tests plus 1).
* **Criterion 5:** `make lint` is clean. No golden `.ron` dumps changed in the diff.
* **Try it:** the commands are valid. The `preview` target exists, `anim/sprint.ron` exists, and `headless` takes `--adapter software`, `--script`, `--shots 0,400` and `--out`.
* **Shader:** the skin wrap leaves non-skin shading unchanged in exact arithmetic (wrap 0 gives the old `nl` cutoff and `kd*nl + spec*nl`).
* **Map sizes:** UVs scaled by the map's own `size` are correct, because smaller map sets are tiled across the 512-texel layer.
* **Determinism:** no simulation code changed.
* **README and Cargo.lock:** the README changes only describe the new feature. Cargo.lock is unchanged.

VERDICT: PASS

## Try it

```
make preview ASSET=body/woman      # target/preview/body-woman.png: dressed woman from 8 sides at 2 elevations, LODs, face close-ups
make preview ASSET=anim/sprint     # target/preview/anim-sprint.png: front and side strip, no skin through the clothes
make build && target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --shots 0,400 --out target/try
# target/try: tick 0 first person (sleeved arm with the lantern), tick 400 third person (dressed woman in the room)
```

Look for: textured skin with soft light past the shadow edge, dark cutout hair, brown eyes and brows, a maroon jacket, dark skirt, striped leggings and boots; the same in `docs/bodies.md`.

## Handoff

**What was built.** Bodies are now several skinned parts on one rig (SPEC 9.6): glTF meshes `PART.lodK`, materials mapped by name, body faces under garments tagged `skin~<garments>` and dropped when an outfit wears any of them, `outfits` / `outfit` in the body RON, `BodyData::dress(outfit)` for later equipment. UVs and per-texel T/B for every part; double-sided materials get back-face copies at load. Map sets may be `Cutout` (base alpha is coverage, cut at 0.5) and materials may be `skin: true` (SPEC 7.6 item 8: per-channel wrapped diffuse `w = (0.45, 0.2, 0.1)`, specular x0.7; a pre-integrated lookup was judged invisible at 384x216). `tools/bodies/fetch_makehuman.py` fetches MakeHuman's CC0 system assets pack into `target/` at a pinned SHA-256; `games/demo/bodies/woman.py` dresses the woman (skin, eyes, brows, lashes, hair, jacket and skirt, leggings, boots) and writes `assets/body/SOURCES.txt` (every source file's URL, CC0 licence, SHA-256, and every output's SHA-256). `oxel preview` body sheets gain three face close-ups. SPEC 2, 7.5, 7.6, 9.3, 9.6, 10 and the README are updated; `docs/bodies.md` has the images, shading choice and numbers.

**Criteria.**
1. All files CC0 and listed in SOURCES.txt. `make bodies` run twice: every output SHA-256 identical (glb 372973e7...); the rig equals the undressed export's (53 joints).
2. `docs/bodies/body-woman.png`: eight sides at 10 and 35 degrees (front, side, back), LOD 0-2, face close-ups front/45/90: dark bob-like braid hair, brown eyes, brows, lashes, textured skin, maroon jacket, dark green skirt, black leggings with a white stripe, boots.
3. `docs/bodies/anim-{walk,run,sprint}.png` front and side: no skin through the clothes at hips, knees, shoulders or elbows in any frame. Small case left: boot soles reach 2 cm below the rig's floor (y = -0.020 m), hidden by the ground in the tour.
4. oxel-asset tests: unknown outfit, unknown garment, body as garment, garment tag no outfit wears, garment material missing its PNG, textured part without UVs, bad mesh names, missing body part, part gaining triangles: each fails with its RON location.
5. Tour on lavapipe: mean frame 31.94 ms (before 24.81 ms; budget 40 ms), p95 40.8 ms; prepare 0.18 -> 0.49 ms, shadows 11.4 -> 15.7 ms (the dressed shadow level). Dumps unchanged: the tour test's pinned palette dump and golden dump both match; replay tests pass. `make lint` clean; `make golden` ran the whole workspace's tests with no failure and re-blessed the images that changed because she is dressed (body-*, vm-*, preview-body-woman, preview-anim-wave, tour-*), each looked at.

**Notes.** Triangles: 20,648 / 10,198 / 5,121 at the three levels (hair 3,000 counted twice for its back faces). A cheap later win: skip the double-sided copies in the shadow pass, which already draws both sides. The posed shadow level carries no UVs, so hair casts a solid shadow (SPEC 7.5). `docs/demo.png` (outside this WP's owns) still shows the undressed figure.
