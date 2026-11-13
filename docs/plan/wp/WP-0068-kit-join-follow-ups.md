---
id: WP-0068
title: Place demo buildings by their collision choices and tighten kit-join checks
milestone: M4
lane: assets
status: done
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
- [x] Join and box error locations, with tests.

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
- 2026-11-13 00:13 [runner] round 1 started for builder code
- 2026-11-13 00:16 [runner] builder session ran on claude-opus-low
- 2026-11-13 00:16 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 00:16 [runner] round 1 started for builder code
- 2026-11-13 00:21 [builder claude-opus-low] all four steps done with tests; running verify
- 2026-11-13 00:22 [runner] builder session ran on claude-opus-low
- 2026-11-13 00:22 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 00:22 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-13 00:26 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-13 00:26 [runner] verified and review passed; done

## Review
### Review 1, round 1 (gpt-sol-xhigh for review, 2026-11-13 00:26)
FINDING R1-F1 NON-BLOCKING crates/oxel-asset/src/library.rs:448  
  Basis: Diagnostic edge case outside shipped asset formatting; identified by inspection.  
  Problem: The locator searches literal `joins:`. Legal RON such as `joins : [(5,5)]` falls back to offset zero, locating the error at `Building(` instead of the offending pair. Tests cover only `joins:`.  
  Fix: Allow whitespace before the colon and add a location regression case.

No other findings in village placement, trim checks, navigation documentation, or determinism. Both “Try it” commands passed: 12 building tests and 1 join test. No files edited.

VERDICT: PASS

## Try it

```
cargo test -p oxel-demo --test building
cargo test -p oxel-asset declared_joins
```
Look for: all building tests pass, including `village_placement_respects_collision_choices`; the joins test checks each bad pair at its own line and column.

## Handoff

- Village: `village::place_building` adds colliders through `Physics::add_building` (each part's collision choice) and spawns the props; `spawn_halls` uses it. Collider order is unchanged (hall uses only `Model` parts), so village dumps and goldens are untouched; `make test` covers them.
- Criterion 1: `village_placement_respects_collision_choices` places the joined building (Box chimney, None trim) via `place_building`: the trim model is solid at a sampled point where the placed physics is empty, the chimney box is solid, and a point inside the wider cap model but outside the box is empty.
- Criterion 2: the trim route is sampled at x = -2.55 (`trim_narrowing`). The test asserts it is clear as shipped and, in the same test, rebuilds the navmesh with the trim set to `Collision::Model` and asserts the check then fails, so the failure is shown on every run.
- Criterion 3: `ErrorSite::Join(index)`; `Report::entry` (generalised from the connection locator) points at the pair. Test pins (line, col) for each bad case including a pair on its own line; the bad Box bounds test asserts kit/test.ron 4:13.
- `oxel-nav` `Geometry::add_building` doc now describes the per-part collision choice.
