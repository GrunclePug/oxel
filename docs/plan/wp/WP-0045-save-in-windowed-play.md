---
id: WP-0045
title: Save and load games from windowed play
milestone: M4
lane: life
status: todo
depends_on: [WP-0038, WP-0044]
builder: code
reviewer: review
owns: [crates/oxel-app/**, crates/oxel-core/src/save.rs, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Enable players to quick-save, quick-load, inspect saved games, and have autosaves created during interactive windowed play, writing atomically to `$XDG_DATA_HOME/<game>/saves`.

## Context
- Builds on WP-0028 ("Save and load the simulation exactly") and WP-0038 ("Draw the same frames after a load as in a straight run"). Both WP-0028 and WP-0038 left out windowed save paths (out of scope).
- **Paths**: Follows the Linux XDG Base Directory specification: `$XDG_DATA_HOME/<game>/saves/` (defaulting to `~/.local/share/<game>/saves/`).
- **Bindings & Actions**:
  - Quick-save (F5) writes `quicksave.ron` atomically via `save::write_atomic`.
  - Quick-load (F9) restores `quicksave.ron` into the running session without restarting the process.
  - Autosave: Creates periodic saves every N minutes (configurable in game settings, default 5 minutes) to rotating slots (`autosave_1.ron`, `autosave_2.ron`, `autosave_3.ron`).
- **Save management**:
  - `SaveManager` scans the save directory, reading headers (timestamp, game version, player level/name, play duration, thumbnail if present) without deserializing full entity world structures.
  - Save/Load UI menu (using WP-0044 UI layer) displaying list of saves with timestamps and delete/load controls.
- **Exact continuation in windowed play**: When loading from a running session, the session flushes input backlog, reloads chunks, rebuilds physics, and calls `Renderer::resume` (from WP-0038) so rendering continues without anchor or visual popping.

## Deliverables
- XDG save directory resolution and save slot management in `oxel-app`.
- Quick-save, quick-load, and periodic autosave timers in windowed session loop.
- Save file metadata header reader and save list API.
- In-game save/load UI menu integrating with WP-0044.
- Automated windowed session save/load tests.
- SPEC 5.10 and 5.20 updates.

## Steps
- [ ] Implement XDG save directory resolution and atomic save naming.
- [ ] Add quick-save (F5) and quick-load (F9) bindings to `Session`.
- [ ] Implement periodic autosave with rotating slots.
- [ ] Implement save metadata header reader and save list API.
- [ ] Build save/load menu UI using WP-0044 components.
- [ ] Add integration tests verifying windowed save/load cycle.

## Acceptance criteria
1. Pressing F5 creates an atomic save file under `$XDG_DATA_HOME/<game>/saves/`.
2. Pressing F9 in a running game immediately restores simulation and renderer state to the exact saved tick.
3. Autosave triggers every N minutes and rotates through slots without hitching interactive gameplay.
4. The save list UI displays all existing saves with formatted dates and allows loading any selected save.
5. Save corruption or power interruption is mitigated by `save::write_atomic` temporary file renaming.
6. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-app
cargo test -p oxel-demo
```

## Out of scope
- Cloud save synchronization.

## Progress log

## Review

## Try it

## Handoff
