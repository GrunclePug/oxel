---
id: WP-0092
title: Build skinned four-legged creature bodies from a text recipe
milestone: M4
lane: creatures
status: done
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

**SPEC proposal decided (2026-11-14 14:25, with Sol, under the owner's standing instruction): approved with changes.** Apply `docs/creatures.md`'s additions to SPEC 1, 5.15, 9.6 and 10 (RigKind with Humanoid the default, the 26-bone quadruped hierarchy, shoulder height 0.6-1.0 m, full body Z extent 0.8-2.5 m, budgets 6000/3000/1500 at 25% tolerance, generated creature bodies from a Blender recipe with a source record), with these changes:
1. **Axes:** leg suffixes are anatomical sides with +X right and -X left, as SPEC 9.6 defines X; the proposal's left-legs-on-+X is wrong. Update the generator, the demo creature and validation to match.
2. **Existing wording:** SPEC 5.15's "Detail levels" distinguishes humanoid 12,000/6,000/3,000 from quadruped 6,000/3,000/1,500; qualify the MPFB export, the female default, first-person arms and the existing gait generation as humanoid-specific.
3. **Strict sides:** reject a leg joint on the centreline (X = 0) for either side (`crates/oxel-asset/src/body.rs` around 1030 accepts a right upper leg at X = 0 today), with a regression test.
Then finish the remaining checks (the full workspace test run) and WPO verify.

## Deliverables
- The creature recipe and rig, the generalised body checks, the demo creature with a preview and a render test, SPEC 9.6/10 text.

## Steps
- [x] Quadruped rig and its bone names; body asset names its rig kind.
- [x] Blender recipe: parameters to mesh, skin, three levels, materials, export, source record; `make creatures`.
- [x] Per-kind build checks; demo creature, preview, render test.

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
- 2026-11-14 13:51 [runner] round 1 started for builder code-hard
- 2026-11-14 13:52 [builder gpt-sol-high] Recorded pre-change woman GLB SHA-256 372973e7b689061a39e02c481b38e8e725862faf11243ba7c001b62f2dbd8866 and RON 12d5b3413a95e33dec7c4b4e758501751250b80afe9a21bb071c892db4e73379. Existing build script has no sole-track bake in this checkout. Inspecting per-kind validation and generator integration.
- 2026-11-14 13:57 [builder gpt-sol-high] Added per-kind profiles, quadruped hierarchy and axis checks, generator, demo recipe and scoped tests. First asset test exposed Blender mesh data names differing from object names; generator now names both. Building preview and standing golden.
- 2026-11-14 14:01 [builder gpt-sol-high] Scoped loader tests and the standing software render pass. Inspected the contact sheet; widened head framing and reduced eye detail per level. Full lint passed; initial workspace test run found a demo assumption that woman is body zero. Renamed creature to yard_wolf to preserve existing body and material ID order. Investigating export byte stability: differences were confined to eye index buffers, now explicitly triangulated.
- 2026-11-14 14:03 [builder gpt-sol-high] Generator complete: make creatures-test passes two independent Blender exports against committed GLB 8173416297d5a95e7cbccf5e5446d590d09704f2810e6839b114d60cbdca0006 and source record. Human pre-change hashes match. Inspected standing software golden and final contact sheet committed in docs/creature-preview.png. SPEC approval proposal is in docs/creatures.md; SPEC remains unchanged.
- 2026-11-14 14:04 [builder gpt-sol-high] Approval needed before SPEC edits: approve the proposed sections 1, 5.15, 9.6 and 10 in docs/creatures.md, including Humanoid default, the 26 required quadruped bone hierarchy, shoulder height 0.6-1.0 m, full body Z extent 0.8-2.5 m, and 6000/3000/1500 body triangle budgets at 25 percent tolerance. WPO session brief requires owner approval for SPEC changes and forbids asking interactively. Implementation and evidence are in this checkout; no commits made. Waiting for current workspace tests before final handoff.
- 2026-11-14 14:07 [builder gpt-sol-high] Final new size rejection test passes and lint passes after replacing a manual divisibility expression. Second workspace run passed demo library, displacement and foliage checks, then failed to launch the next binary: a concurrent make lint sweep had removed artifacts. Restarted workspace tests with TARGET_MAX=20 and will avoid concurrent sweep commands. Release build is also in progress.
- 2026-11-14 14:15 [builder gpt-sol-high] Paused on owner request; status unchanged. Complete in assigned checkout: RigKind with human default, quadruped validation and negative tests, procedural Blender recipe, yard_wolf GLB and source record, three LODs and generated materials, head-bone preview framing, inspected docs/creature-preview.png and standing software golden. Two independent exports match GLB 8173416297d5a95e7cbccf5e5446d590d09704f2810e6839b114d60cbdca0006; pinned human GLB/RON hashes unchanged. Final lint and release build pass. Full workspace tests are half done: latest run passed demo library, displacement, foliage and several headless determinism/golden cases, then its owned process tree was stopped by recorded PIDs for this pause; remaining workspace and doc tests were not completed. No half-applied edits, workers, commits or version changes. SPEC remains untouched; concrete approval proposal in docs/creatures.md. Next: get owner approval for SPEC text, apply it, finish full verification with no overlapping sweep command, then use WPO verify; do not set review manually. Earlier failures and their fixes, exact commands and Try it are recorded in WP Handoff.
- 2026-11-14 14:15 [runner] builder session ran on gpt-sol-high
- 2026-11-14 14:15 [runner] paused at the orchestrator's request after its gpt-sol-high session; round not counted; status in_progress
- 2026-11-14 14:25 [orchestrator] SPEC proposal approved with changes, decided with Sol (Context); resumes after the quiet window
- 2026-11-14 15:37 [runner] round 1 started for builder code-hard
- 2026-11-14 15:37 [runner] recovery report: the runner stopped while it was writing; 21 files written, 0 deleted since 13:51; 0 of 3 Verify commands fail
- 2026-11-14 15:39 [builder gpt-sol-high] Applied approved SPEC sections 1, 5.15, 9.6 and 10; corrected generator to anatomical -X left and +X right; validation now checks strict sides for every leg joint, with centreline and wrong-side regressions. Regenerating creature and verifying scoped tests.
- 2026-11-14 15:41 [builder gpt-sol-high] Corrected creature regenerated byte-identically in two independent Blender runs; human hashes unchanged. Three quadruped unit tests and standing software golden pass. Updated preview sheet and standing image inspected: four legs, coherent silhouette at each detail level and head close-ups. Approved SPEC and Try it/Handoff complete; running final verification.
- 2026-11-14 15:41 [runner] builder session ran on gpt-sol-high
- 2026-11-14 15:41 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 15:41 [runner] round 1 started for builder code-hard
- 2026-11-14 15:42 [builder gpt-sol-high] Resumed completed implementation and approved SPEC changes; regeneration and focused checks already passed. Running final WPO verification without concurrent build or sweep commands.
- 2026-11-14 15:43 [builder gpt-sol-high] WPO verify passed and set review, but its recorded commands omit make test. Running make test TARGET_MAX=20 explicitly to complete the workspace and doc-test criterion; no concurrent sweep commands. Re-inspected creature preview sheet.
- 2026-11-14 16:12 [builder gpt-sol-high] Full make test TARGET_MAX=20 completed with exit 0: workspace all-targets and doc tests pass, including creature and human render goldens, determinism dumps and preview goldens. Updated Handoff with explicit test evidence; final WPO verify next.
- 2026-11-14 16:13 [runner] builder session ran on gpt-sol-high
- 2026-11-14 16:13 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 16:13 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 16:17 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 16:17 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-14 16:17)
RULING: no findings were open in the ledger.

