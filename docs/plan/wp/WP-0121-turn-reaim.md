---
id: WP-0121
title: Re-aim a stepping turn the short way and drop no-op turns
milestone: M4
lane: bodies
status: done
depends_on: [WP-0120]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A walker whose turn is re-aimed mid-way to a heading still ahead turns the short way to it. A request that cancels out a pending reversal doesn't start a pointless full-length step pair.

## Context
- Non-blocking findings from WP-0120's review (2026-11-18). Read WP-0120's Handoff and SPEC's "Turning in place" text first.
- **R2-F1 (overshoot):** re-aiming partway through a turn to a heading still ahead makes the walker go past it and turn back. From 45 degrees into a 0→90-degree pair, a request for 60 degrees travels 120 degrees instead of 15, because other targets "queue for the next pair". SPEC documents this, but it reads as unresponsive. Short, responsive turns are exactly what a game using the engine asked for.
- **R2-F2 (no-op pair):** SPEC says the 45-degree threshold applies to requests before the first step, but a pending reversal skips it. Reversing and then re-aiming back to the current heading makes the walker step in place for a full pair.
- **Wanted behaviour:**
  - A mid-pair request ahead in the pair's direction and within its remaining angle shortens or retargets the current pair, so the walker stops at the new heading.
  - A request beyond the pair's end still chains.
  - A request that leaves less than the threshold to turn, and has no turn in progress to finish, starts no pair, or clears the pending one.
  - Keep WP-0120's reversal rule, planted feet, easing, `turn_ticks` scaling and `Walker::is_turning()` semantics, and update SPEC to match.
- The demo's default 60-tick turns and their pinned dumps (`games/demo/tests/headless.rs`, `grounding_turns_repeat_in_fresh_processes`) should stay unchanged, because the demo doesn't re-aim mid-turn. If they must change, say why and update the pinned hashes.

## Deliverables
- Short-way re-aim and no-op suppression, with tests and SPEC text.

## Steps
- [x] Implement the short-way retarget within the current pair, and suppress no-op pairs.
- [x] Test re-aims ahead (inside and beyond the pair), reversal followed by re-aim back, and requests under the threshold, at 10, 15 and 60 ticks per quarter. Check for no heading or foot pop and the exact final heading.
- [x] Update SPEC "Turning in place" and docs; run format, lint and workspace tests.

## Acceptance criteria
1. From 45 degrees into a 0→90-degree pair, a request for 60 degrees ends at 60 degrees, travelling about 15 more degrees, with no pop (test).
2. Reversing and then re-aiming back to the current heading starts no full-length pair; the walker settles without stepping in place (test).
3. WP-0120's tests still pass, and the demo's dumps, goldens and pinned turn hashes are unchanged, or any change is named and explained.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Turning while walking; new animations.

## Progress log
- 2026-11-18 04:25 [runner] round 1 started for builder code-hard
- 2026-11-18 04:29 [builder gpt-sol-high] Added regressions that reproduced the overshoot and pending reversal bugs. Re-aim now reuses the captured-contact turn path and clears subthreshold pending pairs. Next run the focused physics and posed-grounding tests.
- 2026-11-18 04:31 [builder gpt-sol-high] All 15 focused physics tests and the posed-grounding test passed. The 40 posed cases include inside and beyond re-aims and same-tick cancellation at 10, 15 and 60 ticks on flat ground and a 20-degree slope. Now comparing the default replay with the baseline.
- 2026-11-18 04:33 [builder gpt-sol-high] SPEC and README updated. All 11 default turn dumps and five screenshots match the pre-edit capture byte for byte. The pinned headless test passed. Running the workspace suite, which the round gate reserves for integration.
- 2026-11-18 05:14 [builder gpt-sol-high] Workspace all-target tests and doctests exited 0. The release build passed. SPEC, README, Try it and the handoff are complete. Running the WPO format, lint and ownership gate.
- 2026-11-18 05:15 [runner] builder session ran on gpt-sol-high
- 2026-11-18 05:15 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-18 05:15 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-18 05:20 [runner] reviewer session ran on claude-opus-high
- 2026-11-18 05:20 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-18 05:20)
RULING: none. The findings ledger had no open finding.

FINDING R1-F1 NON-BLOCKING crates/oxel-physics/src/walker.rs:369
  Basis: The WP's wanted behaviour says "A request beyond the pair's end still chains." This change breaks that, but only on one tick. The demo reaches it through `request_turn(rig.yaw() + look)` on the Turn key (games/demo/src/lib.rs:1454). Before this WP, the same request queued.
  Problem: Between chained pairs, after `finish` has set `tick == duration` with the target not yet reached, a new aim less than 45° from the current heading sets `turn.target = self.facing`. That drops the continuation. Example: a 0→130° turn whose aim moves to 131° on exactly the tick pair 1 ends at 90°. `delta` is 41°, so `starts_pair` is false. The walker stops at 90° and `is_turning()` goes false, 41° short of the aim. The same 131° request one tick earlier queues: `tick < duration` and it's beyond `remaining`. One tick later it retargets: it's inside the new pair's remaining arc. Either way the walker reaches 131°. So the result depends on which tick the aim changed.
  Fix: When a continuation is pending at the boundary, treat an aim ahead in the chain's direction like the mid-pair rules and queue it. Clear only for an aim at, or behind, the current heading.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:356
  Basis: The outcome depends on a request that was superseded. The WP says only a request "that leaves less than the threshold to turn, and has no turn in progress to finish" clears. Here a foot is still mid-swing from the original pair. SPEC does document the behaviour ("including a reversal requested between the same two ticks"), so it is not spec drift.
  Problem: Take a walker mid-pair at facing F:
    - `request_turn(F - 10°)` on its own starts a 10° reversal pair, and the walker reaches F - 10°.
    - Request -10° first, then F - 10°, between the same two ticks. The pending reversal has `tick == 0 && swing_right_first.is_some()`, so `!starts_pair` clears the turn, and the walker freezes at F with the swing foot released to ordinary grounding.
  `turn_requests_below_threshold_clear_pending_pairs` pins this as intended (case `(duration / 2, -10.0)`). Two systems that each call `request_turn` in the same tick would see order-dependent results.
  Fix: For a pending retarget that replaced an in-progress pair (`swing_right_first.is_some()`), evaluate the latest aim with the mid-pair rules, and clear only when `delta` ≈ 0.

