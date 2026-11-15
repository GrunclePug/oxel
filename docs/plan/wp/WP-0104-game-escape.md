---
id: WP-0104
title: Let a game take Escape while one of its own screens is open
milestone: M4
lane: app
status: todo
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-app/src/router.rs, crates/oxel-app/src/bindings.rs, crates/oxel-app/src/lib.rs, crates/oxel-app/tests/**, crates/oxel-core/src/game.rs, games/demo/src/story.rs, games/demo/src/lib.rs, games/demo/tests/**, games/demo/data/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game can close its own screens (a dialogue box, a shop, a crafting panel) with Escape through its recorded, replayable action path; Escape keeps releasing the pointer and then quitting when no such screen is open.

## Context
- SPEC 5.10 (the app runner: windowed runtime, input routing, bindings, `--record`, replay), especially its input routing bullet around SPEC.md line 385: while the engine's UI menu is open, the router sends keys to the UI and Escape closes the menu; otherwise Escape (`RELEASE_KEY` in `crates/oxel-app/src/bindings.rs`) releases the pointer and a second one quits (`crates/oxel-app/src/router.rs`). Escape never reaches the game's actions, so a game screen driven by recorded actions can't be closed with it. A game found this with its dialogue box; it closes with Tab and a "Leave" choice for now.
- **Change:** let the game say when one of its screens wants Escape (for example a `Game` method or a flag in its snapshot, read by the runner each frame: choose and say why; the simulation must not read render or window state), and while it does, deliver Escape as a game action the game binds like any other, recorded in the input stream so a replay reproduces it exactly. When no game screen wants it, Escape behaves exactly as today. The engine's own UI menu keeps priority when it is open.
- **Demo:** the dialogue (J, `games/demo/src/story.rs`) closes with Escape too, in a recorded script that replays identically.
- SPEC wording: decide with Sol at the time, under the owner's standing instruction.

## Deliverables
- The routing change, the bindable action, demo use, router tests and a replay test, SPEC text.

## Steps
- [ ] How a game claims Escape; router change; tests.
- [ ] Demo dialogue closes on Escape; recorded script replays identically.
- [ ] SPEC and README.

## Acceptance criteria
1. Router tests: with a game screen claiming Escape, Escape is delivered as the game's action and the pointer stays grabbed; without one, Escape releases and then quits as today; with the engine's menu open, Escape closes the menu.
2. A recorded demo session that opens the dialogue and closes it with Escape replays headless to identical dumps.
3. Existing scripts, goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Rebinding the release or quit keys; a general input-capture system.

## Progress log

## Review

## Try it

## Handoff
