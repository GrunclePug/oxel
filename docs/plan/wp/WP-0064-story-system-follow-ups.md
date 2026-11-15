---
id: WP-0064
title: Fail quests, locate dialogue graph errors and parse the story once
milestone: M4
lane: life
status: done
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
- [x] Demo quest that can fail; scripts and dumps; SPEC and README.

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
- 2026-11-13 05:50 [runner] round 1 started for builder code
- 2026-11-13 06:00 [builder claude-opus-low] Located errors, terminal no-op, FailQuest, parse once, items via item table into pack, demo refusal, SPEC and README done; running verify
- 2026-11-13 06:16 [runner] builder session ran on claude-opus-low
- 2026-11-13 06:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 06:16 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-13 06:17 [reviewer gpt-sol-xhigh] Paused at the orchestrator request. Done: read the entire UTF-8 review request e2acb7e4fb1d389db33a5e11253f7948.prompt.md in chunks, including WP-0064, its acceptance criteria, review protocol, complete supplied diff and symbol-use index; read the wp-orchestration SKILL.md. Half done: substantive review has not started; no spec/caller inspection, verification commands, Try it checks, findings, or verdict completed. No repository files edited, no commits or pushes, no status changes, and no workers started. Next: resume review 1 against base 498ccf78a9bf; read relevant spec sections and WP-0049 handoff, inspect contracts and callers where the supplied diff leaves questions, check acceptance criteria and Try it commands, then return findings R1-F1 onward and the required verdict. Existing Verify success is reported by the runner and has not been independently rerun in this session.
- 2026-11-13 09:22 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-13 09:22 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 09:22 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-13 09:22 [runner] paused at the orchestrator's request before its next session; round not counted; status review
- 2026-11-13 12:09 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-13 12:09 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 12:09 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-13 12:13 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-13 12:13 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-13 12:13 [runner] round 2 started for builder code
- 2026-11-13 12:15 [builder gpt-sol-medium] Fixed R1-F1 with shared item declarations and catalog rejection regression; fixed R1-F2 play command and checked its help; running verification
- 2026-11-13 12:15 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 12:15 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 12:15 [runner] round 2 started for builder code
- 2026-11-13 12:16 [builder gpt-sol-medium] Resumed round 2 and confirmed shared item declarations and corrected play command; running required verification; no blockers
- 2026-11-13 12:32 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 12:32 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 12:32 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 12:34 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 12:34 [runner] verified and review passed; done

## Review
### Review 1, round 1 (gpt-sol-xhigh for review, 2026-11-13 12:13)
FINDING R1-F1 BLOCKING games/demo/build.rs:16  
  Basis: AC5: “an unknown item ID fails the build against the item table”.  
  Problem: Build validation reads the independently maintained `ITEM_NAMES` whitelist, never `outfit::ITEMS`. The actual item definitions and IDs remain separate. Removing a definition while retaining its name still passes asset compilation; delivery then silently requeues `UnknownItem` forever. The consistency unit test does not make this fail the build, contrary to the README and Handoff.  
  Fix: Derive runtime definitions and build-time names from one item declaration, and test rejection against that shared source.

FINDING R1-F2 BLOCKING docs/plan/wp/WP-0064-story-system-follow-ups.md:83  
  Basis: The Try it command `make run ARGS="play"` names a nonexistent subcommand.  
  Problem: Running `target/debug/oxel-demo window --help` returned exit 2: `error: unrecognized subcommand 'window'`. The documented interactive demonstration cannot start.  
  Fix: Replace `window` with `play`; `target/debug/oxel-demo play --help` succeeds.

FINDING R1-F3 NON-BLOCKING games/demo/src/ui.rs:52  
  Basis: The demo’s existing Leave response becomes inaccessible before accepting or refusing.  
  Problem: The greeting now has three available choices, but presentation and input expose only the first two. Leave is hidden, so closing this conversation requires completing or failing the quest.  
  Fix: Provide a way to select Leave while all three responses are available.

