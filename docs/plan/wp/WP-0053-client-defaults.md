---
id: WP-0053
title: Give the client defaults so new options don't break games
milestone: M4
lane: app
status: todo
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
- [ ] Add the constructor and defaults; move the demo onto it.
- [ ] Add a test and the SPEC rule.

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

## Review

## Try it

## Handoff
