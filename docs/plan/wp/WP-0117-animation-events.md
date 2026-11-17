---
id: WP-0117
title: Add validated animation events and record the creature strike
milestone: M4
lane: creatures
status: todo
depends_on: [WP-0094]
builder: code-hard
reviewer: review
owns: [crates/oxel-asset/src/anim.rs, crates/oxel-asset/src/build.rs, crates/oxel-asset/src/format.rs, crates/oxel-asset/tests/**, crates/oxel-tool/src/anims.rs, crates/oxel-tool/src/preview.rs, crates/oxel-anim/src/tests.rs, crates/oxel-render/src/renderer.rs, games/demo/assets/anim/yard_wolf_lunge.ron, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
Animation clips can carry named, validated events at exact ticks, exposed as immutable asset data, and the creature lunge records exactly one `strike` event, so gameplay can time a damage window from clip data and never from posed bones.

## Context
- Split from WP-0095 on 2026-11-16, following its evaluator's split. WP-0095 (creature combat) consumes this.
- **Decided with Sol, 2026-11-14:** WP-0093 records the lunge's strike tick only in a RON comment and `oxel_tool::anims::CREATURE_STRIKE_TICK`. `AnimData` (`crates/oxel-asset/src/anim.rs`) has no field for it.
- **The format:** add optional named events, `events: [(tick, "strike")]`.
  - **Validation at build:** the tick lies within the clip and names are unique per tick. Define and test how events behave at the endpoints and across a loop.
  - **Access:** expose events on `AnimData` and through the generated typed IDs.
  - **Generation:** `oxel anims` writes them for the lunge, with exactly one `strike` event on a combat lunge.
  - **Docs:** document the format in SPEC 9.6 (and SPEC 10 if it lists the format).
- **Compatibility:** omit the field when it's empty, so every existing clip, dump and golden stays byte-identical. Test it.
- **Constructors to update:** the deserialized `Anim` in `crates/oxel-asset/src/format.rs` (around 183), whose schema rejects unknown fields, and the direct `AnimData` constructors in:
  - `crates/oxel-tool/src/preview.rs` (around 662);
  - `crates/oxel-anim/src/tests.rs`;
  - `crates/oxel-render/src/renderer.rs` (around 3046).
- **Renderer authorization (coordinator, 2026-11-16):** `crates/oxel-render/src/renderer.rs` is granted to this WP only to give the existing synthetic test clip an empty event list. No other renderer change. WP-0061 (the island budget, which owns the renderer) now runs after WP-0095 and therefore after this WP.
- SPEC wording is decided with Sol under the owner's standing instruction.

## Deliverables
- Optional animation events with build validation, typed access and docs; the lunge's `strike` event; constructors updated; compatibility tests.

## Steps
- [ ] Add `events` to the animation format and `AnimData`, with build validation, endpoint and loop semantics, and generated typed access.
- [ ] Update every `AnimData` constructor, including the renderer's synthetic clip (empty list only).
- [ ] Have `oxel anims` write the lunge's single `strike` event, and regenerate `yard_wolf_lunge.ron`.
- [ ] Test validation failures, endpoint and loop behaviour, and byte compatibility of existing clips, dumps and goldens. Document the format in SPEC 9.6, README and docs, then run format, lint and workspace tests.

## Acceptance criteria
1. A clip with events builds when valid. Out-of-range ticks, duplicate names on a tick and other invalid events fail the build with a clear message (tests).
2. Events are reachable from `AnimData` and the generated typed IDs, and endpoint and loop semantics are documented and tested.
3. The regenerated lunge clip has exactly one `strike` event at the recorded strike tick. Every other clip, dump and golden is byte-identical.
4. The only renderer change is the synthetic clip's empty event list. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Driving gameplay from the event (WP-0095); any other renderer change.

## Progress log

## Review

## Try it

## Handoff
