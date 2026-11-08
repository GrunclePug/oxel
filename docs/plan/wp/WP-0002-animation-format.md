---
id: WP-0002
title: Add the animation asset format
milestone: M2
lane: assets
status: todo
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
- [ ] Add the format types and parse `assets/anim/*.ron` as a new kind.
- [ ] Validate against the named skeleton.
- [ ] Generate `AnimId` constants and keep animations, in name order, in `AssetSet`, with bones resolved to skeleton indices.
- [ ] Add the demo animation.
- [ ] Unit tests, table-driven where they fit.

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

## Review

## Try it

## Handoff
