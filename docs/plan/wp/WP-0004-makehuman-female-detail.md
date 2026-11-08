---
id: WP-0004
title: Compare detail levels and shading on a female MakeHuman body
milestone: M2
lane: proto
status: done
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
- [x] Make the body female and export the four levels.
- [x] Add smooth normals to the OBJ loader, chosen per render.
- [x] Render the sheets; drop the box figure.
- [x] Rewrite the report for this round.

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
- 2026-11-08 15:15 [runner] round 1 started for builder code
- 2026-11-08 15:17 [builder claude-opus-low] Steps 1 to 3 implemented: female body, four levels, smooth normals with test, sheets; running make proto-body
- 2026-11-08 15:17 [builder claude-opus-low] smooth normals done
- 2026-11-08 15:18 [builder claude-opus-low] Sheets rendered and report rewritten; stale WP-0003 images could not be deleted, noted in Handoff
- 2026-11-08 15:18 [builder claude-opus-low] report done
- 2026-11-08 15:19 [runner] builder session ran on claude-opus-low
- 2026-11-08 15:19 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 15:21 [runner] reviewer session ran on agy-opus-5.5-high
- 2026-11-08 15:21 [runner] verified and review passed; done

## Review
### Review 1, round 1 (agy-opus-5.5-high for review, 2026-11-08 15:21)
No open findings were carried over from earlier reviews. This review found nothing blocking: all five acceptance criteria are met and the Try it command exists. There are four minor (non-blocking) findings and one note for the orchestrator.

**What I checked**

- **Lint and tests:** I ran `make lint` and it passed. I ran `cargo test -p oxel-tool --example body_proto` and all 3 tests passed. I did not re-run `make proto-body`; the runner already ran it.
- **Smooth-normal test (criterion 3):** I worked through the cube-corner test by hand.
  - The corner vertex gets 90° from each of its three faces, so its normal is the diagonal. Counting per triangle would weight the faces 2:1:2, and weighting by area would give 1:0.5:1. Either way the normal tilts, so the test does catch those weightings.
  - The edge vertex gets 90° from the -Z face and 45° + 45° from the -Y face, so its normal sits halfway between them. That matches the test's comment.
  - The report says the world shader renormalises the interpolated normal. That's true: `world.wgsl:87` and `:190`.
- **Sheets (criterion 2):** I looked at `sheet_flat.png`, `sheet_smooth.png` and `closeup.png`.
  - The four levels sit side by side in each of the 2 m, 8 m and third-person rows, all in the same scene and light.
  - Sheet tiles are shown at 2x and the close-up at 4x.
  - Every tile is labelled. The 3x5 font has a glyph for every character the labels use.
  - The close-up crop is 80×180 and starts at row 0 of the 180-pixel canvas, so it doesn't overflow.
- **Report claims:** I measured on-screen heights from the images: about 142 px at 2 m and about 35 px at 8 m, which matches the report. The triangle counts, vertex counts and heights match `times.txt`.
- **Make target and scope (criteria 1 and 5):** `make proto-body` uses `--python-exit-code 1`, so it fails when the Blender script fails. Its only outputs go to `target/prototypes/makehuman` and `docs/prototypes/makehuman`. The only file changed under `crates/` is the example.
- **Determinism:** No new problems. The only wall-clock read is `Instant::now()` in `median_frame`, which already has an `#[expect]` with a reason, and it is profiling code, not simulation.

FINDING R1-F1 NON-BLOCKING docs/prototypes/makehuman.md:46-50
  Basis: The report shows numbers from a different run than the `times.txt` committed next to it, which confuses anyone checking one against the other.
  Problem: The frame-time table doesn't match the committed `docs/prototypes/makehuman/times.txt`. For example, front 2 m, 6k smooth is 3.12 in the report but 2.48 in `times.txt`, and front 2 m, full flat is 7.84 against 8.02. The report says "One run" but doesn't say that this run is not the one in `times.txt`.
  Fix: Copy the values from the committed `times.txt` into the table, or say the table comes from an earlier run.

FINDING R1-F2 NON-BLOCKING docs/prototypes/makehuman.md:53
  Basis: A measured claim that the data doesn't quite support.
  Problem: The report says cost is "about 0.3 ms per thousand triangles". The table gives about 0.22–0.27 ms per thousand on top of a fixed cost of about 1.3 ms: 3k takes about 2 ms, full (26.7k) about 8 ms.
  Fix: Say "about 0.25 ms per thousand triangles on top of about 1.3 ms".

FINDING R1-F3 NON-BLOCKING Makefile:60
  Basis: A stale comment in a file this WP owns.
  Problem: The `proto-body` comment still says "a MakeHuman body (Blender + MPFB2) against the box figure", but this WP removed the box figure.
  Fix: Change it to "a female MakeHuman body at four detail levels, flat and smooth (docs/prototypes/makehuman.md)".

FINDING R1-F4 NON-BLOCKING docs/prototypes/makehuman/ (sheet.png, zoom.png, front_02m.png, front_04m.png, front_08m.png, front_16m.png, third_person.png)
  Basis: Outputs from WP-0003 that nothing links to any more, left in a path this WP owns. `git log --name-status` shows commit 4180aa0 (WP-0003) added them, and this WP neither removes nor regenerates them.
  Problem: The report no longer references them, but they will still ship next to the new sheets and look like current results.
  Fix: `git rm` the seven files.

ORCHESTRATOR: The builder's handoff says it was not allowed to delete the seven stale WP-0003 PNGs listed in R1-F4. Run `git rm` on them at merge.

VERDICT: PASS

## Try it
```
make proto-body
```
Open `docs/prototypes/makehuman.md`, or the images directly: `docs/prototypes/makehuman/sheet_flat.png`, `sheet_smooth.png` and `closeup.png`. Columns are full, 12k, 6k and 3k triangles. Compare flat against smooth in the close-up, and look at how much each level loses compared with full. Frame times are in `docs/prototypes/makehuman/times.txt`.

## Handoff
- The female body (gender 0.0) is exported at full (26,756), 12k, 6k and 3k triangles. The example renders each level alone, in flat and in smooth shading, at 2 m, 8 m and from the third-person camera. Each tile is a 2x canvas with a bitmap-font label. It writes a flat sheet, a smooth sheet, a 2 m close-up at 4x, and `times.txt`. Smooth normals are angle-weighted, and the cube-corner test fails under per-triangle or area weighting.
- What the builder saw: smooth shading removes the highlight speckles, and 6k smooth looks closer to full than 12k flat does.
- Stale WP-0003 outputs (`sheet.png`, `zoom.png`, `front_*.png`, `third_person.png` in `docs/prototypes/makehuman/`) are still tracked. Deleting them was denied, so they need removing at merge: `git rm` them.
