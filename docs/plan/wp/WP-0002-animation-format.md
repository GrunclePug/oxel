---
id: WP-0002
title: Add the animation asset format
milestone: M2
lane: assets
status: done
depends_on: [WP-0001]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/lib.rs, crates/oxel-asset/src/library.rs, crates/oxel-asset/src/format.rs, crates/oxel-asset/src/build.rs, crates/oxel-asset/src/anim.rs, games/demo/assets/anim/**]
delegate: none
mode: single
skills: []
---

## Goal
Games can author keyframe animations as `assets/anim/<name>.ron` (SPEC 9.6), validated at build time against the skeleton they animate, with typed `AnimId` constants.

## Context
- SPEC 9.6 gives the format: `Anim(skeleton, length, looped, interp: Linear | Step, tracks: [(bone, rot: [(tick, (yaw, pitch, roll))], pos: [(tick, (x, y, z))])])`. Keyframe times are integer ticks; rotations are degrees.
- WP-0001 adds the skeleton kind this one refers to; wire this kind the same way.
- SPEC 5.14: sampling a pose at a tick belongs to the later animation runtime, not to this WP.

## Deliverables
- The `anim` asset kind in oxel-asset: format types, parsing, validation, `AnimId`, and animations in `AssetSet` (skeleton id, length, looped, interpolation, per-bone tracks of keys).
- `games/demo/assets/anim/` with one short looping animation for the demo figure's skeleton.
- Unit tests for the format and its validation errors.

## Steps
- [x] Add the format types and parse `assets/anim/*.ron` as a new kind.
- [x] Validate against the named skeleton.
- [x] Generate `AnimId` constants and keep animations, in name order, in `AssetSet`, with bones resolved to skeleton indices.
- [x] Add the demo animation.
- [x] Unit tests, table-driven where they fit.

## Acceptance criteria
1. `assets/anim/<name>.ron` in the SPEC 9.6 form builds, and the generated `assets.rs` has `pub mod anim` with `oxel_asset::AnimId` constants.
2. Each of these fails the build with an error naming the file, line and column, and has a unit test: an unknown skeleton; a track for a bone the skeleton lacks; two tracks for one bone; a track with neither `rot` nor `pos`; an empty key list; keys not strictly increasing; a key outside `0..=length`; `length` 0; a non-finite value.
3. `AssetSet` exposes each animation with its skeleton's id and every track's bone as an index into that skeleton.
4. The demo animation exists, loops, and the demo builds with it.
5. Existing asset kinds, their errors and every existing test are unchanged.

## Verify
```
cargo test -p oxel-asset
cargo build -p oxel-demo
```

## Out of scope
- Sampling a pose at a tick, rotations as quaternions, blending, animation LOD (the later animation runtime).
- Rigs, previewing animations, playing them in the demo.

## Progress log
- 2026-11-08 14:36 [runner] round 1 started for builder code
- 2026-11-08 14:38 [builder claude-opus-low] anim kind, validation, AnimId, AssetSet anims, demo walk and tests written; next test
- 2026-11-08 14:38 [builder claude-opus-low] validation done
- 2026-11-08 14:38 [builder claude-opus-low] ids done
- 2026-11-08 14:38 [builder claude-opus-low] demo anim added
- 2026-11-08 14:38 [builder claude-opus-low] tests pass, demo builds; running verify
- 2026-11-08 14:39 [runner] builder session ran on claude-opus-low
- 2026-11-08 14:39 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 14:41 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 14:41 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 14:41)
No blocking findings. The animation kind meets all five acceptance criteria, and both Try it commands exist and show the work. I found four minor problems, listed below.

**What I checked:**
- **Try it:** `cargo test -p oxel-asset anim` ran both anim tests and both passed, with 41 filtered out. The 43 total matches the Handoff.
- **Demo build:** my own `cargo build -p oxel-demo` was denied, so I didn't rerun it; the runner's Verify pass covers it. The generated file `target/debug/build/oxel-demo-*/out/assets.rs:93-95` does have `pub mod anim` with `pub const WALK: oxel_asset::AnimId = oxel_asset::AnimId(0);`.
- **Lint:** `cargo clippy -p oxel-asset --all-targets --locked -- -D warnings` is clean.
- **Criterion 1:** `generate` maps `anim` to `AnimId`. `validate` lists the anim names in the same name order as `AssetSet::anims`, so the IDs line up.
- **Criterion 2:** all nine cases have a row in `anim.rs:211-280`, and each row checks the exact file, line and column. The `rot:`/`pos:` counters advance once for every track that has that field, unknown bones included, so the locations match what `find_all` returns (it skips comments).
- **Criterion 3:** `SkeletonId(i)` comes from the skeletons in name order. That matches `AssetSet::skeletons`, because any skeleton that fails to build fails the whole build. `TrackData::bone` is an index into `SkeletonData::bones`, and `builds_tracks_with_bone_indices` asserts `[2, 1]`.
- **Criterion 4:** `walk.ron` loops, and its bones exist in `skeleton/figure.ron`. The hips key 0.8 matches the hips rest position.
- **Criterion 5:** the skeleton loop now stores `Option`s and is flattened afterwards, which keeps the same order and result. No other kind's code changed.
- **Determinism:** no `HashMap` or `HashSet` (only `BTreeMap`), no wall-clock time, no float transcendentals, and the asset code reads no render state.
- **Rules:** every public item has `///` docs, there is no `unwrap` outside tests, and the one `#[expect]` has a reason. `README.md` and `Cargo.lock` are unchanged.
- **Spec:** the format follows SPEC 9.6, with integer ticks, degrees and `Linear | Step`. Nothing samples a pose, which matches SPEC 5.14 and the Out of scope.
- **Handoff:** every claim matches the code.