FINDING R1-F4 NON-BLOCKING crates/oxel-asset/src/story.rs:618  
  Basis: Cycle diagnostics should identify the cycle accurately.  
  Problem: `stuck` contains every node unable to reach an exit, including predecessors outside a cycle. For `greeting → loop → spin → loop`, the diagnostic points at `greeting` and describes it as part of the cycle.  
  Fix: Extract an actual cycle and locate its first member.

No further findings in terminal quest handling, failure persistence, shared story initialization, public API documentation, or determinism.

Independent checks passed: asset location regression (1 test), core story suite (6), demo failure/save replay (1), and demo parsing/inventory tests (3). Headless replay exited 0 and produced the expected token inventory entry and Completed story dump. `git diff --check` passed. The runner’s full Verify results were accepted without repeating them. No source files were edited.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-13 12:34)
**Review 2 of WP-0064: PASS.** Both blocking findings from review 1 are fixed, and I found nothing new that blocks. I didn't edit any files.

RULING R1-F1 RESOLVED: `games/demo/src/item_names.rs` now has one `definitions()` declaration that both sides use. The build script includes that file and gets its item names from `ITEM_NAMES`, which comes from `definitions()`. `outfit::ITEMS` is built from the same `definitions()`, and `story_item` looks names up in `ITEM_NAMES`, so the item table and the names checked at build time can no longer drift apart. The headless replay put the token, item `(5)`, into the pack, and the Story dump showed `items: {"token": 1}` and `Completed`.

RULING R1-F2 RESOLVED: `target/debug/oxel-demo play --help` exits with code 0, and Try it now uses `make run ARGS="play"`.

FINDING R2-F1 NON-BLOCKING games/demo/src/outfit.rs:161
  Basis: The duplicate-ID check in `story_item_names_match_the_table` is weaker than it looks. It only passes today because the IDs happen to be declared in order.
  Problem: `sorted.dedup()` runs without sorting first, so it only removes duplicates that sit next to each other. A duplicate `ItemId` declared out of order (for example `[1, 2, 1]`) would get past this assertion. It would only be caught later, if `ItemTable::new` rejects it.
  Fix: Call `sorted.sort_unstable()` before `dedup()`, or collect the IDs into a `BTreeSet` and compare lengths.

FINDING R2-F2 NON-BLOCKING docs/plan/wp/WP-0064-story-system-follow-ups.md:154
  Basis: The Try it comment describes the wrong sequence of key presses.
  Problem: "J, then L: … the guide only offers Leave" isn't what happens. Refusing has `next: None`, so pressing L closes the conversation. The guide only offers Leave after you press J a second time.
  Fix: Change the comment to "J, L, then J again: the journal stays empty and the guide only offers Leave".

Nothing new in:
- the asset error locations (all four located cases pass)
- the terminal no-op in `enter` and the self-successor rejection
- `FailQuest` validation and how failed quests save and replay
- the `LazyLock` that parses the story once
- `deliver` and the full-pack queue
- `skip_serializing_if` on `gives` (saves are RON through `one_line`/`RawValue`, so a missing field reads back as the default)
- `///` docs on the public quest and dialogue API
- determinism (only ordered collections; no wall-clock time)
- the README changes, which only cover what the WP changes

What I ran:
- `cargo build -p oxel-demo`: OK
- The Try it headless replay: exit 0. The tick-8 dump has the pack holding `(5)` and a Story entry matching the Handoff, with the welcome quest `Completed` and `items: {"token": 1}`.
- `cargo test -p oxel-asset errors_locate_their_own_node_and_file`: 1 passed
- The demo lib tests for refusal and resume, story, `outfit::tests::story*` and accepting the gift: 7 passed

I didn't re-run `make lint` or the full Verify suite; I'm relying on the runner's pass for those. R1-F3 and R1-F4 are still open as non-blocking.

VERDICT: PASS

