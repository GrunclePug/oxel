---
id: WP-0074
title: Pin closed-door interiors, overlapping doorways and detours after a timeout
milestone: M4
lane: life
status: todo
depends_on: [WP-0063, WP-0070]
builder: code
reviewer: review
owns: [crates/oxel-core/src/interior.rs, crates/oxel-core/tests/**, crates/oxel-nav/src/npc.rs, crates/oxel-nav/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Close three non-blocking review findings left by WP-0063 (doors seal interiors) and WP-0070 (NPC avoidance): a closed door's sealed interior gets a pinned check in the demo, a closed first doorway no longer hides an open one beside it, and a resident blocked past its wait can still take a detour that opens later.

## Context
- **WP-0063 R1-F3 (test gap).** `games/demo/tests/headless.rs:248`: no village golden or dump shows the closed door from close by (tick 15 is far from it, 145 is mid-swing; dumps are at 200 and 480). The reviewer's own dump gave `Indoors` weight 0.0 at tick 129 outside the closed door, but nothing pins it.
- **WP-0063 R1-F4 (overlapping doorways).** `crates/oxel-core/src/interior.rs:139`: the door-aware weight returns at the first doorway whose band contains the point. If that doorway's door is closed and its band overlaps an open second doorway, the open one's band is ignored and the weight steps at its edge. No current room has overlapping doorways, so this is latent. SPEC 5.22 (Interiors) describes the door-aware weight.
- **WP-0070 R1-F1 (detour after timeout).** `crates/oxel-nav/src/npc.rs:401`: with the default `Fallback::Wait`, once `blocked_ticks` reaches `wait_ticks`, a newly valid detour is discarded against the expired counter. If an obstacle moves enough to allow a way round while still blocking the direct route, the resident stays put. Untested, and not reproduced on game data. SPEC 5.14 describes avoidance and the wait.

## Deliverables
- A village dump at tick 129 with an assertion; the overlapping-doorway fix with a unit test; the detour-after-timeout fix with a recovery test; SPEC 5.22 and 5.14 updated where the behaviour they describe changes.

## Steps
- [ ] Village: dump at tick 129 and assert the player's `Indoors` is `(interior: None, weight: 0.0)`.
- [ ] Interiors: skip a doorway whose door is fully closed and keep searching, so an overlapping open doorway's band counts; unit test with two overlapping doorways, one closed and one open.
- [ ] Avoidance: let a detour that becomes valid after the wait has run out be taken (restart the wait, or treat the new detour as fresh progress); recovery test where an obstacle shifts to open a detour while still blocking the direct route.
- [ ] SPEC wording where it changes.

## Acceptance criteria
1. The village test dumps tick 129 and asserts `"Indoors": (interior: None, weight: 0.0)` there; the existing village dumps and goldens are unchanged.
2. A unit test with a closed doorway whose band overlaps an open doorway's shows the weight easing continuously across the open doorway's band, with no step larger than the band's normal per-centimetre change; single-doorway behaviour and every existing interior test are unchanged.
3. A navigation test blocks a resident past `wait_ticks`, then moves the obstacle so a detour opens while the direct route stays blocked; the resident takes the detour and reaches its goal. The existing avoidance tests, demo NPC positions, render golden and save continuation are unchanged.
4. Same seed and inputs give identical dumps across two runs.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core interior
cargo test -p oxel-nav
cargo test -p oxel-demo --test headless village
make lint
make test
```

## Out of scope
- New door, interior or avoidance features; any game's content.

## Progress log
