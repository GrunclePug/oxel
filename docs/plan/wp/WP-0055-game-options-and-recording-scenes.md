---
id: WP-0055
title: Let games add command-line options and tag recordings with a scene
milestone: M4
lane: app
status: done
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-app/src/lib.rs, crates/oxel-app/src/cli.rs, crates/oxel-app/src/headless.rs, crates/oxel-app/src/session.rs, crates/oxel-app/src/window.rs, crates/oxel-app/tests/**, crates/oxel-core/src/input.rs, crates/oxel-core/tests/**, games/demo/src/main.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game adds its own command-line options next to the engine's, and they show in `--help`. A recording names the scene it was made in, and replaying it in a different scene fails before the first tick with a clear message, instead of drifting silently.

## Context
- `oxel_app::run_with` (`crates/oxel-app/src/lib.rs`) builds `Cli::command()`, parses the arguments and dispatches to the private `play`, `replay` and `headless::run` runners, so a game can't add an option of its own. The demo works around it in `games/demo/src/main.rs`: it removes `--island` from the arguments before calling `run_with`. As a result `--help` doesn't list `--island`, and an option value spelled `--island` is swallowed. Other games on the engine have the same problem.
- **Game options.** Pick the simpler of these two and say why in the Handoff:
  - **A public entry point that takes a parsed `Cli`:** for example `oxel_app::run_cli::<G>(cli, &client) -> ExitCode`. The game defines its own clap `Parser` that flattens `oxel_app::Cli` (or its subcommand) beside its own options, parses, builds its `Client` from what it parsed, and calls the entry point. Check that clap 4 derive supports flattening a struct that holds a `#[command(subcommand)]` before relying on it, and fall back to having the game flatten `Command` if it doesn't.
  - **A hook on the clap command:** the game augments `Cli::command()` before parsing, then reads its own matches and dispatches.
- Either way, the new entry point keeps today's behaviour: `env_logger` set up once with the same default filter, errors printed as `<name>: <error:#>` to stderr, the same exit codes, and `--version` from the client. `run` and `run_with` stay, and become thin wrappers over it, so existing games keep compiling (SPEC 5.10's rule that new options get a default).
- **Scene identity.** `InputScript` (`crates/oxel-core/src/input.rs`) gets an optional `scene: Option<String>`. It is serialized only when present (`#[serde(default, skip_serializing_if = "Option::is_none")]`), so recordings and scripts without it parse and write exactly as today. Keep `InputScript::record(seed, frames)`'s signature, since games may call it, and set the scene by assigning the field or with a small setter. `Client` gets an optional scene with a default of none and a `.scene(..)` setter, and a game sets it from its own options. `play --record` writes the client's scene into the recording.
- **The check.** Before the first tick, `replay` and `headless --script` compare the script's scene with the client's:
  - If both are set and differ, fail with an error naming both, for example `recording is for scene "island", but this run is scene "gallery"`.
  - If the script has a scene and the client has none, that is also a mismatch, naming the scene as none.
  - **Compatibility:** a script without a scene (every recording and hand-written script today) is accepted in any scene, unchanged. Existing goldens, pinned dumps and scripts stay byte-identical.
- **Demo.** Move `--island` to a real option on the demo's own parser, so `oxel-demo --help` lists it. Give the gallery and the island scene identities (`gallery` and `island`), and set them on each client. Keep the existing demo commands working, including `--island` anywhere on the command line if that is cheap. If it isn't, say in the Handoff where it now has to go.
- SPEC: update 5.10 (the `Client`, `run_with` and the CLI), the CLI block and the `play`/`replay`/`headless` notes, and 9.8 (the optional `scene` field and the compatibility rule). Update the README's usage where the demo's `--island` is described.

## Deliverables
- The public entry point (or hook), with `run` and `run_with` built on it.
- `InputScript.scene`, the `Client` scene setter, recording of the scene, and the check in `replay` and `headless`.
- The demo on its own parser, with two scene identities.
- Tests, and the SPEC and README updates.

## Steps
- [x] Add the entry point, and move `run` and `run_with` onto it.
- [x] Add the optional scene to `InputScript` and `Client`; record it; check it in `replay` and `headless`.
- [x] Move the demo onto its own parser with `--island` and two scenes.
- [x] Add the tests, and update SPEC and README.

## Acceptance criteria
1. A test checks that the demo's help output (`--help`, through the binary or the clap command) lists `--island` and the engine's subcommands.
2. A test records or writes a script with `scene: "island"`, runs it headless with the gallery client, and checks that the run fails before simulating, with a message naming both `island` and `gallery`.
3. A test runs a scene-less script in both scenes and checks that it is accepted. Existing scripts, recordings, goldens and pinned dumps are unchanged, and `git diff` shows no changes under `games/demo/tests/golden`, `games/demo/tests/pinned` or `games/demo/tests/scripts`.
4. Unit tests in `oxel-core`: an `InputScript` without `scene` round-trips byte-identically through `to_ron`, and one with `scene` round-trips with it.
5. A recording made by `play --record` (or the session's recording path, tested headless) carries the client's scene.
6. `run` and `run_with` keep their signatures, and the exit codes and error format are unchanged.
7. SPEC 5.10 and 9.8 describe the entry point, the scene field and the compatibility rule. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-app
cargo test -p oxel-demo
```

## Out of scope
- Scene identity in save files.
- Any change to what a scene contains or how a game loads one.

## Progress log
- 2026-11-11 01:21 [runner] round 1 started for builder code
- 2026-11-11 01:23 [builder gpt-sol-medium] Added parsed CLI entry point and optional scene validation and recording propagation; next demo parser and tests
- 2026-11-11 01:23 [builder gpt-sol-medium] Added scene metadata, checks before GPU and simulation, recording test, legacy byte fixture and demo global option parser
- 2026-11-11 01:24 [builder gpt-sol-medium] Moved demo to flattened clap parser with global island option and documented scene identities
- 2026-11-11 01:24 [builder gpt-sol-medium] Added compatibility and pre-start failure tests and updated SPEC README and handoff; running required verification
- 2026-11-11 01:38 [builder gpt-sol-medium] Core app and demo suites passed; fixed clippy items-after-test-module by moving scene tests to file end; rerunning verification
- 2026-11-11 01:50 [runner] builder session ran on gpt-sol-medium
- 2026-11-11 01:50 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-11 01:50 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-11 01:52 [runner] reviewer session ran on claude-opus-high
- 2026-11-11 01:52 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-11 01:52)
FINDING R1-F1 NON-BLOCKING games/demo/src/main.rs:15
  Basis: SPEC 5.10 as changed by this WP says "Configure the parser with the client's name and version." Today the values match: `client::base()` uses `env!("CARGO_PKG_NAME")`/`env!("CARGO_PKG_VERSION")` from the same package. `oxel-demo --version` printed `oxel-demo 0.56.0`.
  Problem: `Options` hardcodes `name = "oxel-demo"` and its own `env!("CARGO_PKG_VERSION")` instead of taking them from the client. If the client's name or version ever changes, `--help`/`--version` and the `<name>:` error prefix (which still comes from `client.name`) would disagree.
  Fix: build the command with `Options::command().name(client.name).version(client.version)` and use `Options::from_arg_matches`, the same way `run_with` does. Or note in a comment that these must match `client::base()`.

FINDING R1-F2 NON-BLOCKING games/demo/tests/scenes.rs:15
  Basis: test safety. CLAUDE.md says tests run next to the live session, and a window in the live session is something to avoid.
  Problem: the `replay` branch starts the real binary in windowed replay mode. It passes today because `check_scene` fails before `window::run` (lib.rs:250). If that check ever moved or broke, this test would open a window in the user's live session and replay a 0-tick script, instead of failing cleanly.
  Fix: test the replay check without the window path (for example a `check_scene` unit test, already present, plus headless only). Or keep the binary test but put it behind the same guard the other windowed paths use.

FINDING R1-F3 NON-BLOCKING SPEC.md:327
  Basis: accuracy of the docs.
  Problem: 5.10 still says "Every game's `main` is one call, `oxel_app::run::<Demo>(...)`", but the demo now parses its own `Options` and calls `run_cli`. Similarly, `games/demo/src/main.rs:2` says `--island` works "anywhere on the command line". After `--` it is now a literal argument, which the WP's own test checks (main.rs:63).
  Fix: change the sentence to "a game's `main` is usually one call…" and mention `run_cli` as the path for games with their own options. Change the module doc to "before or after the subcommand".

Checked and found nothing wrong:
- **Entry point (AC6):** `run` and `run_with` keep their signatures. Logging switched from `init()` to `try_init()` with the same `warn` default. Errors still print as `<name>: {e:#}` with exit 1. Clap parse errors still exit 2 (no-args run gave exit=2).
- **Flattened `Cli`:** flattening keeps `subcommand_required` (the no-args run printed help and exited 2). `oxel-demo --help` and `make run ARGS="--help"` list `--island`, `play`, `replay` and `headless`, and `play --help` shows `--island` as a global option (AC1).
- **Scene check (AC2):**
  - In headless it runs before compile, GPU, assets and the output directory (headless.rs:30). In replay it runs before the sound bank and the window (lib.rs:250).
  - `cargo test -p oxel-demo --test scenes` passed. It checks exit 1, the exact message naming "island" and "gallery", and that the output directory doesn't exist.
- **Compatibility (AC3):**
  - `git diff --stat bea4746 -- games/demo/tests/{golden,pinned,scripts}` is empty, and no fixture script has a `scene` field.
  - Scene-less scripts run in the gallery through `headless.rs`/`record.rs` and on the island through `island.rs` (`headless --island`). Those tests are not ignored.
- **Round trip (AC4):** `to_ron` inserts `scene` only when it is `Some`, and the `seed:` line is always the first match of `    seed:`. The legacy bytes are pinned, and an escaped scene with a quote, backslash and newline round-trips. `cargo test -p oxel-core --lib input` passed (7 tests).
- **Recording (AC5):** `play` sets `session.set_scene(client.scene.clone())`, and `recording()` copies it. The session unit test checks this. Replay sessions still record nothing.
- **Determinism:** the change adds no hash maps, clocks or floats, and the simulation never reads the scene.
- **Lint and format:** `cargo clippy -p oxel-app -p oxel-core -p oxel-demo --all-targets --locked -- -D warnings` was clean, and `cargo fmt --all -- --check` was clean.
- **README:** the change only describes `--island` and scenes, which this WP adds. `Cargo.lock` is untouched.
- **Try it:** all three commands exist. `APP = oxel-demo`, so `make run` runs `cargo run -p oxel-demo`. The replay of the island recording fails before a window opens because of the check placement at lib.rs:250.

VERDICT: PASS

## Try it

```sh
make run ARGS="--help"
make run ARGS="play --island --record target/island.input.ron --ticks 60"
make run ARGS="replay target/island.input.ron"
```

Help lists --island and the engine subcommands. After closing the island run, replay without --island fails naming island and gallery before opening a window.

## Handoff

Chose the parsed Cli entry point: it keeps dispatch typed and lets clap derive compose game options without a command mutation hook. Verified installed clap derive supports flattening Args with subcommands; the demo parser test exercises that exact composition. Clap is re-exported to avoid adding a demo dependency outside the owned paths. The demo keeps --island global. run and run_with retain their signatures; run_cli initializes logging once with the existing warn default and preserves error formatting and exit codes.

Scene checks precede GPU, assets, terrain and simulation startup. Session recordings carry the scene set by play. Unit coverage pins the pre-change empty recording bytes, checks escaped scene round trips, recording propagation and all compatibility cases. Binary tests check gallery rejection for island scripts in headless and replay. Existing headless gallery and island tests exercise scene-less scripts in both scenes; their scripts, pinned dumps and goldens were not edited. No rendering inputs changed, so evidence was not regenerated.
