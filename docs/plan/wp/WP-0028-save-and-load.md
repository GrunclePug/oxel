---
id: WP-0028
title: Save and load the simulation exactly
milestone: M4
lane: play
status: todo
depends_on: [WP-0027, WP-0021, WP-0029, WP-0031]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/game.rs, crates/oxel-core/src/sim.rs, crates/oxel-core/src/save.rs, crates/oxel-core/src/save/**, crates/oxel-core/src/lib.rs, crates/oxel-core/src/rng.rs, crates/oxel-core/src/combat.rs, crates/oxel-core/src/items.rs, crates/oxel-core/src/water.rs, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/**, crates/oxel-core/Cargo.toml, crates/oxel-physics/src/walker.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/tests/**, crates/oxel-app/src/headless.rs, crates/oxel-app/src/cli.rs, crates/oxel-app/src/session.rs, games/demo/src/**, games/demo/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
A game can save its whole simulation at any tick to a file and load it back, and the loaded run continues bit-identically to the run that never stopped: same dumps, same screenshots, from that tick on.

## Context
- SPEC 13's M4 outline lists "save and load (serde, atomic write)". Open-world games (the first is a large exploration RPG; later a GTA-like online game) need saving anywhere, autosaves, and, for networking later, the same "serialize the authoritative state" ability. Getting the shape right now is cheaper than retrofitting it onto many systems.
- What a save holds: the tick, the RNG state (5.3), every entity with its stable `EntityKey` and its saveable components, the key allocator, `AnimState`s, health and pending damage (WP-0027, `combat.rs`), walker state (velocities, grounded, stamina, gait), and the game's own state. What it does not hold: chunks (reloaded from their sources), render state, physics broad-phase internals that are rebuilt. Rapier: rebuild the physics world from saved component state and prove determinism holds (rapier's own state such as contact caches may matter for exact continuation: test it; if exact continuation requires rapier's serialized state, rapier supports serde: use it and say so).
- **Format:** versioned (a header with format version and the game's id and version), RON for readability in tests and a compact form if RON is too big or slow (measure on a few thousand entities); write to a temporary file and rename (code baseline: atomic writes). Loading a save of an unknown or newer version fails with a clear error; older versions get a migration hook the game provides (none yet).
- **Game side:** `Game` (game.rs) gains save/load of its own state; components are registered explicitly (no reflection or macros: CLAUDE.md "no macro magic"), e.g. a list of `(name, save fn, load fn)` per component type the game uses, with the engine's components registered by the engine.
- **Headless:** `oxel-app` headless runner gets `--save-at <tick> <path>` and `--load <path>`, so tests can check "run 600 ticks" equals "run 300, save, load, run 300" by dump and screenshot. The demo uses it in a test.
- Saves are the game's data, under `$XDG_DATA_HOME/<game>/saves` for windowed play (Rust baseline, Paths); headless takes explicit paths.

## Deliverables
- `oxel_core::save` with the format, registry, atomic write and version checks; walker, combat and anim state saved; headless flags; demo test; SPEC section.

## Steps
- [ ] Format, header, registry, atomic write; engine components.
- [ ] Physics rebuild and exact continuation; headless flags.
- [ ] Demo test and SPEC.

## Acceptance criteria
1. A demo test: running a walkthrough 600 ticks gives the same final dump and screenshot as running 300, saving, loading in a fresh process or runner, and running 300 more.
2. The same holds mid-fight (WP-0027's duel test scene) and mid-crossfade.
3. A truncated file, a wrong game id and a newer format version each fail to load with a message naming the problem (tests).
4. The write is atomic: a test shows a failed write leaves the previous save intact.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-physics
cargo test -p oxel-demo
```

## Out of scope
- Save UI, slots and autosave timing (game side), cloud saves, network state sync.

## Progress log

## Review

## Try it

## Handoff
