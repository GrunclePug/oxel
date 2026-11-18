---
id: WP-0123
title: Scale remainder and past-endpoint turn pairs to their arc
milestone: M4
lane: bodies
status: done
depends_on: [WP-0122]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A stepping turn's time is proportional to the angle it still has to turn, wherever the aim changes. Remainder pairs and same-direction aims past a pair's end take time in proportion to their arc, so time no longer jumps around a pair boundary.

## Context
- From WP-0122's review 3 (R3-F1, 2026-11-18, `crates/oxel-physics/src/walker.rs` around 438). Read WP-0122's Review and Handoff and SPEC "Turning in place" first.
- **Today:** WP-0122 arc-scales retargets inside a pair, with a floor of `MIN_RETARGET_TICKS`. But same-direction aims at or past the pair's endpoint, and the remainder pairs after a capped retarget, use the full captured duration. So at 60 ticks per quarter:
  - a 130-degree turn re-aimed to 131 degrees takes 61, 60 or 119 ticks, depending on the tick;
  - a 130-degree turn re-aimed to 0 degrees takes 59, 60 or 120 ticks, and just after the boundary a 0.67-degree remainder costs a full 60-tick pair.
- **Decided (coordinator, 2026-11-18, under the owner's standing rule):**
  - Make every pair's duration proportional to the arc it covers: a quarter turn takes `turn_ticks`, and less takes less, with the existing floor. This applies to remainder pairs and to chained pairs created by same-direction aims past the endpoint.
  - Change SPEC's chaining rule to match.
  - Full quarter-turn pairs keep `turn_ticks` exactly, so the demo's default turns and their pinned dumps should be unchanged. Check them; if a final remainder pair in the demo's turning script shortens, name the changed dumps and update the pinned hashes in `games/demo/tests/headless.rs` with the reason.
- **Also fix:** WP-0120 review R1-F2, the `as` cast at `walker.rs` around 200 (`(... ).round() as u32`). Use a checked conversion, or an `#[expect]` with a reason, per the Rust conventions.
- **Unchanged:** WP-0120's, WP-0121's and WP-0122's guarantees: planted feet, easing, no pops, ending at the newest aim, `Walker::is_turning()` semantics and same-tick order independence.

## Deliverables
- Arc-proportional timing for every pair, SPEC chaining text, the checked cast, and tests.

## Steps
- [x] Arc-scale remainder pairs and past-endpoint chained pairs with the existing floor, and replace the `as` cast.
- [x] Test the R3-F1 examples before, at and after the boundary at 10, 15 and 60 ticks per quarter: total ticks are monotonic in the requested angle, with no jump at the boundary, and each turn ends exactly at the aim.
- [x] Update SPEC "Turning in place"; check or update the pinned turn hashes with a reason; run format, lint and workspace tests.

## Acceptance criteria
1. At 60 ticks per quarter, 130→131 degrees and 130→0 degrees take the same number of ticks (within the floor) whichever tick the aim changes on, and a 0.67-degree remainder takes about the floor, not a full pair (tests).
2. Full quarter-turn pairs still take exactly `turn_ticks`. The walker ends exactly at the aim, with no heading or foot pop (tests).
3. The `as` cast is replaced or justified. Pinned turn dumps are unchanged, or any change is named and explained.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Turning while walking; new animations.

## Progress log
- 2026-11-18 09:22 [runner] round 1 started for builder code-hard
- 2026-11-18 09:24 [builder gpt-sol-high] Read the prior review and prepared the boundary measurement and SPEC update; recording the baseline before editing turn logic.
- 2026-11-18 09:25 [builder gpt-sol-high] Captured the old timings at 10, 15 and 60 ticks. All pairs now share the arc-scaled constructor and retain the captured rate. Measuring the new boundary timings and checking existing fixtures.
- 2026-11-18 09:28 [builder gpt-sol-high] Pinned the boundary timings and exact aims in both directions at 10, 15 and 60 ticks. All 18 focused tests, 56 posed cases and the pinned demo replay passed. Capturing the four-tick reversal remainder on lavapipe.
- 2026-11-18 09:30 [builder gpt-sol-high] SPEC and README now describe arc-scaled chaining. All 11 pinned dumps match, the captured reversal reaches zero on its fourth remainder tick, and make build exited 0. Running the WPO format, lint, workspace test and ownership checks.
- 2026-11-18 09:31 [builder gpt-sol-high] WPO verify passed format, lint and scoped Clippy and set review. The verifier did not report make test, so running the required workspace tests directly.
- 2026-11-18 09:42 [builder gpt-sol-high] Workspace grounding passed all 19 enabled tests. Grounding LOD then failed on a stale 120-tick fixture for a 130-degree turn that now finishes at 87 ticks. Updating the fixture and checking the rest of the workspace.
- 2026-11-18 09:43 [builder gpt-sol-high] The updated slope LOD test passed all 36 cases. Rechecking the formatter, lint and ownership after the fixture update, then rerunning make test.
- 2026-11-18 09:56 [builder gpt-sol-high] The workspace rerun passed the grounding suites and all four grounding LOD tests. The headless integration tests are now running.
- 2026-11-18 10:18 [builder gpt-sol-high] Final make test exited 0 for all enabled workspace targets and doctests. The pinned replay, release build, make lint and formatting all passed. The handoff records the measured timings and slope fixture update.
- 2026-11-18 10:19 [runner] builder session ran on gpt-sol-high
- 2026-11-18 10:19 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 10:19 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 10:23 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 10:23 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-18 10:23)
RULING: the findings ledger has no open findings, so there is nothing to rule on.

