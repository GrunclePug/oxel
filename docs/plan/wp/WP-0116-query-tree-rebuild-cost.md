---
id: WP-0116
title: Measure and bound the collision query tree rebuild when colliders move
milestone: M4
lane: bodies
status: done
depends_on: [WP-0115]
builder: code-hard
reviewer: review
owns: [crates/oxel-physics/**, docs/stair-save-determinism.md, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
Moving colliders (doors, hostiles) cost a measured, bounded amount of simulation time per tick, and save continuation stays exact.

## Context
- Non-blocking finding R1-F1 from WP-0115's review (2026-11-16). Read WP-0115's Handoff and `docs/stair-save-determinism.md` first.
- WP-0115 made scene queries use a query tree built from the current enabled collider bounds in insertion order. It rebuilds the whole tree after any geometry change (`crates/oxel-physics/src/lib.rs`, `Physics::step` and `rebuild_queries`). In the demo, a geometry change can happen about once per hostile per tick, and every tick while a door swings. Nobody has measured the cost.
- It matters for:
  - games with many moving bodies (one game using the engine has seven walking humanoids plus doors);
  - the island tour's frame budget (SPEC 2, and WP-0061's 40 ms lavapipe target).
- **If the cost matters, a likely fix:** keep a static tree that rebuilds only when static geometry changes, plus a small moving-collider set that is queried by brute force or a tiny rebuilt tree. Merge the results in a fixed, deterministic order so traversal order still depends only on saved state, as WP-0115 requires.

## Deliverables
- Measured rebuild cost in the demo's worst cases, recorded in `docs/performance.md`; a bounded design if needed, with exact save continuation kept.

## Steps
- [x] Measure the simulation tick time with and without moving colliders: a door swinging, and the island tour with hostiles. Use `make profile` and a focused benchmark of `rebuild_queries` at realistic collider counts, and record the numbers.
- [x] If the rebuild costs more than 0.25 ms per tick in the worst case on this machine (release build), split static and moving colliders as described in Context, keeping a deterministic order.
- [x] Re-run WP-0115's physics and demo continuation fixtures and the stairs and grounding tests; record the new numbers.

## Acceptance criteria
1. `docs/performance.md` records the measured query-tree cost per tick for the door-swing and hostile cases, before and after any change.
2. The worst-case cost is at most 0.25 ms per simulation tick (release build, this machine), or the measurements show it already was.
3. WP-0115's save-continuation fixtures still pass byte-identically, and no dump or golden changes.
4. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Changing Rapier's own broad phase for the physics pipeline; render-side costs.

## Progress log
- 2026-11-16 15:45 [runner] round 1 started for builder code-hard
- 2026-11-16 15:47 [builder gpt-sol-high] Read WP-0115 evidence and query implementation. Baseline release profile building with temporary rebuild timing. Island has no hostile system; measure island and village hostile scripts separately plus seven-body synthetic stress. No blockers.
- 2026-11-16 15:50 [builder gpt-sol-high] Measured baseline profiles and focused release sweep. Eight rebuilds over 256 static tiles average 0.493084 ms with 0.719326 ms maximum. Implemented static insertion prefix cache and ordered suffix, omitting unused pair generation; validating timing and exact fixtures next.
- 2026-11-16 15:52 [builder gpt-sol-high] Cached-prefix reference-order test passes through motion, removal, static insertion and recenter. Physics suite passed 94 unit tests plus integration fixtures. Release 256-tile eight-sync stress fell from 0.511138 to 0.074717 ms mean, max 0.159794 ms; finishing profiles and complete verification.
- 2026-11-16 15:55 [builder gpt-sol-high] All release captures complete. Actual per-tick rebuild maxima: door 0.071596 ms, hostile encounter 0.170705 ms with up to four rebuilds. Manual release budget guard passes. Evidence, Try it and Handoff written; running required workspace verification.
- 2026-11-16 15:55 [builder gpt-sol-high] First verify stopped on Clippy assertions_on_constants in the ignored benchmark release-mode guard. Removed that redundant assertion; documented command already requires release. Rerunning verification.
- 2026-11-16 15:56 [builder gpt-sol-high] WPO verify passed and set review, but configured round checks ran lint, formatting and scoped Clippy only. Running make test explicitly for acceptance criterion 4 and all continuation fixtures, followed by final release build.
- 2026-11-16 16:03 [builder gpt-sol-high] Explicit make test terminated with exit 143 during grounding stair_correction_does_not_pop; no failing assertion printed. Full test acceptance is not yet established. Running remaining suites in separate commands and final release build.
- 2026-11-16 16:12 [builder gpt-sol-high] Separate grounding suite passed: 19 passed, 22 ignored, 425.28 s. Final make build passed in 30.64 s. Restarted make test with live output is progressing without failures; remaining full-suite tests still running.
- 2026-11-16 16:45 [builder gpt-sol-high] Full live-output make test passed every workspace target and doctest. Grounding 19 passed 22 ignored in 459.12 s; headless 11 passed in 334.12 s; stairs 14 passed 8 ignored in 409.13 s. Exact saves, dumps and goldens unchanged. Final make build passed 30.64 s. Updated final evidence and handoff; rerunning WPO gate.
- 2026-11-16 16:46 [runner] builder session ran on gpt-sol-high
- 2026-11-16 16:46 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-16 16:46 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-16 16:50 [runner] reviewer session ran on claude-opus-high
- 2026-11-16 16:50 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-16 16:50)
I found no blocking problems in WP-0116. The change is correct, all four Try it commands exist and pass, and the documented numbers match the raw logs except for one small slip.

**Why the shortcut is safe:**
- **Same tree as a full rebuild.** The cached part of the tree is never edited after it's built, and copying it keeps it exactly as it was. The movable colliders and anything added after them are then inserted in the same order as before. So the result is the same tree WP-0115's full rebuild makes.
- **Dropping Rapier's `update` call changes nothing for queries.** I checked Rapier and its tree code (Rapier's tree library). `set_aabb` already updates all parent bounds as each collider is inserted. On a freshly built tree, `update` never runs its optimizer. Its full refit keeps the same tree shape and recomputes the same parent bounds. Its only other work is collision pairs and change flags, which queries don't read.
- **The cache can't go stale.** Every sync compares the cached colliders and their bounds against the current ones. A wrong guess about which colliders move would only cost speed, never correctness.

**What I ran and saw:**
- **Benchmark:** at 256 static boxes with 8 movers, before = 0.509 ms mean / 0.992 ms max, after = 0.0649 ms mean / 0.0775 ms max. The 1024-box case is still over budget (0.259 mean / 0.386 max), as the doc says.
- **Other Try it commands:** the ordering test and both save-continuation fixtures (the moving-collision stair forecasts and the demo's swinging-door stair saves) pass.
- **Lint and physics tests:** `make lint` passes; oxel-physics unit tests: 95 passed, 1 ignored.
- **Logs against the doc:** the per-tick maxima from `target/wp116-{door,hostiles}-ticks.log` match (0.071596 ms door, 0.170705 ms hostiles with 4 rebuilds). The door before/after averages and the hostiles "after" average match too.
- **Not re-run:** the full `make test`; I relied on the builder's logged pass.

FINDING R1-F1 NON-BLOCKING docs/performance.md:653
  Basis: Accuracy of a recorded number (criterion 1's evidence). It is a 0.09% gap and doesn't change any conclusion.
  Problem: Hostiles query ms/tick "before" says 0.206232. The 3313 `QUERY_REBUILD` lines in `target/wp116-hostiles.log` total 226.656 ms, which over 1100 ticks is 0.206051.
  Fix: Change it to 0.206051, or name the source of 0.206232.

FINDING R1-F2 NON-BLOCKING crates/oxel-physics/src/query_cost.rs:59
  Basis: Test gap in the new ordering check.
  Problem: The test's "door removal" adds the door back in the same frame, into the same slot. So the lowest movable slot never rises, and the case where a static collider moves from the rebuilt part into the cached part is never tested. That happens when a hostile despawns for good (`remove_hit_capsule`) with static colliders after its slot. The code handles it through the bounds comparison, but nothing checks it.
  Fix: Add a frame that removes the lowest movable collider without adding it back, with a static box inserted after it, then compare query results against the reference rebuild.

VERDICT: PASS

## Try it

```sh
cargo test --release -p oxel-physics moving_query_tree_cost --lib -- --ignored --nocapture
cargo test -p oxel-physics cached_prefix_preserves_fresh_query_order --lib
cargo test -p oxel-physics moving_collision_save_keeps_exact_stair_forecasts
cargo test -p oxel-demo --lib swinging_door_full_stair_saves_continue_exactly
```

The timing test prints before/after stationary, door and seven-capsule-plus-door
costs at 64, 256 and 1024 static boxes. On a quiet machine, the changed path must
stay below 0.25 ms maximum through 256 boxes. The 1024-box sweep is exploratory.
The remaining commands check fresh-tree ordering and exact save continuation.

## Handoff

Implemented a cached static insertion prefix plus an ordered rebuilt suffix.
Prefix bounds/handles are checked at every geometry sync; interleaved static
colliders remain in the suffix to preserve WP-0115 traversal order. Removed
unused query broad-phase pair generation; Rapier pipeline stepping is unchanged.
This avoids a new query merge order and retains exact contact tie handling.

Baseline and changed release profiles cover the gallery, door, island and
village hostile scripts. The island does not implement hostiles; its tour and
the village encounter were measured separately. Focused 256-box stress with
seven capsules and a door dropped from 0.511138 to 0.074717 ms/tick mean, with
changed maximum 0.159794 ms. The retained manual benchmark asserts the 0.25 ms
maximum through 256 static boxes, above the demo collider count of 159.
Real-scene tick-delimited rebuild maxima are 0.071596 ms for the door and
0.170705 ms for hostiles, including up to four rebuilds per tick.
Exploratory 1024-box stress remains above that threshold; this is a measured
workload envelope, not an arbitrary-world execution bound. Full evidence and
limitations are in docs/performance.md.

Added an independent reference-order regression retaining the WP-0115 rebuild,
including its update call. It checks motion, door removal, interleaved static
insertion and origin shifts. Existing physics suite and exact moving-door
forecast fixture passed unchanged. No dump, golden, version or dependency changes.
Validation: WPO verification passed workspace lint, formatting, scoped Clippy
and ownership checks. Explicit `make test` passed all workspace targets and
doctests. Notable suites: grounding 19 passed / 22 ignored (459.12 s), headless
11 passed (334.12 s), stairs 14 passed / 8 ignored (409.13 s). The physics
ordering regression and moving-door exact forecast fixture pass. Final
`make build` passed in 30.64 s. The manual release budget guard also passed
again, with a 0.091824 ms maximum at 256 boxes/eight movers.

The first verify attempt caught a Clippy constant-assertion lint in the manual
benchmark; it was fixed. The first explicit `make test` ended with exit 143
during grounding, without an assertion failure. A separate grounding run passed
(425.28 s), then the complete live-output `make test` rerun passed. No remaining
failures. Commits and review remain with the orchestrator.
