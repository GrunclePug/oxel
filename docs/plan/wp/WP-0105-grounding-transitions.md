---
id: WP-0105
title: Ground residents and hostiles, smooth walk start, and guard the correction peak
milestone: M4
lane: bodies
status: done
depends_on: [WP-0057]
builder: code
reviewer: review
owns: [games/demo/src/npc.rs, games/demo/src/hostiles.rs, crates/oxel-nav/src/npc.rs, crates/oxel-physics/src/walker.rs, crates/oxel-physics/tests/**, games/demo/tests/**, games/demo/Makefile, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Residents and hostiles are grounded like the player, a walker's grounding correction doesn't pop at walk start or restart at any body size, every transition path applies the same reference correction, and a numeric guard catches a regression of the walk-start peak.

## Context
- Follows WP-0057 (conventional grounding: per-foot probes, two-bone IK, eased pelvis, swing blend-out, an eight-tick transition blend). Its review 5 passed with these non-blocking findings in `crates/oxel-physics/src/walker.rs`. Read its merged code, Handoff and SPEC 5.15.
- **First: ground residents and hostiles (MR-F1 from WP-0057's merge review, deferred here, decided with Sol).** Their snapshots hard-code `ground: None` (`games/demo/src/npc.rs` around 318, `games/demo/src/hostiles.rs` around 256), and neither movement path calls the grounding probes, so their feet float or sink on slopes, while SPEC 5.15 says every walker gets per-foot support probes. Compute conventional contacts after their movement and animation updates, persist them with each character (saved), and publish them through `Skinned.ground`. Remove SPEC 5.15's temporary note that NPC grounding lands with WP-0105. Tests: a resident and a hostile on a slope keep planted soles within 3 cm, and a save mid-walk continues identically, for both paths. Demo resident pins, hostile pins and goldens change only where NPCs stand on slopes; name and inspect each.
- **Walk-start peak (review 5 note).** With no numeric per-tick correction bound left, the recorded walk-start correction maximum is 72 mm at 2.1 m, close to the original 86 mm pop R1-F1 reported; only inspection guards it. Add a numeric guard: assert the per-tick correction change at walk start and restart stays at or below its recorded maximum plus a small stated margin at 1.4, 1.8 and 2.1 m, so a regression fails a test. Reduce the peak if R5-F2's fix allows, and record the new numbers.
- **R5-F2 (around 342-396):** add 2.1 m walk-start and restart windows to `grounding-playback`, and either ease the contact weight within the transition or say in SPEC 5.15 that the contact weight and the reach floor are not part of the eight-tick blend.
- **R5-F3 (around 362-370):** apply the same `reference` correction in the transition re-probe as in `probe_ground`, through one shared helper.
- **R5-F4 (around 280-291):** apply the crossfade and turn-preparation reserve only while terrain correction is active (support that isn't flat).
- Flat-ground snapshots, dumps and goldens stay byte-identical; any changed golden is named and inspected.

**Golden refresh authorized (2026-11-15 20:45, coordinator).** Re-render `tour-359.png` locally on lavapipe (`AdapterChoice::Software`, `make golden` or `OXEL_BLESS=1` for the headless tour test only), as earlier WPs did. Pushing oxel to get a CI render is the owner's call and is not available here; CI re-renders goldens when the milestone is pushed (`make golden-ci`).
- **Conditions:**
  - only `tour-359.png` may change;
  - inspect actual against expected, and record in the Handoff that the change is the intended step correction plus its carried-light shift;
  - every other golden and every dump must stay byte-identical;
  - `make lint` and `make test` must pass on the refreshed tree.
- **Commit:** committing is the runner's job; leave the refreshed file in the tree.

## Deliverables
- The three fixes, the numeric walk-start guard, the playback windows, SPEC 5.15 wording if needed.

## Steps
- [x] Shared reference-correction helper (R5-F3); reserve only on non-flat support (R5-F4).
- [x] Walk-start and restart easing or SPEC wording (R5-F2); 2.1 m playback windows.
- [x] Numeric walk-start/restart guard at all three sizes.

## Acceptance criteria
0. Residents and hostiles are grounded: on a slope their planted soles stay within 3 cm, and a save mid-walk continues identically, for both paths (tests).
1. A test fails if the walk-start or restart correction change exceeds its recorded maximum plus the stated margin, at 1.4, 1.8 and 2.1 m.
2. The transition re-probe and `probe_ground` share one reference-correction helper (a test exercises both paths with the same input).
3. Flat ground pays no turn or crossfade reserve (test); flat dumps and goldens are byte-identical.
4. `make lint` and `make test` pass; changed goldens named and inspected.

## Verify
```
cargo test -p oxel-physics
make lint
make test
```

## Out of scope
- The exact planner (WP-0106); stairs (WP-0082); jumping (WP-0058).

## Progress log
- 2026-11-15 19:44 [runner] round 1 started for builder code
- 2026-11-15 19:52 [builder claude-opus-low] Shared support_reference helper and flat-support reserve gate in walker; baseline walk-start maxima 48.161/61.922/72.242 mm recorded; weight easing and reach-floor clamp left the peak unchanged, so SPEC wording instead; next NPC grounding
- 2026-11-15 20:11 [runner] recovery report: the session on claude-opus-low failed (session_error: ); 8 files written, 0 deleted since 19:44; 1 of 4 Verify commands fail
- 2026-11-15 20:13 [builder gpt-sol-medium] Recovered NPC grounding and all three regression guards; native tall start and restart frames inspected; running final verification
- 2026-11-15 20:14 [runner] builder session ran on gpt-sol-medium after fallbacks (claude-opus-low: session_error ())
- 2026-11-15 20:15 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 20:15 [runner] independent review: routes of gpt models are left out (the builder's)

- 2026-11-15 20:30 [orchestrator] review 1 passed but tour-359.png was rewritten during the reviewer session (scope block); restored the committed golden (the builder's verified state) and set status back to review
- 2026-11-15 20:26 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-15 20:26 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 20:26 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 20:36 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 20:36 [runner] review 1 requested changes: R1-F1
- 2026-11-15 20:36 [runner] round 2 started for builder code
- 2026-11-15 20:39 [builder gpt-sol-medium] Moved hostile grounding after final facing update: slope and saved-continuation tests both pass with zero planted error. Moved reference ray into transition branch. Disabling transition reference subtraction makes the complete tour golden test pass; restored required shared reference correction. Confirming intended step image change before CI refresh handoff.
- 2026-11-15 20:40 [builder gpt-sol-medium] R1-F1 isolated to required transition reference subtraction: old calculation passes all tour goldens. Inspected actual and expected tour-359; intended uneven step correction also shifts carried-light illumination. Blocked on reviewer-required CI golden: session forbids commit and push, so orchestrator must publish candidate and provide RUN for make golden-ci, or authorize local refresh. R1-F1 stays open; no golden rewritten. R1-F2 and R1-F3 fixed; slope/save tests and shared-reference regression pass.
- 2026-11-15 20:41 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 20:41 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 20:41 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 20:43 [runner] evaluator session ran on gpt-sol-xhigh after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 20:43 [runner] re-evaluation decided continue
- 2026-11-15 20:43 [runner] round 3 started for builder code
- 2026-11-15 20:45 [builder gpt-sol-medium] Refreshed only tour-359 on software Vulkan and inspected step pose and carried-light shift. Other golden files and dumps unchanged; fresh tour dump exact, ten other frames exact, tick 720 one red-channel unit at one pixel within tolerance. Starting full WPO verification.
- 2026-11-15 21:08 [builder gpt-sol-medium] Full make test passed including workspace targets, documentation tests, all 11 headless cases and resident/hostile pins. Only tour-359 golden changed; Handoff records inspection and exact comparison evidence. Final verification follows.
- 2026-11-15 21:09 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 21:09 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 21:09 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 21:14 [runner] reviewer session ran on claude-opus-high after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 21:14 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-15 20:43)
The coordinator’s authorization removes the block. The diff confirms R1-F2 and R1-F3 are addressed; R1-F1 remains valid until the golden mismatch is resolved.

The next builder should refresh only `tour-359.png` on local lavapipe, inspect and document the step correction and carried-light shift, confirm every other golden and dump is byte-identical, then answer R1-F1 and run WPO verification, including `make lint` and `make test`. Earlier verification is insufficient.

The WP already contains this authorization; no revision or escalation is needed.

DECISION: continue

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 20:36)
RULINGS: the ledger has no open findings.

FINDING R1-F1 BLOCKING games/demo/tests/headless.rs:172 (golden `games/demo/tests/golden/tour-359.png`)
  Basis: Acceptance criterion 4, "`make lint` and `make test` pass; changed goldens named and inspected.", and criterion 3, "flat dumps and goldens are byte-identical". I reproduced the defect on the real code path. I ran `cargo test -p oxel-demo --test headless tour_matches_goldens` on this tree and it failed: `games/demo/tests/golden/tour-359.png: 709 of 82944 pixels differ (allowed 0.100%)`, with output in `target/oxel-test-out/games/demo/tests/golden/tour-359`. I also ran `target/debug/oxel-demo headless --adapter software --shots 0,120,200,349,359,400 --script games/demo/tests/scripts/tour.input.ron` into the scratchpad. Ticks 0, 120, 200, 349 and 400 match their goldens exactly (max difference 0). Only tick 359 differs: max channel difference 174, bounding box (87,0)-(364,216). Two runs of 359 are byte-identical, so this is not run-to-run or driver noise.
  Problem: The WP changes the player's grounded pose at tour tick 359. At that tick the player stands with one foot on a 20 cm step (dump: `height_offset: -0.2`, `lowering: 0.208`). The diff image shows the figure's outline changed, and so did the ceiling lighting, which follows the carried light (it shares the pelvis offset). So the walker.rs changes (the reserve gate or the reference subtracted in the transition re-probe) moved the player. No NPC is involved. The Handoff says "No golden or pinned artifact has been edited", and no changed golden is named. The progress log's "verify passed on this tree" doesn't hold for the committed golden: the earlier reviewer's rewrite of tour-359.png hid the mismatch.
  Fix: Find which walker.rs change moves the player at tick 359. If the change is intended (step support is not flat), re-bless tour-359 from CI (`make golden-ci`) and name and inspect it in the Handoff. Otherwise restore the old behaviour for that case.

FINDING R1-F2 NON-BLOCKING games/demo/src/hostiles.rs:196
  Basis: Why it matters: the hostile's contacts are probed before the attack block snaps `f.walker.facing` toward the target (hostiles.rs:200). The snapshot then pairs the new facing with contacts in body space computed for the old facing, so on a slope the feet are off for one tick. Measured: the hostile slope test's worst planted error is 0.025926 m, close to the 3 cm limit, while the resident's is 0.000000 m. That gap fits this cause, but I haven't isolated it.
  Problem: Grounding runs before the last facing change of the tick.
  Fix: Call `crate::npc::ground` after the attack and facing block, just before `place_hit_capsule`.

FINDING R1-F3 NON-BLOCKING crates/oxel-physics/src/walker.rs:334
  Basis: Why it matters: `support_reference` now does a ray cast every tick for every grounded walker, including when there is no transition. The value is only used inside `if let Some(transition)`. With this WP every resident and hostile is probed each tick at full detail, outside the player's grounding budget, so the wasted cast scales with the NPC count.
  Problem: The reference is computed whether or not a transition runs.
  Fix: Compute `reference` inside the `if let Some(mut transition)` block.

Checked and fine:
* **Transition re-probe and `probe_ground`** use the same helper. The test would fail on the old code, which left a 2 cm skin-clearance difference.
* **Flat-reserve test** discriminates. `required_blended_reach` is never negative, so the old 3 cm crossfade and turn allowance would break the `floor + 0.01` bound, and turns publish contacts even on flat ground.
* **Walk-start guard**: I ran it. Measured 0.048161 / 0.061922 / 0.072242 m per tick for both windows, each bounded by its recorded value + 2 mm.
* **Resident and hostile slope tests**: I ran them. Both pass, including the saved mid-walk continuation.
* **Try it**:
  * Both cargo commands run.
  * The `grounding-playback` target exists and its output has both 2.1 m windows.
  * I inspected frames `slope-2.1-150.png` and `slope-2.1-151.png`: the feet stay supported and nothing pops.
* **SPEC 5.15 wording** matches the code: weight comes from the candidate, the reach floor is applied after the blend, and the uneven test is a tilted normal or an offset over 1 mm.
* **Determinism**: no problems found.

ORCHESTRATOR: The Makefile now runs `games/demo/tests/grounding/playback.py`, a copy of `games/demo/tools/grounding_playback.py` with two windows added. The old script stays in place, unused, because `games/demo/tools/` is outside this WP's owns. Either add it to owns so the builder can delete it, or delete it at merge.

ORCHESTRATOR: The earlier "verification skipped: verify passed on this tree" relied on a run made while tour-359.png on disk was a rewritten copy. After the committed golden was restored, verification should have run again.

VERDICT: CHANGES_REQUESTED
### Review 2, round 3 (claude-opus-high for review, 2026-11-15 21:14)
RULING R1-F1 RESOLVED: I re-ran `cargo test -p oxel-demo --test headless tour_matches_goldens` on this tree and it passed: `test result: ok. 1 passed` in 76.81 s. `git diff --name-only HEAD` shows `games/demo/tests/golden/tour-359.png` as the only changed golden or non-Rust test artifact, as the coordinator's conditions require. I compared it with `HEAD:games/demo/tests/golden/tour-359.png`. 6,926 pixels differ, in bounding box (87,0)-(364,216). The change is limited to a small shift of the player's outline on the step and the ceiling lighting above her, which follows the carried light. That is the step correction and carried-light shift the Handoff names and inspects. The golden was blessed under the coordinator's local-lavapipe authorization, which replaces the CI route the finding asked for.

FINDING R2-F1 NON-BLOCKING games/demo/src/npc.rs:1061
  Basis: Why it matters: both slope tests now report `planted sole error maximum 0.000000 m`, which I measured myself. `slope::planted_error` skips every foot whose sampled ball is more than 5 mm above rest (npc.rs:969). Neither test asserts that any planted foot was measured. A clip or marker change that marks every foot as lifted would therefore pass criterion 0's 3 cm check without testing anything. Review 1 measured a nonzero hostile error (0.025926 m) with this same function, so it does measure today, but the resident path has never shown a nonzero value.
  Problem: The planted-sole bound can pass with nothing measured.
  Fix: Have `planted_error` return how many feet it measured, and assert a minimum count in both tests.

FINDING R2-F2 NON-BLOCKING crates/oxel-physics/src/walker.rs:335
  Basis: Why it matters: `support_reference` casts a ray on every transition tick. Its result is used only when `request.active` is true, so an inactive fade-out (such as a mode change while the body is visible) pays the cast for nothing. The cost is small.
  Problem: The reference cast runs on inactive transitions.
  Fix: Compute `reference` only when `request.active`, for example with `request.active.then(|| self.support_reference(..))`.

FINDING R2-F3 NON-BLOCKING games/demo/src/npc.rs:63
  Basis: Why it matters: `npc::ground` calls `probe_animation_ground`, which runs at full detail with `work_limit: u32::MAX`. Every resident and hostile is probed every tick outside the player's grounding budget, so the cost grows with the number of NPCs. SPEC 5.15 defers the detail policy, so this is not drift, but a crowd scene would show it.
  Problem: NPC grounding cost has no bound or distance limit.
  Fix: When the detail policy lands, route NPC probes through the shared `GroundingRequest` budget.

Checked and fine:
* **Hostile facing**: hostile grounding now runs after the attack-facing update (hostiles.rs:237, just before `place_hit_capsule`). The hostile slope test reports 0.000000 m, down from 0.025926 m.
* **R1-F3 fix**: the reference cast now sits inside the transition branch.
* **Tests I ran**: `transition_re_probe_and_probe_ground_share_the_support_reference` and `flat_support_pays_no_crossfade_or_turn_reserve` pass, and both `slope_tests` pass, including the saved mid-walk continuation.
* **Animation tick**: `npc::ground` probes at `Tick(sim.tick.0 + 1)`, the same convention the player uses (lib.rs:1444).
* **Guard windows**: they match the pause script. Walking starts at tick 60, pauses at 120-149 and restarts at 150; the windows cover ticks 60-75 and 150-165.
* **Playback script path**: `parents[4]` in `tests/grounding/playback.py` resolves to the repository root.
* **Determinism**: no `HashMap`, wall-clock time or std transcendental functions in the new simulation code. The test-only `LazyLock` asset cache is fine.
* **No-op command**: one cargo command in my test chain had a malformed filter and ran nothing. That was my mistake, not the WP's; I re-ran it correctly and the results are above.

ORCHESTRATOR: `games/demo/tools/grounding_playback.py` is still in the tree, unused, since the Makefile now runs `tests/grounding/playback.py`. Delete it at merge, as review 1 noted.

ORCHESTRATOR: `tour-359.png` was blessed locally on lavapipe. When the milestone is pushed, confirm it with `make golden-ci`.

VERDICT: PASS

## Try it

```sh
make -C games/demo grounding-playback
cargo test -p oxel-demo --lib slope_tests -- --nocapture
cargo test -p oxel-demo --test grounding walk_start_and_restart -- --nocapture
```

Open `target/grounding-playback/index.html`, select the 2.1 m start and
restart windows and scrub through the first walking ticks. Feet should remain
supported without a sudden straightening. The tests report resident and hostile
planted-sole error (at most 3 cm), exact saved continuation, and correction peaks.

## Handoff

Round 3: refreshed only `games/demo/tests/golden/tour-359.png` from a fresh
software-adapter tour, under the coordinator authorization. Inspected actual
against expected: the intended shared reference correction moves the player
on the uneven step and shifts the carried-light ceiling illumination.
Every other golden and pinned dump file remains byte-identical to HEAD.
The fresh tour dump is byte-identical to its golden. Rendered tour frames
0, 120, 200, 349, 400, 539, 580, 600, 604 and 640 are byte-identical too;
720 has a single differing pixel within the existing image tolerance, and
its golden remains untouched. WPO verification passed after the refresh,
including physics tests and make lint. Explicit `make test` then passed
all workspace targets and documentation tests, including all 11 headless
tests and resident/hostile pins. No additional golden or dump was rewritten.

Round 2: R1-F1 remains open pending a CI golden refresh. Disabling only the
transition reference subtraction makes `tour_matches_goldens` pass (103.23 s),
isolating the changed image to the intended shared skin-clearance correction,
not the reserve gate. The required correction is restored. Inspected
`target/oxel-test-out/games/demo/tests/golden/tour-359/{actual,expected}.png`:
the step-supported player and carried-light ceiling illumination shift slightly;
this is uneven support, not flat-ground drift. No golden was rewritten.
The reviewer requires `make golden-ci RUN=<id>` for this change. This builder
cannot commit or push a CI candidate under the session rules; the orchestrator
must arrange a CI run of this tree and provide its run ID, or authorize a local
golden refresh. Do not treat the earlier verification as current evidence.

Also addressed R1-F2 by probing hostile contacts after attack-facing changes,
and R1-F3 by computing the reference only inside the transition branch.
Both slope/save tests pass; resident and hostile worst planted errors are now
0.000000 m. The shared-reference regression passes with the correction restored.

Recovered the interrupted builder implementation. Residents and fighters now
save published contacts and probe after movement and animation, at the next
snapshot tick. Both paths have real inclined-world traversal and mid-walk
serialization regressions. Shared support_reference handles ordinary and
transition probes; extra compression applies only on uneven support.

Baseline start/restart correction maxima recorded by the previous builder were
48.161, 61.922 and 72.242 mm at 1.4, 1.8 and 2.1 m respectively. Current results
retain those maxima; the regression permits only 2 mm above each. Easing weight
did not reduce the peak in the prior experiment, so the requested SPEC wording
clarifies that contact weight and reach floor are outside the eight-tick blend.
Playback adds both tall-body windows. Inspected native frames
`slope-2.1-060/061.png` and `slope-2.1-150/151.png`: supported feet and continuous
start/restart pose changes. No golden or pinned artifact has been edited.

Recovery found two test fixtures never entered correction on flat support.
They now seed retained horizontal flat contacts, exercising reference subtraction
and the absence of extra reserve without introducing tilted support. Both pass.
The slope test measurement caches immutable assets to avoid parsing the entire
asset set on every tick. Final verification results are recorded by WPO below.
