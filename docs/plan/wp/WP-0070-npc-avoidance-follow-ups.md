---
id: WP-0070
title: Stop residents backing up and looping on detours
milestone: M4
lane: life
status: todo
depends_on: [WP-0067]
builder: code
reviewer: review
owns: [crates/oxel-nav/src/npc.rs, crates/oxel-nav/tests/**, games/demo/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
A resident who has to step around the player goes round her without first backing up, never follows a detour forever, and SPEC says exactly when the minimum separation can be broken.

## Context
- Follows WP-0067 (engine NPC movement and avoidance), whose reviews passed with three non-blocking findings. SPEC 5.14 (NPCs).
- **Backing up (R2-F2).** The first detour point is set back from the blocker's centre by the full avoidance radius (0.8 m by default). When the blocker is already beside her, that point lies behind her: a player overlapping her from the side, 70 degrees off her heading, made her step back from z 16.0 to 16.62 before turning (`crates/oxel-nav/src/npc.rs`, first detour point). If she is already past `centre - forward * radius`, drop that point or move it forward. Add a test of exactly that case bounding how far she moves backwards.
- **Endless detour (R1-F3).** `blocked_ticks` resets on every tick she follows a detour, so a detour point she can't quite reach (kept more than 0.03 m away by collision or a slope while `local_clear` passes) is followed forever and neither the timeout nor the fallback fires. Cap a detour's ticks or count stalled ticks toward `blocked_ticks`; add a test where the detour point is unreachable by a few centimetres and she recovers within the stated limit.
- **SPEC (R2-F1).** SPEC 5.14 says detours "clear all supplied character capsules" with no exception, but `clear_capsules` lets a resident already inside a blocker's clearance move as long as the separation doesn't shrink. Add: "A resident already inside a blocker's clearance may move only in ways that do not reduce the separation."
- Determinism: the change must leave every existing dump and golden of the demo's residents byte-identical except where a test shows the new behaviour; name any changed one in the Handoff.

## Deliverables
- No backing up on a side brush; bounded detours; the SPEC sentence; tests for both.

## Steps
- [ ] First detour point when the blocker is beside her; test.
- [ ] Detour cap or stalled ticks; test.
- [ ] SPEC 5.14 sentence.

## Acceptance criteria
1. With a player overlapping her from the side, she moves backwards no more than 0.05 m before going round (tested).
2. A detour point she can't reach is abandoned within a stated number of ticks, after which the timeout or fallback applies (tested).
3. SPEC 5.14 states the clearance exception. Existing resident dumps and goldens are unchanged unless named in the Handoff.
4. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-nav
cargo test -p oxel-demo
```

## Out of scope
- Crowds, formations, any game's residents.

## Progress log

## Review

## Try it

## Handoff
