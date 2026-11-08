---
id: WP-0003
title: Prototype a MakeHuman body in the pixel pipeline
milestone: M2
lane: proto
status: done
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
- [x] Write the Blender script; export both meshes.
- [x] Parse OBJ (positions and faces; flat materials, no textures) into `MeshData` in the example.
- [x] Render the three figures side by side at 2, 4, 8 and 16 m from the front, and once from the third-person camera (boom 3 m, as the demo).
- [x] Add `make proto-body`; write the report.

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
- 2026-11-08 14:58 [runner] round 1 started for builder code
- 2026-11-08 15:04 [builder claude-opus-low] Blender script, OBJ parser, renders, make proto-body and report done; next verify
- 2026-11-08 15:04 [builder claude-opus-low] steps 2 to 4 done
- 2026-11-08 15:04 [builder claude-opus-low] renders done
- 2026-11-08 15:04 [builder claude-opus-low] make target and report done
- 2026-11-08 15:05 [runner] builder session ran on claude-opus-low
- 2026-11-08 15:05 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 15:07 [runner] reviewer session ran on agy-opus-5.5-high
- 2026-11-08 15:07 [runner] review 1 requested changes: R1-F1
- 2026-11-08 15:07 [runner] round 2 started for builder code
- 2026-11-08 15:07 [runner] continuing builder session 7eb0108d-fcbc-4605-bfd8-c94f3398347c on claude-opus-low (95,260 tokens of context)
- 2026-11-08 15:07 [builder claude-opus-low] Round 2: fixed R1-F1 and the non-blocking F2 to F6 (report wording, licences, Makefile PHONY, comment order, python-exit-code)
- 2026-11-08 15:08 [runner] builder session ran on claude-opus-low
- 2026-11-08 15:08 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 15:08 [runner] reviewer session ran on agy-opus-5.5-high
- 2026-11-08 15:08 [runner] verified and review passed; done

## Review
### Review 1, round 1 (agy-opus-5.5-high for review, 2026-11-08 15:07)
I checked the diff, the sheet and zoom images, `figure.ron`, `camera.rs` and `clippy.toml`. `make lint` passed (exit 0), and `cargo test -p oxel-tool --example body_proto` passed both tests. `git status -uall` shows that only `crates/oxel-tool/examples/body_proto.rs` changed under `crates/`. I did not re-run `make proto-body`, because it rewrites the PNGs and `times.txt` in `docs/prototypes/makehuman/`, and I can't read the MPFB source under `~/.config/blender`.

The ledger has no open findings, so there are no rulings.

FINDING R1-F1 BLOCKING docs/prototypes/makehuman.md:9
  Basis: I reproduced the defect on the real output. In `body_proto.rs`, `snapshot` puts the full body at x=-1, the reduced body at x=0 and the box at x=+1 (`XS`, line 32). `views()` points the third-person camera at yaw π, looking toward +Z, so +X falls on the left of the screen. In `docs/prototypes/makehuman/sheet.png`, the bottom-left (third-person) tile shows the box figure on the left, then the reduced body, then the full body.
  Problem: The report says "Left to right in every view: full body, reduced body, box figure." That is wrong for the third-person view, so the two bodies are mislabelled in the very view the user will judge by eye.
  Fix: Say that the third-person row is mirrored: box, reduced body, full body, from left to right.

FINDING R1-F2 NON-BLOCKING docs/prototypes/makehuman.md:47-53
  Basis: Readers will check the report's numbers against `times.txt`, and they don't match.
  Problem: The frame-time table comes from a different run than the committed `docs/prototypes/makehuman/times.txt`. For example, front 2 m with the full body alone is 9.47 ms in the report and 7.90 ms in `times.txt`. That gap of 1.6 ms is bigger than the "about 1 ms between runs" the report claims. Every `make proto-body` run rewrites `times.txt`, so the two will keep drifting apart.
  Fix: Copy the table from the committed `times.txt`, or say the table is from an earlier run, and widen the variance claim.

FINDING R1-F3 NON-BLOCKING Makefile:63
  Basis: Acceptance criterion 1 needs `make proto-body` to actually regenerate both OBJ files. `blender -b --python` exits 0 when the script raises an exception unless `--python-exit-code` is set. This is Blender's documented behaviour; I could not run Blender here to reproduce it.
  Problem: If MPFB2 is missing or the script fails and `target/prototypes/makehuman` still holds OBJs from an earlier run, the target quietly renders the old meshes and reports success. On a clean `target/`, the failure shows up later as a confusing "read body_full.obj" error.
  Fix: Change the recipe to `blender -b --python-exit-code 1 --python prototypes/makehuman/make_body.py -- ...`.

FINDING R1-F4 NON-BLOCKING crates/oxel-tool/examples/body_proto.rs:159-160, docs/prototypes/makehuman.md:9
  Basis: The docs make a claim the code doesn't back.
  Problem: The view is called "the demo's third-person camera (boom 3 m, pitch -15 degrees)". The demo's `ThirdPersonRig::default` (`crates/oxel-core/src/camera.rs:85-88`) has boom 3.0 and a pivot 1.6 m up, but it also has a 0.35 m shoulder offset. Its pitch follows the player's look; it isn't fixed at -15°. The example leaves out the shoulder offset and picks the pitch itself. The boom matches what the WP asks for.
  Fix: Call it "boom 3 m and pivot 1.6 m as in the demo, centred and pitched -15° for this sheet".

