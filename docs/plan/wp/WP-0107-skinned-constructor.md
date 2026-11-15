---
id: WP-0107
title: Build a Skinned instance without naming every optional field
milestone: M4
lane: app
status: done
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, crates/oxel-tool/src/**, games/demo/src/**, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game builds the skinned part of a snapshot instance from its required fields and sets optional ones by name, so adding an optional field to `Skinned` never again breaks every game's code.

## Context
- SPEC 5.7 and 5.15: `oxel_core::Skinned` (`crates/oxel-core/src/snapshot.rs`, around 88) holds `body`, `anim`, `garments: Option<..>` and, since WP-0057, `ground: Option<GroundPose>`. Games build it with struct literals, so WP-0057's new field broke a game's build in three places (E0063). The game suggested a constructor.
- **Change:** add `Skinned::new(body, anim)` with every optional field `None`, plus `with_garments(..)` and `with_ground(..)` builder methods (or one per optional field), and mark the struct `#[non_exhaustive]` so code outside `oxel-core` must use the constructor; future optional fields get a default in `new` and a `with_` method. Migrate every struct literal in the workspace (about 17: the demo, the renderer's tests, the tool) to the constructor. Serialization, dumps and snapshots stay byte-identical.
- Say in SPEC 5.7 that games construct `Skinned` with `Skinned::new`.

## Deliverables
- The constructor and builder methods, `#[non_exhaustive]`, every literal migrated, SPEC text.

## Steps
- [x] `Skinned::new` and `with_` methods; `#[non_exhaustive]`.
- [x] Migrate every literal in the workspace.
- [x] SPEC 5.7 sentence.

## Acceptance criteria
1. No `Skinned { .. }` struct literal remains outside `oxel-core`; a doc test shows `Skinned::new(..).with_ground(..)`.
2. Dumps, snapshots, goldens and saves are byte-identical. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Other snapshot types (follow the same pattern later if they gain optional fields).

## Progress log
- 2026-11-15 00:10 [runner] round 1 started for builder code
- 2026-11-15 00:13 [builder gpt-sol-medium] Constructor, builders and compatibility test implemented; all 16 external literals migrated and SPEC 5.7 updated; verification next
- 2026-11-15 00:13 [builder gpt-sol-medium] Migrated every external Skinned literal with unchanged field values
- 2026-11-15 00:13 [builder gpt-sol-medium] Documented constructor and optional builders in SPEC 5.7
- 2026-11-15 00:14 [runner] builder session ran on gpt-sol-medium
- 2026-11-15 00:14 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 00:14 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 00:15 [runner] reviewer session ran on claude-opus-high
- 2026-11-15 00:15 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 00:15)
No open findings were in the ledger, and this review found nothing blocking.

**What I checked**
- **Acceptance criterion 1:** the only `Skinned {` struct literals left are in `crates/oxel-core/src/snapshot.rs`: the definition at line 89 and the test at lines 520 and 534. All 16 literals outside `oxel-core` now go through `Skinned::new`, which matches the handoff's count. `#[non_exhaustive]` is at `snapshot.rs:88`. The doc test `snapshot::Skinned::new (line 104)` shows `Skinned::new(..).with_ground(..)` and passes.
- **Acceptance criterion 2:** the diff touches only `.rs` and `.md` files, so no goldens, dumps or saves changed. Each migrated literal keeps its field values (`garments` and `ground` are `None` or the same expressions as before). Fields and derives are unchanged, so `Debug`, dumps and saves are unaffected. The runner's `make lint` / `make test` pass is consistent with this.
- **Try it:** `cargo test -p oxel-core skinned_builders_preserve_literal_values` gives 1 passed. `cargo test -p oxel-core --doc` gives 1 passed, the `Skinned::new` doc test.
- **Formatting:** `cargo fmt --all --check` exits 0.
- **Determinism:** no new simulation state, collections or float math. Nothing found.
- **README.md and Cargo.lock:** not touched.

FINDING R1-F1 NON-BLOCKING SPEC.md:289
  Basis: SPEC.md is the approved design. The new sentence on line 294 names `with_ground` and calls the struct non-exhaustive, but the struct sketch five lines above still shows only `body`, `anim` and `garments`. The `ground` field has been missing from the sketch since WP-0057.
  Problem: someone reading SPEC 5.7 sees a `Skinned` with no `ground` field next to text that sets one.
  Fix: add `pub ground: Option<GroundPose>` and `#[non_exhaustive]` to the sketch on line 289.

FINDING R1-F2 NON-BLOCKING crates/oxel-core/src/snapshot.rs:108
  Basis: the doc example is the API's public demonstration, and `with_ground(None)` only shows the default value again.
  Problem: the example doesn't show a real optional value being set. It meets criterion 1's wording but teaches little.
  Fix: build a `Garments` value or a `GroundPose` in the example and assert that it is carried through.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-core skinned_builders_preserve_literal_values
cargo test -p oxel-core --doc
```
Look for the constructor compatibility test and the builder documentation example to pass.

## Handoff

Added a non-exhaustive Skinned API with optional fields defaulting to None. Builders accept Option values so games can pass their existing optional outfit and grounding state directly. Migrated all 16 external literals.
The compatibility test retains the original struct literal representation and compares all optional-field combinations, including clearing previously set options. Fields, derives, rendering, dump and save implementations are unchanged; existing golden files are unchanged. SPEC 5.7 documents construction through the new API.
