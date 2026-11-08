---
id: WP-0006
title: Add oxel-anim: sample, crossfade and pose skeletons
milestone: M2
lane: m2
status: done
depends_on: [WP-0005]
builder: code-hard
reviewer: review
owns: [Cargo.toml, crates/oxel-anim/**, crates/oxel-core/src/lib.rs, crates/oxel-core/src/anim_state.rs, games/demo/assets/anim/**]
delegate: none
mode: single
skills: []
---

## Goal
The `oxel-anim` crate turns an animation state into a posed skeleton and a skinned body's joint palette (SPEC 5.15, M2 step 3), deterministically and with the key meaning SPEC 9.6 now defines, so skinned rendering (step 4) only has to upload matrices.

## Context
- SPEC 5.15 (animation state, not poses; sampling in the renderer; crossfades), 9.6 (keys are offsets from rest in the body's axes, with the exact formula; `Linear` slerps rotations, `Step` holds; holding before the first key; looping and holding past the last), 3 (`oxel-anim` depends on `oxel-asset`; the simulation never depends on it).
- Data it consumes, all indexed by skeleton bone: `oxel_asset::SkeletonData` (`skeleton.rs`: bones in file order, parent index, rest `Transform`), `AnimData` (`anim.rs`: tracks by bone index, keys of `[f32; 3]`), `BodyData` (`body.rs`: `inverse_bind` per skeleton bone, `joints` as skeleton bone indices). `Transform::rotation` in `format.rs` is the yaw-pitch-roll convention keys use.
- `AnimState` must be plain data in `oxel-core`, because snapshots carry it (step 4) and the simulation must not depend on `oxel-anim`: the current clip (animation id, start tick, speed), an optional previous clip, and a crossfade length in ticks.
- Determinism: the math runs in f64 with glam's `libm` feature, as elsewhere in the engine, so equal inputs give equal bits on every run.
- `games/demo/assets/anim/walk.ron` was written when keys replaced the rest pose; its rotation keys mean the same now (the demo figure's rest rotations are zero), but its hips height keys (0.8, 0.77) must become offsets (0, -0.03).

## Deliverables
- `AnimState` (and its clip type) in `oxel-core`, documented, not yet in `Instance`.
- The `oxel-anim` crate: sample one clip at a fractional tick into a local pose; crossfade two local poses; sample an `AnimState` at a tick; compose a local pose into body-space bone matrices; multiply by a body's inverse binds into a joint palette (f32 column-major, ready for upload).
- `walk.ron` converted to offsets.
- Unit tests, table-driven where they fit.

## Steps
- [ ] Add `AnimState` to oxel-core and the `oxel-anim` crate to the workspace.
- [ ] Sample a clip: slerp/lerp or step between keys, hold before the first key, wrap or hold past the last, offsets applied per SPEC 9.6.
- [ ] Crossfade, `AnimState` sampling (speed scales time since the clip's start), composition, joint palette.
- [x] Convert `walk.ron`; tests.

## Acceptance criteria
1. A rotation key turns a bone about the body's axes whatever its rest rotation: on a test skeleton whose bone rests rotated 90 degrees, a key of pitch 30 gives the same body-space rotation change as on an unrotated bone, matching SPEC 9.6's formula; position keys likewise.
2. Hand-computed values match for: a single key, interpolation halfway (slerp for rotations), `Step`, before the first key, a looped clip past its end, an unlooped clip past its end, a two-bone chain (the child carried by its parent), a crossfade at 0, half and full weight, and speed 2 and 0.5.
3. Sampling the demo's `woman` body at rest (no tracks) gives a joint palette of identity matrices within 1e-4, which proves its rest pose and inverse binds agree.
4. The same inputs give bit-identical palettes twice in one process and across two test processes; no std float transcendental functions appear in `oxel-anim` (clippy's disallowed-methods passes).
5. `oxel-core` does not depend on `oxel-anim` (`cargo tree -p oxel-core`); existing tests pass, and the demo builds with the converted `walk.ron`.

## Verify
```
cargo test -p oxel-anim
cargo test -p oxel-core
cargo build -p oxel-demo
```

## Out of scope
- `Instance.anim`, GPU skinning, rendering, interpolation between snapshots (step 4); animation LOD bands (step 5); animations for the woman (step 6).

## Progress log
- 2026-11-08 16:01 [runner] round 1 started for builder code-hard
- 2026-11-08 16:08 [builder claude-opus-medium] AnimState in oxel-core, oxel-anim crate with sampling, crossfade, composition and palette, walk.ron converted, tests pass; next verify
- 2026-11-08 16:08 [runner] builder session ran on claude-opus-medium
- 2026-11-08 16:08 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 16:11 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 16:11 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 16:11)
I found no blocking issues. The crate meets all five acceptance criteria and the Try it commands work.

**What I checked**
- I read SPEC §3, §5.15, §9.4 and §9.6, the asset types the crate consumes (`Transform::rotation`, `AnimData`/`Key` and its validation, `BodyData::inverse_bind`, skeleton order and scale checks), and the diff.
- `cargo test -p oxel-anim`: 10 passed, 1 ignored (the child test the cross-process check runs).
- `cargo test -p oxel-core play_moves`: 1 passed.
- `make lint`: clean, including clippy's `disallowed-methods` (criterion 4).
- `cargo tree -p oxel-core` (all edge kinds): no `oxel-anim` (criterion 5). The workspace `glam` has the `libm` feature.
- `Cargo.lock` adds only the `oxel-anim` package, which follows from the new crate. `README.md` is untouched and doesn't list crates.
- Nothing in the demo plays `walk.ron` (no use of `anim::WALK`), so no dumps or goldens depend on the converted keys.

**Criteria**
- **1:** I worked the §9.6 formula by hand: with `W` the rest body rotation, the posed body rotation is `P·rest·W⁻¹KW = K·W`. The position offset goes through the parent's rest linear inverse. The test table covers unrotated, rotated 90°, under a rotated parent, and under a scaled, rolled parent.
- **2:** I hand-checked the table, chain and speed values (for example the chain gives (-1, 1.5, 0), forward +Y; speed 2 at tick 101.5 gives yaw 13.5°, height 0.15). Every listed case is covered.
- **3:** `woman_at_rest_gives_identity_palette` uses the real demo body files and passes within 1e-4.
- **4:** The palette bits match within one process and across two processes.
- **5:** `oxel-core` doesn't depend on `oxel-anim`, and `walk.ron`'s hips keys are now 0 / -0.03.
- The Handoff's claims (API shapes, fade weight formula, the extra `oxel-core` dependency, the loop reading) all match the code.

No earlier findings are open in the ledger, so there is nothing to rule on.

FINDING R1-F1 NON-BLOCKING crates/oxel-anim/src/lib.rs:182
  Basis: The baseline rule says "use `expect(\"...\")` only for an invariant that can't fail" and "A panic means a bug, never bad input". This invariant can fail. No current caller passes a NaN or infinite clip time, so nothing reproduces today.
  Problem: If the clip time is NaN, `time <= first.tick` is false and `rposition` finds no key, so `expect("time is past the first key")` panics. That happens when `Clip.speed` is NaN, or when `speed` is infinite and the time since start is 0 (0·∞ = NaN, and `clamp` keeps it NaN). `speed` is a public `f32` with no validation, and the panic would be in the renderer.
  Fix: Have `clip_time` map a non-finite time to 0 (or treat a `None` from `rposition` as holding the first key), and document `speed` as finite.

FINDING R1-F2 NON-BLOCKING crates/oxel-anim/src/lib.rs:110
  Basis: SPEC 9.6 says a rotation key turns the bone "about those axes", the body's. Skeleton validation (`skeleton.rs:88`) only rejects zero scale, so negative and non-uniform scales are valid. Neither demo skeleton is known to use them, so this is not reproduced on real data.
  Problem: `W` is built from the quaternions alone (`parent_rot * rest.rot`) and ignores the parents' scale. Under a mirrored parent (scale x = -1), a yaw key turns the child the opposite way in body space. Under a non-uniform parent scale, the turn is sheared. Only the uniform-scale case is tested.
  Fix: Reject negative and non-uniform bone scales, or document that keys are body-axis exact only under uniform positive scale.

FINDING R1-F3 NON-BLOCKING crates/oxel-anim/src/lib.rs:172
  Basis: SPEC 9.6 says "past the last key a looped animation wraps while an unlooped one holds". That sentence contrasts looped against unlooped behaviour past the last key.
  Problem: In a looped clip whose track ends before `length` (keys at 0 and 30, length 40), the track holds its last value from 30 to 40 and then jumps to the first value at the wrap. That is the same hold an unlooped clip gets. The Handoff states this reading. It only differs from the other reading (interpolating from the last key back to the first key at `length`) when the last key is before `length` and its value differs from the first. Neither `walk.ron` nor the spec's example hits that case.
  Fix: Settle the reading in the spec (see the orchestrator note), then add a table case for a looped track whose last key is before `length`.

FINDING R1-F4 NON-BLOCKING docs/plan/wp/WP-0006-oxel-anim.md:33
  Basis: The WP file is the record of progress.
  Problem: Three of the four Steps are still unchecked, though the work they describe is done.
  Fix: Tick the first three Steps.

ORCHESTRATOR: SPEC 3 says `oxel-anim` "depends on `oxel-asset`", but it now also depends on `oxel-core` because `AnimState` lives there. The WP requires this and the graph stays acyclic. Consider naming that dependency in SPEC 3.

ORCHESTRATOR: SPEC 9.6's loop wording is ambiguous for a looped track whose last key is before `length` (hold, or interpolate back to the first key). Clarify it before step 6 writes body animations, so whatever reading the code takes matches the spec.

VERDICT: PASS

## Try it

Nothing to try by hand: nothing renders skinned bodies yet (step 4), so the crate is only exercised by its tests. To watch them pass:

```
cargo test -p oxel-anim
cargo tree -p oxel-core | grep oxel-anim    # prints nothing: the simulation does not depend on it
```

## Handoff

- `oxel_core::{AnimState, Clip}` (`crates/oxel-core/src/anim_state.rs`): plain serde data, not yet in `Instance`. `Clip { anim, start, speed: f32 }`; `AnimState { current, previous: Option<Clip>, fade: u32 }`; `AnimState::play(clip, fade)` moves current to previous.
- `oxel-anim` (`crates/oxel-anim/src/lib.rs`): `Rig::new(SkeletonId, &SkeletonData)` precomputes each bone's body-space rest rotation `W` and its parent's inverse rest frame; `sample_clip(rig, anim, clip_time)`, `crossfade(from, to, weight)`, `sample_state(rig, anims, state, tick: f64)`, `compose(rig, pose) -> Vec<DMat4>` (body space), `palette(bones, inverse_bind) -> Vec<[[f32; 4]; 4]>`. Errors go through `AnimError` (unknown anim, wrong skeleton, bone count).
- oxel-anim depends on oxel-core as well as oxel-asset, for `AnimState`. SPEC 3 names only oxel-asset, but the WP puts `AnimState` in oxel-core and asks oxel-anim to sample it, so this follows. The graph stays acyclic: oxel-core does not depend on oxel-anim (`cargo tree` shows none).
- Reading of SPEC 9.6 that I picked: a looped clip wraps its time modulo `length`, and within one cycle each track holds its first key before that key and its last key after it. The usual case has keys at 0 and `length`, where both readings agree. A position offset goes through the inverse of the parent's full rest linear frame, so it stays in body metres under a scaled parent too.
- The fade weight is `(tick - current.start) / fade`, clamped to 0..1; time before a clip's start counts as 0 clip ticks.
- Tests (`crates/oxel-anim/src/tests.rs`): criterion 1 runs a table over unrotated, rotated, under-rotated-parent and under-scaled-rolled-parent bones. I checked it fails if the formula becomes the naive `rest * K` or the position skips the parent frame. Criterion 2 has a 16-case sampling table plus slerp, two-bone chain, crossfade and speed tests. Criterion 3 is `woman_at_rest_gives_identity_palette`, built from the demo's real body files and passing within 1e-4. For criterion 4, the cross-process test re-runs the test binary on an ignored child test and compares palette bits as hex.
- `walk.ron`: the hips keys are now offsets 0 / -0.03.
