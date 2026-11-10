---
id: WP-0035
title: Dress skinned bodies: skin maps, eyes, hair and clothes
milestone: M3
lane: look
status: todo
depends_on: [WP-0034]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-tool/**, games/demo/**, tools/**, SPEC.md, docs/look.md, docs/look/**, docs/bodies.md, docs/bodies/**, Makefile, .gitignore]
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
- [ ] Fetch and licence-check the assets; export script dresses the demo's woman.
- [ ] Multi-mesh bodies and outfits in the format and renderer; cutout hair.
- [ ] Skin shading; previews, goldens, frame strips; budgets.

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

## Review

## Try it

## Handoff
