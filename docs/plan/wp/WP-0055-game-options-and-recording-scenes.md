---
id: WP-0055
title: Let games add command-line options and tag recordings with a scene
milestone: M4
lane: app
status: todo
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
- [ ] Add the entry point, and move `run` and `run_with` onto it.
- [ ] Add the optional scene to `InputScript` and `Client`; record it; check it in `replay` and `headless`.
- [ ] Move the demo onto its own parser with `--island` and two scenes.
- [ ] Add the tests, and update SPEC and README.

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

## Review

## Handoff
