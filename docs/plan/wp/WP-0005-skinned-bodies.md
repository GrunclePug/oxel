---
id: WP-0005
title: Import skinned bodies from glTF
milestone: M2
lane: m2
status: todo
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
- [ ] Add `gltf` and the `body` kind with its RON format and typed IDs, embedding `.glb` files.
- [ ] Load and validate the glTF as SPEC 9.6 lists; register its skeleton.
- [ ] Write the demo's body script and `make bodies`; export and commit the woman.
- [ ] Tests for the format, every check and the skeleton registration.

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

## Review

## Try it

## Handoff
