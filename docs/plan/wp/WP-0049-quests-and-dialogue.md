---
id: WP-0049
title: Drive quests and dialogue trees from validated text assets
milestone: M4
lane: life
status: todo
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

## Deliverables
- Quest and dialogue RON formats with build-time validation in `oxel-asset`.
- `QuestManager` and `DialogueRunner` in `oxel-core`.
- UI presentation overlay hooks in `oxel-app` / `games/demo`.
- Serialization and dump integration for quests and dialogue state.
- Automated determinism and branching dialogue tests.
- SPEC updates.

## Steps
- [ ] Design quest and dialogue tree RON schemas in `oxel-asset`.
- [ ] Implement build-time validation checking graph connectivity and cross-references.
- [ ] Implement quest state machine and objective progress evaluator in `oxel-core`.
- [ ] Implement dialogue tree traversal, condition checks, and effect execution.
- [ ] Connect dialogue choices and quest journal to WP-0044 UI layer.
- [ ] Add serialization and state dump coverage; write unit and integration tests.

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
```

## Out of scope
- Voice acting audio integration (audio player hooks in WP-0051).
- Localization / translation tables (strings are UTF-8 in asset files).

## Progress log

## Review

## Try it

## Handoff
