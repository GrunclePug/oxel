---
id: WP-0092
title: Build skinned four-legged creature bodies from a text recipe
milestone: M4
lane: creatures
status: todo
depends_on: []
builder: code-hard
reviewer: review
owns: [tools/creatures/**, tools/bodies/**, crates/oxel-asset/src/**, crates/oxel-asset/tests/**, crates/oxel-render/tests/**, crates/oxel-tool/src/preview.rs, games/demo/creatures/**, games/demo/assets/body/**, games/demo/assets/skeleton/**, games/demo/assets/material/**, games/demo/build.rs, Makefile, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game can have a skinned four-legged creature (a wolf- or boar-like animal about 0.6-1 m at the shoulder) as a body asset with a rig, three detail levels and materials, built from a committed text recipe like the human bodies, and drawn by the existing skinned renderer.

## Context
- SPEC 5.15 and 9.6 describe skinned bodies, and today they are human only: a MakeHuman (MPFB2) export through `tools/bodies/dress.py`, about 12,000, 6,000 and 3,000 triangles, 1.4 to 2.1 m tall, MPFB's game-engine bones, rig-fit checks against the mesh. Requested by a game for its first creature; species, stats and look stay in the game.
- **Source rule (project rules, `CLAUDE.md`):** Claude authors the assets; MakeHuman bodies and physically based materials are the only binary exceptions. So the creature comes from a generated recipe, not an imported model pack: a committed Blender script (`tools/creatures/`, run by `make creatures` like `make bodies`) builds the mesh from parameters (body length, shoulder height, leg and neck proportions, head, tail), skins it to a generated quadruped rig, cuts three detail levels, and exports the glTF. Its outputs are committed beside the recipe, with a source record like `SOURCES-<name>.txt` that lists no third-party file (or any CC0 texture it uses, with URL, licence and SHA-256). Materials: generated or the existing CC0 scan path (`docs/look.md`).
- **The rig:** a quadruped skeleton with stable bone names the rest of the engine can rely on (for example `pelvis`, `spine_01`..`spine_03`, `neck`, `head`, `jaw`, `tail_01`..`tail_03`, and per leg `upperleg_fl`, `lowerleg_fl`, `foot_fl`, `toe_fl` for front/hind left/right). Define it once in SPEC 9.6 next to the humanoid rig; a body names which rig kind it uses.
- **Where it lives:** creature bodies are bodies: `assets/body/<name>.ron` and `.glb` (the asset build's `build::collect` accepts only known directories, so no new `assets/creature/`), with a field naming the rig kind. **Size:** today `BodyData::height` is the mesh's whole Y extent; for a creature define and check the shoulder height (the highest point of the front shoulder joints above the feet in the rest pose) and the body length, and keep the human height check as it is. **Rig checks:** the quadruped rig's required bones, hierarchy (pelvis root, spine chain to neck and head, four legs from pelvis and spine_03, tail from pelvis) and axes (+Y up, -Z forward, as SPEC 1 sets) are checked at build, and malformed rigs are rejected with tests. **Preview:** `crates/oxel-tool/src/preview.rs` frames the face for humans; frame a creature by its head bone.
- **Generalise the checks, not loosen them:** triangle levels and size range per rig kind (a creature has its own budget, for example about 6,000 / 3,000 / 1,500, and a shoulder height range); the rig must still fit its own mesh (every bone inside the full-detail bounds grown by 5 cm). Human bodies keep exactly today's checks and outputs (the demo's woman byte-identical).
- **Demo:** add one creature body (a generic wolf-like animal), with a preview sheet (`oxel` preview of skinned bodies, WP-0011) looked at by eye, and a render test of it standing.
- **Policy:** this adds generated creature bodies (a committed recipe with its binary output, no third-party sources) to the project's binary exceptions; the project rules were updated on 2026-11-14 to say so. Exclude creature bodies and clips from the humanoid sole-track bake (WP-0057, WP-0088). If WP-0088 is in flight, coordinate edits to `games/demo/build.rs`.
- SPEC 1, 5.15, 9.6 and 10 wording for creature bodies: decide it with Sol when the shape of the change is clear, under the owner's standing instruction.

## Deliverables
- The creature recipe and rig, the generalised body checks, the demo creature with a preview and a render test, SPEC 9.6/10 text.

## Steps
- [ ] Quadruped rig and its bone names; body asset names its rig kind.
- [ ] Blender recipe: parameters to mesh, skin, three levels, materials, export, source record; `make creatures`.
- [ ] Per-kind build checks; demo creature, preview, render test.

## Acceptance criteria
1. `make creatures` regenerates the demo creature byte-identically (two runs), with a source record; the asset build accepts it under the creature checks and rejects a creature outside its size range or triangle budget, naming the file.
2. The demo's woman and every human asset, golden and dump are unchanged.
3. A render test draws the creature in its rest pose on the software adapter against a golden; its preview sheet is in `docs/` and was inspected.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Gaits and animation (WP-0093); walking, collision and behaviour (WP-0094); fur or feather rendering.

## Progress log

## Review

## Try it

## Handoff
