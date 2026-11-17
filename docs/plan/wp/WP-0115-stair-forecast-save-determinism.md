---
id: WP-0115
title: Keep stair forecasts exact across save and load when collision geometry moves
milestone: M4
lane: bodies
status: done
depends_on: [WP-0114]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/**, crates/oxel-core/src/anim_state.rs, crates/oxel-core/tests/**, games/demo/src/stairs.rs, games/demo/src/lib.rs, games/demo/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A game that saves while collision geometry is moving (for example, a door mid-swing), loads, and continues produces exactly the same run as one that never saved, including the saved stair preparation state.

## Context
- Reported on 2026-11-16 by a game using the engine at 0.120.0. A walker is on a street while a door swings. The game saves at tick 1895, loads, and continues. The resumed run diverges from the uninterrupted one at tick 3378, and only in `StairHistory.bodies`, the speculative continued-input capsule forecasts (`crates/oxel-core/src/anim_state.rs` around 258, built in `crates/oxel-physics/src/walker.rs` around 1910-1940).
  - The first future feet sample differs in the last bits: X -64.11889300397888 against -64.11889300413895, and Z 3281.2104339156067 against 3281.210433917833.
  - With every forecast removed, the complete dumps are identical, and current contacts and entity state still match at the first failure.
- **Likely cause:** the cached suffix is reused when `epoch`, movement, capsule and the next body match. New forecast samples are then stepped with `Character::step` against the collision world. After a load, that world is rebuilt (for example, the door collider is placed at its saved pose rather than moved there tick by tick), and it differs from the live world in the last bits. Confirm this before fixing.
- **Acceptable outcomes (pick one with evidence):**
  1. The collision world rebuilt on load is bit-identical to the live one for the same saved state. For example, set collider poses the same way on both paths, or snap poses, so every query (including the forecast steps) returns the same results. Prefer this when feasible, because it also protects every other query.
  2. The forecast is not exact saved state. It is recomputed deterministically from saved exact inputs after load, the same way the live run computes it, so both runs produce identical forecasts and identical later behaviour. It is not dumped as exact state if it cannot be.

  Either way, rounding or stripping the forecast only in dumps to hide a difference is not acceptable. The game will not do that on its side either.
- The game's reproducer is its own code and not part of this repository. Build an independent engine test, described in Steps.
- Determinism rules apply: no `HashMap`, wall-clock time or std transcendental functions in simulation code.

## Deliverables
- The cause named with evidence; the fix; an engine test that saves during a collision change and continues exactly with stair forecasts.

## Steps
- [x] Reproduce in an engine test: a walker on or near stairs, a collider that moves between ticks (a door-like body swinging), a save mid-motion, a load into a rebuilt world, and continuation. Compare the full dump, including `StairHistory`, against an uninterrupted run, and confirm the forecast diverges.
- [x] Find where the rebuilt world differs from the live one, and choose outcome 1 or 2 with evidence.
- [x] Implement it, and make the test pass for several save ticks, including mid-swing and just after the motion ends.
- [x] Update SPEC (save and load and collision epoch) if the contract changes; run format, lint and workspace tests.

## Acceptance criteria
1. The engine test saves while a collider moves, loads into a rebuilt world, and continues with full dumps, including `StairHistory`, byte-identical to the uninterrupted run, for at least three save ticks.
2. Existing save-continuation, stairs and grounding tests pass unchanged, or any changed dump or golden is named and explained.
3. No forecast or other state is rounded or removed only in dumps to hide a difference.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing stair planning bounds or the grounding algorithm beyond what exact continuation needs.

## Progress log
- 2026-11-16 14:07 [runner] round 1 started for builder code-hard
- 2026-11-16 14:10 [builder gpt-sol-high] Reproduced unchanged controller failure: door sweep case 75 saved at tick 5 diverges at tick 21 only in forecast bodies while current Character remains exact. Collider pose creation and update both assign the identical Pose; investigating history-dependent query traversal.
- 2026-11-16 14:12 [builder gpt-sol-high] Confirmed query traversal cause: canonical current-geometry BVH eliminates all 600 sweep failures without changing forecast serialization. Pinned legacy stairs continuation remains unchanged and passes. Added full demo save and dump continuation fixture; next run WPO verification.
- 2026-11-16 14:14 [builder gpt-sol-high] Implemented canonical scene queries and three-save regression coverage, with unchanged exact forecast state and legacy fixtures. Full saved stair preparation fixture passes; evidence and Try it commands written. Running required verification.
- 2026-11-16 14:15 [builder gpt-sol-high] WPO verify passed and set review; reported make lint, rustfmt check and scoped Clippy passing. Running explicit workspace tests and release build to record remaining project checks.
- 2026-11-16 14:18 [builder gpt-sol-high] Explicit workspace tests caught a pinned hostile path regression from binned query-tree construction. Switched to fresh Rapier insertion with its conservative bounds; both the pinned hostile path and exact moving-door forecast regression now pass unchanged. Continuing full verification.
- 2026-11-16 14:30 [builder gpt-sol-high] Final workspace run passed all 49 active demo unit tests and the grounding suite: 19 passed, 22 ignored in 375.64 seconds, with unchanged dumps and goldens. Remaining integration suites and final release build are running.
- 2026-11-16 14:34 [builder gpt-sol-high] Headless integration suite passed all 11 tests in 268.09 seconds, including fresh-process, save/load, hostile, tour, door/interior and sky comparisons. No reference images changed. Continuing remaining workspace suites.
- 2026-11-16 14:44 [builder gpt-sol-high] Complete stairs integration suite passed unchanged: 14 passed, 8 ignored in 363.31 seconds, including all three body sizes, saved preparations, interruptions and repeated reloads. Terrain and water suites are now running.
- 2026-11-16 14:53 [builder gpt-sol-high] Explicit make test passed: workspace all-targets and doctests, including all retained goldens and exact saved-state fixtures. Final release build is running; no version, reference dump or golden changes.
- 2026-11-16 14:53 [builder gpt-sol-high] Final make build passed in 28.82 seconds. WPO verify, workspace lint, all workspace tests, doctests and release build pass. Handoff and Try it are complete; WP remains review. No commits or version changes made.
- 2026-11-16 14:53 [runner] builder session ran on gpt-sol-high
- 2026-11-16 14:53 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 14:53 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 14:59 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 14:59 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-16 14:59)
RULING: the ledger has no open findings.

FINDING R1-F1 NON-BLOCKING crates/oxel-physics/src/lib.rs:433
  Basis: performance. Any collider change rebuilds the whole query tree, which also runs a pair traversal over every collider. The demo makes collider changes inside its per-hostile loop: `games/demo/src/hostiles.rs:238` calls `place_hit_capsule` (which sets `synced = false`), and the next hostile's ground query then calls `sync()`. With N hostiles that is about N full rebuilds of the world tree each tick. A swinging door rebuilds it every tick of its swing. Before this change each sync was only rapier's incremental `world.step()`. Neither the handoff nor `docs/stair-save-determinism.md` measures this cost; the doc says only "costs memory and a rebuild after collision changes". Budgets are checked by hand at milestone end (`docs/performance.md:170`), so this doesn't block.
  Problem: the cost grows with the number of world colliders times the number of collider changes in a tick, and nobody has measured it.
  Fix: measure it with `make profile` or a hostile/village run and record the numbers in the doc. If the cost matters, keep a canonical tree for static colliders that rebuilds only when static geometry changes, plus a small canonical tree for moving colliders.

FINDING R1-F2 NON-BLOCKING games/demo/src/stairs.rs:330
  Basis: test gap, reproduced. I copied the tree to the scratchpad with the old `lib.rs`, `hit.rs` and `melee.rs` from 0763bee and the new tests, then ran both tests there:
  - The physics test fails on the old engine as the handoff says: `save 5, tick 21; body equal true, forecast equal false`.
  - `swinging_door_full_stair_saves_continue_exactly` passes on the old engine: `1 passed ... finished in 13.69s`.
  So the demo fixture is extra coverage, not a regression test for this bug. Acceptance criterion 1 still holds through the physics test.
  Problem: the doc and the Try it section present the demo fixture alongside the regression test without saying it can't tell the old engine from the new one.
  Fix: say so in `docs/stair-save-determinism.md`, or move the door or walker so the fixture fails on the old engine.

FINDING R1-F3 NON-BLOCKING docs/stair-save-determinism.md:19
  Basis: an unstated limit on the "outcome 1" claim. `rebuild_queries` inserts colliders in `ColliderSet` iteration order (slot order), and each leaf's index is the collider's slot. Slots depend on the history of removals and re-additions, because the arena reuses freed slots. That history comes from `sync_terrain`, `remove_hit_capsule` and `remove_door`. A loaded world that adds the same colliders in a different order gets a different tree, which is the same kind of traversal-order divergence this WP fixes. I did not reproduce this; it is a hypothetical.
  Problem: the doc says queries now depend only on "current enabled collider bounds". It doesn't say they still depend on collider slot order, so games must rebuild with matching insertion and removal order.
  Fix: state that dependence in the doc, or in SPEC 5.20 with the owner's approval.

Checked with no problems found:
- **Query routing:** every scene query (`move_with`, `sphere_cast`, `overlaps`, `ray_cast_all`, `cast`, melee `sweep_piece`) goes through `queries()` after `sync()`. A grep finds no other direct `world` query in oxel-physics.
- **Rebuild trigger:** every mutator, including `set_door`, `set_hit_capsule`, `recenter` and terrain, sets `synced = false`, so the tree is never stale.
- **Rapier API:** in rapier 0.36.1, `set_aabb` followed by `update(&[], &[])` on a fresh tree is deterministic for the same inputs, and the optimizer never runs on it.
- **Door timing:** the claim that saves fall mid-swing and just after it ends checks out. 180°/s over a 90° swing is 30 ticks, so physics saves 5 and 17 are mid-swing and 31 is just after. Demo saves 215 and 227 are mid-swing and 241 is just after.
- **Try it:** both commands exist and pass on this tree (physics 0.13 s, demo 13.53 s).
- **SPEC references:** 5.15 and 5.20 are correct. The SPEC has no text about the broad phase or the query pipeline, so it needs no change.
- **Other changes:** `Stairs::step` still uses epoch 0, so its behaviour is unchanged. No version, `Cargo.lock`, README, golden or dump files changed, and the scratch copy has been deleted.
- **Not re-run:** I did not re-run `make test` or `make lint`, since the runner's Verify already passed them. Acceptance criteria 1, 3 and 4 are met; criterion 2 rests on the builder's runs and the runner's verify.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-physics moving_collision_save_keeps_exact_stair_forecasts
cargo test -p oxel-demo --lib swinging_door_full_stair_saves_continue_exactly
```

Both tests should pass. The first checks exact forecasts after rebuilding collision
geometry at saves 5, 17 and 31; the second checks complete dumps, saves and
snapshots with active stair preparation at saves 215, 227 and 241.

## Handoff

Implemented outcome 1 for scene queries: a deterministic query BVH rebuilt from
current collider bounds removes movement-history-dependent traversal. Rapier
keeps its separate incremental broad phase. Every engine scene query uses the
canonical tree. Forecast save/dump data and the collision epoch contract are
unchanged; no SPEC change is required.

The unchanged engine failed the retained geometry at save 5, continuation tick
21: current Character exact, StairHistory.bodies different. Collider poses were
already exact. A 200-geometry, three-save sweep isolated the failing case. The
retained regression covers three saves and asserts collider pose equality; the
full demo fixture also covers saved occupied supports and active preparation.
See docs/stair-save-determinism.md for cause, evidence and tradeoff. Query-tree
memory and rebuild work after collision changes are the implementation cost.

Targeted legacy stair continuation passed without changing its pinned dumps or
snapshots. No golden images or saved fixtures were regenerated. Versioning,
commits and review remain with WPO.

Validation: WPO verify passed (format, workspace lint, scoped Clippy and owns
checks). Explicit `make test` then passed all workspace targets and doctests;
`make build` passed (release build, 28.82 s).
Long suites already run: grounding 19 passed / 22 ignored in 375.64 s; headless
11 passed in 268.09 s; stairs 14 passed / 8 ignored in 363.31 s. All 94 physics
unit tests passed. The initial bulk-built query tree failed a pinned hostile
position; fresh Rapier insertion fixes that failure without updating the pin.
