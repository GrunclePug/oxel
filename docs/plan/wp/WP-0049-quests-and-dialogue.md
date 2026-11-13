---
id: WP-0049
title: Drive quests and dialogue trees from validated text assets
milestone: M4
lane: life
status: done
depends_on: [WP-0048]
builder: code
reviewer: review
owns: [crates/oxel-asset/**, crates/oxel-core/src/quest.rs, crates/oxel-core/src/dialogue.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Provide data-driven quest state machines (stages, objectives, conditions, rewards, journal entries) and branching dialogue trees with prerequisites and effects, authored in RON with build-time validation, saved state, and UI presentation hooks.

## Context
- Builds on WP-0031 (items/inventory), WP-0044 (UI layer), WP-0045 (saving), and WP-0048 (NPCs).
- Open-world adventure games require quest tracking and dialogue interaction with characters.
- **Quest State Machines**:
  - Defined in RON (`assets/quest/*.ron`).
  - Structure: quest ID, title, stages with stage IDs, objectives (`GoToLocation`, `TalkToNpc`, `CollectItems`, `DefeatTarget`), conditions for stage completion, rewards (items, experience/status flags), journal log text.
  - `QuestLog`: tracks active, completed, and failed quests; handles objective updates.
- **Dialogue Trees**:
  - Defined in RON (`assets/dialogue/*.ron`).
  - Structure: dialogue nodes with speaker name, text lines, player response choices.
  - Each response choice has optional conditions (`HasItem`, `QuestStageIs`, `FlagTrue`) and effects (`GiveItem`, `SetQuestStage`, `SetFlag`, `StartCombat`).
- **Build-Time Validation**:
  - `build.rs` compiles quests and dialogue: checks for dead-end dialogue choices, circular references without exits, unknown quest IDs, missing item IDs (from item table), and missing NPC keys.
- **UI & Saves**:
  - UI hooks (using WP-0044) to display dialogue choice menus and quest journal lists.
  - Active quest stages, completed objectives, and dialogue flags are fully saved and included in state dumps.

**Re-evaluation note (2026-11-12).**
R1-F2 and R2-F1 are upheld by AC1. Both reviews rejected the same loss of reference identity: narrowing a string search to a choice still confuses its valid stage name with an invalid item name, and unknown quests fall back to the choice label. The round 2 regression omits the preceding `SetQuestStage("welcome", "gift")` that reproduces R1-F2. The recorded verification passed, but did not cover these cases. Revise the diagnostic implementation before another builder round; no tier escalation or split is needed.

- **Structural direction:** first implement and test source locations in `oxel-asset`. Retain source spans keyed by the asset, node/stage, choice, field and condition/effect/objective index. Semantic validation must retain that structural identity through to error formatting. Use parser spans or a RON-aware token walk that respects nesting, comments, strings and escapes; do not derive locations from rendered error messages, substring searches for names, or counts of `text:`. Existing RON syntax remains accepted. Keep location metadata separate from serialized story and save data; this repair needs no new dependency or runtime system.
- **Precision contract:** semantic reference errors from `Story::load` and build compilation report the source file, 1-based line and 1-based Unicode-character column, plus the authored field path. For an invalid item, quest/stage or NPC reference inside an enum variant, anchor at the first character of that exact constructor (`GiveItem`, `HasItem`, `CollectItems`, `SetQuestStage`, `QuestNotStarted`, `QuestStageIs`, `StartCombat`, `TalkToNpc` or `DefeatTarget`). For direct `npc` or dangling `next` references, anchor at the invalid value's first character (the opening quote for a string, or the first digit for a numeric key). Parse errors retain the RON parser's coordinates. An enclosing choice, another argument or another occurrence of the same name is not an exact location.
- **Regression contract:** exercise `Story::load` on temporary copies of the committed demo story assets, with one invalid reference per case, and assert the complete diagnostic with independently specified numeric coordinates. The unchanged demo layout mutated to `GiveItem("gift", 1)` must anchor at `dialogue/welcome.ron:7:58`; changing only the effect quest to `SetQuestStage("welcom", "gift")` must anchor at `7:24`. Also cover `HasItem`, `CollectItems`, `QuestNotStarted`, `QuestStageIs` (unknown quest and unknown stage), NPC references and a dangling branch on its own line. Include repeated names/constructors across arguments, choices and stages, misleading `text:`/constructor text in strings and comments, alternate whitespace and Unicode before a failing reference. A valid preceding occurrence must never capture the error's span.
- **Scope and evidence:** preserve the resolved R1-F1 and R1-F3 behavior, all acceptance criteria and existing Verify/Try it commands. Non-blocking findings remain non-blocking. Run the focused source-location tests first, then the asset suite and required WPO verification; answer R1-F2 and R2-F1 only after their real demo-asset regressions pass. Reuse rendering evidence while its inputs are unchanged.

## Deliverables
- Quest and dialogue RON formats with build-time validation in `oxel-asset`.
- `QuestManager` and `DialogueRunner` in `oxel-core`.
- UI presentation overlay hooks in `oxel-app` / `games/demo`.
- Serialization and dump integration for quests and dialogue state.
- Automated determinism and branching dialogue tests.
- SPEC updates.

## Steps
- [ ] First add failing `Story::load` regressions for both open findings and the precision contract above.
- [ ] Replace heuristic coordinate recovery with structural source spans and indexed validation failures; pass the focused regressions before broader work.
- [ ] Run the asset suite and required WPO verification, then record evidence against R1-F2 and R2-F1.
- [x] Design quest and dialogue tree RON schemas in `oxel-asset`.
- [x] Implement build-time validation checking graph connectivity and cross-references.
- [x] Implement quest state machine and objective progress evaluator in `oxel-core`.
- [x] Implement dialogue tree traversal, condition checks, and effect execution.
- [x] Connect dialogue choices and quest journal to WP-0044 UI layer.
- [x] Add serialization and state dump coverage; write unit and integration tests.

## Acceptance criteria
1. Invalid dialogue nodes (dangling branch IDs, unknown items/quests) fail the build with exact error locations.
2. Selecting dialogue options correctly checks conditions and triggers state effects (e.g. accepting a quest, receiving an item).
3. Quest stages progress automatically as objectives are satisfied, recording journal entries.
4. Saving mid-dialogue or during quest progression restores exact dialogue node and objective counts on load.
5. State dumps include quest and dialogue flags deterministically.
6. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-core
cargo test -p oxel-demo
make run ARGS="headless --adapter software --script games/demo/tests/scripts/story.input.ron --dumps 2,8 --out target/story"
```

## Out of scope
- Voice acting audio integration (audio player hooks in WP-0051).
- Localization / translation tables (strings are UTF-8 in asset files).

## Progress log
- 2026-11-12 19:03 [runner] round 1 started for builder code
- 2026-11-12 19:06 [builder gpt-sol-medium] Implemented text schemas, cross reference and graph validation, saved quest progress and dialogue cursor; integrating build and demo next
- 2026-11-12 19:09 [builder gpt-sol-medium] Added build-time story loading and demo input, UI presentation, save registry and dumps; testing branch effects and saved objective counts
- 2026-11-12 19:10 [builder gpt-sol-medium] Completed runtime and demo integration; focused story tests passed 3 of 3, both core and demo checks passed; starting required verification
- 2026-11-12 19:11 [runner] builder session ran on gpt-sol-medium
- 2026-11-12 19:11 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-12 19:11 [runner] round 1 started for builder code
- 2026-11-12 19:11 [builder gpt-sol-medium] Resumed implementation and inspected dialogue traversal, prerequisite tests, save continuation and asset validation; running required verification now
- 2026-11-12 19:12 [builder gpt-sol-medium] Confirmed dialogue traversal rechecks prerequisites and applies effects atomically
- 2026-11-12 19:12 [builder gpt-sol-medium] Confirmed demo dialogue choices and journal use existing UI callback and recorded input actions
- 2026-11-12 19:12 [builder gpt-sol-medium] Confirmed serialized quest counts and conversation cursor with exact continuation regression coverage
- 2026-11-12 19:13 [runner] builder session ran on gpt-sol-medium
- 2026-11-12 19:13 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-12 19:13 [runner] round 1 started for builder code
- 2026-11-12 19:13 [builder gpt-sol-medium] Resumed existing implementation; running required verification gate to resolve remaining failures
- 2026-11-12 19:17 [builder gpt-sol-medium] Verification process terminated with exit 143 and no diagnostic output; retrying the required gate
- 2026-11-12 19:19 [runner] builder session ran on gpt-sol-medium
- 2026-11-12 19:19 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-12 19:19 [runner] round 1 started for builder code
- 2026-11-12 19:21 [builder gpt-sol-medium] Blocked: required verification was terminated twice with exit 143 during demo testing; asset and core suites passed including three story tests. Need a verification execution that survives the headless suite; no gate checks were weakened
- 2026-11-12 19:24 [builder gpt-sol-medium] Confirmed verification termination with exit 143 even while keeping the current turn active and waiting for completion. WP is already blocked by another session. Asset and core tests passed; no final demo or ownership gate pass is claimed. Resolve orchestration termination and concurrent verification before retrying
- 2026-11-12 19:35 [builder gpt-sol-medium] Verification completed with exit 0: asset core and demo suites passed; workspace format and clippy passed; WPO set status to review. Updated handoff with completed evidence.
- 2026-11-12 19:36 [runner] builder session ran on gpt-sol-medium
- 2026-11-12 19:36 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 19:36 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 19:41 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 19:41 [runner] review 1 requested changes: R1-F1, R1-F2, R1-F3
- 2026-11-12 19:41 [runner] round 2 started for builder code
- 2026-11-12 19:43 [builder gpt-sol-medium] Fixed all three blocking review findings; exact diagnostic regression and four core story tests passed; running required foreground verification
- 2026-11-12 19:55 [builder gpt-sol-medium] Foreground verify ended with exit 143 and no diagnostic output; focused tests passed; retrying required gate without implementation changes
- 2026-11-12 20:08 [builder gpt-sol-medium] Round 2 verification passed with exit 0; all crate tests, headless story dumps, formatting and workspace Clippy passed; WPO set status to review
- 2026-11-12 20:08 [runner] builder session ran on gpt-sol-medium
- 2026-11-12 20:08 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 20:08 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 20:12 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 20:12 [runner] review 2 requested changes: R1-F2, R2-F1
- 2026-11-12 20:12 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-12 20:16 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-12 20:16 [runner] re-evaluation decided revise
- 2026-11-12 20:16 [runner] round 3 started for builder code
- 2026-11-12 20:20 [builder gpt-sol-medium] Implemented structural RON locations and indexed validation context; demo reference regressions and asset suite passed; running required verification
- 2026-11-12 20:20 [runner] builder session ran on gpt-sol-medium
- 2026-11-12 20:20 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-12 20:20 [runner] round 3 started for builder code
- 2026-11-12 21:40 [orchestrator] unblocked: the builder's wpo verify (session 9e347519) passed after the runner had queued a new builder; that builder request (afe62291) was never launched and is cancelled. Status set to review so the next run re-verifies and reviews (review 3) without a builder.
- 2026-11-13 01:37 [runner] settled a builder session that outlived its runner (gpt-sol-medium): cancelled_by_operator
- 2026-11-13 01:37 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-13 01:37 [runner] check scope: whole workspace: README.md belongs to no package
- 2026-11-13 01:57 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 02:00 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 02:00 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-12 20:16)
Revised [WP-0049](docs/plan/wp/WP-0049-quests-and-dialogue.md) with structural source spans, exact coordinate rules, and regression tests for both open findings. Both are supported by AC1; repeated text-search patches failed the same precision requirement.

Criteria and review history are preserved. Whitespace and normalized integrity checks pass. Implementation tests were not rerun.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-12 19:41)
No open findings carried over from earlier reviews.

FINDING R1-F1 BLOCKING docs/plan/wp/WP-0049-quests-and-dialogue.md:108
  Basis: Try it command does not show the work. The review rule says "Check that the WP's '## Try it' section gives commands that exist and would show the work (a wrong or missing command is BLOCKING)". I ran `target/debug/oxel-demo headless --adapter software --script games/demo/tests/scripts/story.input.ron --out <scratch>/story`. It exited 0 and wrote only `run.txt`. No state dump came out, so the "final state dump includes Story…" that line 110 promises doesn't exist.
  Problem: the headless runner writes dumps only for `--dumps` or `--dump-every`. With `--dumps 2,8` it writes `state-000008.ron`, which holds `"Story": (quests: (quests: {"welcome": (stage: "gift", counts: [1], status: Completed)}, flags: {"welcomed": true}, items: {"token": 1}, …), dialogue: (dialogue: None, node: None))`. The overlay also only shows in `display-*.png` when `--display` is given.
  Fix: add `--dumps 2,8` to the command and name `target/story/state-000008.ron`. Optionally add `--shots 2,8 --display 1280x720` so the dialogue and journal overlay can be seen.

FINDING R1-F2 BLOCKING crates/oxel-asset/src/story.rs:162
  Basis: AC1 "Invalid dialogue nodes (dangling branch IDs, unknown items/quests) fail the build with exact error locations." I reproduced the wrong location on the real code path. A scratch crate called `oxel_asset::story::Story::load` on a copy of the demo's assets, with one change: `games/demo/assets/dialogue/welcome.ron` line 7 had `GiveItem("token", 1)` replaced by `GiveItem("gift", 1)`. The output was `…/assets/dialogue/welcome.ron:4:85: dialogue/welcome/node/greeting/choice/0: unknown item gift`. The bad effect is on line 7. Line 4 column 85 is the word "gift" inside the spoken text "Will you accept a small gift?".
  Problem: for unknown items and NPCs, the location comes from `text.find(name)` over the whole file. That returns the first occurrence of the name anywhere: in dialogue lines, in another node, or in a stage ID. A bare NPC number such as `1` is matched the same way. The more precise node and choice offset only applies when that search finds nothing. Nothing tests `load`'s line and column output at all; `validation_rejects_broken_branches_and_references` covers only `validate`'s field paths.
  Fix: search for the token only from the choice or stage offset onward (`text[choice_offset.or(node_offset)..]`), or better, record spans while parsing. Add a test that runs `load` on a temp dir and asserts the exact `file:line:column`.

FINDING R1-F3 BLOCKING crates/oxel-core/src/quest.rs:61
  Basis: a defect I reproduced on the real code path and data. I ran `target/debug/oxel-demo headless --adapter software --script <scratch>/repeat.input.ron --dumps 6,14`. The script presses Talk@1, ChooseFirst@3, ChooseFirst@5, Talk@7, ChooseFirst@9, ChooseFirst@11.
    - At tick 6: `items: {"token": 1}, journal: ["Collect the welcome token."]`, quest Completed.
    - At tick 14: `items: {"token": 2}, journal: ["Collect the welcome token.", "Collect the welcome token."]`.
  Problem: `enter` treats only an *Active* quest at the same stage as a no-op. A `SetQuestStage` effect on a completed quest therefore resets it to Active with zero counts. It pushes the journal entry again, and `update` then pays the stage rewards a second time. In the demo, every repeat of J then K re-runs the completed welcome quest and grants another token. That also breaks AC3's "recording journal entries", because the journal fills with duplicates.
  Fix: make `enter` refuse, or no-op, on a quest whose status is Completed or Failed, unless an explicit restart is authored. Alternatively, have validation reject `SetQuestStage` on a completed quest. Gate the demo's Accept choice on `QuestStageIs` or a flag, and add a test that re-runs the conversation.

FINDING R1-F4 NON-BLOCKING crates/oxel-asset/src/story.rs:343
  Basis: this matters for authoring diagnostics, the case AC1 is about.
  Problem: `unreachable node` and `cycle without exit` (line 324) name neither the node nor the cycle, and `load` maps both to line 1, column 1 of the file. In a large dialogue the author has to search by hand.
  Fix: include the first offending node ID in the path (`dialogue/{id}/node/{n}: unreachable`), so the existing node-offset lookup can locate it.

FINDING R1-F5 NON-BLOCKING crates/oxel-core/tests/story.rs:145
  Basis: test gap on AC3, "Quest stages progress automatically as objectives are satisfied".
  Problem: `world_objectives_and_stage_transition` uses a single stage with `next: None`, so nothing tests advancing to a successor stage. That path is untested: `enter(next)` after `Completed`, the new counts vector, and the second journal entry. The demo quest also has only one stage.
  Fix: give the fixture a second stage and assert the stage ID, the reset counts, both journal entries, and that the reward was applied once.

FINDING R1-F6 NON-BLOCKING crates/oxel-core/src/quest.rs:11
  Basis: the WP Context says `QuestLog` "tracks active, completed, and failed quests".
  Problem: nothing can ever set `Status::Failed`; there is no fail effect or condition. The `Status` variants, the `Event` enum and `demo::story::State` and `tick` also lack `///` docs. The Rust baseline says "`///` on every public item of a library".
  Fix: add a `FailQuest` effect, or drop `Failed` until it's needed, and document the public items.

FINDING R1-F7 NON-BLOCKING games/demo/src/story.rs:30
  Basis: wasted work every tick and every frame.
  Problem: `crate::assets::story()` re-parses the whole embedded RON story on every simulation tick (60 Hz) and again on every UI frame (`ui.rs:46`), even when no story component exists.
  Fix: cache the parsed story in a `LazyLock` in the generated code, or in `Demo`, and return a `&'static Story`.

FINDING R1-F8 NON-BLOCKING crates/oxel-asset/src/build.rs:331
  Basis: spec intent. The WP Context says the check is for "missing item IDs (from item table)".
  Problem: items are checked against a hand-kept `story-catalog.ron`, and `GiveItem` credits a separate story ledger, not the demo's `Inventory` (used in `outfit.rs`). The Handoff discloses this. Still, "receiving an item" in AC2 never reaches the game's inventory, and nothing enforces that the catalog matches the item table.
  Fix: leave as is for the engine. Optionally have the demo build check its item table against the catalog, or sync the ledger into `Inventory` in `story::tick`.

ORCHESTRATOR: the WP's Verify block doesn't run the demo's story path headlessly with dumps. Consider adding the corrected Try-it headless command, with `--dumps`, as evidence.

Where I found nothing:
- **Input actions:** indices 16–18 are unique and appended, so earlier recordings still map correctly.
- **Determinism:** only BTreeMap and BTreeSet are used, no transcendental functions, and dialogue effects apply atomically by cloning first.
- **Save and dump:** the "Story" component is registered for both. The mid-dialogue save test checks the dumps are equal after load.
- **Rebuilds:** the build script reruns on story edits, because the assets root directory is watched.
- **Dependencies:** no Cargo.toml or Cargo.lock changes.
- **README:** its key table and "Quests and dialogue" text match the code.
- **SPEC:** the 5.14 paragraph matches the implementation.
- **Overlay:** in `display-000002.png` it shows the speaker, the line and the K/L choices; after completion it shows the journal.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-12 20:12)
Review 2 of WP-0049 requests changes. R1-F1 and R1-F3 are fixed. R1-F2 is fixed on the line but still points at the wrong column. One new blocking finding: unknown-quest errors point at the wrong line.

RULING R1-F1 RESOLVED: Try it and Verify now pass `--dumps 2,8`. I ran `target/debug/oxel-demo headless --adapter software --script games/demo/tests/scripts/story.input.ron --dumps 2,8 --out target/story-review`.
- It wrote `state-000002.ron`, which has `dialogue: Some("welcome"), node: Some("greeting")`.
- It wrote `state-000008.ron`, which has `"welcome": (stage: "gift", counts: [1], status: Completed)`, `flags: {"welcomed": true}` and `items: {"token": 1}`.
- That matches what the Try it text says.

RULING R1-F2 STILL-OPEN: the line is now right, but the column still points at another token with the same name. A stage ID was one of the false matches the finding named.
- I reran the reviewer's exact case: a copy of the demo assets with `GiveItem("token", 1)` changed to `GiveItem("gift", 1)`, loaded through `Story::load` in a scratch crate.
- The error now reads `…/dialogue/welcome.ron:7:49: dialogue/welcome/node/greeting/choice/0: unknown item gift`.
- Line 7 is correct. Column 49 is the stage argument `"gift"` in `SetQuestStage("welcome", "gift")`, which is valid. The bad reference `GiveItem("gift"` starts at column 58 on that line.
- The cause is that the search for the quoted name is narrowed to the choice, but within the choice it still returns the first `"gift"`.
- Two other cases now locate correctly:
  - `HasItem("gift", 1)` in the farewell node gives 12:58.
  - `CollectItems("welcome", 1)` in the quest file gives 5:35, even though `"welcome"` appears earlier as the quest ID.
- Fix: search for the constructor together with the name (`GiveItem(`/`HasItem(`/`CollectItems(` followed by the quoted name), or record spans while parsing. Add the demo-asset case above to the regression test.

RULING R1-F3 RESOLVED: I reran the repeat case on the real demo with my own script: Talk@1, ChooseFirst@3, ChooseFirst@5, Talk@7, ChooseFirst@9, ChooseSecond@10, Talk@11, ChooseSecond@12, with dumps at 6, 9, 11 and 14.
- At every dump the state stays `items: {"token": 1}`, the journal holds one entry, and the quest stays `Completed`.
- Accept is hidden and refused on the second conversation, and Leave exits.
- `demo_conversation_cannot_repeat_rewards` and the two-stage case in `world_objectives_and_stage_transition` pass (oxel-core story tests: 4/4).

FINDING R2-F1 BLOCKING crates/oxel-asset/src/story.rs:213
  Basis: AC1 "Invalid dialogue nodes (dangling branch IDs, unknown items/quests) fail the build with exact error locations." I reproduced it on the real code path. In a copy of the demo assets, I changed `SetQuestStage("welcome", "gift")` to `SetQuestStage("welcom", "gift")` in `dialogue/welcome.ron` line 7, then ran `Story::load`. The output was `…/dialogue/welcome.ron:6:14: dialogue/welcome/node/greeting/choice/0: unknown quest/stage welcom/gift`.
  Problem: the bad quest reference is on line 7. Line 6, column 14 is the choice's `text:` field, because unknown-quest errors carry no name to search for and fall back to `choice_offset`. The same applies to `QuestNotStarted` and `QuestStageIs` conditions. The choice is also found by counting `text:` matches after the node (line 209), so a spoken line containing `text:` would shift it to the wrong choice.
  Fix: locate quest references the same way as items (constructor plus the quoted quest ID, searched from the choice or stage onward), or record spans while parsing. Add a `load` test that asserts the exact `file:line:column`.

FINDING R2-F2 NON-BLOCKING crates/oxel-core/src/quest.rs:76
  Basis: robustness of authored data. A dialogue author can trip this, and validation does not catch it.
  Problem: `enter` now returns `Err("quest … is terminal")`. `select` passes that error up (line 106), and `games/demo/src/story.rs:36,49,55` turns it into an error from the whole simulation tick. Any choice with `SetQuestStage` that isn't gated by `QuestNotStarted`/`QuestStageIs` would therefore abort the game once its quest completes. The demo data is gated, so it doesn't happen today. Separately, a stage whose `next` is its own ID makes `enter` a no-op while the quest stays Active, so its rewards are paid again on every update. Validation accepts that too.
  Fix: make `SetQuestStage` on a terminal quest a no-op in `effect`, or reject ungated `SetQuestStage` choices and self-successor stages in `validate`.

ORCHESTRATOR: R1-F4 (unreachable or cycle errors land on 1:1), R1-F6 (`Status::Failed` can never be set) and R1-F7 (the story RON is parsed again every tick and every frame) are still present. They were non-blocking and need no answer, but are worth a follow-up WP if the story system grows.

Where I found nothing:
- **Diagnostics:** dangling branch locates exactly at 6:14 (the `next: Some("farewel")` line is the choice line here).
- **Saves and dumps:** the save round-trip is unchanged and the demo cursor test passes.
- **Determinism:** no new hash maps, wall-clock reads or transcendental functions in the round 2 changes.
- **UI:** choices are labelled by authored index (K/L), so the L-only re-greeting lines up with `ChooseSecond`.

VERDICT: CHANGES_REQUESTED
### Review 3, round 2 (claude-opus-high for review, 2026-11-13 02:00)
RULING R1-F2 RESOLVED: Source locations now come from a structural walk of the RON tokens (`crates/oxel-asset/src/story/locations.rs:4`), keyed by indexed field paths that `validate_at` sets for each condition, effect and objective (`crates/oxel-asset/src/story.rs:439-504`). They no longer come from name searches. I counted the demo assets by hand. In `dialogue/welcome.ron` line 7, `GiveItem` starts at column 58 and `SetQuestStage` at column 24. On line 6, `QuestNotStarted` starts at column 52. On line 12, `HasItem` starts at column 50. Line 2 has `npc: 1` with its value at column 25. In `quest/welcome.ron` line 5, `CollectItems` starts at column 22. These match the expected values in `demo_source_locations` (`story.rs:45-213`). That test copies the real demo assets, mutates them with `GiveItem("gift", 1)`, and gets `7:58`. It also covers a valid preceding `GiveItem("token")`, a raw string and a nested comment containing `GiveItem("gift"`, `é` before the reference, `GiveItem ( "gift"` with extra spaces, and a later stage. `cargo test -p oxel-asset story` passed 2 of 2. I also ran my own scratch crate against `Story::load`. CRLF line endings still give `7:58`. A float tuple and a `TalkToNpc` before the bad `CollectItems` give `5:74`, which is correct. A second dialogue file whose spoken line contains `GiveItem("x", 1)` gives `zz.ron:1:153`, which is the real constructor.

RULING R2-F1 RESOLVED: Unknown-quest errors now carry their condition or effect index. The demo copy changed to `SetQuestStage("welcom", "gift")` reports `dialogue/welcome.ron:7:24: …/effects/0`. `QuestNotStarted("welcom")`, `QuestStageIs("welcom", "gift")` and `QuestStageIs("welcome", "bad")` each report `6:52`. Choices are now found by structural index, not by counting `text:`. All of these are asserted in `demo_source_locations`, which passes. A dangling `next` on its own line reports `8:3`, the opening quote.

FINDING R3-F1 NON-BLOCKING crates/oxel-asset/src/story.rs:424
  Basis: This is about the quality of error locations, which AC1 cares about. The precision contract covers reference errors, the re-evaluation note keeps R1-F4 non-blocking, and an empty quest is not a dialogue node, so this does not block. But round 3 made these errors point at the wrong place: before, they fell back to 1:1.
  Problem: `location` is a single variable that is updated as validation goes. Errors that don't set it themselves inherit whatever the last check left there. I reproduced three cases with my scratch crate:
  - **Wrong file:** a second quest file `quest/zzz.ron` containing `stages: []` reports `quest/welcome.ron:5:22: quest/welcome/stages/0/objectives/0: quest/zzz: invalid ID or empty stages`. That is a different file and a valid objective.
  - **Wrong node:** an unreachable `orphan` node added as `nodes/1` reports `welcome.ron:12:50: dialogue/welcome/nodes/2/choices/0/conditions/0: … unreachable node`. That is the valid `HasItem` on `farewell`.
  - **Unrelated condition:** a cycle without an exit lands on that same unrelated condition.
  Fix: Set `location` at the start of each quest and dialogue, before the `invalid ID or empty …` checks (`story.rs:424` and `story.rs:477`). Point the cycle and unreachable errors at the first offending node (`/nodes/{n}`), or clear the location so they fall back to the file alone.

FINDING R3-F2 NON-BLOCKING crates/oxel-asset/src/story/locations.rs:99
  Basis: The WP says "Existing RON syntax remains accepted", and ron 0.12 accepts the in-file `#![enable(implicit_some)]` extension.
  Problem: With that extension, `next: "farewel"` parses and fails as `dangling branch`. The location is missing, so `unwrap_or(0)` (`story.rs:360`) silently reports `welcome.ron:1:1` while the message names `…/next/0`. Reproduced: `…/dialogue/welcome.ron:1:1: dialogue/welcome/nodes/0/choices/0/next/0: … dangling branch`. The demo doesn't use this extension.
  Fix: When `…/next/0` is missing, fall back to `…/next`. Or reject the extension in story assets.

FINDING R3-F3 NON-BLOCKING docs/plan/wp/WP-0049-quests-and-dialogue.md:87
  Basis: The WP file should be accurate when it merges.
  Problem: The three round-3 steps are still `- [ ]`, although the Handoff says all three are done. I confirmed the regressions pass and the structural spans exist.
  Fix: Tick the three steps.

ORCHESTRATOR: R1-F4, R1-F6 and R1-F7, plus R2-F2 (an ungated `SetQuestStage` on a terminal quest aborts the tick), are still open and non-blocking. R3-F1 belongs in the same follow-up as R1-F4.

Where I found nothing:
- **Tokenizer:** strings with escapes, raw strings `r#"…"#`, nested block comments, line comments and the `#![…]` header are all skipped correctly. Columns count Unicode characters, and line counting works with CRLF. Floats and exponents inside constructor parentheses don't shift the indices of later siblings.
- **Build path:** `build.rs` calls the same `Story::load`, so build diagnostics get the same coordinates. Location data is kept only in `load` and stays out of the serialized `Story` and the saves.
- **Determinism:** only `BTreeMap` and `BTreeSet` are used, and nothing new touches the runtime or simulation.
- **R1-F1 and R1-F3:** both stay resolved. Round 3 did not change the Try it commands, the runtime or the demo assets. `cargo test -p oxel-core --test story` passed 4 of 4.
- **Dependencies:** Cargo.toml and Cargo.lock are unchanged. README and SPEC did not change in round 3.

VERDICT: PASS

## Try it

```sh
make run ARGS="play"
```
Press J for the guide, K to accept the token, and K again to leave. The bottom overlay shows dialogue choices and the quest journal. F5/F9 saves and restores the cursor and story progress.

```sh
make run ARGS="headless --adapter software --script games/demo/tests/scripts/story.input.ron --dumps 2,8 --out target/story"
```
The final state dump at `target/story/state-000008.ron` includes Story with the completed welcome quest, token count and welcomed flag.

## Handoff

Round 3 final WPO verification passed with exit 0 and status set to review. Asset, core and demo suites, the headless story run with dumps 2,8, workspace formatting and workspace Clippy with warnings denied all passed. WPO applied rustfmt to the two implementation files. Both open blocking findings are answered as fixed.

Round 3 replaces error-text searches with a RON-aware structural token walk and validation locations keyed by asset, node/stage index, choice index, field and reference index. Locations remain outside serialized data. Demo-copy regressions cover both open findings, every reference constructor, direct NPC and multiline next values, repeated constructors, a later stage, nested comments, raw and escaped strings, alternate whitespace and Unicode columns. The original focused test expected the old argument location and failed at the new constructor location before its assertion was updated. The asset suite passed 75 tests and one doctest before the final raw-string and later-stage cases were added; focused tests were rerun afterward. Existing runtime and rendering inputs are unchanged. Required WPO verification follows.

Round 2 final verification passed with exit 0 and WPO set status to review: asset, core and demo tests; headless story run with dumps 2,8; workspace format check; workspace Clippy with warnings denied. The first foreground attempt ended with exit 143 without diagnostics; the unchanged retry passed. All three blocking findings are answered as fixed.

Round 2: corrected Try it and Verify to request dumps from the headless story run. Scoped reference diagnostics to the current choice/stage and quoted item tokens, with an exact file/line/column regression test containing the same item name in earlier spoken text. Terminal quests reject stage entry; normal successor transitions retain Active status until the final stage. The demo acceptance choice requires QuestNotStarted, preventing repeat gifts. Added real demo conversation replay and two-stage progression regressions. Focused diagnostic test passed (1/1); core story tests passed (4/4). Required WPO verification follows.

Verification continuation: WPO verify completed with exit 0 and set status to review. All oxel-asset, oxel-core and oxel-demo tests passed, including all three story integration tests; workspace formatting and clippy with warnings denied passed. Earlier exit 143 interruptions came from competing verification runs stopped by the coordinator. No implementation changes were made during this continuation.

Implemented story schemas and build compilation, graph/reference validation, quest objective evaluation, dialogue effects, persistent cursor, demo UI hooks and story saves/dumps. Initial focused verification: cargo check -p oxel-core and cargo check -p oxel-demo passed; cargo test -p oxel-core --test story passed 3 tests. Story inventory is an ordered name/count ledger that games must synchronize with their own ItemTable/Inventory; the demo token is held in that ledger. The guide is a standalone sample conversation opened by J, rather than a proximity interaction with a village resident. Semantic diagnostics identify the asset and field path, with source coordinates for unknown items and NPCs; other semantic errors currently point to the start of the asset.
