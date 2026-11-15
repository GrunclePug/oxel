---
id: WP-0104
title: Let a game take Escape while one of its own screens is open
milestone: M4
lane: app
status: done
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-app/src/window.rs, crates/oxel-app/src/router.rs, crates/oxel-app/src/bindings.rs, crates/oxel-app/src/lib.rs, crates/oxel-app/tests/**, crates/oxel-core/src/game.rs, games/demo/src/story.rs, games/demo/src/lib.rs, games/demo/tests/**, games/demo/data/**, SPEC.md, README.md, docs/**]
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

**Re-evaluation note (2026-11-14).** Round 2 was dispatched without satisfying round 1's ownership prerequisite: its actual builder access contract still excludes `crates/oxel-app/src/window.rs`, and WP-0058 still owns that path through `crates/oxel-app/src/**`. The keyboard-event handler in `window.rs` calls `Router::key` with only key-event data; it must read the game's Escape claim and supply it to the router. `Session::runner()` already exposes the game and simulation, so no session API change is needed. The diff still contains only WP notes, and neither round has a verify log. Both builder blocks are supported by the WP's scope; retain builder `code` and resolve dispatch scope before retrying.

**Ownership prerequisite (orchestrator).** Keep this WP `blocked` until the orchestrator reconciles WP-0058's overlapping ownership, adds `crates/oxel-app/src/window.rs` to this WP's `owns`, and regenerates the builder access contract. Before unblocking and dispatching, check that both the WP's `owns` and the next builder's writable-path contract explicitly contain `crates/oxel-app/src/window.rs`. A `revise` decision or another context note alone does not satisfy this gate. This evaluator may not add an already-owned path or edit WP-0058, so `owns` is unchanged here. No user design decision or higher builder tier is needed.

**Next builder.** Prefer a default-false `Game::wants_escape(&self, sim: &Sim)` query, read from the session at the keyboard-event boundary. It reads simulation state without putting input policy into render snapshots or feeding window state into the simulation. Bind Escape to an ordinary demo action and use the existing recording path. Preserve engine-menu priority, repeat/synthetic filtering, and delivery of an Escape key-up after the dialogue closes, so the action cannot stay held. Cover those transitions in router tests and extend the existing recorded-session/headless replay test; keep all acceptance criteria and existing scripts, goldens and pinned dumps unchanged.

## Deliverables
- The routing change, the bindable action, demo use, router tests and a replay test, SPEC text.

## Steps
- [x] Orchestrator: reconcile WP-0058's overlapping ownership of `window.rs`. (2026-11-14 20:30: `window.rs` added to this WP's owns; WP-0058 is todo and not running, so its broader `crates/oxel-app/src/**` claim doesn't block this WP. WP-0058 depends on WP-0057, so it starts after this WP merges or rebases on it.)
- [x] Orchestrator: add `crates/oxel-app/src/window.rs` to this WP's owns, regenerate and check the builder access contract, then unblock and dispatch. Do not start another builder before both scopes include the path.
- [x] How a game claims Escape; router change; tests.
- [x] Demo dialogue closes on Escape; recorded script replays identically.
- [x] SPEC and README.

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
- 2026-11-14 20:14 [runner] round 1 started for builder code
- 2026-11-14 20:15 [builder gpt-sol-medium] Blocked: add crates/oxel-app/src/window.rs to owns and builder access contract; keyboard routing there must read the game Escape claim through Session::runner. Inspected routing and story paths; no implementation edits or tests. Recommended a default-false Game::wants_escape query with ordinary recorded action binding.
- 2026-11-14 20:15 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 20:15 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 20:15 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 20:19 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 20:19 [runner] re-evaluation decided revise
- 2026-11-14 20:19 [runner] round 2 started for builder code
- 2026-11-14 20:20 [builder gpt-sol-medium] Blocked in round 2: ownership prerequisite remains unmet. WP-0058 still owns crates/oxel-app/src/**; WP-0104 and the dispatched builder access contract exclude window.rs. Orchestrator must reconcile ownership and regenerate the access contract before redispatch. No implementation changes or tests.
- 2026-11-14 20:20 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 20:21 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-14 20:21 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-14 20:22 [evaluator gpt-sol-xhigh] Re-evaluation after round 2: confirmed the real window.rs keyboard routing boundary and the unchanged builder access contract. WP-0104 is blocked pending orchestrator action: reconcile WP-0058 ownership, add crates/oxel-app/src/window.rs to WP-0104 owns, regenerate and check the builder writable-path contract, then unblock. Please resolve this dispatch prerequisite before another builder round; no user design decision or tier escalation is needed. Goal, acceptance criteria and Verify commands are unchanged; no implementation or runtime tests were performed.
- 2026-11-14 20:23 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 20:23 [runner] re-evaluation decided revise
- 2026-11-14 20:23 [runner] round 3 started for builder code
- 2026-11-14 20:30 [orchestrator] window.rs added to owns; ownership prerequisite met; stale builder request cancelled so the next builder gets the updated access contract
- 2026-11-14 20:24 [runner] paused at the orchestrator's request when its session was cancelled; round not counted; status in_progress
- 2026-11-14 20:24 [runner] round 3 started for builder code
- 2026-11-14 20:25 [runner] recovery report: the runner stopped while it was writing; 1 files written, 0 deleted since 20:23; 0 of 2 Verify commands fail
- 2026-11-14 20:26 [builder gpt-sol-medium] Implemented simulation Escape query, routing, demo binding and replay assertions; checking focused tests next
- 2026-11-14 20:27 [builder gpt-sol-medium] Router baseline 6 passed and updated 7 passed; implementation and documentation ready for full verification
- 2026-11-14 20:27 [builder gpt-sol-medium] WPO verify passed and set status to review; router baseline and updated tests passed; no commits or version changes made
- 2026-11-14 20:27 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 20:27 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 20:27 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 20:32 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 20:32 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-14 20:19)
Revised WP-0104: confirmed the missing `window.rs` scope and documented WP-0058’s overlapping ownership as a prerequisite. Acceptance criteria remain unchanged. Document checks passed; runtime tests were not run.

DECISION: revise
### After round 2 (gpt-sol-xhigh, 2026-11-14 20:23)
Revised WP-0104 and marked it blocked until the orchestrator reconciles ownership and includes `window.rs` in both `owns` and the builder access contract. Retained builder `code` and all acceptance criteria.

Document checks passed. WPO lint: 0 errors, 15 overlap warnings. No implementation changes or runtime tests.

DECISION: revise

## Review
### Review 1, round 3 (claude-opus-high for review, 2026-11-14 20:32)
I found no blocking problems in WP-0104, so the verdict is PASS. There are three minor findings.

**What I checked:**
- **Tests:** `cargo test -p oxel-app --lib router` passed 7 of 7, including the new `claimed_escape_keeps_pointer_and_releases_after_claim_clears`. `cargo test -p oxel-demo --test record` passed 2 of 2 in 89 s. `cargo test -p oxel-demo --lib story` passed 7 of 7.
- **Criterion 1:** the router tests cover all three cases. With a claim, Escape goes to the game and the pointer stays grabbed. Without one, Escape releases and then quits. With the engine's menu open, Escape goes to the UI. Repeats and X11's invented presses are still dropped, and the key-up reaches the game after the claim clears.
- **Holding Escape when the pointer is released:** opening the menu, losing focus or releasing the pointer goes through `Route::Release`. That calls `grabbed(false)`, which clears `escape_down`, and `release_all()`, so the action can't stay held.
- **Criterion 2:** the record test opens the dialogue with J and closes it with Escape through the demo's key bindings. It asserts the claim turns on and off, asserts `CloseDialogue` is in the recording, and the recording replays headless to the same dump.
- **Criterion 3:** no scripts, goldens or dump files changed. `CloseDialogue` uses index 21, which is unique (`Hostiles` is 20), and no existing index moved. Nothing depends on `Act`'s ordering, and actions are stored by name.
- **Determinism:** the window runner only reads the simulation through `Game::wants_escape`. The simulation reads no window or render state.
- **Docs:** the SPEC 5.10 sentence, the README key table and the README story paragraph all match the code. The SPEC line 385 rule (Escape closes the menu) still holds.
- **Try it:** the command works. `make run` passes `ARGS` to `cargo run -p $(APP)`, and `oxel-demo play --help` lists both `--adapter` and `--record`. I didn't open a window.

FINDING R1-F1 NON-BLOCKING crates/oxel-app/src/lib.rs:58
  Basis: The doc no longer matches what the code does, so whoever writes the next game gets misled.
  Problem: The `bindings` doc still says "[`RELEASE_KEY`] is the runner's own". A game can now bind Escape and receive it while `Game::wants_escape` is true, as the demo's `BINDINGS` does.
  Fix: Reword it to say the runner keeps `RELEASE_KEY` unless `Game::wants_escape` claims it.

FINDING R1-F2 NON-BLOCKING games/demo/src/story.rs:100
  Basis: The new branch fires even when no dialogue is open, and it skips the rest of the story tick.
  Problem: `if input.pressed(CloseDialogue) { ...; return Ok(()); }` skips both `sync` calls and the quest `Refresh` for that tick. It also cancels a `Talk` pressed in the same tick. A live session can't trigger this, because the router only sends Escape while the dialogue is open. A hand-written or edited script holding `CloseDialogue` would still lose a tick of quest updates, deterministically.
  Fix: Act only when `was_open`, and skip the choice loop without returning early, so `sync`/`Refresh` still run.

FINDING R1-F3 NON-BLOCKING crates/oxel-app/src/window.rs:769
  Basis: There's a test gap at the window boundary.
  Problem: The router tests pass `wants_escape` in by hand, and the record test feeds `Session` directly. No test checks that the window handler reads `game.wants_escape(&sim)`. Also, no unit test in `story.rs` steps `CloseDialogue` through a `SimRunner` the way the existing Talk tests do.
  Fix: Add a `story.rs` test running Talk, None, CloseDialogue that asserts the dialogue is closed and two runs give the same dump. The window line is simple enough to leave to review.

VERDICT: PASS

## Try it

```sh
make run ARGS="play --adapter software --record /tmp/oxel-escape.input.ron"
```

Press J to open dialogue, then Escape to close it while the pointer stays captured. With dialogue closed, Escape releases the pointer and another Escape quits. The recording includes CloseDialogue.

## Handoff

Implemented default-false Game::wants_escape queried from simulation at the keyboard-event boundary. The demo binds Escape to CloseDialogue without changing existing action indices. Engine UI priority, repeat/synthetic filtering, and key-up after the claim clears are covered by router tests. Existing scripts, goldens and pinned dumps are untouched.

Baseline before implementation: all 6 original router tests passed. After implementation: all 7 router tests passed. Recorded-session coverage explicitly asserts dialogue opens and closes and CloseDialogue is recorded, then compares the live dump to headless replay. WPO verification supplies full lint and test results.
