---
id: WP-0090
title: Keep a resident moving when a door closes on her
milestone: M4
lane: life
status: todo
depends_on: [WP-0087]
builder: code
reviewer: review
owns: [crates/oxel-core/src/npc.rs, crates/oxel-core/src/door.rs, crates/oxel-core/tests/**, crates/oxel-nav/src/**, crates/oxel-nav/tests/**, games/demo/src/**, games/demo/tests/**, games/demo/data/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A resident going through a door (WP-0087) never ends up stuck in the doorway or idle at the end of her approach: if the door closes on her she re-opens it when permitted and holds outside the swing, she always reaches her approach point or times out, and every fallback is tested.

## Context
- Follows WP-0087 (residents open the doors on their route). Read its merged code, SPEC 5.14 and 5.22 text, Handoff and its review findings R1-F4, R1-F5 and R1-F7, which stayed open through seven reviews as non-blocking.
- **R1-F4, door closed on her (`crates/oxel-nav/src/npc.rs`, around 208).** If the door starts `Closing` while she crosses (`auto_close`, or someone else toggles it), she holds in the doorway; `step_door` stops the leaf against her capsule. With `Fallback::Wait` she stands there for good and the door stays stuck; with `TurnBack` she abandons her target. Review 7 found this covers every remaining failure when a door is closed on her. Fix: while crossing, if the door is `Closed` or `Closing` and she is not yet in the doorway, ask for it to open again when she is permitted (same rule as WP-0087: never reverse a door someone else is opening), and hold outside the swing radius rather than inside it; once she is in the doorway, keep walking to the exit point (her capsule already holds the leaf).
- **R1-F5, never arriving (`npc.rs`, around 171).** The arrival test compares her feet with the raw approach point, but her path ends at the mesh's nearest point to it, which differs when the approach point is off the mesh (a doorway facing a wall or a narrow passage closer than about 1.9 m). She never arrives, never holds, so `blocked_ticks` never advances, and she stands idle forever. Fix: use the path's last waypoint as the arrival target, or count non-arrival at the path's end as waiting.
- **R1-F7, untested fallbacks (`crates/oxel-nav/src/door.rs`, around 476).** The held-leaf case runs only with `Fallback::TurnBack`. Add a held case with `Fallback::Wait` (she stays outside the swing and keeps waiting after `wait_ticks`) and test the close-behind wait; decide whether a close-behind timeout should drop only the closing step instead of turning her back through the door, and say why in the Handoff.
- Determinism and saves as in WP-0087: stable resident order, saved door progress, exact continuation after a load mid-sequence.

## Deliverables
- The fixes with tests; SPEC 5.14/5.22 wording where behaviour changes.

## Steps
- [ ] Failing tests for each finding first (door closed mid-approach and mid-crossing; approach point off the mesh; held leaf with `Wait`; close-behind timeout).
- [ ] Fixes.
- [ ] SPEC and Handoff.

## Acceptance criteria
1. A door closed (by `auto_close` or another actor) while she approaches or waits makes her hold outside the swing and re-request opening if permitted; one closed while she is in the doorway doesn't stop her reaching the exit point. With both fallbacks she reaches her target or applies the SPEC 5.14 timeout; never stuck in the doorway (tests fail before the fix).
2. An approach point off the mesh: she arrives (or times out) instead of standing idle (test fails before the fix).
3. Held-leaf with `Fallback::Wait` and the close-behind timeout are tested; the close-behind timeout behaviour is stated in SPEC.
4. WP-0087's tests, the demo's resident pins, goldens and dumps are unchanged except where these fixes change a door scenario (named in the Handoff). Save continuation mid-sequence is exact. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
cargo test -p oxel-core npc
make lint
make test
```

## Out of scope
- Locks, keys as items, the player's door handling.

## Progress log

## Review

## Try it

## Handoff
