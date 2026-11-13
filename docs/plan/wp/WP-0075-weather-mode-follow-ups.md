---
id: WP-0075
title: Keep a held storm's wind and test weather modes end to end
milestone: M3
lane: world
status: todo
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
- [ ] Hold of the running regime keeps its target and wind.
- [ ] Tests for mid-regime and held-to-held switches.
- [ ] A toy game overriding `weather_mode` through `SimRunner` step, save and load.
- [ ] `weather_climate` doc; SPEC.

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

## Review

## Try it

## Handoff