FINDING R1-F1 NON-BLOCKING crates/oxel-physics/src/walker.rs:1178
  Basis: This changes how default turns over 90 degrees feel, and the WP's Context says "Unchanged: ... easing". On the default 60-tick path, the 90-degree first pair turns linearly at 1.5 degrees per tick. The remainder pair after it now uses its own timing (`quarter_turn_ticks` is Some), so it starts its eased curve from rest. For a 130-degree turn the remainder is 40 degrees over 27 ticks. The first tick moves 40·smoothstep(1/27) ≈ 0.16 degrees, and the peak reaches 1.5·40/27 ≈ 2.2 degrees per tick. Before this change the remainder was linear at 0.67 degrees per tick. So the body slows almost to a stop at the pair boundary, then turns faster than the quarter-turn rate. Heading and feet stay continuous, so this is not a pop, and the posed and LOD tests pass. But it is a visible hitch in a default 130- or 170-degree turn. The Handoff's 0.16-degree leftover after the boundary reversal comes from this same slow start.
  Problem: Same-direction chained pairs created in `finish()` don't carry the previous pair's heading speed, although same-direction retargets do (`heading_tangent` in `retarget`).
  Fix: Seed `next.heading_tangent` from `facing - completed.heading_at(completed.duration - 1)` when a chained pair continues in the same direction, the way `retarget` does. Alternatively, add a test that bounds the per-tick heading-speed change across a default chained boundary.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:447
  Basis: This is the remaining gap against the Goal ("time no longer jumps around a pair boundary"). At 60 ticks, re-aiming from 130 to 0 degrees leaves 59, 60 and 64 ticks when the aim changes before, at and after the boundary. The arc-proportional times are about 59, 60 and 60. The reversal after the boundary covers 90.16 degrees. It is clamped to a 90-degree pair, and the leftover 0.16 degrees then pays the full 4-tick floor. This meets criterion 1 ("within the floor"), so it does not block.
  Problem: A reversal that is only slightly over a quarter turn always pays one extra floor pair.
  Fix: Optional. Let a final remainder below `TURN_AIM_DEADBAND` fold into the preceding pair, or accept and document the 4-tick cost as the builder did.

I found nothing else. These are the checks I made:
- **Correctness:** Every `TurnState::new` caller keeps the rule "`quarter_turn_ticks` is None, so `duration` is the quarter rate": `request_turn` at :418, the boundary restart at :447, `retarget` at :210 and the chain in `finish` at :1180. That also holds for the rounding case (for example 89.6 degrees rounds to 60 ticks) and for the floor capped at quarter ticks below 4. `anchored()`, the lift scaling and old saves all stay consistent with it.
- **The cast:** `#[expect]` names the reason, the value is bounded because the angle is clamped, and `make lint` passes, so the expectation is fulfilled.
- **SPEC, README and doc comments:** they match the code: the floor capped at `turn_ticks`, arc-scaled lift on shortened pairs, the default-duration pairs that rounding produces, and same-direction aims past the endpoint chaining an arc-scaled pair.
- **Handoff table:** its "After change" columns match the unit-test rows exactly. I did not check the "Before change" columns.
- **Determinism:** `.round()` is not a transcendental function, and no hash containers or clock reads were added.

