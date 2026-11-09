---
id: WP-0014
title: Keep the third-person pivot out of colliders
milestone: M2
lane: m2
status: todo
depends_on: [WP-0013]
builder: code
reviewer: review
owns: [crates/oxel-core/src/camera.rs, SPEC.md, games/demo/tests/**]
delegate: none
mode: single
skills: []
---

## Goal
`ThirdPersonRig` never puts its pivot (the head point the boom hangs from) inside a collider: under a ceiling lower than the pivot plus the camera's radius, the pivot drops to where the camera sphere fits, so a game can set the pivot at the character's real head height.

## Context
- `ThirdPersonRig::update_blended` (`crates/oxel-core/src/camera.rs`) builds `head = body + Y * pivot.y` and casts from it: head to shoulder, then shoulder back along the boom. It never checks `head` itself, so a camera sphere (`radius`, default 0.2 m) centred there can sit in a ceiling or a fixture above a short character. SPEC 5.13 "Collision" says the boom is cast from the head to the shoulder, then back to the camera.
- Found in a game: a 1.55 m character with the pivot at her head (1.5 m) walks under a fixture at 1.6 m; her capsule fits, the camera sphere at the pivot reaches into it, and the walkthrough's "camera stays out of walls" check fails. The game had to lower its pivot to 1.35 m (chin height) to keep the sphere inside the capsule.
- The fix: before the shoulder cast, cast the camera sphere from a point inside the body up to `head` (`body` is the feet; a start at `body + Y * (radius + SKIN)` sits inside any capsule at least `radius` wide; pick it and say why in a comment), and use the hit, less `SKIN`, as the head point when there is one. Same closure, same `SKIN` margin as the other casts. The pivot drops at once and comes back by itself as the ceiling ends; say in the Handoff whether a capped rise (as the boom recovers) is needed and why.
- `oxel-core` does not depend on physics: the cast stays the game's closure.
- Update SPEC 5.13 "Collision" to name the upward cast (the user approved this fix).

## Deliverables
- The upward pivot cast in `update_blended`, with unit tests in `camera.rs` next to the existing boom tests.
- SPEC 5.13 updated.

## Steps
- [ ] Add the upward cast; unit tests (low ceiling, clear, ceiling exactly at the pivot).
- [ ] Run the demo's goldens; SPEC.

## Acceptance criteria
1. With a ceiling at 1.6 m and the pivot at 1.5 m (radius 0.2), the returned camera sphere never overlaps the ceiling, in a unit test with a closure that models the ceiling.
2. With nothing overhead the camera is exactly where it was before (unit test against the old formula), so every existing golden and dump in the workspace is unchanged.
3. The pivot comes back to its full height on the first tick the ceiling is gone (or at the capped rate the Handoff justifies), shown by a unit test.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-demo
```

## Out of scope
- Changing the default pivot, boom or radius; first-person eye placement.

## Progress log

## Review

## Try it

## Handoff
