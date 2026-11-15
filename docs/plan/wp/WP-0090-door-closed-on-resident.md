---
id: WP-0090
title: Keep a resident moving when a door closes on her
milestone: M4
lane: life
status: done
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
- [x] Failing tests for each finding first (door closed mid-approach and mid-crossing; approach point off the mesh; held leaf with `Wait`; close-behind timeout).
- [x] Fixes.
- [x] SPEC and Handoff.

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
- 2026-11-14 15:39 [runner] round 1 started for builder code
- 2026-11-14 15:41 [builder gpt-sol-medium] Added interrupted crossing and held leaf regression matrix with exact saved continuation; baseline test compiling after shared build lock. Existing merged code already stores projected approach endpoints.
- 2026-11-14 15:43 [builder gpt-sol-medium] Regression matrix established baseline failure; projected arrival was already fixed by WP-0087 and is now pinned
- 2026-11-14 15:43 [builder gpt-sol-medium] Interrupted crossing and close timeout fixes pass ten saved-continuation scenarios
- 2026-11-14 15:43 [builder gpt-sol-medium] SPEC and Handoff updated with measured failures and scope; starting required verification
- 2026-11-14 15:45 [builder gpt-sol-medium] Required WPO verify passed and set review; running full make test separately because scoped verification omitted it
- 2026-11-14 16:16 [builder gpt-sol-medium] Full make test passed with exit 0: workspace all-target tests and doctests, unchanged demo resident pins, resident and door goldens, save continuations, all render integration and crawl checks. WPO verify previously passed and set review. git diff --check passed.
- 2026-11-14 16:16 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 16:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 16:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 16:21 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 16:21 [runner] review 1 requested changes: R1-F1
- 2026-11-14 16:21 [runner] round 2 started for builder code
- 2026-11-14 16:23 [builder gpt-sol-medium] R1-F1 fixed: close-behind blocker now precedes hold point; both fallbacks assert timeout and Open leaf with successful destination. Focused regression passed; starting required verification.
- 2026-11-14 16:24 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 16:24 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 16:24 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 16:26 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 16:26 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-14 16:21)
I left the worktree untouched. To test, I ran the WP's test in a scratch copy of the tree with a probe in it, once against the pre-fix `npc.rs` from b0b46b5 and once against the fixed one. I've since deleted that copy.

**Per-scenario results**

| Scenario | Before the fix | After the fix |
|---|---|---|
| 0: closed before entry | fails (Wait stuck at z 15.95) | passes |
| 1: closed in the doorway | fails (Wait stuck at z 14.51) | passes |
| 2: held leaf | passes | passes |
| 3: close-behind timeout | passes | passes |
| 4: approach off the mesh | passes | passes |
| My probe: `auto_close = Some(20)` | fails (Wait stuck at z 15.44) | passes |

Scenario 3 passes before the fix because it never reaches the timeout, which is finding R1-F1 below.

**Checked with nothing found**
- **Door logic:** the before-swing branch (back to the approach and opening wait) and the in-swing branch (keep walking to the exit, reopen only if Closed or Closing, never reverse Opening) match the SPEC 5.14 and 5.22 wording.
- **Destination:** the close-behind early return keeps it for both fallbacks.
- **Off-mesh approach:** R1-F5 really was already fixed in WP-0087; both discovery and replanning store the final projected waypoint.
- **Wait count carry-over:** I suspected `blocked_ticks` from the approach wait would shorten the close-behind wait. It doesn't: ordinary walking resets the count to 0 (`npc.rs:874`). My probe measured at most 30 during close-behind holds.
- **Determinism:** no HashMap, wall-clock time or std float functions were added.
- **Unchanged files:** demo pins, goldens and dumps are untouched, and the Try it command exists and runs the test.

FINDING R1-F1 BLOCKING crates/oxel-nav/src/door.rs:277
  Basis: Acceptance criterion 3, "Held-leaf with `Fallback::Wait` and the close-behind timeout are tested; the close-behind timeout behaviour is stated in SPEC." Reproduced as follows. I copied the tree to a scratch directory and added an `eprintln!` in the timeout branch (`npc.rs:333`) and in the close-behind hold. I then ran `cargo test -p oxel-nav --lib interrupted_door_sequences -- --nocapture` on the WP's code. The timeout branch fired 0 times. All 620 close-behind hold ticks had `nblockers=0`, and the highest `blocked_ticks` during a hold was 30.
  Problem: Scenario 3 adds its blocker only when `walker.body.feet.z < 12.0`. While she holds to close the door she stands still at z 12.21, so the blocker never appears. She closes the unoccupied door and walks on, so the new timeout code (`npc.rs:333-339`) never runs. That is why scenario 3 also passes on the pre-fix code. I changed the threshold to `< 12.5` in the scratch copy. The timeout then fired at (10.0, 0.0098, 12.213) and both fallbacks passed. On the pre-fix code the same scenario failed: Wait stayed at z 12.21 and TurnBack went back out to z 17.91. The production code is correct; only the test misses it. The Handoff's line "Matrix covers ... occupied close-behind timeout with both fallbacks" is therefore inaccurate.
  Fix: Add the scenario 3 blocker once she is crossing and past the far-side threshold (for example z < 12.5), not at z < 12.0. Assert the timeout ran: the door is left Open, `door_progress` is None and she reaches INSIDE. Correct the Handoff line.

FINDING R1-F2 NON-BLOCKING crates/oxel-nav/src/door.rs:268
  Basis: Criterion 1 names a door closed "by `auto_close` or another actor". The matrix only toggles the door, which covers another actor. auto_close reaches the same Closing state through `Door::step`, and my scratch scenario (`door.auto_close = Some(20)`) failed before the fix and passed after. So the behaviour holds, but no test pins it.
  Fix: Add an auto_close scenario to the matrix, for example `door.auto_close = Some(20)` with interruption detected when the state becomes Closing.

