---
id: WP-0068
title: Place demo buildings by their collision choices and tighten kit-join checks
milestone: M4
lane: assets
status: todo
depends_on: [WP-0066]
builder: code
reviewer: review
owns: [games/demo/src/village.rs, games/demo/tests/building.rs, crates/oxel-nav/src/geom.rs, crates/oxel-asset/src/library.rs, crates/oxel-asset/src/building.rs, crates/oxel-asset/tests/**, SPEC.md]
delegate: none
mode: single
skills: []
---

## Goal
Every building the demo places respects each part's collision choice from WP-0066, the trim check really tests that trim doesn't collide, and a bad join points its author at the pair that's wrong.

## Context
- Follows WP-0066 (declared joins and a per-part collision choice), whose review passed with four non-blocking findings. SPEC's modular building section and 5.9 (physics).
- **Village placement (R1-F1).** `games/demo/src/village.rs` places the hall by calling `crate::place` with each instance's model colliders, not `Physics::add_building`. Nothing is wrong today because the hall uses only `Model` parts, but a `None` or `Box` part would still collide everywhere. Place buildings through `Physics::add_building` (or the same path the demo's other building uses), so a part's collision choice holds wherever a building is placed. Dumps and goldens of the existing village stay byte-identical.
- **Trim navigation check (R1-F2).** `games/demo/tests/building.rs` (around line 425) passes whether or not the trim collides. Sample where the trim overhangs (about x = -2.55 in the test's frame) so the check fails if trim becomes solid; prove it by making it fail once with the trim set to collide, then restore.
- **Doc comment (R1-F3).** `crates/oxel-nav/src/geom.rs:23` no longer describes what its function does; correct it.
- **Join error location (R1-F4).** A bad join is reported at the `joins:` line (`crates/oxel-asset/src/library.rs`, around line 763), not at the offending pair. Point it at the pair's own line and column, and have the bad-`Box`-bounds test check where its error points, like the other asset error tests.

## Deliverables
- Village buildings placed through their collision choices; a meaningful trim check; a correct doc; located join and box errors with tests.

## Steps
- [ ] Village placement through `add_building`; existing dumps and goldens unchanged.
- [ ] Trim check that fails if trim collides.
- [ ] Doc comment.
- [ ] Join and box error locations, with tests.

## Acceptance criteria
1. A test places a building with a `None` and a `Box` part through the village's path and shows the `None` part has no collider and the `Box` part only its box; the existing village dumps and goldens are byte-identical.
2. The trim navigation test fails when the trim is made to collide (shown once in the Handoff) and passes as shipped.
3. A bad join's error names the offending pair's exact line and column; the bad-`Box`-bounds test asserts its location.
4. `make lint` and `make test` pass.

## Verify
```
make lint
cargo test -p oxel-asset
cargo test -p oxel-demo --test building
```

## Out of scope
- New kit features; any game's buildings.

## Progress log

## Review

## Try it

## Handoff
