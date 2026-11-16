# Stair forecasts across moving-collision saves

WP-0115 retains the existing exact-save contract (SPEC 5.20 and stair contacts
in 5.15). Forecast bodies remain serialized and dumped at full precision.

The cause was Rapier 0.36.1's history-dependent broad-phase BVH, rather than
different collider poses. Moving leaves refits and incrementally optimizes that
tree. Rebuilding a world at the saved poses creates a different traversal order.
The character controller processes contacts in traversal order, including during
speculative continued-input steps. Floating-point results can consequently differ
even while the current character remains identical.

The independent physics fixture has tiled ground, four steps and a swinging
door. A sweep of 200 hinge poses/headings with saves at ticks 5, 17 and 31
isolated case 75: on the unchanged engine, save tick 5 first diverged at tick 21,
with equal current characters but unequal forecast bodies. The retained fixture
pins that geometry and also asserts exact equality of every collider pose.

Scene queries now use a BVH built from current enabled collider bounds in collider
iteration order, using fresh Rapier insertion and its usual conservative bounds. It rebuilds
after geometry changes, then is shared by controller, overlap, camera and hit
queries. Rapier retains its incremental broad phase for its physics pipeline.
Games still restore colliders in stable order and invalidate stair preparation
with the collision epoch when geometry changes. No cache or save contract changes.
The query tree depends on collider insertion and removal order as well as on
current bounds, so a loaded world must add its colliders in the same order as
the live one; a world that adds the same colliders in a different order can
still diverge.

The retained physics test continues
90 ticks at three save points, including after the swing ends. A second fixture
wraps the independent demo stairs in a game with a saved swinging door, increments
the collision epoch during motion, and compares full dumps, saves and snapshots
through tick 270 after saves at 215, 227 and 241. Each save has active stair
preparation; two are mid-swing and the third is immediately after it ends.

The demo fixture (`swinging_door_full_stair_saves_continue_exactly`) also
passes on the engine before this fix, so it guards the game-level save path
rather than the cause; the physics fixture is the regression test that fails on
the old engine.

The pinned pre-retirement stair continuation test passes unchanged; no reference
dumps or golden images were regenerated. The additional query tree costs memory
and query maintenance after collision changes; unchanged geometry reuses the tree.

WP-0116 caches the static insertion prefix before the lowest-slot door or hit
capsule, then clones that tree and inserts the remaining colliders in the same
slot order. Static colliders interleaved with movable colliders stay in the
suffix: splitting them out would change contact tie ordering. Every sync compares
the prefix handles and conservative bounds, so terrain replacement, slot reuse,
static insertion and origin shifts invalidate it without a second dirty flag.
Rapier's `set_aabb` immediately propagates bounds; the query tree no longer calls
`update`, which refits change flags and generates unused collision pairs after
fresh insertion. Its optimizer has no debt after fresh insertions. The physics
pipeline and its separate broad phase still step normally.

The retained reference-order test compares character movement and sphere casts
against the WP-0115 full rebuild with its `update`, through door motion and
removal, static insertion after movable geometry and origin recentering. Existing
save-continuation fixtures and pins remain the acceptance checks. Performance
measurements and the measured workload envelope are in `performance.md`.
