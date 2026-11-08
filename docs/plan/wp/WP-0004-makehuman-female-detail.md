---
id: WP-0004
title: Compare detail levels and shading on a female MakeHuman body
milestone: M2
lane: proto
status: todo
depends_on: [WP-0003]
builder: code
reviewer: review
owns: [prototypes/makehuman/**, crates/oxel-tool/examples/body_proto.rs, docs/prototypes/makehuman.md, docs/prototypes/makehuman/**, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
A second look through the pixel pipeline, on a female body (the default for characters from now on), to find the lowest detail level that keeps what the full mesh shows, and whether smooth shading keeps more of it than flat shading. The user picks from the sheet. Still a prototype: no engine API.

## Context
- WP-0003 built the pipeline: `prototypes/makehuman/make_body.py` (Blender with MPFB2, headless) exports OBJ into `target/prototypes/makehuman/`, and `crates/oxel-tool/examples/body_proto.rs` renders a contact sheet; `docs/prototypes/makehuman.md` is its report. Extend both; replace the report's content with this round's.
- The user's verdict on WP-0003: the 1,500-triangle body loses too much compared with the full mesh; the box figure is no longer of interest; characters are female by default.
- Shading: the engine's `Vertex.normal` is interpolated by the world shader (`crates/oxel-render/src/shaders/world.wgsl`), and the doc comment calls it a face normal only because the asset pipeline builds flat meshes. Smooth shading needs only per-vertex normals averaged over the faces around each vertex (angle-weighted), computed in the example's OBJ loader. The full body's flat triangles broke the top toon band into speckles of the highlight colour (WP-0003 report); smooth normals may remove that.
- Lavapipe frame times from WP-0003: full body about 8 ms, 1,500 triangles about 1.4 ms (`docs/prototypes/makehuman/times.txt`).
- Licence: MakeHuman / MPFB2 core assets only (CC0).

## Deliverables
- The Blender script builds an adult female body (MPFB's gender macro at its female end, other macros at their defaults, all values written in the script) and exports the full mesh and decimated copies of about 12,000, 6,000 and 3,000 triangles.
- The example renders, without the box figure, every level at 2 m and 8 m from the front and from the third-person camera, once with flat and once with smooth normals, as contact sheets (a flat sheet, a smooth sheet, and a close-up sheet at 2 m with both shadings side by side).
- The report: the slider values, each level's triangle count, the median frame time of each level and shading on lavapipe, the licences, and what the builder observed.

## Steps
- [ ] Make the body female and export the four levels.
- [ ] Add smooth normals to the OBJ loader, chosen per render.
- [ ] Render the sheets; drop the box figure.
- [ ] Rewrite the report for this round.

## Acceptance criteria
1. `make proto-body` regenerates every mesh and sheet from a clean `target/`, writing nothing outside `target/` and `docs/prototypes/makehuman/` (besides the report), and fails when the Blender script fails.
2. The sheets show the four levels side by side, each 1.8 m tall and lit the same, at 2 m, 8 m and third person, in flat and in smooth shading, at the canvas's own pixels (integer-scaled for viewing), with every tile labelled by level and shading.
3. Smooth normals are angle-weighted averages of the faces around each vertex, and a unit test in the example checks them on a small mesh.
4. The report lists the slider values, triangle counts, frame times per level and shading, and every asset's licence.
5. Nothing under `crates/` other than the example changes; `make lint` passes.

## Verify
```
make proto-body
cargo test -p oxel-tool --example body_proto
```

## Out of scope
- Engine changes (mesh import, skinning, rigs, the asset pipeline's normals); textures, clothes and hair; male bodies.
- Choosing the level: the user does that from the sheets.

## Progress log

## Review

## Try it

## Handoff
