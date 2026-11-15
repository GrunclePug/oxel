---
id: WP-0107
title: Build a Skinned instance without naming every optional field
milestone: M4
lane: app
status: todo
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
- [ ] `Skinned::new` and `with_` methods; `#[non_exhaustive]`.
- [ ] Migrate every literal in the workspace.
- [ ] SPEC 5.7 sentence.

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

## Review

## Try it

## Handoff
