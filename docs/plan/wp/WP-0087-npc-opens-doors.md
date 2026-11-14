---
id: WP-0087
title: Let a resident open the doors on her route
milestone: M4
lane: life
status: todo
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-core/src/npc.rs, crates/oxel-core/src/door.rs, crates/oxel-core/tests/**, crates/oxel-nav/src/**, crates/oxel-nav/tests/**, games/demo/src/**, games/demo/tests/**, games/demo/assets/**, games/demo/data/**, SPEC.md, README.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A scheduled resident whose route is cut by a shut door she is allowed to open walks to a spot clear of the leaf's swing, opens the door, waits until it is fully open, walks through, and (if the game asks) closes it behind her. The game decides which doors each resident may open; the engine does the rest, deterministically and across saves.

## Context
- SPEC 5.14 (scheduled NPCs, routes, avoidance and the wait) and 5.22 (doors: `Door`, `DoorState`, `Door::toggle`, `Physics::step_door`, door links enabled only while `Open` through `NavMesh::sync_door`). Today the planner refuses a path through a closed door's link, so a resident whose work or bed is behind a shut door never gets there unless the game opens it.
- **Requested by a game** that does this on its own side: a resident may open the doors of houses holding her work or bed anchors. When a shut door stands between her and her target, she walks to a point 2.3 m from the doorway, clear of the leaf's swing, opens it, waits until it is `Open`, then lets the planner route through. She leaves other doors alone. The engine version should make that generic.
- **Engine parts:**
  1. **Permission.** A saved, ordered set of door `EntityKey`s on `Npc` that she may open, set by the game (update `SavedNpc`, its conversion, and a default so older saves load with none). The rule for who gets which keys stays with the game.
  2. **Finding the door.** When the route to her target fails only because of closed door links she may open, plan as if those links were enabled, and take the first such door on that path as the one to open. `NavMesh::set_link_enabled` changes shared mesh state, so don't toggle it for the query: give the planner a query-local override (the links this query may treat as enabled) or an equivalent, keeping link identity so the door is known. A path that needs a door she may not open stays refused, as today. Physical traversal still needs the door `Open` (5.22); only discovery treats it as passable. Note `blocked_door` (npc.rs) is only a private crossing check, not discovery.
  3. **Stand-off approach.** Walk to a point on her side of the doorway, outside the leaf's swing arc (derived from the `Hinge`, the leaf width and the swing direction, plus her capsule radius and a margin), not a fixed 2.3 m.
  4. **Open and wait.** Toggle the door (the same `Door::toggle` a player's `Use` calls) only if it is `Closed` or `Closing`: never reverse a door that is already `Opening` or `Open`, whoever started it. Then wait while it is `Opening`. Today the step receives an immutable `NavMesh` and unkeyed `&[Door]` and returns only a footstep flag, so add what it needs: door keys mapped to links, and either keyed mutable door access or an action the step returns for the game to apply in key order (pick one and say why). Count the door wait explicitly: today the no-path and `blocked_door` branches don't advance the blocked-wait timeout, so state how waiting for a door counts toward it, and keep SPEC 5.14's timeout and fallbacks for a leaf held back by a character. Once `Open` and the link is enabled, re-plan through it.
  5. **Closing behind (optional, per resident or per game).** After she is through and clear of the swing, close the door if she opened it and nobody else is in the doorway.
  6. **Saves.** Her door state (approaching, waiting, closing behind) is saved and continues exactly after a load mid-sequence.
- **Owner approved (2026-11-14)** adding this feature to SPEC 5.14 and 5.22, with the permission as a saved set of door keys on `Npc`.
- Determinism: doors are processed in key order; residents step in stable key order (SPEC 5.14). No change to residents who have no door permission: the demo's existing resident positions and goldens stay identical unless the demo opts in.
- **Demo.** In a separate demo scenario, give a resident the cottage door's key (5.22) and a schedule slot inside, with the door shut, so she opens it, goes in, and closes it behind her; pin her positions and add a golden of her at the door.

## Deliverables
- Per-resident door permission, the open-door sequence in `oxel-nav`'s resident step, saved state, tests, the demo opt-in with goldens, and SPEC 5.14/5.22 text.

## Steps
- [ ] Permission and saved state on `Npc`; door discovery through links she may open.
- [ ] Stand-off point outside the swing, toggle, wait for `Open`, re-plan; optional close behind.
- [ ] Tests, save continuation mid-sequence, demo opt-in, SPEC and docs.

## Acceptance criteria
1. A test: a resident with permission whose target is behind a shut door stops outside the swing arc (never inside it while approaching, waiting, or while the leaf moves), opens the door, waits until `Open`, walks through and reaches her target; with close-behind on, the door ends `Closed` after she is clear.
2. A resident without permission for that door does not open it, and behaves as today (the route is refused and the existing fallbacks apply).
3. A character standing in the swing holds the leaf (5.22); the resident waits, and the blocked-wait timeout and fallbacks apply as SPEC 5.14 states.
4. A save made while she approaches, while the door swings, and while she closes it behind her continues identically to the unsaved run (dumps equal).
5. Residents without door keys behave exactly as before: the demo's existing resident pins, goldens and dumps are unchanged, so put the door-opening demo in its own scenario (its own script, pins and goldens) rather than changing an existing one; name every new or updated fixture in the Handoff. A saved `Npc` from before this change loads with no keys. Same seed and inputs give identical dumps. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-nav
cargo test -p oxel-core npc
make lint
make test
```

## Out of scope
- Locks, keys as items, knocking, the player's door handling; any game's own permission rules.

## Progress log

## Review

## Try it

## Handoff
