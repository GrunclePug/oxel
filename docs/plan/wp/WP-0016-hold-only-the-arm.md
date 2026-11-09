---
id: WP-0016
title: Hold the lamp with the arm, not the whole torso
milestone: M2
lane: m2
status: todo
depends_on: [WP-0015]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, games/demo/**, docs/demo.png, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
In third person a body carrying the lamp walks, runs and sprints with its whole gait (hip bob, torso sway, the left arm's swing); only the right arm holds still, and the lamp model stays in her hand.

## Context
- WP-0013 (done; read its Handoff and Review 2) added the hold pose: `hold_pose` in `crates/oxel-render/src/renderer.rs` overrides the right arm and fingers and puts every ancestor of the held arm at rest (`clavicle_r`, the spine bones, `pelvis`, the root), so the hand stays at a fixed place in the body's frame and `Carry::body` (`crates/oxel-core/src/snapshot.rs`) can place the light there from the simulation. The demo draws the world body with `HOLD`, so in third person her pelvis and torso stay frozen at rest while her legs walk or run (WP-0013 R2-F1). Keep that rest-the-ancestors behaviour for the viewmodel arms: in first person they hang from the camera and must not bob.
- For the world body, hold only from the shoulder down (`upperarm_r` and below; decide whether `clavicle_r` holds too and say why), and let the ancestors play the clip. The hand then moves with her torso by a few centimetres, so a lamp at a fixed offset would drift off it.
- Draw the lamp model at the hand instead: a generic renderer feature, an instance attached to a bone of a skinned instance in the same snapshot (posed by that body's palette, at a fixed offset in the bone's frame), so held items follow the hand they are in. Design the snapshot field so a game can attach any model to any named bone; make the lamp the first user. The simulation still owns the light: it stays at `Carry::third_person`, the held hand's position at rest. Measure the distance between the light and the drawn lamp over a walk, run and sprint cycle and put the maximum in the Handoff; it must be under 6 cm (the light grid's 1/16 m, SPEC 7.5), or the rest offset gets tuned until it is.
- Third-person tour goldens and `docs/demo.png` (tour frame 539, 3x) change: look at each. First-person goldens must not change. The crawl gate (`make crawl-tour`, SPEC 8.6) must still hold.
- Update SPEC 7.7 and 5.15 for the world body's hold and the attached instance (the user approved this change).

## Deliverables
- Arm-only hold for world bodies; the viewmodel's hold unchanged.
- Bone-attached instances in the snapshot and renderer, with a render test; the demo's third-person lamp drawn attached to `hand_r`.
- Updated goldens, `docs/demo.png`, SPEC, and the crawl numbers in the Handoff.

## Steps
- [ ] Split the hold: arm-only for world bodies, ancestors at rest for the viewmodel.
- [ ] Bone-attached instances; attach the demo's lamp to her hand.
- [ ] Measure light-to-lamp distance; goldens, `docs/demo.png`, `make crawl-tour`; SPEC.

## Acceptance criteria
1. A render test shows a held world body's pelvis and spine moving with its walk clip (their posed transforms differ across the cycle) while `hand_r`'s rotation relative to `upperarm_r`'s parent chain stays the hold pose.
2. A render test shows an attached instance following its bone: moving the bone moves the instance by the same amount.
3. Over a walk, run and sprint cycle the carried light stays within 6 cm of the drawn lamp; the maximum is in the Handoff.
4. First-person goldens are unchanged; changed third-person goldens and `docs/demo.png` are looked at; `make crawl-tour` meets SPEC 8.6 and its numbers are in the Handoff; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo
make crawl-tour
```

## Out of scope
- Picking up or dropping items, left-hand holds, attaching to non-skinned instances.

## Progress log

## Review

## Try it

## Handoff