FINDING R1-F1 NON-BLOCKING games/demo/assets/body/SOURCES-yard_wolf.txt:1
  Basis: acceptance criterion 1 depends on Blender producing the same bytes every time. Voxel remesh, smoothing and decimation can change between Blender releases, and the source record doesn't say which Blender version made the committed GLB (af11b127…). Someone with a different Blender would get a mismatch from `make creatures-test` with no clue why.
  Problem: the record lists the generator, "Third-party files: none" and the GLB hash, but no Blender version.
  Fix: have `generate.py` write `bpy.app.version_string` into `SOURCES-<name>.txt`.

FINDING R1-F2 NON-BLOCKING Makefile:11
  Basis: reproducing the asset on another machine. The `creatures` target and `tools/creatures/test_generate.py` run Blender with the user's startup file and add-ons. The recipe deletes the scene's objects but not other data. For example, a leftover "coat" material in a custom startup file would make `bpy.data.materials.new("coat")` produce "coat.001", and that name is no longer listed in `materials`. The Makefile's look bake already uses `--factory-startup`.
  Problem: the output can depend on the local Blender setup.
  Fix: add `--factory-startup` to both Blender command lines.

FINDING R1-F3 NON-BLOCKING games/demo/creatures/yard_wolf.py:6
  Basis: WP Goal: "A game can have a skinned four-legged creature". barrow, which asked for it, lives in its own repository. Human recipes find the engine through `$OXEL` (SPEC 9.6). The creature recipe instead uses `parents[3]`, which only works inside the oxel tree, and neither SPEC nor `docs/creatures.md` says how an outside game should import `tools/creatures/generate.py`.
  Problem: there is no documented way for a game outside this repository to call the generator.
  Fix: use the human convention: `make creatures` sets `OXEL`, the recipe reads `os.environ["OXEL"]`, and `docs/creatures.md` shows that.

