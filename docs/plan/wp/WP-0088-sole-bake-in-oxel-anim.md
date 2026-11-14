---
id: WP-0088
title: Bake sole tracks in oxel-anim for any body
milestone: M4
lane: bodies
status: todo
depends_on: [WP-0057]
builder: code
reviewer: review
owns: [crates/oxel-anim/**, games/demo/build.rs, games/demo/Cargo.toml, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Any game with skinned walkers gets the sole and leg-reach tracks that foot grounding needs from one engine call in its build script, for each of its bodies, instead of copying the demo's code.

## Context
- Follows WP-0057 (leg IK on slopes, turning in place). Its review 2 finding R2-F5 (`games/demo/build.rs`, around line 11): the sole and leg-reach bake (about 80 lines) lives only in the demo's build script and hard-codes the body named "woman", so a game with other rigs (a second body, residents) would have to copy it, and every animation is baked against that one rig.
- Move the bake into `oxel-anim`, for example `bake_sole_tracks(&AssetSet, body) -> String` (or per body and clip, whatever WP-0057's data needs), and call it from the demo's build script for each body that walks. Keep the generated output for the demo's woman byte-identical.

## Deliverables
- The bake in `oxel-anim` with tests; the demo's build script calling it; SPEC 5.15 / 10 text if they describe where the bake lives.

## Steps
- [ ] Move the bake into `oxel-anim`, parameterised by body.
- [ ] Demo build script calls it; generated tracks unchanged.
- [ ] Test with a second rig size (for example the 1.4 m and 2.1 m bodies WP-0057 tests).

## Acceptance criteria
1. The demo's generated sole and reach tracks are byte-identical before and after.
2. A test bakes two different bodies and gets tracks fitted to each (different leg lengths give different reach).
3. No body name is hard-coded in the engine or the demo's build script beyond the demo's own body list.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-anim
make lint
make test
```

## Out of scope
- Changing the grounding planner or its bounds.

## Progress log

## Review

## Try it

## Handoff
