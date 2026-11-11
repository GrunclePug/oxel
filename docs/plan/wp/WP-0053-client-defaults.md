---
id: WP-0053
title: Give the client defaults so new options don't break games
milestone: M4
lane: app
status: done
depends_on: [WP-0045]
builder: code
reviewer: review
owns: [crates/oxel-app/src/lib.rs, crates/oxel-app/src/saves.rs, crates/oxel-app/tests/**, games/demo/src/main.rs, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game builds its `oxel_app::Client` by naming only the options it uses. Every new client option added later comes with a default, so games in other repositories keep compiling when the engine grows.

## Context
- `oxel_app::Client` is a struct with every field public and required: `name`, `version`, `assets`, `look`, `bindings`, `sounds` (WP-0051), `ui` (WP-0044) and `autosave_minutes` (WP-0045). Each new field has broken the barrow game (a separate repository on oxel) until it added the field by hand. Three times so far, and more WPs in this lane will add options (doors, NPCs, quests).
- Pick one way and say why in the Handoff:
  - **Required fields as arguments:** `Client::new(name, version, assets)` takes the fields with no sensible default, plus chained setters (`.look(..)`, `.bindings(..)`, `.sounds(..)`, `.ui(..)`, `.autosave_minutes(..)`).
  - **Defaults with struct update:** a `Client::defaults(name, version, assets)` returning the struct, used with Rust's struct update syntax (`Client { bindings: B, ..Client::defaults(...) }`).
- Either way, the defaults are: `Look::default()`, no bindings beyond the runner's, an empty sound bank (`fn` returning an empty `SoundBank`), no UI, and `saves::AUTOSAVE_MINUTES`.
- No macros or builder crates (CLAUDE.md). Keep it plain Rust.
- Update the demo's `main.rs`, the doc comment's one-line example in `lib.rs`, SPEC (the `oxel-app` section that describes `Client`) and the README. State in SPEC the rule that new client options get a default.

## Deliverables
- The constructor, the demo on it, a test that builds a minimal client with only the required fields, and the SPEC rule.

## Steps
- [x] Add the constructor and defaults; move the demo onto it.
- [x] Add a test and the SPEC rule.

## Acceptance criteria
1. A test builds a `Client` from only `name`, `version` and `assets`, and checks each default.
2. The demo builds its client through the new API, and its goldens and dumps are unchanged.
3. SPEC states that every new client option comes with a default.
4. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-app
cargo test -p oxel-demo
```

## Out of scope
- Changing what any option does.

## Progress log
- 2026-11-10 18:12 [runner] round 1 started for builder code
- 2026-11-10 18:13 [builder claude-opus-low] Client::new with setters and defaults, demo moved, test, SPEC rule, README; running verify
- 2026-11-10 18:13 [builder claude-opus-low] test and SPEC rule done
- 2026-11-10 18:20 [runner] builder session ran on claude-opus-low
- 2026-11-10 18:20 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 18:36 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 18:36 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 18:36)
## Review of WP-0053: client defaults

**Commands run**
- `make lint` passed: clippy ran with `-D warnings` and printed none.
- `cargo test -p oxel-app --test client` passed. Both tests ran: `minimal_client_has_defaults` and `setters_override_defaults`.
- `make test` exited 0. Every summary line I captured read `ok` with 0 failed, and no `FAILED` or `panicked` lines appeared. One caveat: I cut the output to the first 20 grouped lines and the exit code is `head`'s. So this is strong evidence, not a complete check. The runner's Verify run passed separately.

**Checked and found nothing wrong**
- **`Client::new` and its setters (`crates/oxel-app/src/lib.rs:69-125`):** the defaults match the WP's list exactly: `Look::default()`, `&[]`, `None`, an empty `SoundBank` through `no_sounds`, and `saves::AUTOSAVE_MINUTES`. Each setter has `#[must_use]`. There are no macros or builder crates, and no dependency changes.
- **Criterion 1:** the test builds the client from name, version and assets only. It checks `look`, `bindings`, `ui`, `sounds` (it calls the function and checks the bank is empty) and `autosave_minutes`. `Look` derives `PartialEq`, so the comparison is valid.
- **Criterion 2:** the demo's `main.rs` passes the same `look()`, `BINDINGS`, `draw_ui` and `sounds` as before. Its autosave value was already `AUTOSAVE_MINUTES`, which is now the default, so the runner gets identical input. The simulation is untouched, so dumps and goldens can't move, and the demo tests pass.
- **Criterion 3:** SPEC 5.10 now says "Every new client option comes with a default and a setter …". The one-line example in SPEC matches the new API.
- **No struct literals left:** nothing outside the WP plans still builds `Client { … }`; the grep found none.
- **README:** one feature bullet was added, and it describes only this change.
- **Try it:** `cargo test -p oxel-app --test client` exists and passes. `make run ARGS="play"` maps to `cargo run -p oxel-demo -- play` (`APP = oxel-demo` in `config.mk`), which is the windowed demo. Both commands are valid.
- **Determinism:** no simulation code changed.

FINDING R1-F1 NON-BLOCKING crates/oxel-app/src/lib.rs:64
  Basis: rustdoc quality. `Client` now has both a field and a method called `sounds`, so the link `[`Client::sounds`]` can resolve either way, and rustdoc may warn that it is ambiguous. I could not confirm this because `cargo doc` is not on the allowed command list.
  Problem: the link in the doc comment for `no_sounds` may produce a rustdoc ambiguity warning or point to the method instead of the field.
  Fix: write it as `[field@Client::sounds]`, or as the method link `[`Client::sounds()`]`.

FINDING R1-F2 NON-BLOCKING crates/oxel-app/tests/client.rs:39
  Basis: test gap. `setters_override_defaults` covers `.look()`, `.bindings()` and `.autosave_minutes()`, but not `.ui()` or `.sounds()`. A setter that silently did nothing would pass. Only the demo's windowed path would catch it, and that path isn't tested headless.
  Problem: two of the five setters have no test.
  Fix: also call `.ui(f)` and `.sounds(bank_fn)` in that test, then assert `client.ui.is_some()` and that `(client.sounds)()` returns the bank you passed in.

ORCHESTRATOR: `Client`'s fields are still public, and the struct has no `#[non_exhaustive]`. A game that still builds it as a struct literal (barrow does today) will break on the next new field. Once barrow uses `Client::new`, a follow-up WP could make the fields private or add `#[non_exhaustive]`, so the SPEC rule actually holds for every game.

VERDICT: PASS

## Try it
```
cargo test -p oxel-app --test client
make run ARGS="play"
```
The test builds a client from name, version and assets only and checks each default; the demo plays as before (same look, bindings, UI, sounds, autosave every 5 minutes).

## Handoff
- Chose required fields as arguments plus chained setters: `Client::new(name, version, assets)` then `.look()`, `.bindings()`, `.ui()`, `.sounds()`, `.autosave_minutes()`. Why: struct update syntax only works while every field stays public and still makes games write the full struct expression; setters let a later option add a field (or become private) without touching any game, and read as one expression in `main`. Fields stay public so existing struct literals (barrow) keep compiling until they move over.
- Defaults: `Look::default()`, `&[]` bindings, `ui: None`, `oxel_app::no_sounds` (empty `SoundBank`), `saves::AUTOSAVE_MINUTES`.
- Demo `main.rs` sets the same values it set before (its autosave was already `AUTOSAVE_MINUTES`), so goldens and dumps are unchanged.
- Test: `crates/oxel-app/tests/client.rs` (defaults, setters). SPEC 5.10 states the rule; README feature bullet added.