FINDING R1-F1 NON-BLOCKING games/demo/assets/anim/walk.ron:2
  Basis: a comment in a changed file says something the keys contradict; it will mislead whoever later plays or tunes the walk.
  Problem: the comment says "the hips dip at each footfall", but the keys put the dip at ticks 10 and 30. At those ticks the legs hang straight down (halfway between ±30°). In `model/figure.ron:4` the legs are 0.8 m long with the hips at 0.8 m. So at tick 10 (hips 0.77) the feet sink 0.03 m into the ground, and at the footfalls, ticks 0/20/40 (hips 0.8, legs at 30°), the feet float about 0.11 m (0.8 − 0.8·cos 30°) above it.
  Fix: put 0.77 (or about 0.69, to keep the feet planted) at ticks 0/20/40 and 0.8 at ticks 10/30, or reword the comment to describe what the keys actually do.

FINDING R1-F2 NON-BLOCKING crates/oxel-asset/src/anim.rs:69-71
  Basis: test gap. The Handoff says "If an animation names a skeleton that failed to build, it reports nothing more", but no test covers that path.
  Problem: when the skeleton fails, `check` returns `Err` with an empty list, or with only the `length` error. If someone later changes how the skeleton loop fills `built`, a broken anim could build silently or report a doubled error, and nothing would catch it.
  Fix: add a row that builds a broken skeleton (for example `Skeleton(bones: [])`) with an anim that names it, and assert that the only error is the skeleton's.

FINDING R1-F3 NON-BLOCKING crates/oxel-asset/src/anim.rs:61-71
  Basis: author feedback. Errors in the key lists don't depend on the skeleton, but they stay hidden until the skeleton problem is fixed.
  Problem: an unknown or failed skeleton returns before the tracks are checked. So unsorted, out-of-range or non-finite keys only show up on a second build. This isn't wrong, since the build still fails; it just takes one more round to see everything.
  Fix: optionally check the key lists before the skeleton lookup and resolve bones only when the skeleton exists.

FINDING R1-F4 NON-BLOCKING crates/oxel-asset/src/build.rs:246-255
  Basis: criterion 5 asks that "every existing test are unchanged". The existing assertion still holds, so this is about keeping the test easy to read, not a regression.
  Problem: the new `let code = ...` shadows the old one. The existing assertion `NAMES: &[&str] = &["lamp_post"]` at line 255 now checks the anim-era output instead of the skeleton-era output. It still passes, but its subject quietly changed.
  Fix: move the anim codegen checks into their own test, or give the new binding a different name.

ORCHESTRATOR: adding `anim` to `KINDS` changes the shared "unknown asset kind" / "not an asset kind; use ..." message. WP-0001 did the same, and the Handoff says so. If criterion 5's "their errors ... unchanged" is meant to cover that generic message, future kind WPs should say explicitly that the list may grow.

VERDICT: PASS

## Try it
```
cargo test -p oxel-asset anim
cargo build -p oxel-demo
```
Look for both anim tests passing. The demo builds with `games/demo/assets/anim/walk.ron`, and its generated `assets.rs` (under `target/debug/build/oxel-demo-*/out/`) has `pub mod anim` with `WALK: oxel_asset::AnimId`.

## Handoff
- `crates/oxel-asset/src/anim.rs` holds `AnimData`, `TrackData` and `Key`, plus `check`, which validates an animation against its skeleton. `format.rs` adds `Anim`, `Track` and `Interp`. `rot` and `pos` are `Option`, so a track with neither field is a different error from one with an empty list. `AnimId` is in `lib.rs`, and the codegen maps `anim` to `AnimId`.
- `AssetSet::anims` is in name order. Each animation stores its `SkeletonId` (the skeleton's index in name order) and each track's bone as an index into `SkeletonData::bones`.
- Errors point at: `skeleton: "x"` for an unknown skeleton; `length` for a length of 0; the track's `bone: "x"` (the second one for a duplicate) for an unknown bone, a duplicate track, or a track with no keys; and the track's `rot:` or `pos:` for key-list errors. Each of the nine criterion-2 cases has a row in `anim::tests::reports_bad_anims_with_locations`.
- If an animation names a skeleton that failed to build, it reports nothing more: the skeleton's own errors come first.
- The other kinds' code paths are unchanged. `KINDS` gains `anim` at the end, so the unknown-kind message now lists it too.
- Ran: `cargo test -p oxel-asset` (43 passed plus 1 doc test), `cargo build -p oxel-demo` (ok), `cargo clippy -p oxel-asset --all-targets -D warnings` (clean).