Commands I ran, all passing:
- `cargo test -p oxel-physics --lib turn`: 18 passed.
- `cargo test -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture`: passed. New 130-degree cases peak at 5.841 mm planted drift and 0.098274 m/tick motion, matching the Handoff.
- `cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes`: passed, so all 11 pinned hashes are unchanged.
- `cargo test -p oxel-demo --test grounding_lod slope_turns`: passed.
- `make lint`: clean.

Acceptance criteria:
1. 130 to 131 degrees takes 87, 87 and 91 ticks in total, a spread of 4, which is the floor. 130 to 0 degrees leaves 59, 60 and 64 ticks. The leftover after the boundary costs 4 ticks, not 60.
2. The tests assert that full quarter pairs take exactly `turn_ticks` and that the turn ends exactly at the aim, which the posed and LOD pop checks confirm.
3. The cast is justified and the pinned hashes are unchanged.
4. `make lint` passes here. I did not re-run the full `make test`; the builder reports exit 0.

All three Try-it commands exist and show the work.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-physics --lib turn
cargo test -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture
cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes
```

The unit tests check exact finish ticks and headings on both sides of a pair boundary. The posed cases print planted-foot drift, sole error, and per-tick bone motion on flat ground and a 20-degree slope. The fresh-process replay checks the pinned turn dumps and compares the rendered frames byte for byte.

## Handoff

Initial pairs, retargets, and chained pairs use the same arc-proportional round-to-nearest calculation. The positive quarter-turn setting caps the four-tick floor, so settings below four still take exactly their configured time for a full quarter turn. Shortened pairs remember the captured rate for subsequent aims and seed their eased contacts from the last published contacts. They scale extra lift by their arc to keep tiny remainders from taking a full-height step. The cast has a Clippy expectation justified by the bounded rounded count.

The table records ticks remaining before, at, and after the pair boundary.

| Ticks per quarter | Re-aim from 130° to | Before change | After change |
| ---: | ---: | ---: | ---: |
| 10 | 91° | 11 / 10 / 4 | 5 / 4 / 4 |
| 10 | 131° | 11 / 10 / 19 | 6 / 5 / 7 |
| 10 | 0° | 10 / 10 / 20 | 10 / 10 / 14 |
| 15 | 91° | 16 / 15 / 4 | 5 / 4 / 4 |
| 15 | 131° | 16 / 15 / 29 | 8 / 7 / 10 |
| 15 | 0° | 15 / 15 / 30 | 15 / 15 / 19 |
| 60 | 91° | 61 / 60 / 4 | 5 / 4 / 4 |
| 60 | 131° | 61 / 60 / 119 | 28 / 27 / 30 |
| 60 | 0° | 59 / 60 / 120 | 59 / 60 / 64 |

The 60-tick reversal just after the boundary now has about 0.16° left after its return quarter turn, because the shortened 40° pair eases its heading. That final remainder takes four ticks. Re-aims past the active pair keep that pair and may incur the floor on an additional pair.

All 18 focused physics tests and 56 posed cases passed. The ten new posed cases reached the exact aim, with peak planted drift of 5.841 mm and peak bone motion of 98.274 mm per tick. The default lavapipe replay matched all 11 pinned hashes and reproduced all five PNGs in fresh processes.

The first workspace run exposed an old 120-tick expectation for ±130° turns in the slope grounding LOD test. The test now pins 87 ticks and follows each pair's actual swing split. It passed for all three body sizes, both after walking and from rest.

A separate lavapipe capture replayed the 130° to 0° re-aim after the boundary. The full return pair ended at 0.002798 radians on sample 181, and the four-tick remainder reached exactly 0.0 radians on sample 185. The rendered near-final frames showed no visible jump.

`make build`, `make lint`, and the final `make test` exited 0. The workspace run passed all enabled targets and doctests. WPO verification also passed its format, scoped Clippy, and ownership checks.
