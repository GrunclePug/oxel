---
id: WP-0081
title: Let the demo leave a three-choice greeting, point cycle errors at the cycle, and keep melee off allies
milestone: M4
lane: life
status: done
depends_on: [WP-0064, WP-0078]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/story.rs, crates/oxel-asset/tests/**, games/demo/src/ui.rs, games/demo/src/story.rs, games/demo/src/hostiles.rs, games/demo/tests/**, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Three loose ends from the story and fight work: the demo can always leave a conversation, a dialogue cycle error names a node that is in the cycle, and a hostile's melee swing never hurts another hostile.

## Context
- Follows WP-0064 (failable quests, located dialogue errors, the story parsed once) and WP-0078 (the demo fight's retreat, detour and cost), whose reviews passed with these non-blocking findings open. Read their merged code and Handoffs first. SPEC's quest and dialogue section and 5.14 hostile behaviour.
- **WP-0064 R1-F3, Leave is hidden (`games/demo/src/ui.rs:52`).** The guide's greeting now has three available responses, but the demo's presentation and input expose only the first two (K and L), so `Leave` can't be chosen until the quest is accepted or refused. Give the player a way to pick every available response (for example a third key, or listing all of them), and update the on-screen labels and README.
- **WP-0064 R1-F4, cycle errors point outside the cycle (`crates/oxel-asset/src/story.rs:618`).** The "cycle without exit" check reports the first node of `stuck`, every node that can't reach an exit, which includes predecessors outside any cycle: for `greeting → loop → spin → loop` it points at `greeting` and calls it part of the cycle. Find an actual cycle among the stuck nodes and locate the error at its first member; name the cycle's nodes in the message.
- **WP-0078 R2-F1, melee hits allies (`games/demo/src/hostiles.rs`).** WP-0078 filtered other `Hostile` entities out of arrow hits only; a hostile's melee swing can still hit another hostile (in the 50-fighter timing test, fighter 0 ended in Flee from an ally's hit). Apply the same ally filter to melee, and keep the recorded fight's pinned transitions (Alert 82, Chase 142, Attack 284, Flee 290, Home 802) unless the filter changes them, saying why.

## Deliverables
- All available responses selectable in the demo, with labels and README; cycle errors located at a cycle member, with a test; melee filtered like arrows, with a test.

## Steps
- [x] Every available response selectable; labels; README.
- [x] Cycle error at an actual cycle member; test with a predecessor outside the cycle.
- [x] Melee ally filter; test; fight pins checked.

## Acceptance criteria
1. In the demo, `Leave` (and any third available response) can be chosen while all three greeting responses are offered; a scripted test chooses it and the conversation closes with the quest still unstarted.
2. A dialogue `greeting → loop → spin → loop` fails the build with the error located at `loop` or `spin` (its line and column) and both named; the existing located-error tests still pass.
3. A hostile's melee swing that reaches another hostile doesn't damage it (test); the recorded fight's transitions and dumps are unchanged or each change is named.
4. Same seed and inputs give identical dumps. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-demo story
cargo test -p oxel-demo hostile
make lint
make test
```

## Out of scope
- New dialogue, quest or combat features; any game's content.

## Progress log
- 2026-11-13 13:00 [runner] round 1 started for builder code
- 2026-11-13 13:02 [builder gpt-sol-medium] Implemented J for third dialogue response, cycle-member diagnostics and hostile melee ally filtering; regression tests added, focused validation underway
- 2026-11-13 13:02 [builder gpt-sol-medium] Cycle diagnostics and melee regression implemented; focused melee geometry and no-damage test passes; running required verification
- 2026-11-13 13:08 [builder gpt-sol-medium] WPO verify passed asset, story and hostile tests plus workspace formatting and lint; recorded fight pins unchanged; running explicit make test because verify output omitted it
- 2026-11-13 13:25 [builder gpt-sol-medium] Explicit make test passed all workspace targets and doctests, including all ten headless tests and unchanged encounter goldens; all steps complete and verified for review
- 2026-11-13 13:26 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 13:26 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 13:26 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 13:30 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 13:30 [runner] review 1 requested changes: R1-F1
- 2026-11-13 13:30 [runner] round 2 started for builder code
- 2026-11-13 13:31 [builder gpt-sol-medium] Corrected melee regression passes and mutation fails with ally health 90; restored filter and running required verification
- 2026-11-13 13:36 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 13:36 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 13:36 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 13:37 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 13:37 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 13:30)
The review asks for changes. The melee ally filter is correct, but its regression test still passes with the filter turned off. The other two parts of the WP are sound.

**What I checked:**
- **Try it commands:** all three exist and pass: `cycle_location_excludes_its_predecessor`, `hostile_melee_reaches_ally_without_damage` and `story_third_response_leaves_unstarted_and_replays`.
- **Mutation check on the melee test:** on a scratch copy outside the worktree, I turned off only the new melee filter (`|e| false && sim.world.satisfies::<&Hostile>(e)` at `hostiles.rs:222`). `cargo test -p oxel-demo --lib hostile_melee_reaches_ally_without_damage` still passed (`1 passed`). With trace output added, the real swing never hits anyone: by the time it runs, the attacker's facing is `3.141592653589793` and its feet are `(2078, 0, 32)`. The ally stands at `(2078, 0, 31.3)`, behind it. Only the probe, which is called with facing `0.0`, reaches the ally.
- **Cycle check:** correct. An earlier check rejects nodes with no choices and branches to missing nodes. So every stuck node has a successor that is also stuck, and following one edge from each must end in a cycle. The `expect`s therefore can't fire. The error is located at `loop`, line 3 column 2, and names `loop, spin`. That meets criterion 2.
- **Third response:** criterion 1 is met. J only picks the third response when the dialogue was already open, so the press that opens it does not also choose. Selection is skipped when there is no third response. The existing tests that press J, K and L still match the new behaviour. Labels and README are accurate.
- **Determinism:** the filter looks up an entity by key and checks a component, so it stays deterministic. The runner's `make lint` / `make test` results are taken as given.

FINDING R1-F1 BLOCKING games/demo/src/hostiles.rs:276
  Basis: Acceptance criterion 3, "A hostile's melee swing that reaches another hostile doesn't damage it (test)". Reproduced on a scratch copy with only the melee filter disabled: `cargo test -p oxel-demo --lib hostile_melee_reaches_ally_without_damage` gives `test result: ok. 1 passed`. Trace output shows `step` swinging with facing 3.141592653589793 (π) from `(2078,0,32)`, while the ally is at `(2078,0,31.3)`. No hit happens.
  Problem: by the time the swing runs, `step` has turned the attacker to face π, away from the ally. The real swing never reaches the ally, so health stays 100 with or without the filter. The `reached` probe only shows that a swing would hit at facing 0.0. It does not check the swing `step` actually runs, so the test is vacuous.
  Fix: make the real swing in `step` reach the ally. Either put the ally on the side the attacker faces after `step` (+Z), or take the probe's feet and facing from the attacker after each `step`. Then confirm the test fails when the filter is removed.

FINDING R1-F2 NON-BLOCKING games/demo/src/story.rs:98
  Basis: the WP's Goal says "the demo can always leave a conversation".
  Problem: Talk no longer restarts an open conversation. At a node with fewer than three available responses, J now does nothing. At `farewell`, the only choice, Goodbye, needs `HasItem("token", 1)`. If the token were still queued because the pack is full, the conversation would offer no response at all. Before this change, J restarted it, and K then picked Leave. This can't happen in the demo today: the pack has 8 slots and holds at most 5 items.
  Fix: when J finds no third response, have it close or restart the conversation as it used to, or note the limitation.

FINDING R1-F3 NON-BLOCKING games/demo/src/lib.rs:250
  Basis: documentation accuracy.
  Problem: the `Act::Talk` doc comment still says "Open the sample dialogue." It doesn't mention that it now picks the third response while a dialogue is open. The updated `tick` doc comment at `story.rs:79` is also no longer wrapped like the lines around it.
  Fix: update the `Act::Talk` doc comment and rewrap the `tick` comment.

ORCHESTRATOR: SPEC.md:549 says the demo "picks the first or second available response with K/L". It doesn't mention J picking the third response. SPEC.md is outside this WP's owns and needs the user's approval, so a separate change should add it.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-13 13:37)
RULING R1-F1 RESOLVED: The round-2 test now proves the filter works. The ally sits at `origin + (0, 0, 0.7)`, and the probe takes the attacker's real feet and facing after each `step` (`games/demo/src/hostiles.rs:318-327`). I copied the tree to the scratchpad, outside the worktree, and changed only line 222 to `|e| false && sim.world.satisfies::<&Hostile>(e)`. `cargo test -p oxel-demo --lib hostile_melee` then failed at `hostiles.rs:338` with `left: 90 right: 100` (`0 passed; 1 failed`). On the real tree the same test passes (`1 passed`). This matches the builder's report. I deleted the scratch copy afterwards.

What I checked this round:
- **Try it commands:** all three exist and pass on the current tree: `cycle_location_excludes_its_predecessor` (oxel-asset, 1 passed), `hostile_melee_reaches_ally_without_damage` (1 passed) and `story_third_response_leaves_unstarted_and_replays` (1 passed).
- **Changes since round 1:** only the melee test changed. The filter at `hostiles.rs:219-224` and the cycle and dialogue code are the same as in review 1, and its rulings on them still hold (criteria 1 and 2 met).
- **Determinism:** the test only changes test setup, and the filter is the same entity-key lookup as before. I found nothing new.
- **README:** the changes are limited to the J key and the melee ally behaviour this WP adds. Nothing out of scope.
- **New findings:** none. R1-F2 and R1-F3 stay non-blocking as raised in review 1. I don't raise them again.

VERDICT: PASS

## Try it

```sh
make run
```

Press J to open the guide greeting. K accepts, L refuses, and J selects Leave. Leaving closes the dialogue without starting the quest.

```sh
cargo test -p oxel-asset cycle_location_excludes_its_predecessor
cargo test -p oxel-demo hostile_melee_reaches_ally_without_damage
cargo test -p oxel-demo story_third_response_leaves_unstarted_and_replays
```

All three regression tests should pass.

## Handoff

Round 2: corrected the melee regression by placing the ally on the +Z side and probing with the actual attacker feet and facing after each encounter step. The focused test passes with filtering enabled. Temporarily disabling only the melee ally filter makes it fail with ally health 90 instead of 100 (exit 101); the filter was restored before verification. R1-F1 is fixed. R1-F2 remains a hypothetical full-pack limitation outside current demo inputs; R1-F3 and the SPEC wording need paths or approval outside this WP ownership.

J now selects the third available response while dialogue is open; K/L retain their existing response positions. Labels and README describe it. The scripted regression opens then leaves and checks an unstarted quest and identical same-seed dumps. No new input action is needed.

Cycle diagnostics follow deterministic successors among stuck nodes until repetition, then report only the cycle suffix with its first member location. The predecessor regression pins loop at line 3, column 2 and names loop and spin.

Melee ignores Hostile targets. A geometry probe proves that the regression swing reaches the ally; the actual encounter step leaves its health at 100. Existing recorded-fight transition and health pins are retained verbatim (Alert 82, Chase 142, Attack 284, Flee 290, Home 802). Initial focused compilation exposed test borrow/mutability/field errors; corrected before verification. The focused melee regression passed. WPO verification supplies the remaining full validation results. No version bump or commit by this builder.

Final validation: WPO verify passed and set status to review. Explicit make test subsequently passed all workspace targets and documentation tests, including all ten demo headless tests (251.53 seconds), unchanged hostile encounter goldens and fresh-process/save comparisons, terrain, renderer and pixel-stability checks. Recorded fight transition, health and position pins all pass unchanged. No remaining failures.
