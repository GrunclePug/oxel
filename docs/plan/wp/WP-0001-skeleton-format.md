---
id: WP-0001
title: Add the skeleton asset format
milestone: M2
lane: assets
status: todo
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-asset/src/lib.rs, crates/oxel-asset/src/library.rs, crates/oxel-asset/src/format.rs, crates/oxel-asset/src/build.rs, crates/oxel-asset/src/skeleton.rs, games/demo/assets/skeleton/**]
delegate: none
mode: single
skills: []
---

## Goal
Games can author skeletons as `assets/skeleton/<name>.ron` (SPEC 9.6): the build validates them and generates typed `SkeletonId` constants, so later rigs and animations can refer to them by name.

## Context
- SPEC 9.6 gives the format: `Skeleton(bones: [(name, parent, at), ...])`; `parent` is optional, `at` is a `Transform` (default identity) relative to the parent.
- SPEC 5.6: every asset kind is parsed and validated by `oxel_asset::build::compile` at build time, with errors carrying `file:line:column`; SPEC 5.14: the foundation provides the skeleton and keyframe formats, while the animation runtime is a later crate.
- How a kind is wired today: `KINDS` and the per-kind parsing in `crates/oxel-asset/src/library.rs`, the typed ID structs in `lib.rs`, and the ID type per kind in `build.rs`. Note `build.rs` maps unknown kinds to `ModelId` with a `_` arm: the new kind needs its own arm.
- The demo's player is `games/demo/assets/model/figure.ron` (legs, torso, arms, head): its skeleton follows those parts.

## Deliverables
- The `skeleton` asset kind in oxel-asset: format types, parsing, validation, `SkeletonId`, and skeletons in `AssetSet` (bone names, parent indices, rest transforms).
- `games/demo/assets/skeleton/figure.ron`, a skeleton for the demo figure.
- Unit tests for the format and its validation errors.

## Steps
- [ ] Add the format types and parse `assets/skeleton/*.ron` as a new kind.
- [ ] Validate: unique bone names; exactly one root (no parent); every parent names a bone listed before it; finite values within the existing range rules.
- [ ] Generate `SkeletonId` constants and keep skeletons, in name order, in `AssetSet`.
- [ ] Add the demo figure's skeleton.
- [ ] Unit tests, table-driven where they fit.

## Acceptance criteria
1. `assets/skeleton/<name>.ron` in the SPEC 9.6 form builds, and the generated `assets.rs` has `pub mod skeleton` with `oxel_asset::SkeletonId` constants (not `ModelId`).
2. A duplicate bone name, a second root, a parent that is missing or listed after its child, and a non-finite `at` each fail the build with an error naming the file, line and column, as other kinds' errors do; each case has a unit test.
3. `AssetSet` exposes each skeleton's bones in file order with their parent index and rest transform.
4. `games/demo/assets/skeleton/figure.ron` exists, matches the figure's parts (a root, hips, torso, head, both arms, both legs), and the demo builds with it.
5. Existing asset kinds, their errors and every existing test are unchanged.

## Verify
```
cargo test -p oxel-asset
cargo build -p oxel-demo
```

## Out of scope
- Rigs and animations (WP-0002 adds animations; rigs later), posing, rendering or previewing skeletons.
- An `oxel-anim` crate.

## Progress log

## Review

## Try it

## Handoff
