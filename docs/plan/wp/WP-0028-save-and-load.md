---
id: WP-0028
title: Save and load the simulation exactly
milestone: M4
lane: play
status: done
depends_on: [WP-0027, WP-0021, WP-0029, WP-0033]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/game.rs, crates/oxel-core/src/sim.rs, crates/oxel-core/src/save.rs, crates/oxel-core/src/save/**, crates/oxel-core/src/lib.rs, crates/oxel-core/src/camera.rs, crates/oxel-core/src/rng.rs, crates/oxel-core/src/combat.rs, crates/oxel-core/src/items.rs, crates/oxel-core/src/water.rs, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/**, crates/oxel-core/Cargo.toml, crates/oxel-physics/src/walker.rs, crates/oxel-physics/src/melee.rs, crates/oxel-physics/src/lib.rs, crates/oxel-physics/tests/**, crates/oxel-app/src/headless.rs, crates/oxel-app/src/cli.rs, crates/oxel-app/src/session.rs, games/demo/src/**, games/demo/tests/**, SPEC.md]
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

- **Orchestrator (2026-11-09):** the owns additions `crates/oxel-core/src/camera.rs` and `crates/oxel-physics/src/melee.rs` are approved (camera rig and swing state must be saved). The windowed save path under `$XDG_DATA_HOME` is out of scope here; the first game's save UI WP will add it.

## Deliverables
- `oxel_core::save` with the format, registry, atomic write and version checks; walker, combat and anim state saved; headless flags; demo test; SPEC section.

## Steps
- [x] Format, header, registry, atomic write; engine components.
- [x] Physics rebuild and exact continuation; headless flags.
- [x] Demo test and SPEC.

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
- 2026-11-09 20:08 [runner] round 1 started for builder code-hard
- 2026-11-09 20:21 [builder claude-opus-medium] Step 1 mostly done: oxel_core::save (format, header, registry, GameState, atomic write, version checks), Game trait hooks, SimRunner save/load, Health and Damages Deserialize, tests in crates/oxel-core/tests/save.rs and inline save tests pass. Headless CLI flags parsed but headless.rs not wired. Next: physics Deserialize, headless wiring, duel and demo tests, SPEC. Blocker: Walker restore needs Deserialize on PlayerRig in crates/oxel-core/src/camera.rs and Swing in crates/oxel-physics/src/melee.rs, neither in owns
- 2026-11-09 20:22 [runner] builder session ran on claude-opus-medium
- 2026-11-09 20:22 [runner] builder session handed off (the claude 5h usage window is at 89% and burning 0.90%/min: about 10 min to its cap, which will cut this session off); round not counted; a fresh session continues from its handoff
- 2026-11-09 20:22 [runner] round 1 started for builder code-hard
- 2026-11-09 21:11 [builder agy-gemini-flash-high] WP-0028: implement save and load with bit-identical continuation
- 2026-11-09 21:15 [runner] builder session ran on agy-gemini-flash-high
- 2026-11-09 21:15 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 21:15 [runner] no route for the reviewer (review): no route left for 'review'. Failed here: none. Unavailable: agy-opus-5.5-high: agy 3p-weekly 93% >= 85%; claude-opus-high: 5h 91.0% >= 85%; claude-opus-xhigh: 5h 91.0% >= 85%; claude-opus-medium: 5h 91.0% >= 85%; agy-opus-5.5-medium: agy 3p-weekly 93% >= 85%; round not counted; status review; run stopped
- 2026-11-09 23:02 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-09 23:02 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 23:14 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 23:14 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-09 23:14 [runner] round 2 started for builder code-hard
- 2026-11-09 23:15 [builder claude-opus-medium] Round 2: fixed R1-F1 README flags and R1-F2 fallible component_as with demo test; also R1-F3 spec measurement line and R1-F9 test rename. Next: verify
- 2026-11-09 23:20 [runner] builder session ran on claude-opus-medium
- 2026-11-09 23:20 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-09 23:21 [runner] reviewer session ran on claude-opus-high
- 2026-11-09 23:21 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-09 23:14)
I found two blocking problems: the README's headless flag table wasn't updated, and loading a save with an unknown prop name crashes the demo. Everything else holds up.

**What I ran:**
- `make lint` passed.
- `make test` passed. The workspace tests stage finished, because the doc-test stage that follows it ran with 0 failures.
- `cargo test --release -p oxel-demo --test headless save_and_load` passed in 96.9 s.
- The 5,000-entity measurement gave 1,554,059 bytes in both builds. Writing took 168 ms and reading 358 ms in debug, and 54.5 ms and 155.9 ms in release.
- A headless tour run to tick 602 shows `previous: Some(..)`, `fade: 8`, `fade_start: (601)` at tick 602. So that save point really is mid-crossfade.

**Acceptance criteria:**
1. Met: `games/demo/tests/headless.rs` runs 610 ticks straight, then loads the tick-300 save in a fresh process and compares the dump and screenshot at 600.
2. Met: the duel saves at ticks 8, 32 and 50 continue tick by tick, and the demo continues from a save at tick 602. The duel scene has no renderer, so it only compares dumps.
3. Met: `bad_saves_fail_naming_the_problem` covers a wrong game, a newer and an older format, a newer and an older data version, an unknown component, a malformed file, and truncation at 16 cut points.
4. Met: `a_failed_write_leaves_the_previous_save` covers a failure halfway through a write and a failure before it starts.
5. Met: lint and tests pass, as above.

**Where I found nothing wrong:**
- **Save format:** saving entities archetype by archetype, rebuilding empty archetypes, the key allocator, and the RNG and tick.
- **Errors and migration:** header checks, the migration path, and the unregistered-component error.
- **Headless loop:** the start tick, reading frame `t-1`, writing the save after the dump, `prev == curr` after a load, and the order of saving relative to dumps.
- **Rebuilds on load:** the demo's collider rebuild (props sorted by key, the same order `new` used), and the duel's hit-capsule rebuild and `Damages` state.
- **Rapier:** rebuilding the physics world without its serialized state is enough; the 600 and 610 dumps and screenshots match.
- **Spec and Try it:** the SPEC's command-line text and registry claims match the code, the 5.14-after-5.19 ordering follows the existing pattern, and the Try it commands exist and exercise the work.
- **Cargo.lock:** it only adds `tempfile`, which follows from the WP's `Cargo.toml` change.

FINDING R1-F1 BLOCKING README.md:143
  Basis: ~/code/CLAUDE.md, "Before you finish": "If the change affects anything the README documents (features, flags, environment variables, keybindings, requirements), update the README in the same change."
  Problem: The README's `headless takes these:` table (README.md:145-161) lists every headless flag, but this change adds `--save-at TICK PATH` and `--load PATH` (crates/oxel-app/src/cli.rs:120-125) and neither is in it. README.md:90 also says `run.txt` holds the seed, but with `--load` it now writes `load: <path>` instead (headless.rs:323-327).
  Fix: Add rows for `--save-at` (repeatable, writes the save atomically after tick TICK) and `--load` (starts from the save's tick and conflicts with `--seed`), and mention the `load:` line in `run.txt`.

FINDING R1-F2 BLOCKING games/demo/src/lib.rs:175
  Basis: ~/code/rust/CLAUDE.md, "Rust conventions": "Panics: no `unwrap()` outside tests. Use `expect("...")` only for an invariant that can't fail, and make the message state the invariant. A panic means a bug, never bad input."
  Problem: `prop_from_save` calls `panic!("unknown prop model {}", s.name)` when a save names a model that isn't in the assets. A save is an input file: it can be hand-edited, or written by an older build before a model was renamed. Running `oxel-demo headless --load` on such a file crashes the process instead of failing with an error. The cause is in the engine API: `Registry::component_as` takes `from: fn(S) -> T` (crates/oxel-core/src/save.rs:262), which cannot fail, so a game has no way to reject bad saved data.
  Fix: Make `component_as`'s `from` return `Result<T, String>`, map the error into `SaveError::Deserialize` or `Malformed` in the load closure (save.rs:288-294), and have `prop_from_save` return an error for an unknown name.

FINDING R1-F3 NON-BLOCKING SPEC.md:202 (5.19 "Measurements")
  Basis: The spec records a measurement, and the description should match the code that produced it.
  Problem: The spec says "5,000 entities with 3 components (key, position, health, memory)". That names four items, and the test (crates/oxel-core/src/save.rs:672) actually saves `Body`, `Health` and `AnimState` plus the key. The timings (~61 and ~157 ms) are release-build numbers; debug measures 168 and 358 ms, and the spec doesn't say which build.
  Fix: Change the line to "5,000 entities with a key, a 5-field body, Health and AnimState; release build: 1.55 MB, write ~55 ms, read ~156 ms".

FINDING R1-F4 NON-BLOCKING crates/oxel-core/src/camera.rs:193
  Basis: A determinism trap for the next game that saves a `Walker`.
  Problem: `PlayerRig.view` is still `#[serde(skip)]`, but `body_view` reads it (camera.rs:308). `oxel_physics::register` registers `Walker` as a whole, so a game that relies on it loads a third-person walker with `view: None`. That gives a distance of 0, so the body is drawn fully faded (`fade: 16`) in the load tick's snapshot, and the carried light is placed wrongly on the first tick. The demo avoids this only by hand, with `set_view` from its own `CameraSave` (games/demo/src/lib.rs:441-446).
  Fix: Save the view through the registry entry (for example `component_as` for `Walker` with the camera included), or document on `register` that games must restore it.

FINDING R1-F5 NON-BLOCKING crates/oxel-core/src/camera.rs:79,193-194 and :444-448
  Basis: The change weakens encapsulation without needing to.
  Problem: `ThirdPersonRig.current` and `PlayerRig.mode`, `toggled`, `blend` and `view` were made `pub`, but `Deserialize` doesn't need public fields. `view` is now both public and wrapped by the new `view()`/`set_view()`, so outside code can break the blend invariants.
  Fix: Put the fields back to private and keep only `set_view`.

FINDING R1-F6 NON-BLOCKING crates/oxel-core/src/save.rs:380-406
  Basis: Query order is a determinism invariant (SPEC 5.2) that this module says it preserves.
  Problem: `write` drops two kinds of empty archetype: ones without a key, and keyed ones holding an unregistered type. `restore` therefore doesn't recreate them. If an entity enters one of those type sets after a load, hecs creates the archetype at the end, so queries visit it at a different position than in the run that never stopped. Nothing in the repo hits this today.
  Fix: Record skipped empty archetypes as placeholders, or make an unregistered type an error even when its archetype is empty.

FINDING R1-F7 NON-BLOCKING crates/oxel-app/src/headless.rs:306-316, cli.rs:156-162
  Basis: CLI usability; mistakes fail silently or only after a long run.
  Problem: With `--load`, any `--shots`, `--dumps` or `--save-at` tick below the save's tick is silently skipped. `--save-at` with a game that doesn't save (`SAVES: None`) only fails when the save tick is reached, after rendering every tick before it.
  Fix: Validate the schedule against the start tick after loading, and reject `--save-at` up front when `G::SAVES` is `None`.

FINDING R1-F8 NON-BLOCKING crates/oxel-core/tests/hook_test.rs:1-13
  Basis: Test clarity.
  Problem: `save_kind_properties` only checks that a struct literal's fields read back. It tests nothing, and the file's name doesn't match its contents.
  Fix: Delete the file.

FINDING R1-F9 NON-BLOCKING games/demo/src/lib.rs:859
  Basis: The test's name doesn't match what it checks.
  Problem: `demo_save_and_load_continues_identically` compares only the dump at the save tick and never steps the loaded runner. The continuation is actually covered by the headless test.
  Fix: Step both runners some ticks and compare, or rename the test to `..._round_trips`.

FINDING R1-F10 NON-BLOCKING crates/oxel-core/src/save.rs:483-491
  Basis: The error messages should name the real problem (criterion 3 in spirit).
  Problem: `parse_error` labels any parse error whose span reaches the last line as `Truncated`. A corrupted closing bracket in a complete file is reported as "the save is truncated".
  Fix: Classify as truncated only on `ron::Error::Eof`, or when the error position is at the end of the text.

ORCHESTRATOR: The diff extends the WP's own `owns` line (adding `crates/oxel-core/src/camera.rs` and `crates/oxel-physics/src/melee.rs`). The builder logged both paths as blockers. If the orchestrator didn't approve this, it should confirm it, because only the orchestrator may change `owns`.
ORCHESTRATOR: The Context says saves go under `$XDG_DATA_HOME/<game>/saves` for windowed play, but nothing implements a windowed save path, and the Deliverables don't list one. Either add it to a later WP's scope, or state that it is out of scope here.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-09 23:21)
RULING R1-F1 RESOLVED: The README's headless table now has rows for `--save-at` and `--load` (README.md:161-162). The row text matches `cli.rs:120-125`: `--save-at` takes two values and can be given more than once, and `--load` has `conflicts_with = "seed"`. README.md:90 now describes the `load:` line in `run.txt`.

RULING R1-F2 RESOLVED: `Registry::component_as` now takes `from: fn(S) -> Result<T, String>` (crates/oxel-core/src/save.rs:260-275). When `from` fails, the load closure returns `SaveError::Malformed("component {name}: {msg}")` (save.rs:295-296). `component::<T>` passes `Ok`, so its behaviour is unchanged. `prop_from_save` (games/demo/src/lib.rs:168-183) now returns an error for an unknown model name and for an index that doesn't fit, and it no longer panics. The new test `a_save_naming_an_unknown_prop_model_fails_to_load` changes a saved model name and checks that the error names both `unknown prop model "no_such_model"` and `Prop`. It passes. I also ran `demo_save_and_load_round_trips`, oxel-core's `tests/save.rs` (5 tests) and `cli::tests::parses_saves_and_loads`, and all of them pass. SPEC 5.19's registry line now describes the fallible `from`, and its measurement line now names the release build and the real components, which also deals with R1-F3. `make lint` passes.

I found nothing new in the round-2 changes. That covers README.md, the `component_as`/`push` signature change in save.rs, the demo's `prop_from_save` and its two tests, and the SPEC 5.19 edits. The NON-BLOCKING findings from review 1 that weren't addressed (R1-F4 to R1-F8 and R1-F10) need no answer under the protocol, and I am not raising them again.

VERDICT: PASS

## Try it
```
cargo test -p oxel-core
cargo test -p oxel-physics
cargo test -p oxel-demo
```

## Handoff