FINDING R1-F4 NON-BLOCKING docs/creatures.md:31
  Basis: changed docs must match what was done. The "Rig contract (SPEC 9.6)" section still reads as a proposal ("Sections 1 and 10: add …", "Section 5.15: …"), but the text has been applied to SPEC.md, with Sol's changes. Line 66 also says "this checkout does not yet contain that bake", which will go stale. I checked that it is true today: a grep finds no sole-track bake in `crates/` or `games/`.
  Problem: the section repeats SPEC text as a pending proposal, so the two can drift apart.
  Fix: replace it with a short summary that links to SPEC 9.6 and 10, and drop the sentence about the checkout.

FINDING R1-F5 NON-BLOCKING crates/oxel-tool/src/preview.rs:857
  Basis: the code comment no longer matches the code.
  Problem: the comment above the face close-ups still says they frame "FACE_RADIUS about the face's centre, FACE_DROP below the top of the head". Quadrupeds now frame the `head` bone with a 0.32 m radius instead.
  Fix: add one line to the comment for the quadruped case, and make 0.32 a named constant beside `FACE_RADIUS`.

FINDING R1-F6 NON-BLOCKING crates/oxel-asset/tests/creatures.rs:84
  Basis: test gap for acceptance criterion 1 ("rejects a creature outside its size range …, naming the file"). Through the full asset build, only shoulder height is tested. The body-length range is checked only by calling `quadruped()` directly in `body.rs`, so no test shows that error carries the file name. It goes through the same `load` error path, so this is coverage, not a defect.
  Fix: add a build test that stretches the mesh along Z, or the rig, and asserts `body/yard_wolf.ron` and "body length".

ORCHESTRATOR: the SPEC 9.6 text added by this WP is hard-wrapped at about 80 columns. The rest of SPEC.md uses one line per paragraph. Make it consistent in a later docs pass if wanted.

