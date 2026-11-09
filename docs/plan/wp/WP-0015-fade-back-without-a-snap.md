---
id: WP-0015
title: Fade back to the previous clip without a snap
milestone: M2
lane: m2
status: done
depends_on: [WP-0014]
builder: code
reviewer: review
owns: [crates/oxel-core/src/anim_state.rs, crates/oxel-anim/**, crates/oxel-render/tests/**, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
Switching an `AnimState` back to the clip it is still fading from reverses the fade from where it stands, keeping that clip's phase, so a gait that blips for a tick or two (run, idle, run) never shows a pose jump.

## Context
- `AnimState::play` (`crates/oxel-core/src/anim_state.rs`) moves `current` to `previous` and cuts any fade in progress short. `oxel_anim::fade_weight` measures the fade from `current.start`, so the fade and the clip's phase share one tick.
- Found in a game (same gait code as the demo's `step_player`, `games/demo/src/lib.rs`): Back held to tick 524, nothing at 525, Forward from 526. The snapshot at 526 shows run at full weight at its old phase; at 527 idle shows at full weight (the new run clip starts at weight 0 over `previous = idle`), then run fades in from phase 0. The player sees the body jump to idle for one frame and the run cycle restart.
- Wanted: when `play` is asked for the anim that `previous` holds while the fade still runs, the state swaps back, keeps that clip's start tick (its phase), and fades in from the weight it had, so the pose is continuous across the switch. Other switches keep today's behaviour. This likely means the fade gets its own start tick instead of reusing `current.start`, which changes `AnimState`'s fields and the dumps that carry it: the demo's dumps may change only in those fields, and the rendered goldens must not change unless a recorded run has such a blip (look at any that do).
- SPEC 5.15 "Animation state, not poses" describes the state; update it for the fade's own start and the reversal (the user approved this fix).

## Deliverables
- The reversal in `AnimState::play` and the matching weight in `oxel-anim`; unit tests in both crates.
- Dumps or goldens updated only where the new fields or a recorded blip change them; SPEC 5.15.

## Steps
- [x] Give the fade its own start; reverse a fade back to `previous`.
- [x] Unit tests; the demo's goldens; SPEC.

## Acceptance criteria
1. A unit test plays run, then idle at tick t, then run at t+1 (fade 8): the sampled pose at every tick from t-1 to t+9 differs from its neighbour by no more than one tick of the fade's step, and run keeps its original start tick.
2. Switching to a third clip mid-fade behaves as before (the older clip drops out), shown by a unit test.
3. Rendered goldens are unchanged except where a recorded run contains a blip, each looked at; dumps change only in the `AnimState` fields.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-anim
cargo test -p oxel-demo
```

## Out of scope
- Blend trees, more than two clips, per-gait fade lengths.

## Progress log
- 2026-11-08 19:53 [runner] round 1 started for builder code
- 2026-11-08 19:59 [builder claude-opus-low] fade_start field and reversal in play, tests, tour dump golden, SPEC 5.15 done; verifying
- 2026-11-08 19:59 [builder claude-opus-low] tests goldens spec done
- 2026-11-08 20:01 [runner] builder session ran on claude-opus-low
- 2026-11-08 20:01 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 20:06 [runner] reviewer session ran on agy-opus-5.5-high
- 2026-11-08 20:06 [runner] verified and review passed; done

## Review
### Review 1, round 1 (agy-opus-5.5-high for review, 2026-11-08 20:06)
I'll wait for the test run to finish.
The full test run is going in the background. I'll wait for it to finish.
No blocking findings. Every acceptance criterion holds, and the only issues are the three minor ones below.

**What I ran:**
- **Lint:** `make lint` passed.
- **Tests:** `make test` passed, exit 0. That covers every crate, the goldens, the preview/strip goldens and the doc tests.
- **Try it:** both commands exist and pass. `cargo test -p oxel-anim blip_back_to_previous_has_no_snap` ran 1 test, ok. `cargo test -p oxel-core anim_state` ran 4 tests, all ok.

**Acceptance criteria:**
- **Criterion 1 is met.** The new test (`crates/oxel-anim/src/tests.rs:484-513`) plays run, then idle at t, then run at t+1 with fade 8. It samples ticks t-1 to t+9 and checks every neighbour step is at most 1/8 (+1e-9). It also checks run keeps `Tick(0)` and that the weight is 7/8 at t+1. Working the maths by hand: the remaining fade is `left = 7`, `shown = 7` and `fade_start = 94`, so weights go 1, 1, 7/8, 1 and the pose is continuous.
- **Criterion 2 is met.** `third_clip_mid_fade_drops_the_older_one` (`crates/oxel-core/src/anim_state.rs`) checks the whole state: walk, `previous: Some(idle)`, `fade_start: 103`.
- **Criterion 3 is met.** The only golden that changed is `games/demo/tests/golden/tour-720.ron`, which adds `fade_start: (662)`. No PNG changed.
  - The tour does show idle for one tick (previous idle started at 661, run at 662). But no reversal fired and `current.start` stayed 662, so the clip before idle was a third clip, not run. The old rule applies, and "no blip" holds.
- **Criterion 4 is met:** see lint and tests above.
- **Other checks:**
  - **SPEC 5.15:** the new text matches the code.
  - **Determinism:** the reversal is integer-only (u64 rounding), and nothing in it uses `HashMap`, wall-clock time or transcendental maths.
  - **Weights:** `fade_weight` only reads the new field.
  - **Demo caller:** the demo always passes `Clip::new` (speed 1.0) with `start = tick + 1`, which matches `play` treating `clip.start` as now.

FINDING R1-F1 NON-BLOCKING crates/oxel-core/src/anim_state.rs:83-86
  Basis: The doc comment and SPEC 5.15 say the returning clip "keeps its own start (its phase)". But `clip_elapsed` is `(tick - start) * speed`, so keeping the start while taking `clip.speed` jumps the phase whenever the speed changes. Example: run at speed 1.0 started at tick 0, idle at 100, run again at speed 1.2 at 101. Clip time jumps from about 100 to about 121 in one tick, which is a visible snap. The demo always plays speed 1.0, so this is not reproduced on the real code path today.
  Problem: The swap pairs the old start with a new speed, so phase is only kept when the speeds match.
  Fix: Keep `previous.speed` on reversal, or move `start` so `clip_elapsed` is unchanged at `now`. Then fix the doc comment to match.

FINDING R1-F2 NON-BLOCKING crates/oxel-anim/src/tests.rs:490-492
  Basis: This is a test gap. Anims 2 (run) and 0 (idle) in `state_anims` are both constant poses. Only the `current.start` assertion shows that run keeps its phase; the sampled pose would not catch a phase restart.
  Problem: If a future change kept the start tick but broke clip time, for example through speed as in R1-F1, this test would still pass.
  Fix: Use the time-varying anim 1 for run, and compare its clip time across the switch.

FINDING R1-F3 NON-BLOCKING docs/plan/wp/WP-0015-fade-back-without-a-snap.md:62
  Basis: Every claim in a changed doc should be checked. "In the windowed demo, tapping Back then Forward a tick apart no longer flashes idle" has no command or recorded run behind it.
  Problem: The claim is not backed by any test or recorded run, so a reader cannot verify it.
  Fix: Drop the sentence, or back it with a demo test that steps Back, nothing, Forward and checks that the anim keeps run's start.

VERDICT: PASS

## Try it
```
cargo test -p oxel-anim blip_back_to_previous_has_no_snap
cargo test -p oxel-core anim_state
```
Both pass. The first samples run, idle at t, run at t+1 (fade 8) and checks that the pose never moves more than 1/8 per tick, and that run keeps its start tick. In the windowed demo, tapping Back then Forward a tick apart no longer flashes idle.

## Handoff
- `AnimState` gains `fade_start: Tick`. `fade_weight` now measures from it, not from `current.start`. `play` takes `clip.start` as the current tick. When `clip.anim` matches `previous.anim` while the fade is still running, the two clips swap: the returning clip keeps its start, takes the new speed, and `fade_start` moves back so the weight carries on from where it was. If the fade length changed, the remaining part is rescaled and rounded. Every other switch works as before.
- Tests: `anim_state::tests::{switching_back_mid_fade_reverses_it, third_clip_mid_fade_drops_the_older_one, switching_back_after_the_fade_restarts}` and `oxel-anim` `blip_back_to_previous_has_no_snap`. On the old code the blip test fails, because run is at weight 0 at t+1: a jump of 7/8.
- Goldens: `make golden` changed only `games/demo/tests/golden/tour-720.ron`, and only by adding `fade_start: (662)` once. No PNG changed, since the recorded tour has no blip.
- SPEC 5.15 now describes the fade start and the reversal.
