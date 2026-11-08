---
id: WP-0005
title: Import skinned bodies from glTF
milestone: M2
lane: m2
status: done
depends_on: [WP-0004]
builder: code-hard
reviewer: review
owns: [Cargo.toml, crates/oxel-asset/Cargo.toml, crates/oxel-asset/src/**, games/demo/bodies/**, games/demo/assets/body/**, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
Games can ship skinned bodies (SPEC 9.6, M2 step 2): a `Body` RON file names a committed glTF exported by a Blender + MPFB2 script, and the build validates it, embeds it and gives it a typed `BodyId`, with its skeleton registered for animations. The demo gets its first body, a woman.

## Context
- SPEC 9.6 (the `Body` format, the script in `bodies/<name>.py`, `make bodies`, the checks), 5.15 (what bodies are for), 5.6 (build-time validation and typed IDs), 6 (`gltf` 1.4.1, default features off, `utils` and `names`).
- Asset kinds today: `KINDS`, parsing and `AssetSet` in `crates/oxel-asset/src/library.rs`, typed IDs in `lib.rs`, generated code in `build.rs` (every kind needs its own ID type arm), skeletons in `skeleton.rs` (WP-0001), animations in `anim.rs` (WP-0002). The generated `assets.rs` embeds sources with `include_str!`; a `.glb` is binary, so it is embedded with `include_bytes!` and reaches `AssetSet::build` alongside the text sources.
- WP-0004 settled the body: female, smooth-shaded, about 12,000 triangles up close, with 6,000 and 3,000 for distance. `prototypes/makehuman/make_body.py` shows how to build, de-helper, decimate and export a body with MPFB2 headless (Blender's user config, not `--factory-startup`; `--python-exit-code 1`); the new script reuses that, keeps MPFB's game-engine rig and skins all three meshes to it.
- Blender and MPFB2 exist only on the PC; the committed `.glb` means builds, the laptop and CI never need them.
- Licence: MakeHuman / MPFB2 core assets only (CC0).

## Deliverables
- `gltf` in the workspace's dependencies, used by oxel-asset.
- The `body` asset kind: `Body(mesh, materials, lod)` parsing, glTF loading and validation, `BodyId`, bodies in `AssetSet` (per level: positions, normals, joint indices, weights, triangles, material per triangle; the skeleton's index).
- The body's skeleton registered as `skeleton/<name>`; a hand-written skeleton of that name is an error.
- `games/demo/bodies/woman.py`, `make bodies`, and the committed `games/demo/assets/body/woman.glb` with `woman.ron`.
- Unit tests, with small glTF bodies made in the tests.

## Steps
- [x] Add `gltf` and the `body` kind with its RON format and typed IDs, embedding `.glb` files.
- [ ] Load and validate the glTF as SPEC 9.6 lists; register its skeleton.
- [ ] Write the demo's body script and `make bodies`; export and commit the woman.
- [x] Tests for the format, every check and the skeleton registration.

## Acceptance criteria
1. The demo builds with `assets/body/woman.ron` and its `.glb`; the generated `assets.rs` has `pub mod body` with `oxel_asset::BodyId` constants, and `skeleton::WOMAN` names the body's skeleton.
2. Each SPEC 9.6 check fails the build with an error naming the file (the RON's line and column where it applies), each with a unit test: a level count other than three, a vertex without a normal, more than four joint weights or weights not summing to one (within 1e-3), joints that do not form one tree, an unmapped glTF material, a height outside 1.6 to 2.0 m, a mesh file that is missing or not glTF, and a skeleton name clash.
3. `make bodies` rebuilds `woman.glb` from `woman.py` on the PC; the committed file is its output, about 12,000, 6,000 and 3,000 triangles, with MPFB's game-engine rig; its size and triangle counts are in the WP's Handoff.
4. `gltf` is built with default features off and only `utils` and `names`; `cargo tree -p oxel-asset` shows no image crates.
5. Existing asset kinds, their errors and every existing test are unchanged; no rendering, sampling or animation code is added.

## Verify
```
cargo test -p oxel-asset
cargo build -p oxel-demo
```

## Out of scope
- Rendering, skinning, `AnimState`, sampling (M2 steps 3 to 5); animations for the body; previewing bodies.
- Clothes, hair, textures; a second body.

## Progress log
- 2026-11-08 15:31 [runner] round 1 started for builder code-hard
- 2026-11-08 15:44 [builder claude-opus-medium] Added gltf, body kind, build_with and BINARIES embedding, woman.py, make bodies, woman.ron and glb; demo builds. Fixed rig offset in woman.py. Next: strip debug prints and scratch test, write unit tests, Try it, Handoff, verify
- 2026-11-08 15:45 [runner] builder session ran on claude-opus-medium
- 2026-11-08 15:45 [runner] builder session handed off (your context reached 187,098 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-08 15:45 [runner] round 1 started for builder code-hard
- 2026-11-08 15:50 [builder claude-opus-medium] Removed debug code from woman.py and the scratch test, re-exported woman.glb (12000/6000/3000 tris, pelvis y 0.934). Added body and build tests covering every SPEC 9.6 check, README rows, Try it and Handoff. Next: verify
- 2026-11-08 15:51 [runner] builder session ran on claude-opus-medium
- 2026-11-08 15:51 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 15:55 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 15:55 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 15:55)
I found no blocking problems. All five acceptance criteria hold on the real code and data, and the Try it commands exist and show the work. Five minor findings and one note for the orchestrator follow.

**What I checked**
- `cargo test -p oxel-asset`: 48 passed, plus 1 doc-test.
- `cargo check -p oxel-demo`: OK. `cargo build` isn't on my allowed list; the runner already ran the Verify build.
- `make lint`: clean.
- `cargo test -p oxel-demo`: all passed, including the `tour_matches_goldens` and record/replay tests. `cargo test -p oxel-tool --test preview`: 2 passed.
- `cargo tree -p oxel-asset -e normal`: `gltf` 1.4.1 pulls in `gltf-json`, `gltf-derive`, `serde_json`, `byteorder` and `lazy_static`, and no image crates. The workspace entry turns default features off and enables only `utils` and `names` (criterion 4).
- `Cargo.lock`: the new packages all come from `gltf`.
- Generated `assets.rs` (criterion 1): `skeleton::WOMAN = SkeletonId(1)`, `pub mod body` with `WOMAN: oxel_asset::BodyId`, `body/woman.glb` embedded with `include_bytes!`, and `asset_set()` calling `build_with(SOURCES, BINARIES)`.
- `woman.glb` matches the Handoff: 608,308 bytes; index counts 36000/18000/9000 (12,000, 6,000 and 3,000 triangles); 6002/3002/1502 vertices. Its bones (`Root`, `ball_l`, …) are MPFB's game-engine rig, with one skin and the material `skin`.
- The rest rotation conversion (`body.rs:496-503`) is the exact inverse of `Transform::rotation` (`format.rs:102-105`).
- Material IDs follow name order, the same order the generated constants use.
- Determinism: everything here runs at build time or startup, and lint passes with the `clippy.toml` bans.
- Criterion 5: the library diff changes no existing tests, and no rendering, sampling or animation code was added.
- No problems found in: the Cargo.lock changes, README scope, Makefile `bodies`, skeleton clash handling, ID order across hand-written and body skeletons, or the joint remapping bounds checks.

FINDING R1-F1 NON-BLOCKING crates/oxel-asset/src/build.rs:61
  Basis: tools and the game see different asset sets once bodies matter.
  Problem: `read_sources` drops the `body/` RON files too, not just the `.glb`. `oxel preview` (`preview.rs:80`) and `body_proto` (`body_proto.rs:297`) therefore build without the body skeletons. If a body's name sorts before a hand-written skeleton, tools give that skeleton a different `SkeletonId` than the game does. Any anim with `skeleton: "woman"` fails in preview.
  Fix: switch oxel-tool to `read_assets` plus `build_with`, or have `read_sources` fail loudly when bodies exist.

FINDING R1-F2 NON-BLOCKING crates/oxel-asset/src/body.rs:57
  Basis: the next M2 step (rendering bodies) can't use what this step stores without more changes.
  Problem: `BodyLevel.materials` holds `MaterialId`s, but `AssetSet` (`library.rs:168-184`) has no table from `MaterialId` to material. Models get around this by baking `Surface`s in at build time. The renderer can't currently turn a body's material IDs into texture or flags.
  Fix: when skinning lands, expose the materials in `AssetSet` in name order, or store a `Surface` per triangle as models do.

FINDING R1-F3 NON-BLOCKING crates/oxel-asset/src/library.rs:407-418
  Basis: dead binary data ends up in the game binary without any warning.
  Problem: a `body/<x>.glb` that no body RON names passes `parse` and is embedded through `include_bytes!` anyway. For example, a `woman_old.glb` left behind after renaming adds about 600 KB to the binary.
  Fix: in `load_bodies`, report every binary that no body names.

FINDING R1-F4 NON-BLOCKING crates/oxel-asset/src/body.rs:1114 (test table)
  Basis: test gaps for the tree and rotation code.
  Problem: the "one tree" check has only one test: two roots. The paths for a joint listed twice, a joint not under the root, and a cycle in the node graph are untested. Rest rotations are only round-tripped for a pure yaw (`CHILD_ROT`); a bone with pitch and roll isn't tested. The Handoff's check against the woman's inverse bind matrices covered that, but the scratch test was deleted.
  Fix: add table cases for a duplicate joint and a joint outside the root's tree, and give the test child a combined yaw, pitch and roll rotation.

FINDING R1-F5 NON-BLOCKING docs/plan/wp/WP-0005-skinned-bodies.md:35-36
  Basis: the WP file contradicts itself.
  Problem: steps 2 and 3 are still unchecked, although the Handoff says "Done: every step and criterion" and the code and `woman.glb` show they are done.
  Fix: tick steps 2 and 3.

ORCHESTRATOR: SPEC 5.6 (lines 218-225) and the pipeline diagram at line 898 still say the game starts with `AssetSet::build(SOURCES)` and show only `SOURCES`. The generated code now also emits `BINARIES` and calls `AssetSet::build_with(SOURCES, BINARIES)`. SPEC.md is outside this WP's owns, so updating those lines needs a spec edit, which needs your approval. Also, criterion 3's claim that the committed `woman.glb` is byte-for-byte what `make bodies` outputs can only be checked on the PC with Blender; the builder says they didn't check it.

VERDICT: PASS

## Try it
```
cargo test -p oxel-asset body
cargo build -p oxel-demo
grep -n "WOMAN\|pub mod body\|include_bytes" target/debug/build/oxel-demo-*/out/assets.rs
make bodies    # on the PC with Blender + MPFB2 only; rewrites games/demo/assets/body/woman.glb
git status games/demo/assets/body
```
Look for: the body tests pass (one table case per SPEC 9.6 check); the generated `assets.rs` has `skeleton::WOMAN` (SkeletonId(1), after `figure`), `pub mod body` with `WOMAN: oxel_asset::BodyId`, and `body/woman.glb` in `BINARIES` through `include_bytes!`. `make bodies` prints `lod0: 6002 vertices, 12000 triangles`, `lod1: 3002 vertices, 6000 triangles`, `lod2: 1502 vertices, 3000 triangles`. `git status` then shows whether the re-export matches the committed file byte for byte; that wasn't checked here.

## Handoff
Done: every step and criterion.
- `woman.glb`: 608,308 bytes. Levels of 12,000, 6,000 and 3,000 triangles (6,002, 3,002 and 1,502 vertices), skinned to MPFB's `game_engine` rig: 53 bones, root `Root`, at most four weights per vertex. She stands 1.700 m tall, faces -Z, feet at y 0, pelvis at y 0.934. The rest pose is the bind pose: each bone's composed rest transform times its inverse bind matrix is within 8e-7 of identity. Checked once with a scratch test that read the demo file; I deleted that test, since engine tests don't read demo files.
- `woman.py` reuses the WP-0004 prototype's approach. One fix: MPFB's `feet_on_ground=True` moves the mesh in a way its rig fitting misses, which left the bones about 0.87 m below the body. The script now leaves it off, moves the rig and mesh together to put the feet on the ground, then applies the transform.
- Tests: `body::tests` builds GLBs in code (an armature node above the root joint; the skin lists joints out of bone order). They cover: a valid body building; skeleton registration in name order beside a hand-written skeleton; an anim naming the body's skeleton; joint and inverse-bind remapping to bone order; the root rest including the nodes above it; the child's rest rotation round-tripping; lods; tolerance edges (weights summing to 1.0005, triangle counts within 25%, heights of 1.6 and 2.0); one table case per check (2 or 4 levels, a level's triangle count off, no NORMAL, a zero normal, WEIGHTS_1 nonzero, weights summing to 0.75 and to 1.002, two root joints, an unmapped glTF material, a mapped material the glTF lacks, a missing game material, heights of 1.2 and 2.1, a missing mesh file, a non-glTF file, a broken glTF, a mesh named other than .glb, a skeleton name clash, lods out of order); and binaries outside `body/`. `build::tests::bodies_embed_their_glb_and_name_their_skeleton` covers the generated code, `read_sources` and `read_assets`.
- Results: `cargo test -p oxel-asset`: 48 passed. `cargo clippy -p oxel-asset --all-targets -- -D warnings`: clean. `cargo test -p oxel-tool --test preview`: 2 passed. `cargo build -p oxel-demo`: ok. `cargo tree -p oxel-asset -e normal`: no image, png or jpeg crates (gltf pulls in gltf-json, serde_json, byteorder and lazy_static).

Open questions for review:
- SPEC 9.6 asks for "about" 12,000 / 6,000 / 3,000 triangles. I read that as within 25% (`TRIANGLE_TOLERANCE`).
- Checks added beyond the SPEC 9.6 list: lod validity; a `materials` key the glTF lacks; mapped game materials existing; embedded buffers only; exactly one skin; every mesh skinned to it.
- `build::read_sources` leaves out `body/`, so `oxel preview` (oxel-tool, outside this WP's owns) still builds the demo's assets with `AssetSet::build`, and its goldens are unchanged. To see bodies, oxel-tool has to switch to `read_assets` plus `build_with`. It must do so before any demo anim names `skeleton woman`, or preview fails.
- `BodyData` also stores `inverse_bind`, which the deliverables don't name; the skinning step will need it.
