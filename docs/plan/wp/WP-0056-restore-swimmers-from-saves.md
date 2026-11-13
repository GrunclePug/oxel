---
id: WP-0056
title: Restore swimmer state from saves
milestone: M4
lane: play
status: done
depends_on: []
builder: code-simple
reviewer: review
owns: [crates/oxel-physics/src/swim.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
A game can keep a swimming or diving player in a save (SPEC 5.20) and load it back, continuing bit-identically, without copying the engine's swimmer schema.

## Context
- `oxel_physics::Swimmer` and `WaterMode` (`crates/oxel-physics/src/swim.rs`) derive `Serialize` but not `Deserialize`. `Walker`, the swimmer's first field, already derives both, and `oxel_physics::register` (`crates/oxel-physics/src/lib.rs`) registers `Character`, `Walker` and `Swing` as save components.
- Derive `Deserialize` for `WaterMode` and `Swimmer`, keeping every field: `walker`, `mode`, `velocity`, `speed`, `breath`, `head_under`, `drowning` and `owed`. Field names and the serialized form stay as they are, so dumps don't change.
- Register `Swimmer` in `oxel_physics::register` beside `Walker`, so a game whose entities carry a `Swimmer` component saves and loads it with no schema of its own. That doesn't change saves or dumps of games without swimmers. If a game keeps the swimmer inside its own component instead (as the demo's island does with `Player`), the derive alone is enough. Say in the Handoff which one the tests use.
- `PlayerRig.view` (`crates/oxel-core/src/camera.rs`) stays `#[serde(skip)]`. A game restores it after loading with `rig.set_view(Some(camera))`, as the demo does in its `Game::load` (`games/demo/src/lib.rs`). If SPEC 5.20 doesn't say so yet, add one sentence: the camera rig's view isn't saved, and the game restores it from its saved camera with `set_view`.
- The demo's island doesn't save, so the tests live in `oxel-physics` (`crates/oxel-physics/tests/swim.rs` already has a scripted swimming game, and `tests/duel.rs` shows a save and load through `GameState` and `Registry`).
- Keep the simulation rules (CLAUDE.md, "Determinism"): no `HashMap`, no wall-clock time, and no std float transcendentals.

## Deliverables
- `Deserialize` for `Swimmer` and `WaterMode`, and `Swimmer` registered as a save component.
- Round-trip and continuation tests, and the SPEC sentence if it's missing.

## Steps
- [x] Add the derives and the registration.
- [x] Add the round-trip test and the save-and-continue test, and the SPEC sentence.

## Acceptance criteria
1. A test round-trips a `Swimmer` in each `WaterMode` through RON (`ron::to_string`, then `ron::from_str`). Its non-default fields (velocity, breath below full, `head_under`, a non-zero `drowning` and `owed`) come back equal, compared with `==`.
2. A test runs the scripted swimming game straight through, and again saved and loaded at a tick at the surface (`Swimming`) and at a tick under water (`Diving`, with breath below full). From the load tick onwards, its state dumps match the straight run exactly.
3. Existing dumps and goldens are unchanged, and `cargo test -p oxel-physics` and `cargo test -p oxel-demo` pass.
4. SPEC 5.20 lists `Swimmer` among the components `oxel_physics::register` registers, and says the rig's view is restored with `set_view`.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-physics
```

## Out of scope
- Saving the island demo, or changing any swimming rule.
- Saving `PlayerRig.view`.

## Progress log
- 2026-11-11 18:36 [runner] round 1 started for builder code-simple
- 2026-11-11 18:41 [builder agy-flash-high] Derived Deserialize for WaterMode and Swimmer, registered Swimmer in oxel_physics::register
- 2026-11-11 18:56 [builder agy-flash-high] Added ron round-trip and mid-swim save continuation tests, updated SPEC 5.20
- 2026-11-11 18:57 [runner] builder session ran on agy-flash-high
- 2026-11-11 18:57 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-11 18:57 [runner] independent review: routes of gemini models are left out (the builder's)
- 2026-11-11 19:18 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-11 19:18 [runner] verified and review passed; done

## Try it
```
cargo test -p oxel-physics --test swim
```
All 4 tests pass: scripted swimming replay, surface swimming without drowning, ron round-tripping in each WaterMode, and mid-swim save/load continuation.

## Review
### Review 1, round 1 (gpt-sol-xhigh for review, 2026-11-11 19:18)
No findings in correctness, spec conformance, test coverage, documentation, or determinism.

Validation passed: documented Try it command (4 tests), `make lint`, and `make test` (546 passed, 7 ignored, 0 failed).

VERDICT: PASS

## Handoff
- Derived `Deserialize` for `WaterMode` and `Swimmer` in `crates/oxel-physics/src/swim.rs`. All fields are preserved: `walker`, `mode`, `velocity`, `speed`, `breath`, `head_under`, `drowning`, `owed`.
- Registered `Swimmer` in `oxel_physics::register` (`crates/oxel-physics/src/lib.rs`) alongside `Character`, `Walker`, and `Swing`.
- Updated `SPEC.md` section 5.20 to list `Swimmer` among the registered physics components and noted that `PlayerRig.view` is not saved and restored with `rig.set_view(Some(camera))`.
- Added tests in `crates/oxel-physics/tests/swim.rs`:
  - `swimmer_in_each_water_mode_round_trips_through_ron`: tests round-tripping a `Swimmer` in each `WaterMode` (`Walking`, `Wading`, `Swimming`, `Diving`) with non-default fields (velocity, breath below full, `head_under`, non-zero `drowning` and `owed`), asserting equality with `==`.
  - `mid_swim_saves_continue_identically`: tests saving and loading mid-swim both at the surface (`Swimming` at tick 4) and underwater (`Diving` with breath below full at tick 60), verifying that all dumps match the straight run bit-identically from the load tick onwards.
- The tests attach `Swimmer` directly as an entity component via `sim.spawn((Swimmer::new(...), Health::new(...)))`, using the engine registration in `oxel_physics::register`.