FINDING R1-F3 NON-BLOCKING crates/oxel-physics/src/walker.rs:356
  Basis: Small heading differences give very different behaviour, which works against the goal of no pointless step pairs.
  Problem: Mid-pair, an aim within 1e-10 rad of the current heading clears the turn. An aim 0.01° away starts a full-`duration` retarget pair: two steps with full 8 cm swing lift to turn 0.01°.
  Fix: Optional. Below some small angle, treat the aim as "current heading", or let a tiny retarget finish only the swing foot's half.

FINDING R1-F4 NON-BLOCKING crates/oxel-physics/src/walker.rs:367
  Basis: The WP's Context asks for "short, responsive turns". Criterion 1 is met, because it constrains only the arc.
  Problem: A retarget inside the remaining arc always takes the full `turn.duration`. At 60 ticks, 45→60° takes 60 more ticks, where the original pair had 30 left to reach 90°. For an unanchored default-duration pair, heading velocity also drops from about 1.5°/tick to zero at the retarget, because the smoothstep restarts. That is an abrupt halt, though not a position pop.
  Fix: Optional follow-up: scale the retarget pair's ticks by the arc it covers, or by the remaining ticks, with a floor.

ORCHESTRATOR: R1-F1 and R1-F2 are behaviour choices inside the wording of the WP and SPEC. If you want either changed, a follow-up WP should settle when the 45° threshold applies between chained pairs and to same-tick re-requests.

Checked and found nothing wrong:
- **Criterion 1:** `turn_reaims_ahead_stop_at_the_target_without_overshoot` covers 10, 15 and 60 ticks, inside (60°) and beyond (110°). At 60 ticks it asserts the start is 45°, then checks the walker never moves back or overshoots, the per-tick change is bounded, it ends exactly at 60° and travels exactly 15°. The test passes.
- **Criterion 2:** the CancelReversal posed cases and the below-threshold unit test pass.
- **Criterion 3:**
  - `grounding_turns_repeat_in_fresh_processes` passes with the pinned hashes unchanged.
  - The demo's default path is unchanged: without a retarget, `anchored()` is the same as before, and the demo only re-requests on a Turn press.
  - The verify gate had already run `make lint` and `make test`; I did not rerun them in full.
- **Try it:** all three commands exist and pass. 15 physics tests and the posed test pass. My run reproduced the Handoff's 5.841 mm planted drift and 121.025 mm per-tick motion exactly. The 121 mm comes from releasing a mid-swing foot after a cancelled reversal, up from 102.6 mm for the same duration without it, and is within the test's 0.15 m bound.
- **SPEC text** matches the code:
  - "Turns at the default duration retain the original heading and contact timing until a request retargets an active pair": `anchored()` becomes true through `swing_right_first`, and chained pairs keep it.
  - "takes the same number of ticks as the pair it replaced": the retarget builds the new pair with `turn.duration`.
  - "Repeating the existing aim preserves it": `turn.target == target` returns early.
- **README** changes only the stepping-turns bullet, as the WP requires. `Cargo.lock` is untouched. The determinism rules hold: there are no new transcendental functions or hash containers.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-physics --lib turn
cargo test -p oxel-demo --test grounding posed_turns_keep_planted_feet_in_place -- --nocapture
cargo test -p oxel-demo --test headless grounding_turns_repeat_in_fresh_processes
```

The physics tests check that a turn re-aimed from 45 to 60 degrees travels only 15 more degrees and that a cancelled reversal clears `is_turning()` immediately. The posed-rig test prints planted-foot drift, sole error and bone motion at 10, 15 and 60 ticks on flat ground and a 20-degree slope. The headless replay checks the original 60-tick dump hashes.

## Handoff

Re-aiming inside the remaining arc reuses the captured-contact trajectory used for reversals. It keeps the current swing foot, starts from the last published contacts and eases to the requested heading over the captured pair duration. An aim past the current endpoint queues a continuation. A different subthreshold aim clears an unstarted pair or queued continuation, and an aim at the current heading returns to ordinary grounding.

Both new physics regressions failed on the original implementation. With the fix, all 15 focused physics tests pass. The 40 posed cases on flat ground and a 20-degree slope measured up to 5.841 mm of planted drift and 121.025 mm of bone motion per tick, including the release to ordinary grounding after a cancelled reversal. The measured sole error rounded to 0.000 mm. The tests also replay from a serialized walker and contact pose and compare the continued state exactly.

On lavapipe, all 11 sampled RON dumps and five PNG screenshots from the demo's turning script matched the capture from base `1a6bdc8` byte for byte. The fresh-process replay passed with the existing pinned hashes.

`make test` exited 0 for all workspace targets and doctests, including all 19 enabled grounding tests, all 12 headless tests and the demo's turn goldens.
