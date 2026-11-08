---
id: WP-0006
title: Add oxel-anim: sample, crossfade and pose skeletons
milestone: M2
lane: m2
status: todo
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
- [ ] Convert `walk.ron`; tests.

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

## Review

## Try it

## Handoff
