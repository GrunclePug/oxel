---
id: WP-0074
title: Pin closed-door interiors, overlapping doorways and detours after a timeout
milestone: M4
lane: life
status: done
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
- [x] Village: dump at tick 129 and assert the player's `Indoors` is `(interior: None, weight: 0.0)`.
- [x] Interiors: skip a doorway whose door is fully closed and keep searching, so an overlapping open doorway's band counts; unit test with two overlapping doorways, one closed and one open.
- [x] Avoidance: let a detour that becomes valid after the wait has run out be taken (restart the wait, or treat the new detour as fresh progress); recovery test where an obstacle shifts to open a detour while still blocking the direct route.
- [x] SPEC wording where it changes.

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
- 2026-11-13 02:05 [runner] round 1 started for builder code
- 2026-11-13 02:08 [builder gpt-sol-medium] Added tick 129 dump assertion and two reproducing regression tests; fixed closed doorway selection and fresh detour wait budget; verification next
- 2026-11-13 02:08 [builder gpt-sol-medium] Implemented all requested fixes and SPEC clarifications; added regression evidence and Try it commands; running required verification
- 2026-11-13 02:09 [builder gpt-sol-medium] Village baseline passed with tick 129 pinned and existing goldens and save continuation unchanged: 1 passed in 104.83 seconds; required verify running
- 2026-11-13 02:12 [builder gpt-sol-medium] SPEC clarifications complete; verify passed and set review; running make test because verify output omitted that acceptance command
- 2026-11-13 02:30 [builder gpt-sol-medium] Verification passed and status is review. Explicit make test also passed: workspace all-target tests and documentation tests, including unchanged NPC golden and save continuation, all nine headless tests, and both new regressions. No remaining blockers.
- 2026-11-13 02:30 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 02:30 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 02:30 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 02:33 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 02:33 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 02:33)
I found no blocking issues in WP-0074, and all three changes meet their acceptance criteria. Three non-blocking findings follow.

What I checked and ran:
- **Village check at tick 129 (criteria 1 and 4):** I ran the current `target/debug/oxel-demo` with dumps at ticks 100, 120, 129 and 135. Up to tick 129 the door is `Closed` with `open: 0.0` and `Indoors` is `(interior: None, weight: 0.0)`. At tick 135 the door is `Opening` with `open: 0.1667` and `Indoors` is `(interior: Some(57), weight: 0.0179)`. So at tick 129 the player is inside the doorway's band, and the new assertion genuinely tests the closed door. The extra dump only adds a file, and the test compares tick 129 between two processes.
- **Overlapping doorways (criterion 2):** In the new unit test the closed doorway's band covers x 0.4–3.6 and the open one's covers x 1.4–4.6, so they do overlap and the closed one is listed first. The step limit `0.15625*1.5*0.01` is the band's steepest change per centimetre. A single closed doorway still returns the box's value, the same as before. `cargo test -p oxel-core --lib interior`: 5 passed.
- **Detour after the wait runs out (criterion 3):** Without the fix, `steer` sets the detour and then throws it away because the counter has already run out, so the test's `.is_some()` check would fail. With the fix it passes. `cargo test -p oxel-nav detour`: 4 passed.
- **Try it:** all three commands exist, and their filters match the new tests.
- **Docs:** the doc comment and both SPEC sentences match the code. A missing door entity counts as open 0.0, so it is skipped, as SPEC 5.22 says.

FINDING R1-F1 NON-BLOCKING crates/oxel-nav/src/npc.rs:384
  Basis: Not reproduced on game data. It weakens the wait bound in SPEC 5.14: "after the game-set timeout it keeps waiting or changes its destination to the activity origin".
  Problem: Every newly valid detour now sets `blocked_ticks` to 0, even when the wait has not run out. Suppose blockers are moving, so a detour is valid one tick and fails the check the next (`clear`, then `waiting` adds 1). The count then just alternates between 0 and 1 and never reaches `wait_ticks`, so the `Fallback::TurnBack` resident never turns back. Before this change the count kept growing across these attempts.
  Fix: Reset only when the wait has already run out, e.g. `if npc.blocked_ticks >= tuning.wait_ticks { npc.blocked_ticks = 0; }`. That restores the bound for TurnBack and while the wait is still running, and still passes the new recovery test.

FINDING R1-F2 NON-BLOCKING crates/oxel-nav/src/npc.rs:403
  Basis: SPEC 5.14 (line 547) still says a point she cannot reach "is abandoned once the timeout is reached; after the game-set timeout it keeps waiting".
  Problem: With `Fallback::Wait`, a detour that is valid but can't be reached is now dropped at the timeout and picked again with a fresh count on the next tick. She keeps re-trying the same detour every `wait_ticks`+1 ticks, forever. That no longer matches "keeps waiting", and no test pins either behaviour.
  Fix: Apply R1-F1's narrower reset, or say in SPEC 5.14 that with Wait the detour is retried after each timeout.

FINDING R1-F3 NON-BLOCKING crates/oxel-core/src/interior.rs:140
  Basis: Not reproduced, since no room has overlapping doorways. It still goes against the doc comment's "so it never jumps where it can be seen".
  Problem: Skipping a door only when its openness is exactly `0.0` turns a smooth change into a jump in time. While the first doorway's door closes, the weight eases toward the box's value, then jumps to the open doorway's value on the tick `open` reaches 0. SPEC placement is also awkward: both new sentences come before each section's opening paragraph, so 5.22 mentions "doorway bands" before it describes them, and the 5.14 sentence sits apart from the avoidance paragraph at line 547.
  Fix: Blend the next doorway's value in by `(1 - open)` instead of a hard cutoff, or note the limitation. Move each SPEC sentence into the paragraph about the same behaviour (5.22's band description, 5.14's avoidance paragraph).

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-core interior
cargo test -p oxel-nav
cargo test -p oxel-demo --test headless village
```
Look for passing overlapping doorway continuity, expired wait recovery, and village golden/save/dump checks (including exact tick 129 occupancy across two processes).

## Handoff

Closed doors are skipped when selecting overlapping doorway bands; newly valid detours reset their wait budget. SPEC 5.22 and 5.14 describe these behaviours. No assets, goldens, versions or dependencies changed.

Regression evidence: before the fixes, the overlapping band test failed at x=1.41 with weight 0 instead of the independently calculated smoothstep band; the recovery test failed at the first newly available detour after 600 blocked steering ticks. With the detour fix the recovery test passes and the resident reaches its goal. Existing single-door and avoidance tests remain in the required verification suite.