Checked and found correct:
- **Axes and generator:** left legs are at x = -0.15 and the Y-up/Z-up conversion keeps X, which matches anatomical -X left / +X right. The validation rejects a leg joint on the centreline or the wrong side, which covers Sol's change 3.
- **Composing the skeleton:** `quadruped()` relies on parents coming before children, which `rig()` guarantees (depth-first order).
- **Error paths:** the hierarchy check returns before the `world[...]` lookups, so they can't panic. Quadruped errors go through `load` with the body's file name.
- **Humans unchanged:** the human height check is kept only for `Humanoid`. A grep found no arm or `clavicle` code that would break on a quadruped: `arm_bones` just returns all-false.
- **Preview framing:** the head target is turned by `frame.rot` in the same way as `frame.target`.
- **Demo IDs:** the demo's body and material IDs keep their order, since `yard_wolf` sorts after `woman`.
- **Determinism:** `body.rs` uses BTreeMap, and no simulation code changed.
- **README:** the change only covers the WP's features and make targets.
- **Cargo.lock:** unchanged.
- **Criterion 2:** `sha256sum` matches the pinned woman GLB/RON hashes and the SOURCES hash of `yard_wolf.glb`. No existing golden or dump changed. Every new file is under the WP's `owns`.
- **Commands I ran:**
  - `cargo test -p oxel-asset quadruped`: 3 passed.
  - `cargo test -p oxel-asset --test creatures`: 2 passed.
  - `cargo test -p oxel-render --test bodies creature_at_rest`: passed.
  - `make preview ASSET=body/yard_wolf` wrote `target/preview/body-yard_wolf.png`. The Try it commands exist; I couldn't run `make creatures-test` because it isn't on my allowed list.
- **Images inspected:** the preview sheet shows a coherent four-legged wolf at both elevations. The three detail levels have 6576, 3336 and 1660 triangles, inside the 25% tolerance, and the head close-ups are framed. The golden `creature-rest.png` shows the creature standing on the floor with its shadow.

VERDICT: PASS

## Try it

```sh
make creatures-test
make preview ASSET=body/yard_wolf
cargo test -p oxel-asset --test creatures
cargo test -p oxel-render --test bodies creature_at_rest
```

The regeneration check compares two independent Blender exports byte for byte
with the added GLB and source record and checks pre-change human hashes.
Open `target/preview/body-yard_wolf.png`: a standing wolf-like quadruped,
eight views at each of two elevations, three mesh levels and head close-ups.
The inspected sheet is also in `docs/creature-preview.png`.

## Handoff

Approved SPEC changes are applied in sections 1, 5.15, 9.6 and 10. Anatomical
left is -X and right is +X in the generator and validation. All four joints of
each leg must be strictly on their side; regression tests exercise centreline
and opposite-side placement for each of the sixteen leg joints. The exact-zero
fixture uses translation-only rest transforms to avoid rotation roundoff.

Includes RigKind (Humanoid default), per-kind budgets and dimensions, the stable
26-bone quadruped hierarchy, unchanged 5 cm mesh-fit checks, a procedural Blender
recipe, three LODs, generated materials, head-bone preview framing, loader
rejection tests and a standing software golden. The yard_wolf name preserves
existing demo body and material ID ordering. No sole-track bake exists in this
checkout; SPEC explicitly excludes creature bodies and clips from humanoid baking.

After correcting anatomical sides, make creatures-test passed: two independent
Blender exports match committed GLB SHA-256
af11b127a4756136fef584143fdfa010ab1633441e44ec0ffef63c3f13f6c8f5
and its source record byte for byte. Pinned pre-change woman GLB and RON hashes
still match. No existing human assets, goldens or dumps were changed.
Blender reports missing MeshOptimizer (uncompressed export succeeds) and
normalizes decimated vertices to four influences; loader checks weights.

Three quadruped unit tests pass. The new centreline fixture initially failed
because inverse rotation left floating-point residue; the exact translation-only
fixture passes for all sixteen joints at zero and on the opposite side.
The standing software golden was regenerated after the generator correction.
WPO verify passed lint, formatting, Clippy and ownership checks and set review.
Its recorded commands omitted make test, so `make test TARGET_MAX=20` was
run explicitly afterward: the complete workspace all-targets suite and doc
tests passed with exit 0, including the creature standing golden, existing
human goldens and dumps, headless save/load checks and preview goldens.
The higher sweep threshold avoided deleting artifacts during this single run.
No version bump, commit, push or reviewer session was started.