FINDING R1-F5 NON-BLOCKING Makefile:3, Makefile:60-62
  Basis: This follows the Makefile's existing pattern: every target is listed in `.PHONY`, and each comment sits directly above its own target.
  Problem: `proto-body` is missing from `.PHONY`. The new block also went in between the preview target's comment ("Render one of the demo's assets ... make preview ASSET=...") and `preview:`, so that comment now sits above `proto-body`.
  Fix: Add `proto-body` to `.PHONY`, and move the new block above line 60 or below `preview`.

FINDING R1-F6 NON-BLOCKING docs/prototypes/makehuman.md:66-67
  Basis: Criterion 3 asks for "the licence of every asset used".
  Problem: For the box figure, palette and textures, the report says "the demo's own assets", which isn't a licence. Line 67 also has a typo: "eyes materials".
  Fix: Say these are proprietary under the repository's `LICENSE`, and fix the typo.

I found nothing wrong in these areas:
* **OBJ parser:** it handles negative indices, `v//n` corners, fanning and degenerate triangles.
* **Shape-key baking:** the order of key removals leaves the baked shape on the mesh.
* **Decimate ratio:** it matches the report.
* **Orientation:** the OBJ export axes make the bodies face +Z.
* **Third-person camera:** its position matches what `ThirdPersonRig` computes.
* **Box figure height:** it really is 1.68 m (head at 1.55 + 0.13), so the 1.0714 scale is right.
* **Pixel heights in the report:** 140, 70, 35 and 17 px match a 60° field of view on a 180 px canvas.
* **Sheet layout:** 3x tiles in 2 columns and 3 rows, as the report describes.
* **Zoom crop:** the maths is correct.
* **Determinism:** `Instant::now` has an `#[expect]` with a reason, and no banned float functions are used.
* **Scope:** everything changed is within the WP's owns.
* **Try it:** `make proto-body` exists, and it writes `sheet.png` and `zoom.png`, which the section points to.

ORCHESTRATOR: `games/demo/assets/model/figure.ron:1` says "1.8 m tall", but the parts reach 1.68 m. Either the comment or the model should be fixed in a WP that owns `games/demo/assets`.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (agy-opus-5.5-high for review, 2026-11-08 15:08)
RULING R1-F1 RESOLVED: [makehuman.md:9](file:///home/grunclepug/code/rust/oxel-worktrees/WP-0003/docs/prototypes/makehuman.md#L9) now says the front views run full body, reduced body, box figure from left to right, and that the third-person view is mirrored: box figure, reduced body, full body. I opened `docs/prototypes/makehuman/third_person.png` and it shows the textured box on the left, then two bare bodies, which matches. That order also follows from `XS` and yaw π in `body_proto.rs`.

What I checked this round:
* **`git status --short -uall`:** under `crates/`, only `crates/oxel-tool/examples/body_proto.rs` is new or changed. Everything else is inside the WP's owns.
* **`make lint`:** exit 0.
* **`cargo test -p oxel-tool --example body_proto`:** 2 passed, 0 failed.
* **Makefile lines 60-63:** `proto-body` is now in `.PHONY`. Its block sits above the preview target's comment. The recipe uses `--python-exit-code 1`.
* **Try it:** the `make proto-body` target exists and writes `sheet.png` and `zoom.png`, which is what the section points to.
* **Not re-run:** I did not run `make proto-body`, because it would overwrite the committed PNGs and `times.txt`.

FINDING R2-F1 NON-BLOCKING crates/oxel-tool/examples/body_proto.rs:159-160
  Basis: The report was corrected for R1-F4, but the code's doc comment still makes the old claim, so the two now disagree.
  Problem: The comment on `views()` still says "the demo's third-person camera (boom 3 m, pitch -15 degrees)". The demo's rig has a shoulder offset and a pitch that follows the player's look; this camera has neither.
  Fix: Reword it to match makehuman.md:9: boom 3 m and pivot 1.6 m as in the demo, centred, with a fixed -15° pitch.

FINDING R2-F2 NON-BLOCKING prototypes/makehuman/make_body.py:3
  Basis: The usage line in the header is what someone would copy to run the script by hand.
  Problem: It shows `blender -b --python ...` without `--python-exit-code 1`. Run that way, Blender exits 0 even when the script fails, which is the silent failure R1-F3 fixed in the Makefile.
  Fix: Add `--python-exit-code 1` to the usage line, matching Makefile:62.

FINDING R2-F3 NON-BLOCKING docs/prototypes/makehuman.md:47-53
  Basis: Readers will compare the report's table with the committed `times.txt`.
  Problem: The table still comes from a different run than `times.txt`. For example, front 2 m with the full body alone is 9.47 ms in the table and 7.88 ms in `times.txt`. The report now says this and gives a variance of up to about 2 ms, so it is no longer misleading, but the two files still disagree.
  Fix: Copy the table from the committed `times.txt`.

ORCHESTRATOR: Still open from review 1: `games/demo/assets/model/figure.ron:1` says "1.8 m tall", but its parts reach 1.68 m. A WP that owns `games/demo/assets` should fix either the comment or the model.

VERDICT: PASS

## Try it
```
make proto-body
```
Needs Blender with MPFB2 enabled in your Blender config. Open `docs/prototypes/makehuman/sheet.png` and `zoom.png`, and read `docs/prototypes/makehuman.md` for triangle counts and frame times.

## Handoff
All four steps done. `make proto-body` exports both OBJs into target/prototypes/makehuman and writes sheet.png, zoom.png, one 1x PNG per view and times.txt into docs/prototypes/makehuman. The demo box figure is 1.68 m, not 1.8 m as its comment says, so the example shows it at uniform scale 1.0714. Only crates/oxel-tool/examples/body_proto.rs changed under crates/.
