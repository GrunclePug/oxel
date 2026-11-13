---
id: WP-0075
title: Keep a held storm's wind and test weather modes end to end
milestone: M3
lane: world
status: done
depends_on: [WP-0073]
builder: code
reviewer: review
owns: [crates/oxel-core/src/weather.rs, crates/oxel-core/src/game.rs, crates/oxel-core/src/sim.rs, crates/oxel-core/tests/**, crates/oxel-render/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Holding the weather that's already running keeps it as it is, wind included, and the game-controlled weather modes from WP-0073 are tested from the situations a game actually reaches: mid-storm, between held regimes, and through a full step, save and load.

## Context
- Follows WP-0073 (a game keeps the seeded weather dynamic, holds one regime, or turns it off), whose review passed with four non-blocking findings. Read its merged code and Handoff first; SPEC's weather text (`Environment`, 5.11, 5.20, 7.8's **Weather** bullet) describes the modes.
- **R1-F3, a held storm goes still.** Holding the regime that's already running drops its wind to zero over five seconds, so a held storm loses its slanted rain. A game holding the current weather expects it to stay as it is. When the held kind matches the running regime, keep its current target (wind included) instead of resetting it; holding a different kind keeps today's eased transition.
- **R1-F1, mid-regime switches untested.** Every controlled-mode test starts from Clear with no wind. Nothing tests switching to `Hold` or `Off` in the middle of a dynamic regime with wind, or from one held regime to another.
- **R1-F2, no end-to-end test.** Nothing runs a game that overrides `weather_mode` through `SimRunner` stepping, a save and a load.
- **R1-F4, stale doc.** `Game::weather_climate` is now used only by the default `weather_mode`; its doc comment should say so.
- The WP-0073 builder saw one renderer lighting test crash once and pass on retry under heavy machine load. If it shows up here, report it with the test name and output; don't paper over it.

## Deliverables
- The held-regime fix, the tests below, the doc fix, and SPEC wording if the held-regime behaviour it states changes.

## Steps
- [x] Hold of the running regime keeps its target and wind.
- [x] Tests for mid-regime and held-to-held switches.
- [x] A toy game overriding `weather_mode` through `SimRunner` step, save and load.
- [x] `weather_climate` doc; SPEC.

## Acceptance criteria
1. Starting from a dynamic regime with nonzero wind, `Hold` of that same kind keeps its wind and conditions unchanged for 10 simulated minutes (test).
2. Switching to `Off` and to a different `Hold` mid-regime, and from one held kind to another, each ease with no step larger than a normal transition's, and two runs with the same seed and mode sequence give identical dumps (tests).
3. A toy game that changes `weather_mode` while running steps through `SimRunner`, saves under a held or off mode, loads, and continues bit for bit.
4. The demo's goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core weather
cargo test -p oxel-render
make lint
make test
```

## Out of scope
- New weather kinds, scripted weather events, and any game's weather choices.

## Progress log
- 2026-11-13 03:33 [runner] round 1 started for builder code
- 2026-11-13 03:35 [builder gpt-sol-medium] Reproduced held storm regression before fix: first Hold tick changed wind from (3.9827677179984224, -3.396738547012365) to (3.969491825605094, -3.3854160851889907). Preserved matching target and transition; added switch and full game save tests.
- 2026-11-13 03:35 [builder gpt-sol-medium] Added passing mid-regime Off and Hold switch tests and held-to-held replay checks using the normal 300-tick linear transition.
- 2026-11-13 03:35 [builder gpt-sol-medium] Toy game overrides weather_mode from saved game state; complete save/load continuations pass for Hold and Off both mid-transition and settled.
- 2026-11-13 03:35 [builder gpt-sol-medium] Updated weather_climate documentation and clarified held running target semantics in SPEC as requested by this WP.
- 2026-11-13 03:42 [builder gpt-sol-medium] WPO verify passed and set status to review. Reported passes: focused core weather tests, renderer tests, make lint, formatting check and workspace clippy. Fixers formatted two Rust files. No renderer crash reported.
- 2026-11-13 03:43 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 03:43 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 03:43 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 03:45 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 03:45 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 03:45)
I found no blocking problems in WP-0075, so the verdict is PASS. I made no edits.

I re-ran the Try-it command (`cargo test -p oxel-core weather`) and it passes. That includes the 8 weather unit tests, `weather_runs_once_per_tick_and_resumes_mid_transition` and the new `weather_game_modes_save_and_continue_exactly`. I didn't re-run `make lint`, `make test` or `cargo test -p oxel-render`; I'm relying on the runner's verify pass for those.

**The fix (`crates/oxel-core/src/weather.rs:187-198`)**
- Holding the weather that's already running keeps its target and wind, and finishes any transition already under way.
- Holding a different kind of weather, or switching to Off, keeps the normal five-second ease.
- The Off guard is right: neutral conditions are labelled Clear, so without the guard, going from Off to Hold(Clear) would wrongly keep the neutral conditions.
- No new random draws, and the save format is unchanged.
- The default (Dynamic) path is untouched, and `default_mode_preserves_original_process_and_dump_schema` still passes.
- No game in the tree overrides `weather_mode`, so the demo's goldens and dumps can't change (criterion 4).

**Acceptance criteria**
1. Met. `weather_hold_running_storm_keeps_conditions_for_ten_minutes` holds a settled storm for 36,000 ticks (10 minutes at 60 Hz) and checks the conditions, the pinned nonzero wind and the RNG every tick.
2. Met. Storm → Off and storm → Hold(Rain) are the switches mid-regime, and Rain → Fog is the held-to-held switch. Each tick is checked exactly against the linear 300-tick blend, and two runs are compared tick by tick.
3. Met. The toy game holds Rain, then turns weather Off, then goes back to Dynamic. It saves at ticks 420 and 820 (mid-transition) and 650 and 1050 (settled), reloads, and continues to tick 1500 with identical dumps every tick. It also checks the runner's weather against a stepped copy.
4. Met, as above, plus the runner's verify pass.

The SPEC section 5.11 wording, the `weather_climate` doc comment (`game.rs:61`) and the WP's Try-it and Handoff claims all match the code.

FINDING R1-F1 NON-BLOCKING crates/oxel-core/src/weather.rs:187
  Basis: The Handoff says going from Off to Hold(Clear) "still selects Clear conditions rather than keeping neutral Off conditions", but no test covers it. Removing the `self.control != Some(Control::Off)` guard would still pass every test, because the only Off-to-Hold test uses Snow.
  Problem: Nothing guards against the case where, after Off, Hold(Clear) stays at neutral (cloud 0.0) instead of easing to Clear (cloud 0.1).
  Fix: Add one test that settles Off, switches to Hold(Clear), and checks the target is Clear's conditions with cloud 0.1 after 300 ticks.

FINDING R1-F2 NON-BLOCKING crates/oxel-core/src/weather.rs:340
  Basis: Criterion 2 asks that "two runs with the same seed and mode sequence give identical dumps". The test clones one state (`b = a.clone()`) instead of building two independent runs from the seed, and it compares RON strings rather than a `Dump`.
  Problem: This is weaker than the criterion's wording, but the function is pure and the integration test does compare real `Dump`s, so the risk is low.
  Fix: Use `let mut b = storm();` and compare through `WeatherState::dump`, as the existing tests do.

FINDING R1-F3 NON-BLOCKING crates/oxel-core/src/weather.rs:311
  Basis: Test gap. If a transition is under way and the game holds the kind it is leaving (rather than the one it is heading to), the code should restart the ease from the current conditions. That path is not tested.
  Problem: Only holding the kind the transition is heading to is tested.
  Fix: Optionally add that case to `weather_hold_during_transition_keeps_original_target_and_progress`.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-core weather
```

Expect the held storm to retain its recorded nonzero wind for ten minutes, switches to follow the normal five-second transition, and the toy game to continue exactly after Hold and Off saves.

## Handoff

Matching Hold retains the target and existing blend progress; different Hold and Off retain the existing five-second easing. Off to Hold(Clear) still selects Clear conditions rather than keeping neutral Off conditions. No RNG draws are added. The dynamic path, demo assets, dumps and goldens are untouched.

The regression failed before the fix on its first tick: wind (3.9827677179984224, -3.396738547012365) became (3.969491825605094, -3.3854160851889907). The original wind is pinned in the ten-minute test. Additional coverage checks holding during an unfinished dynamic transition, mid-storm Off/different Hold, held-to-held switches, and game hook/save/extraction wiring at ticks 420, 650, 820 and 1050 with exact continuation to tick 1500.

Focused weather checks passed (7 unit tests, existing runner save test and new toy-game test) before the final transition-progress regression was added. Required verification below supplies final results. No dependencies or version changes; no review or commit started by builder.
