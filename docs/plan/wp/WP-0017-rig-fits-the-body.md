---
id: WP-0017
title: Fit body rigs to their mesh and check it at build
milestone: M2
lane: m2
status: todo
depends_on: [WP-0016]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/body.rs, games/demo/bodies/**, games/demo/assets/body/**, games/demo/assets/anim/**, games/demo/src/carry.rs, games/demo/tests/**, docs/demo.png, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
A skinned body's skeleton is fitted to its own mesh, and the asset build rejects a body whose bones stray outside it, so no game ships a rig sized for MPFB's default body.

## Context
- Found in barrow (a 1.55 m body): MPFB2's `HumanService.create_human(..., detailed_helpers=False)` drops the `joint-*` vertex groups the rig is fitted from, so every bone falls back to the rig file's default-body position. Her skeleton was about 1.3x too tall for her mesh. Passing `detailed_helpers=True` (and still deleting the helper geometry and groups afterwards, as the script already does for the mask helpers) fixes it. The demo's `games/demo/bodies/woman.py:62` still passes `False`; her body is near MPFB's default, so the error is smaller, but her bones are not hers.
- Fix the demo: `detailed_helpers=True`, `make bodies`, `make anims`, then re-measure the carry tables (`games/demo/src/carry.rs`, regenerator `cargo test -p oxel-demo --test carry print_carry_tables -- --ignored --nocapture`) and the viewmodel offsets in `carry()` if the hand moved. Goldens and `docs/demo.png` (tour frame 539, 3x) will change: rewrite them and look at each.
- The build check (`crates/oxel-asset/src/body.rs`, where `HEIGHT_RANGE` is checked): every bone's rest position composed to body space must lie inside the mesh's bounding box grown by a small margin (pick it, e.g. 5 cm, and say why); otherwise a clear error naming the worst bone, its position and the box. Test it with a body whose skeleton is scaled 1.3x (fails) and the demo's woman (passes). Document the rule in SPEC 9.6 next to the height range.
- Also in the demo's `games/demo/tests/carry.rs`: the crossfade check runs only over neighbouring gaits (`GAITS.windows(2)`), but play goes straight from idle to run (Forward from a standstill) and between any two gaits. Check every ordered pair of different gaits.

## Deliverables
- The demo's body rebuilt with a fitted rig; its anims, carry tables, goldens and `docs/demo.png` updated.
- The rig-fits-mesh check with tests; SPEC 9.6.
- The carry test over every ordered gait pair.

## Steps
- [ ] Add the rig check and its tests; see whether today's demo body passes.
- [ ] Rebuild the demo's body fitted; anims; carry tables; goldens; `docs/demo.png`.
- [ ] Every gait pair in the carry test; SPEC.

## Acceptance criteria
1. A body whose bones lie outside its mesh's box (beyond the margin) fails the asset build with the bone named; the rebuilt woman passes. Say in the Handoff whether the old woman passed or failed and by how much.
2. `make bodies` and `make anims` regenerate the demo's body and cycles byte for byte when run twice; strides stay within 15% (the `anims` test).
3. The carry test checks every ordered pair of different gaits and passes at 6 cm.
4. Changed goldens and `docs/demo.png` are looked at; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-demo
```

## Out of scope
- Clothes, hair, textures; new gaits; barrow (it already has the fix).

## Progress log

## Review

## Try it

## Handoff