FINDING R1-F3 NON-BLOCKING crates/oxel-nav/src/door.rs:229
  Basis: Test coverage. Every interrupted sequence runs from OUTSIDE to INSIDE, where the leaf swings away from her on the approach side. The reverse crossing, where the leaf swings into her approach side, takes different geometry through the in-swing and before-swing branches.
  Fix: Run the matrix in both directions, as `resident_door_case` does.

FINDING R1-F4 NON-BLOCKING crates/oxel-nav/src/door.rs:296
  Basis: The save check runs the expected and actual steps against the same `physics`. Physics is never rebuilt from the saved `Door` as `load` does, so the check proves the NPC state continues exactly, but not a full save and load mid-sequence.
  Fix: Optionally rebuild a fresh `Physics` with `set_door` from the saved door for the expected branch.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-14 16:26)
Review 2 of WP-0090 passes: R1-F1 is resolved and I found no new blocking issues.

I ran `cargo test -p oxel-nav --lib interrupted_door_sequences`, which passed (1 test, 5.94s). `cargo clippy -p oxel-nav --all-targets --locked -- -D warnings` gave no warnings, and `cargo fmt --all -- --check` and `git diff --check` were both clean. I didn't rebuild the pre-fix code; review 1 already measured that.

RULING R1-F1 RESOLVED: Scenario 3 now adds its blocker below z 12.5 (`crates/oxel-nav/src/door.rs:334`), before she holds at z 12.21, so the blocker is in place while she waits to close the door. The new `closing_timed_out` flag is set only on the tick where she was crossing with her wait budget spent (`blocked_ticks + 1 >= wait_ticks`) and her door progress is then dropped. On that tick the test checks the door is `Open` and that she asked for no door action (`door.rs:394-398`). After the run it checks, for both fallbacks, that the timeout happened, the door is still `Open`, she is within 0.2 m of INSIDE and has no door progress (`door.rs:410-413`, `422-427`). The test passes, so the timeout code (`npc.rs:333-339`) runs with both `Wait` and `TurnBack`. Before the fix it could not pass: with `Wait` she never drops her door progress, so the flag stays false. With `TurnBack`, review 1 measured her back out at z 17.91, which fails the INSIDE check. The corrected Handoff matches what the test now checks.

Checked with nothing found:
- **Round 2 test changes:** the blocker stays at (10.5, 0, 13.5) for the rest of the run, so `step_door` keeps the leaf open and the final `Open` check holds for a real reason. Her wait budget is read before the step, so it can't be true by accident.
- **Early return:** on the timeout tick she isn't moved and her animation doesn't advance, the same as the existing early return at `npc.rs:256`.
- **Try it:** the command exists and runs the test.
- **Determinism:** the round 2 changes are test-only and add no banned APIs.

The non-blocking findings R1-F2 to R1-F4 from review 1 stay as they were; I didn't raise them again.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-nav interrupted_door_sequences -- --nocapture
```
Expect all ten sequences (five scenarios with both fallbacks) to pass, including exact serialized continuation at every tick.

## Handoff

Round 2 corrects R1-F1: the close-behind blocker now appears below z=12.5, before the resident holds at z=12.21. The original scenario never exercised its claimed timeout coverage. The test now observes crossing progress being dropped after the full waiting budget, asserts no closing action and an Open door at that transition, and requires the door to remain Open while the resident reaches INSIDE with no door progress, for both fallbacks. The review measured this corrected trigger failing against pre-fix code (Wait held at z=12.21; TurnBack returned to z=17.91). The earlier matrix coverage statement below applies to this corrected fixture. Non-blocking suggestions R1-F2 through R1-F4 remain outside this focused test correction.

Implemented interrupted-crossing recovery and bounded close-behind housekeeping. Before swing entry, a closing leaf invalidates the crossing route and resumes the saved safe approach/opening operation. Inside the swing, the existing exit route continues under physics capsule collision; only this door is omitted from the follower plane barrier. A permitted resident also reopens Closed/Closing here: the first implementation that merely continued walking stalled against the closing physical leaf at (10.3701981, 0.02, 13.2862539). Opening is never reversed. Close-behind timeout drops closing for both fallbacks and retains the destination, because traversal already succeeded and returning through the occupied doorway would undo it.

Regression-first evidence: unchanged implementation failed the new matrix in scenario 0 with Wait, remaining at (10, 0.0039, 15.9466667) after 1800 ticks. After fixes, `cargo test -p oxel-nav interrupted_door_sequences -- --nocapture` passed (1 test, ten sequences, 16.23 seconds). Matrix covers external closing before entry and at the doorway, held opening with Wait/TurnBack, occupied close-behind timeout with both fallbacks, and an off-mesh saved approach replanned to its projected endpoint. Each tick compares serialized NPC/walker/animation/RNG/results after load against uninterrupted continuation. Walker render-view cache is intentionally excluded by its serialization contract. Initial fixture assumed discovery at tick 1; corrected to tick 2 after slot initialization.

R1-F5 was already fixed in merged WP-0087: discovery and resumption both assign the final projected waypoint to progress.approach. Its new off-mesh regression passes without an additional production fix; claiming a pre-fix failure for that behavior would be inaccurate. No demo pins, dumps, assets or goldens changed or regenerated: their inputs are unchanged. SPEC 5.14 and 5.22 describe interrupted crossing and close-behind timeout. No version change, commit, or reviewer launched under WPO rules. Full verification results follow in the progress log.