## Try it
```
make run ARGS="headless --adapter software --script games/demo/tests/scripts/story.input.ron --dumps 2,8 --out target/story"
grep -o '"Outfit".*' target/story/state-000008.ron | head -c 400; echo
grep -o '"Story".*' target/story/state-000008.ron
cargo test -p oxel-asset errors_locate_their_own_node_and_file
cargo test -p oxel-demo refusing_fails_the_quest
make run ARGS="play"   # J, L, then J again: the journal stays empty and the guide only offers Leave
```
Look for: an `Outfit` entry whose pack holds item `(5)` (the token) and a `Story` entry with the welcome quest `Completed` and `items: {"token": 1}`; the asset test prints nothing on success, and its expected strings show each error's file, line, column and node ID.

## Handoff
- **Located errors (R1-F4, R3-F1).** `validate_at` resets the location at the start of every quest (`/id`, then `/stages`) and dialogue (`/id`, `/nodes`, `/npc`), so no error inherits another's. Unreachable nodes report `dialogue/{id}/node/{n}: unreachable` at `/nodes/{i}`; a cycle without exit reports its first stuck node there and lists every stuck node (`cycle without exit through loop, spin`). The three R3-F1 cases plus a self-successor stage are pinned with exact `file:line:column` in `oxel-asset` `story::tests::errors_locate_their_own_node_and_file`. The old combined messages `invalid ID or empty stages/nodes` are split into `invalid ID` and `empty stages`/`empty nodes`.
- **Terminal quests (R2-F2): chosen design is the no-op.** `QuestManager::enter` on a completed or failed quest returns `Ok(())` and changes nothing, so an ungated `SetQuestStage` can never stop the tick (test `failed_quest_saves_and_ignores_later_stage_changes`, and `world_objectives_and_stage_transition` now asserts the no-op). A stage whose `next` is its own ID fails validation (`stage names itself as next`).
- **Failure (R1-F6).** New `Effect::FailQuest(quest)`, validated against known quests. An active quest keeps stage and counts and becomes `Failed`; an unstarted one is recorded failed at its first stage; terminal ones stay. No fail condition (deadline) was added: it needs tick tracking the event model lacks, so it is not simple. Docs added on `Status`, `Event`, the error sections, and the demo's `State` fields.
- **Parse once (R1-F7).** `build.rs` now generates `pub fn story() -> &'static Story` backed by a `LazyLock`; callers pass the reference. Test `story::tests::the_story_is_parsed_once` (same instance on every call). The story dump after accepting the gift is pinned to the string recorded before this WP (`accepting_the_gift_dumps_as_before_and_fills_the_pack`).
- **Items (R1-F8).** Design: the game provides the catalog from its item table. `games/demo/src/item_names.rs` holds `ITEM_NAMES` (name, ItemId); `build.rs` `include!`s it and calls the new `oxel_asset::build::compile_with_items`, so an unknown item fails the build against the table (the catalog file now holds only NPC keys, and listing items there too is an error). `outfit::ITEMS` gains `TOKEN` (ItemId 5), and a unit test checks every name maps to a table entry. Why: build scripts can't read a Rust `LazyLock` table, the engine stays free of any game's items, and one const list is shared by both sides. `GiveItem` now queues into `QuestManager::gives`; `QuestManager::deliver` hands grants to the game in order and keeps what doesn't fit. The demo puts them into the player's pack and then writes the pack counts of story-mentioned items into `items`. Full pack: the grant stays queued, isn't counted, and goes in on the first tick there's room (`a_full_pack_keeps_the_gift_queued`).
- **Demo.** The guide's greeting gains choice 1 `Refuse the gift` (`FailQuest("welcome")`); `Leave` is now index 2. K/L now pick the first/second *available* response (UI labels follow), since L would otherwise never reach Leave; no existing script pressed L.
- **Dump changes.** `story.input.ron` dumps: tick 2 unchanged; tick 8 unchanged except a new `Outfit` resource (the pack now holds the token, so the outfit differs from the default). `QuestManager.gives` is skipped when empty, so Story entries are byte-identical. A failed quest dumps `status: Failed`.

Round 2: R1-F1 now derives both runtime definitions and build-time names from `item_names::definitions`; there is no independent name whitelist. R1-F2 uses the existing `play` subcommand.
