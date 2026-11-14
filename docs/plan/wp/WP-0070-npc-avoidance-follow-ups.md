---
id: WP-0070
title: Stop residents backing up and looping on detours
milestone: M4
lane: life
status: done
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
- [x] First detour point when the blocker is beside her; test.
- [x] Detour cap or stalled ticks; test.
- [x] SPEC 5.14 sentence.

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
- 2026-11-13 00:18 [runner] round 1 started for builder code
- 2026-11-13 00:24 [builder claude-opus-low] First detour point moved forward, stalled detour ticks count as blocked, SPEC 5.14 sentences, two tests; running verify
- 2026-11-13 00:24 [builder claude-opus-low] steps 2 and 3 done
- 2026-11-13 00:24 [builder claude-opus-low] spec done
- 2026-11-13 00:41 [runner] builder session ran on claude-opus-low
- 2026-11-13 00:41 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 00:41 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-13 00:45 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-13 00:45 [runner] verified and review passed; done

## Review
### Review 1, round 1 (gpt-sol-xhigh for review, 2026-11-13 00:45)
FINDING R1-F1 NON-BLOCKING crates/oxel-nav/src/npc.rs:401  
  Basis: Timeout recovery with the default `Fallback::Wait` is untested; this scenario was not reproduced on game data.  
  Problem: Once `blocked_ticks` reaches `wait_ticks`, newly valid detours are immediately discarded using the expired counter. If an obstruction shifts enough to permit a detour while still blocking the direct route, the resident remains stationary.  
  Fix: Add a recovery test and allow a newly valid detour to retry after timeout.

No other findings in side-brush handling, clearance wording, or determinism. The “Try it” command passed all 11 tests with the documented measurements. Navigation tests: 21 passed, 1 ignored. Demo NPC tests: 10 passed, including the existing positions, render golden, and exact save continuation. No files edited.

VERDICT: PASS

## Try it
```
cargo test -p oxel-nav npc::tests -- --nocapture
```
Look for `side brush backwards 0.0000 m` (0.6139 m before this WP) and `abandoned at Some(195), gap 0.0741 m` (never abandoned before).

## Handoff
- First detour point: when it lies behind her along her heading it is moved forward, level with her, so she steps sideways first (`crates/oxel-nav/src/npc.rs`, `steer`). Dropping the point instead left no valid detour in the side case, so moving it was chosen.
- Endless detour: after each step, a tick whose progress toward the current detour point is under `DETOUR_PROGRESS` (2 mm) increments `blocked_ticks`, otherwise resets it; steering no longer resets it on detour ticks. Once `blocked_ticks >= wait_ticks` the detour is abandoned and `waiting` applies the timeout or fallback. Stated limit: `wait_ticks` stalled ticks.
- Tests: `side_brush_goes_round_without_backing_up` (player 0.5 m away, 70 degrees off heading; asserts at most 0.05 m backwards and arrival; measured 0.0000 m, unchanged code 0.6139 m) and `unreachable_detour_point_is_abandoned` (a head-height beam that local_clear sphere sweeps miss keeps her 0.074 m from the point; TurnBack with wait_ticks 60; abandoned at tick 195 with the destination set to the origin; unchanged code never abandons). Both fail with their fix disabled.
- SPEC 5.14: added the required clearance-exception sentence, plus one sentence each on the moved first point and on stalled detour ticks counting as blocked (they describe this WP's behaviour).
- Existing oxel-nav npc tests pass unchanged; demo dumps and goldens are checked by the Verify run, none changed by name.
