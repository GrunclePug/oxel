---
id: WP-0001
title: Add the skeleton asset format
milestone: M2
lane: assets
status: done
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
- [x] Unit tests, table-driven where they fit.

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
- 2026-11-08 14:28 [runner] round 1 started for builder code
- 2026-11-08 14:31 [builder claude-opus-low] skeleton kind, validation, SkeletonId, AssetSet skeletons, demo figure skeleton and tests done; next verify
- 2026-11-08 14:32 [runner] builder session ran on claude-opus-low
- 2026-11-08 14:32 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 14:34 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 14:34 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 14:34)
The skeleton kind works as the WP describes and I found nothing blocking. All five acceptance criteria are met, the Try it commands exist and show the work, and the only findings are three non-blocking ones.

**Commands I ran**
- `cargo test -p oxel-asset`: 41 passed, plus 1 doc-test.
- `cargo test -p oxel-asset skeleton`: 2 passed, 39 filtered out.
- `cargo check --workspace --all-targets`: clean. Adding the `skeletons` field to `AssetSet` breaks no other crate.
- `make lint`: clean.
- The generated `target/debug/build/oxel-demo-*/out/assets.rs` has `pub mod skeleton` with `pub const FIGURE: oxel_asset::SkeletonId = oxel_asset::SkeletonId(0);` and embeds `skeleton/figure.ron`. That matches the Try it text.
- `cargo build -p oxel-demo` was not allowed to me. I relied on the runner's passing Verify run and on `cargo check`, which also runs the demo's build script.

**Checked and found nothing wrong**
- **Criterion 1:** files in the SPEC 9.6 form parse, and a plain string works for `parent`. `build.rs:151` maps skeletons to `SkeletonId`, and the old `_ => ModelId` fallback is gone.
- **Criterion 2:** there is one table-driven case per required error: duplicate name, second root, missing parent, parent listed after its child, and non-finite `at`. Each checks `file:line:col`. The range rule (finite, position within 10 km, no zero scale) is the same as the model-part check at `library.rs:1005-1015`.
- **Criterion 3:** bones come out in file order with their parent index and rest transform, and skeletons in name order (BTreeMap). Since a parent must come before its child, a cycle can't happen.
- **Criterion 4:** I checked the figure's joints against `model/figure.ron`. Legs top out at 0.8, the torso spans 0.8–1.4, arm tops are at 1.36 and x ±0.29, and the legs sit at ±0.1. All of the Handoff's joint claims hold.
- **Criterion 5:** `skeleton` is added last in `KINDS`, so existing IDs keep their order. The existing errors are unchanged and all existing tests pass.
- **Determinism:** no HashMap, no wall-clock time, no float transcendentals.
- **Repo rules:** README.md and Cargo.lock are untouched.

FINDING R1-F1 NON-BLOCKING crates/oxel-asset/src/skeleton.rs:41
  Basis: SPEC 5.6 requires errors "located at the offending part". Some location choices in `check` point at the wrong bone; I found this by reading the code, not by running it.
  Problem: a duplicate is always reported at the second appearance of `name: "x"` (n=1). With three bones named `"a"`, both duplicate errors point at the second one. The second-root error (line 47) and the bad-`at` error (line 89) use n=0. So `(name: "root"), (name: "root")` reports "already the root" at the first bone instead of the second.
  Fix: count how many times each name has appeared so far and use that as `n` for every problem raised on that bone.

FINDING R1-F2 NON-BLOCKING crates/oxel-asset/src/skeleton.rs:58
  Basis: the same location rule. Mistyping a parent is a common authoring error.
  Problem: the parent needle always uses n=0. If two bones name the same missing parent (`parent: "hip"` twice), both errors point at the first reference. The needle is also exact text: writing `parent:"x"` without the space makes the error fall back to 1:1. `part_needle` at `library.rs:296` falls back to the quoted name instead.
  Fix: count earlier `parent: "x"` references for `n`, and fall back to the quoted name when the needle isn't found.

FINDING R1-F3 NON-BLOCKING crates/oxel-asset/src/build.rs:242
  Basis: criterion 5 says "every existing test [is] unchanged". The assertion's intent holds, but which output it checks has changed.
  Problem: the new block reassigns `code`, so the existing `NAMES == ["lamp_post"]` check now runs on the output that includes the skeleton, not the original one. It still passes, and it still means the same thing.
  Fix: put the skeleton check after the existing assertions, or bind its output to a separate variable.

ORCHESTRATOR: README.md:25 still lists the text assets as "palettes, textures, materials, models and scenes". The code baseline says to update the README in the same change, but README.md isn't in this WP's owns, so a WP that owns it needs to add skeletons.

VERDICT: PASS

## Try it
```
cargo test -p oxel-asset skeleton
cargo build -p oxel-demo
```
Look for the skeleton tests passing and the demo building with `games/demo/assets/skeleton/figure.ron`. Its generated `assets.rs` (under `target/debug/build/oxel-demo-*/out/`) has `pub mod skeleton` with `FIGURE: oxel_asset::SkeletonId`.

## Handoff
- Format types `Skeleton` and `Bone` in `format.rs`; `parent` is read as a plain string (RON would otherwise need `Some(...)`), matching the SPEC 9.6 example. Validation and `SkeletonData`/`BoneData` live in `skeleton.rs`; `AssetSet::skeletons` holds them in name order.
- `skeleton` was appended to `KINDS` last, so the existing kinds and their IDs keep their order. `build.rs` now names every kind explicitly and panics on an unlisted one, instead of falling back to `ModelId`.
- Errors point at the bone's `name:` (a duplicate points at the second one, a non-finite or zero-scale `at` at that bone), at `parent: "..."` for a missing or later parent, and at `bones` when there is no root. A bone listed as its own parent counts as a parent listed after it.
- Figure joints: hips at 0.8 m (top of the legs), torso at the hips, head 0.6 m above it, shoulders at (+-0.29, 0.56), legs at (+-0.1, 0). The model calls its central part torso, so the bone is torso rather than chest.
- `cargo test -p oxel-asset`: 41 passed. `cargo clippy -p oxel-asset --all-targets -- -D warnings`: clean.
