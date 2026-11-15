---
id: WP-0102
title: Fishing building blocks: cast, bite, catch window and catch table
milestone: M4
lane: skills
status: todo
depends_on: [WP-0101]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/fishing.rs, crates/oxel-core/src/water.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/tests/fishing*, crates/oxel-render/src/bobber.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/src/lib.rs, crates/oxel-render/tests/fishing*, games/demo/src/fishing.rs, games/demo/src/lib.rs, games/demo/data/fish*, games/demo/tests/fishing*, games/demo/tests/golden/fishing-*, SPEC.md, README.md, docs/fishing.md]
delegate: none
mode: single
skills: []
---

## Goal
A game can let a character cast a line into water, wait for a seeded bite, react within a catch window, and land a catch from a table the game supplies, with the bobber shown by the renderer. The minigame's feel and the fish stay in the game.

## Context
- Follows WP-0101 in the same lane. SPEC 5.17 (water bodies: `Water::at` gives the body and surface at a point), 5.18 (items; `ItemLog`), 5.7 (snapshots: what the renderer draws comes from the snapshot), 4 (saves, dumps, seeded RNG).
- **Casting:** a `FishingLine` component: cast from the character toward a target point; the line lands where the target meets a water surface, or fails cleanly if there's no water within the cast range. `Water::at` returns surface, depth and current but no body identity, and `None` at or above the surface: define a cast query (for example, a downward probe from above the target that finds the surface below), and a stable body identity the game supplies with its water bodies, extending `water.rs` as needed. State: casting, waiting, bite, reeling, done, with the bobber's position.
- **Bite and window:** a seeded bite timer per cast (from a seed the game passes, the water body and a per-body or per-kind rate the game supplies), then a catch window in ticks during which the game's input must react; react in the window and the catch is drawn from a runtime catch table the game supplies (item IDs and weights, validated when constructed: no zero total, no unknown items); react early or late and it's lost. Everything deterministic from the seed and the inputs.
- **Timing pinned:** casting and reeling take fixed game-set tick counts; the catch window is [bite tick, bite tick + window) in ticks; moving more than a game-set distance or cancelling ends the cast with no catch. Each is tested.
- **The catch** goes into the inventory through `ItemLog::pick_up`, with the same no-room handling as WP-0101.
- **Renderer:** the bobber's position and state go in the snapshot; the renderer draws a bobber (and a simple line) from them. Rendering never feeds back.
- **Saves and dumps:** a save at any state continues identically.
- **Demo:** cast into the village pool or the sea in a scenario (its own script, pins and a golden of the bobber).
- SPEC wording: decide with Sol at the time, under the owner's standing instruction.

## Deliverables
- The fishing component and its states, seeded bite and catch window, catch tables, snapshot and renderer bobber, saves and dumps, the demo scenario, SPEC text.

## Steps
- [ ] Cast onto water, states, bobber in the snapshot.
- [ ] Seeded bite, catch window, catch table, inventory.
- [ ] Renderer bobber; saves and dumps; demo scenario; SPEC.

## Acceptance criteria
1. Tests: a cast onto water lands on its surface; onto dry ground or out of range it fails cleanly; the bite tick is the same for the same seed and inputs; reacting inside the window catches from the table, outside it loses the fish; a full inventory follows the defined rule.
2. Saves in each state continue identically (dumps equal).
3. A golden shows the bobber on water, inspected; existing scenarios, goldens and dumps are unchanged. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- The minigame's feel, fish behaviour, rods or bait progression (the game's).

## Progress log

## Review

## Try it

## Handoff
