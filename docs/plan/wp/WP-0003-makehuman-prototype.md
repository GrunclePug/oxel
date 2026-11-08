---
id: WP-0003
title: Prototype a MakeHuman body in the pixel pipeline
milestone: M2
lane: proto
status: todo
depends_on: []
builder: code
reviewer: review
owns: [prototypes/makehuman/**, crates/oxel-tool/examples/body_proto.rs, docs/prototypes/makehuman.md, docs/prototypes/makehuman/**, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
A side-by-side look, through the real pixel pipeline, at a smooth CC0 human body from MakeHuman (MPFB2) against the demo's box figure, so the user can decide by eye whether M2 moves from rigid segmented parts to imported, skinned meshes. A prototype: nothing here becomes engine API.

## Context
- The question: SPEC 9.6 has PS1-style rigid parts made of text primitives. A smooth body would need glTF import, skinning and an imported rig (SPEC changes the user approves after seeing this). At the 320x180 canvas a standing character is about 40-80 pixels tall, so the comparison must show what survives at that size.
- Licence: MakeHuman and MPFB2 exports, and MPFB2's core assets (base mesh, targets), are CC0, fine for a closed-source game. Use core assets only; third-party clothes, hair or skins carry their own licences and are out of scope.
- Tools on this machine (the PC): Blender 5.2 (`blender -b --python <script>` runs headless) with the MPFB2 extension installed in the user's Blender config. Its scripting services live in its installed source under `~/.config/blender/5.2/extensions/`; read them for how to create a human, set modifiers (macro sliders such as gender, age, muscle, weight, height) and export.
- Checked on this machine: with the user's Blender config (not `--factory-startup`, which leaves extensions off), `from bl_ext.blender_org.mpfb.services.humanservice import HumanService; HumanService.create_human()` makes a human of 19,158 vertices and 18,486 faces. That includes MakeHuman's helper geometry (joint and clothes helpers): remove it (MPFB's helper vertex groups) so only the visible body is exported.
- Rendering from code: `crates/oxel-tool/src/hall.rs` builds a scene from `MeshData` and `AssetSet::from_meshes` and renders it headless; follow it. The demo's figure is `games/demo/assets/model/figure.ron` (1.8 m, boxes).
- "Everything is text": the body is defined by the Blender script and its slider values; the exported meshes are generated into `target/`, never committed.

## Deliverables
- `prototypes/makehuman/make_body.py`: a Blender script that builds one adult body with MPFB2 from slider values written in the script, in its rest pose, and exports two OBJ files into `target/prototypes/makehuman/`: the full base mesh and a reduced copy (Blender's decimate) of about 1,500 triangles.
- `crates/oxel-tool/examples/body_proto.rs`: loads those OBJ files and the box figure, renders them through the headless pipeline (320x180 canvas, toon bands, palette, fog, one shadowed point light over a floor) and writes a contact sheet.
- A `make proto-body` target that runs both.
- `docs/prototypes/makehuman.md` with the sheet (`docs/prototypes/makehuman/*.png`), each mesh's triangle count, the frame time of each view on lavapipe, and what the builder observed.

## Steps
- [ ] Write the Blender script; export both meshes.
- [ ] Parse OBJ (positions and faces; flat materials, no textures) into `MeshData` in the example.
- [ ] Render the three figures side by side at 2, 4, 8 and 16 m from the front, and once from the third-person camera (boom 3 m, as the demo).
- [ ] Add `make proto-body`; write the report.

## Acceptance criteria
1. `make proto-body` regenerates both OBJ files and the contact sheet from a clean `target/`, with no file outside `target/` and `docs/prototypes/makehuman/` written.
2. The sheet shows the full body, the reduced body and the box figure, all 1.8 m tall and lit the same, in every view listed in Steps, at the canvas's own pixels (integer-scaled for viewing).
3. The report names the slider values, each mesh's triangle count, the frame time of each view, and the licence of every asset used (CC0 core assets only).
4. Nothing under `crates/` other than the example changes; `make lint` passes.

## Verify
```
make proto-body
test -s docs/prototypes/makehuman.md
```

## Out of scope
- Engine changes: glTF import, skinning, rigs, poses or animation; textures and skin maps; clothes, hair and other non-core assets.
- Deciding the M2 direction: the user does that from the sheet.

## Progress log

## Review

## Try it

## Handoff
