---
id: WP-0064
title: Fail quests, locate dialogue graph errors and parse the story once
milestone: M4
lane: life
status: todo
depends_on: [WP-0049, WP-0067]
builder: code
reviewer: review
owns: [crates/oxel-core/src/quest.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/src/dialogue.rs, crates/oxel-core/tests/**, crates/oxel-asset/**, games/demo/src/**, games/demo/build.rs, games/demo/assets/**, games/demo/tests/**, SPEC.md, README.md]
delegate: none
mode: single
skills: []
---

## Goal
A game's quests can fail as well as complete, a broken dialogue graph points its author at the node that's wrong, the story is parsed once instead of every tick, and an item a quest gives reaches the game's inventory. Every game with quests uses this.

## Context
- Follows WP-0049 (quests and dialogue from validated text assets), whose reviews left six non-blocking findings open (R1-F4, R1-F6, R1-F7, R1-F8, R2-F2, R3-F1). SPEC's quest and dialogue section, 5.18 (items and inventories), 5.20 (saves). Before starting, read WP-0049's merged code and Handoff: the file names in `owns` follow its layout; if they differ, keep to the same modules and say so in the Handoff.
- **Graph errors with locations (R1-F4).** `unreachable node` and `cycle without exit` name neither the node nor the cycle, and the loader maps both to line 1, column 1. Include the first offending node ID in the error path (for example `dialogue/{id}/node/{n}: unreachable`), and for a cycle the nodes in it, so the existing node-offset lookup gives the exact line and column, like every other asset error.
- **Error locations point at the right place (R3-F1, with R1-F4).** In `crates/oxel-asset/src/story.rs` (around 424 and 477), `location` is one variable updated as validation goes, so an error that doesn't set it inherits whatever the last check left. WP-0049's reviewer reproduced three cases: a second quest file `quest/zzz.ron` with `stages: []` is reported at `quest/welcome.ron:5:22` (another file, a valid objective); an unreachable `orphan` node is reported at a valid `HasItem` condition on another node; and a cycle without an exit lands on that same unrelated condition. Set the location at the start of each quest and dialogue, before their `invalid ID or empty …` checks, and point unreachable and cycle errors at their first offending node.
- **Failing quests (R1-F6).** `Status::Failed` exists but nothing can set it. Add a fail effect (and, if it fits the condition language simply, a fail condition such as a stage's deadline in ticks or an objective that becomes impossible), validated at build time like the others. A failed quest saves, loads and appears in dumps. Document every public item of the quest and dialogue API with `///`, including `Status`, `Event` and the demo's story state.
- **A terminal quest can't abort the game (R2-F2).** `quest.rs` `enter` returns `Err("quest … is terminal")` for a completed (or, after this WP, failed) quest; `select` passes it up and the demo's story turns it into an error from the whole simulation tick. Any choice with an ungated `SetQuestStage` would therefore stop the game once its quest is over (the demo data is gated, so it doesn't happen today). Separately, a stage whose `next` is its own ID makes `enter` a no-op while the quest stays active, so its rewards are paid again on every update; validation accepts that too. Make `SetQuestStage` on a terminal quest a no-op, or reject ungated `SetQuestStage` choices in validation, and reject a stage that names itself as `next`; say which in the Handoff.
- **Parse once (R1-F7).** `assets::story()` re-parses the embedded RON story on every simulation tick and every UI frame. Parse it once (a `LazyLock` in the generated code, or held by the game) and hand out a shared reference; nothing in the simulation changes.
- **Items reach the inventory (R1-F8).** `GiveItem` credits a separate story ledger, and item IDs are checked against a hand-kept catalog instead of the item table. Make quest items real: either the story's item checks read the game's item table at build time, or the game provides the catalog from its item table, so the two can't drift; and giving an item puts it in the receiving inventory (5.18), with what happens when it's full stated and tested. Pick the simplest design that keeps the engine free of any one game's item list, and say why.
- **Determinism and saves.** Nothing new reads wall-clock time or unordered maps; existing story dumps change only where a failed status or an inventory entry now appears, and each change is named in the Handoff.

## Deliverables
- Located graph errors; quest failure; one-time story parsing; quest items in inventories; docs on every public item.
- Tests for each; the demo story extended with one failable quest; SPEC and README updates.

## Steps
- [ ] Located unreachable and cycle errors, and per-quest/per-dialogue locations, with tests on broken assets.
- [ ] Terminal quests and self-successor stages can't abort the tick or repay rewards.
- [ ] Fail effect (and condition if simple), saves, dumps, docs.
- [ ] Parse the story once.
- [ ] Quest items through the item table and into the inventory.
- [ ] Demo quest that can fail; scripts and dumps; SPEC and README.

## Acceptance criteria
1. A dialogue with an unreachable node, and one with a cycle that has no exit, each fail the build with the node's exact line and column and its ID in the message; an empty quest in a second quest file is reported in that file, not another (tests on broken assets, including WP-0049 R3-F1's three cases).
2. A `SetQuestStage` reaching a completed or failed quest no longer errors the simulation tick (or the story fails validation, per the chosen design), and a stage naming itself as `next` fails validation (tests).
3. A quest fails through the new effect (and condition, if added); a save taken after it failed loads and replays to identical dumps.
4. The story is parsed once per process (a test or counter shows it), and simulation dumps are unchanged by the change.
5. An item a quest gives appears in the receiving inventory; an unknown item ID fails the build against the item table; the full-inventory case behaves as stated (tests).
6. Every public item of the quest and dialogue API has a `///` doc. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-core
cargo test -p oxel-demo
```

## Out of scope
- New dialogue features (voice, portraits, timed choices), quest journals beyond what WP-0049 drew, any game's content.

## Progress log

## Review

## Try it

## Handoff
