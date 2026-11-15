---
id: WP-0087
title: Let a resident open the doors on her route
milestone: M4
lane: life
status: done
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

**Re-evaluation note (2026-11-14).** After rounds 3–4, revise the contract between route validation and following before another integration round. R3-F1 and R4-F1 expose the same class of defect: validation assumes departure from waypoint centres, but the follower skips points within its arrival radius and departs from its actual feet. Fixing the initial skip left the later departure offset unaccounted for. The latest verification log passes nav tests (36 passed, 1 ignored), core NPC tests (2 passed), lint and formatting; those tests omit R4-F1's starts. First isolate and test the executable route contract below; more stand-off attempts or individual start-position patches do not establish it.

- **Ruling.** R4-F1 is upheld and remains open: its existing-yard reproduction violates AC1's arrival requirement, and the departure-offset mismatch is present in `npc.rs`. These starts are close to the eroded mesh, are accepted by `NavMesh::path`, and include the same wall offset as R3-F1's accepted regressions; the Goal imposes no requirement to start exactly on the projected mesh. R1-F1/R1-F2, R2-F1 and R3-F1 remain resolved under their recorded rulings. Preserve their fixes and regressions. This revision answers no finding as fixed; earlier non-blocking findings retain their recorded severity.
- **One geometry contract.** Let `d(p)` be horizontal distance from feet to hinge, and use a single conservative safety radius `R = leaf.x + leaf.z / 2 + capsule.radius + tuning.clearance` for segment validation, standing and permission to toggle. Include arrival tolerance when choosing a stand-off so arrival still guarantees `d(feet) >= R`. Take the approach side from the selected discovery link's departure endpoint, never from the resident's initial position relative to the doorway plane. Validate the projected navmesh endpoint and every segment, including actual movement after avoidance or collision deflection; a safe destination alone is insufficient.
- **Follower contract.** Let `e = tuning.arrival_radius`. Before crossing, every committed approach movement from actual feet `a` to actual feet `b` must satisfy `min(d(a + t * (b - a))) >= R` for `0 <= t <= 1`. Route validation and following must share the waypoint-advancement rule, or door routes must use an explicitly stricter arrival rule whose movements are validated. Account for the actual-feet connector to the projected start, consecutive skipped waypoints, and departure anywhere within `e` of each reached waypoint; validating only centre-to-centre segments or skipping the initial near waypoint is insufficient. A conservative implementation may validate nominal segments against `R + e`, with a separately checked connector from actual feet and stand-off arrival margin, or validate each newly selected segment from its actual departure and choose another safe route when it fails. Starts with `R <= d(feet) < R + e` must still be able to move safely outward; extra planning margin must not create another blanket rejection. Never teleport feet to their projection. Keep runtime checks after avoidance and collision as the final guard.
- **Recover before approaching.** A resident initially inside `R` with a Closed door must first retreat to clearance on the reachable entry side, keeping the door Closed. During this recovery prefix, for every segment `p(t)`, require `d(p(t)) >= d(p(0))` throughout, with outward progress until clear; checking only endpoints or skipping all segments until the first clear waypoint is insufficient. Keep ordinary collision and closed-door crossing checks. Once outside, every approach segment must remain outside `R`; do not re-enter until the door is Open and its link enabled. This recovery is a prerequisite for the safe approach, not a relaxation of AC1: retain the existing approach/wait/opening/closing clearance assertions and add recovery assertions. Never request a swing until the resident is clear; another actor's moving leaf still uses the existing physics protection and wait policy.
- **Explicit progress.** Distinguish recovery, safe approach, waiting, crossing to the far-side clearance, and optional closing, either in saved state or unambiguously from saved fields. A failed recovery/approach query, an exhausted path short of clearance, or a stalled movement must advance the existing blocked timeout and honor Wait/TurnBack. It must not silently retry forever with `door_progress=None`. Save continuation must include the recovery prefix. Align SPEC 5.14 and `DoorProgress` comments with the route entry side and far-side crossing point; keep physical traversal restricted to Open.
- **Replan after rejection.** A rejected or stalled non-recovering approach invalidates its route; on the next attempt, plan from the current actual feet instead of replaying the same unsafe segment with unchanged progress. Retain the pending door, destination and elapsed wait across invalidation, either explicitly or through saved fields. Count each blocked tick once, preserving the timeout through failed queries and replacement paths; reset only on actual movement progress under the existing wait policy. A genuinely obstructed route may keep waiting or turn back, but the unobstructed reported starts must complete the door sequence. Check save continuation immediately before and after invalidation as well as during recovery, opening and closing.
- **Regression contract.** First extend the yard fixture to accept both start and goal. Add (10, 0, 12.8) to OUTSIDE and (10, 0, 15.2) to INSIDE, with (10, 0, 11.5) to OUTSIDE as the control, for both swing signs. Assert outward recovery with a stationary Closed leaf, then the unchanged swing-clear approach/open/wait/cross/close sequence and arrival. Retain side/rear starts and the negative permission case. Add blocked recovery with both fallback policies and exact continuation after a recovery save. Do not remove clearance checks to admit the new starts or regenerate unrelated goldens.
- **Departure-offset regressions.** Add (7.1, 0, 14.5) and (7.5, 0, 14.5) to INSIDE, and (7.1, 0, 13.5) to OUTSIDE, for both swing signs, retaining all earlier hinge-side cases. Pin a deterministic small matrix spanning the reported wall offsets (z 14.4–14.65 and 13.35–13.6) and x 7–9, including on-mesh controls and starts inside R, between R and R + e, and beyond R + e; retain only collision-free starts with reachable routes. Test a later waypoint departure within `e`, not just the projected start. On approach and wait ticks assert the full R (with only a numerical epsilon), and check the minimum along each actual movement segment rather than only its endpoint; retain the moving-leaf and recovery assertions. Add a forced rejected/stalled approach to exercise replanning and both timeout fallbacks without counter resets. Keep the existing demo fixtures and goldens unchanged unless their inputs actually change.

**Re-evaluation note (2026-11-14).** After rounds 5–6, establish the door sequence's resumption and phase-transition contract before another integration patch. R5-F1 and R6-F1 both expose an invalidated approach being resumed without its geometric prerequisites: first an empty approach falls through to the destination route, then the fix treats any feet outside R as a valid crossing start. The latest session verification passes nav tests (40 passed, 1 ignored), core NPC tests (2 passed), lint and formatting; its player fixture manually clears the route and omits the natural west-side blocker stall. Passing those fixtures does not establish resumption from the real stall path.

- **Ruling and scope.** R6-F1 is upheld and remains open. Its reported yard reproduction meets the review protocol and violates AC1's arrival requirement and the required blocked timeout. The implementation admits crossing from off-axis feet at `npc.rs:310–318`, resets blocked time when assigning the crossing route at `:340`, and excludes crossing from post-collision stall accounting at `:370–371`. R5-F1/R5-F2 and all earlier resolved findings remain resolved; preserve their fixes and regressions. Earlier NON-BLOCKING findings, including R1-F4 and R1-F7, retain their recorded severity. This revision fixes no finding and adds no requirement to resolve those distinct policies.
- **One pending operation.** Separate discovery of a new door from resuming a known door. An invalidated route means approach planning is needed, not arrival. Retain the pending key, route entry side, destination, opening ownership and blocked time through failed queries, replacement routes and recovery completion. Resume that door even when an ordinary path to the destination has become complete because another actor opened it. Plan from actual feet to the stored, validated `progress.approach`; if necessary choose another stand-off under the same entry-side and geometry rules. Failed planning waits with the operation retained. Do not let the ordinary follower substitute a destination or exit route for an unfinished approach. Schedule changes, door removal and TurnBack may cancel as already specified. Saved fields may encode the phases without a new enum, but their interpretation must be unambiguous.
- **Crossing entry invariant.** For every transition from recovery/approach/waiting to crossing, actual feet must be within `e = tuning.arrival_radius` of the validated stand-off, outside R, with the door Open and its synchronized link enabled. An empty path, Open leaf or distance from the hinge alone proves none of the missing conditions. Replanning while the leaf is Open uses the same projected-endpoint, actual-feet connector, arrival-disk and full-R segment checks as an ordinary approach, including movement after avoidance and collision. Retain safe outward recovery near R. Only after stand-off arrival may the resident route to the far-side clearance point. This keeps the open leaf out of the approach and prevents an off-axis crossing route from hitting it. Preserve `opened` when resuming; a door opened solely by another actor must not acquire close-behind ownership.
- **Progress and timeout invariant.** Account for stalls after physics and any rejected movement in both approach and crossing, independently of the pre-crossing swing-clearance guard. A crossing collider stall while the door is Open must advance blocked time exactly once per tick, including when the ordinary follower already counted a wait or reset its counter before collision. Assigning a path or changing phase does not reset elapsed waiting; actual movement progress and the existing bounded detour-retry policy govern resets. Failed queries and exhausted routes short of their active clearance point also count. Apply Wait and TurnBack as specified. Preserve R5-F2: an Alarmed facing pause retains its route and destination and neither consumes blocked time nor invalidates the route. Align SPEC 5.14 and progress comments with these rules without relaxing physical traversal or swing clearance.
- **Regression first, through the real stall.** Use the existing yard, goal INSIDE and player far away at (100, 0, 100). Start at (4, 0, 15) and (5, 0, 16), swing -90, with another actor opening on the first approach tick or 30 ticks later. Supply a radius-0.3 capsule through `Context::blockers`, 0.6–0.9 m ahead, held for 60 or 120 ticks and then removed. Pin a small deterministic set from those reported combinations that produces real approach invalidation; record the blocker placement rule and first failing trace. Do not clear `npc.path` by hand in this regression. Assert the stall/invalidation occurs, crossing starts only at the validated stand-off, full-R segment clearance holds until crossing, and arrival follows blocker removal. Include both fallback policies with a pause shorter than their timeout; use a separate sustained crossing obstruction to prove Wait and TurnBack and exact once-per-tick accounting. Retain controls for self-opening, the opposite swing and an east start; keep dedicated forced-rejection tests separate from natural sequences.
- **Continuation and evidence.** Compare saved and unsaved continuations immediately before and after natural invalidation, while the known door is Open and its approach needs replanning, at crossing entry, and during an Open-door crossing stall. Preserve the pending door, ownership and elapsed blocked time exactly. Retain all recovery, departure-offset, facing, permission, held-leaf and close-behind regressions and the unchanged demo fixtures and goldens. First establish these transition and accounting checks in isolation, then run the full sequence and the existing Verify commands; record measured results and fixture changes in Handoff before answering R6-F1.

## Deliverables
- Per-resident door permission, the open-door sequence in `oxel-nav`'s resident step, saved state, tests, the demo opt-in with goldens, and SPEC 5.14/5.22 text.

## Steps
- [x] (Waived 2026-11-14: reproduced by a mutation check after the implementation, not on the original tree; the fix and its regressions were confirmed in review 7.) Reproduce R6-F1 with a natural west-side capsule blocker and another actor opening the leaf; assert actual route invalidation and record the failing transition and arrival trace before implementation changes.
- [x] Isolate and test pending-door resumption and crossing entry under the contract above: replan to the validated stand-off even when the ordinary destination path is complete, preserve ownership, and admit crossing only after actual arrival with Open and an enabled link.
- [x] Isolate post-collision crossing stall accounting with Wait and TurnBack; preserve elapsed time across path/phase changes, count each tick once, and retain the Alarmed pause exemption. Check exact saved continuation across natural invalidation, resumption, crossing entry and stall.
- [x] Integrate and run the natural blocker cases and controls, then all retained geometry, recovery, facing and save regressions. Align SPEC/comments, answer R6-F1 with evidence, and run the existing Verify commands. Record every fixture change; preserve unrelated demo fixtures and goldens.
- [x] Permission and saved state on `Npc`; door discovery through links she may open.
- [x] Add the near-door regression cases first, demonstrating R2-F1 while retaining the existing swing-clearance cases.
- [x] Add R4-F1's three departure-offset regressions first and record their failures; retain all resolved recovery, side/rear and swing-clearance cases.
- [x] Isolate and test the shared route/follower contract: actual-feet connector, arrival-disk departures, skipped waypoints, full-R segment clearance and safe outward movement near R. Establish this before changing the rest of the door sequence.
- [x] Integrate approach invalidation and deterministic replanning from actual feet, preserving blocked time and saved pending-door state; verify forced stalls with Wait and TurnBack.
- [x] Run the bounded wall-offset matrix and full open/wait/cross/close sequence for both swing signs, with segment assertions against R; verify exact continuation through recovery and route invalidation as well as the existing saved phases. Align SPEC/doc comments and preserve separate demo fixtures and existing goldens.
- [x] Answer R4-F1 with implementation evidence, then run the existing Verify commands and record results and every fixture change in Handoff.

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
- 2026-11-14 10:28 [runner] round 1 started for builder code
- 2026-11-14 10:31 [builder gpt-sol-medium] Added saved permissions and doorway progress plus query-local link discovery; implementing and testing the resident sequence next.
- 2026-11-14 10:32 [builder gpt-sol-medium] Resident sequence fixture passes open, cross and close; added permission refusal, held-leaf timeout and separate cottage save-continuation scenario. Demo fixture compilation is in progress.
- 2026-11-14 10:34 [builder gpt-sol-medium] Added separate cottage routine, exact phase save continuation and approach pin; captured and inspected npc-door golden; updated SPEC and README. Starting required verification.
- 2026-11-14 10:35 [builder gpt-sol-medium] Verification passed nav and core tests but lint rejected an unnecessary too-many-arguments expectation; removed it and retrying verification.
- 2026-11-14 10:35 [builder gpt-sol-medium] Reviewing the final diff found that crossing must plan to the far-side clearance before discovering later doors. Updated that route; re-running verification on the final code.
- 2026-11-14 10:37 [builder gpt-sol-medium] Final WPO verify passed. Full make test is still running; all 43 demo library tests passed, including existing resident pins and golden plus the new cottage door golden and save continuations. Release build is queued after tests.
- 2026-11-14 10:47 [builder gpt-sol-medium] Full suite continues: all ten headless replay tests passed in 424.08 seconds, including unchanged village door and interior goldens. No failures so far.
- 2026-11-14 11:06 [builder gpt-sol-medium] Full make test passed across all workspace targets and documentation tests. make build is compiling the release binaries after the standard target-size sweep.
- 2026-11-14 11:07 [builder gpt-sol-medium] Completed: final WPO verify, full make test including documentation tests, make build and git diff check all passed. Release build finished in 1m 19s. Handoff records fixtures, implementation choices and validation. Ready for WPO review.
- 2026-11-14 11:07 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:07 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 11:08 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 11:14 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 11:14 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-14 11:14 [runner] round 2 started for builder code
- 2026-11-14 11:16 [builder gpt-sol-medium] Fixed route entry side and validated all approach segments; expanded regression fixture passes for side and rear starts and both swing signs. Both blocking findings answered; starting final verification.
- 2026-11-14 11:16 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 11:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 11:21 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 11:21 [runner] review 2 requested changes: R2-F1
- 2026-11-14 11:21 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-14 11:26 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 11:26 [runner] re-evaluation decided revise
- 2026-11-14 11:26 [runner] round 3 started for builder code
- 2026-11-14 11:27 [builder gpt-sol-medium] Near-door regression failed on the unchanged implementation; outward recovery and unified segment checks now pass both swing signs and existing side/rear starts. Adding blocked recovery coverage and final documentation.
- 2026-11-14 11:28 [builder gpt-sol-medium] Recovery, blocked fallback regressions and SPEC alignment complete. Narrow resident tests pass (4). Starting required WPO verification; no fixture regeneration.
- 2026-11-14 11:29 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:29 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 11:29 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 11:34 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 11:34 [runner] review 3 requested changes: R3-F1
- 2026-11-14 11:34 [runner] round 4 started for builder code
- 2026-11-14 11:36 [builder gpt-sol-medium] Fixed hinge-side recovery and added regression evidence; five resident tests pass; starting required verification.
- 2026-11-14 11:36 [builder gpt-sol-medium] Verification passed nav and core tests but lint rejected an unnecessary argument-count expectation; removed it and retrying.
- 2026-11-14 11:37 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:37 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 11:37 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 11:46 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 11:46 [runner] review 4 requested changes: R4-F1
- 2026-11-14 11:46 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-14 11:50 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 11:50 [runner] re-evaluation decided revise
- 2026-11-14 11:50 [runner] round 5 started for builder code
- 2026-11-14 11:52 [builder gpt-sol-medium] Reproduced R4-F1 with 2949 blocked ticks; arrival-disk validation and outward failed-query recovery pass all three departure regressions. Running full-R segment assertions and bounded wall-offset matrix next.
- 2026-11-14 11:54 [builder gpt-sol-medium] Departure regressions and 112 wall-offset cases pass with forced route rejection and full-R segments; stalled approach Wait and TurnBack fixture passes. Handoff and SPEC updated; running required verification.
- 2026-11-14 11:54 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:54 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-14 11:54 [runner] round 5 started for builder code
- 2026-11-14 11:55 [builder gpt-sol-medium] Resumed round 5; inspected arrival-disk validation, saved pending-door replanning and regression fixtures; answered R4-F1 with implementation evidence. Running required verification.
- 2026-11-14 11:56 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 11:56 [runner] check scope: 3 changed package(s) and 6 dependent(s) of 11: oxel-anim, oxel-app, oxel-core, oxel-demo, oxel-nav, oxel-physics, oxel-render, oxel-terrain, oxel-tool
- 2026-11-14 11:56 [builder gpt-sol-medium] Round 5 verification passed: nav tests, core NPC tests, make lint, formatting and scoped clippy across nine packages. R4-F1 is answered; ready for independent review. No demo fixtures or goldens regenerated in this continuation.
- 2026-11-14 11:56 [builder gpt-sol-medium] Arrival-disk contract and full-R movement regressions passed verification.
- 2026-11-14 11:56 [builder gpt-sol-medium] Saved pending-door invalidation and both stalled fallback regressions passed verification.
- 2026-11-14 11:56 [builder gpt-sol-medium] Wall-offset matrix and saved phase regressions passed verification; existing demo fixtures preserved.
- 2026-11-14 11:56 [builder gpt-sol-medium] R4-F1 answered and successful verification recorded in Handoff.
- 2026-11-14 11:57 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 12:04 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 12:04 [runner] review 5 requested changes: R5-F1, R5-F2
- 2026-11-14 12:04 [runner] round 6 started for builder code
- 2026-11-14 12:06 [builder gpt-sol-medium] Fixed player-open invalidated approach and facing timeout regressions; eight player sequences pass; natural yard fixtures restored; running required verification.
- 2026-11-14 12:07 [builder gpt-sol-medium] Round 6 verification passed and status is review; R5-F1 and R5-F2 answered; natural yard and player interaction regressions passed; handoff updated.
- 2026-11-14 12:07 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 12:07 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 12:07 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 12:17 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 12:17 [runner] review 6 requested changes: R6-F1
- 2026-11-14 12:17 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-14 12:20 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-14 12:20 [runner] re-evaluation decided revise
- 2026-11-14 12:20 [runner] round 7 started for builder code
- 2026-11-14 12:24 [builder gpt-sol-medium] Natural blocker regression passes ten sequences; restoring the unsafe empty-route crossing rule makes it fail at tick 32 from off-axis feet (3.801,15.748). Sustained crossing obstruction passes both fallbacks with exact tick accounting. Adding continuation comparisons before final verification.
- 2026-11-14 12:25 [builder gpt-sol-medium] Round 7: eleven resident tests pass including natural invalidation and exact continuation, crossing entry and both sustained crossing fallbacks. SPEC and Handoff updated, demo fixtures unchanged. Running required verification.
- 2026-11-14 12:25 [builder gpt-sol-medium] Known-door resumption and stand-off crossing entry pass natural blocker controls for both fallbacks.
- 2026-11-14 12:25 [builder gpt-sol-medium] Crossing post-collision timeout and exact per-tick save continuation pass both fallback policies.
- 2026-11-14 12:26 [builder gpt-sol-medium] Verification passed nav and core tests but lint rejected a nested fixture conditional; collapsed it and retrying required verification.
- 2026-11-14 12:26 [builder gpt-sol-medium] Round 7 verification passed and status is review; R6-F1 answered, all eleven resident regressions pass, exact continuation and crossing timeout checked, demo fixtures unchanged.
- 2026-11-14 12:27 [runner] builder session ran on gpt-sol-medium
- 2026-11-14 12:27 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 12:27 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 12:37 [runner] settled a reviewer session that outlived its runner (claude-opus-high): ok
- 2026-11-14 12:37 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-14 12:37 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 12:37 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 12:39 [reviewer claude-opus-high] Review 7 paused before any ruling. Done: read the brief, the WP ledger, the diffs of oxel-nav/src/npc.rs and oxel-core/src/npc.rs, step/steer/waiting, and the new fixtures resident_natural_blocker_resumption and resident_crossing_stall_fallbacks. Half done: started a scratch copy for probes, then removed it; no probes or tests were run. Repo unchanged (same 11 git status entries). Next: run cargo test --release -p oxel-nav resident_, then a scratch probe for R6-F1's original inputs: a static blocker 0.6/0.7/0.9 m ahead held 60/120 ticks (the fixture instead refreshes it each tick), external opening at delay 0/30, starts (4,15) and (5,16), swing -90. Also check the crossing exit off-mesh case, where a crossing stall with Wait never ends (R1-F5-like). Then rule on R6-F1 and write the verdict.
- 2026-11-14 13:04 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-14 13:04 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 13:04 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 13:04 [runner] paused at the orchestrator's request before its next session; round not counted; status review
- 2026-11-14 13:06 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-14 13:06 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-14 13:06 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-14 13:15 [runner] reviewer session ran on claude-opus-high
- 2026-11-14 13:15 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-14 11:26)
Revised [WP-0087](/home/grunclepug/code/.worktrees/oxel/t3-84067f24-bc4fd66c3a87641d/docs/plan/wp/WP-0087-npc-opens-doors.md:33) with an explicit outward recovery contract and regression steps. Both rounds exposed approach geometry gaps.

Acceptance criteria and review history remain unchanged. `git diff --check` passed. WPO verification failed because R2-F1 remains unanswered; the next builder must fix it.

DECISION: revise
### After round 4 (gpt-sol-xhigh, 2026-11-14 11:50)
Revised [WP-0087](/home/grunclepug/code/.worktrees/oxel/t3-84067f24-bc4fd66c3a87641d/docs/plan/wp/WP-0087-npc-opens-doors.md:33): R3/R4 repeat the same route/follower mismatch. Added explicit movement invariants, regression-first steps, and replanning that preserves blocked time.

Goal, acceptance criteria and review history are unchanged. `git diff --check` passed; WPO verification failed because R4-F1 remains unanswered and upheld.

DECISION: revise
### After round 6 (gpt-sol-xhigh, 2026-11-14 12:20)
Revised [WP-0087](/home/grunclepug/code/.worktrees/oxel/t3-84067f24-bc4fd66c3a87641d/docs/plan/wp/WP-0087-npc-opens-doors.md:44) with explicit resumption, stand-off arrival, crossing timeout, and natural blocker regression requirements.

R6-F1 remains upheld and open. Goal, acceptance criteria, review history, and implementation files are unchanged.

`git diff --check` passed. WPO verification failed because R6-F1 remains unanswered.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-14 11:14)
I reviewed WP-0087 and am requesting changes: two blocking findings. One is a defect I reproduced on the demo village. No repository file was changed: the reproductions ran in a scratch copy, which I've deleted, and `git status` shows the same 11 entries as at the start. The finding ledger had no open findings, so there are no rulings.

FINDING R1-F1 BLOCKING crates/oxel-nav/src/npc.rs:152
  Basis: a defect reproduced on the real code path and the real data. I copied the tree to a scratch directory and added probe tests that reuse the WP's own setup: the `npc-door.ron` routine, permission for the cottage door and `close_doors = true`. Then I ran `cargo test -p oxel-demo --lib --no-default-features probe_demo_side` for 2400 ticks from three starting points:
  - From (2078, 0, 30), the WP's own start, she opens the door and ends near (2078, 22).
  - From (2078, 0, 16), north of the cottage, nothing happens: `first=None opened=false`, and she ends at her start with `path=0`.
  - From (2070, 0, 23), beside the cottage, the result is the same.
  For all three starts, `nav.path_with_links(start, (2078,0.05,22), walking, &[0])` gives `complete=true`, and the plain `nav.path` gives `false`. The yard fixture behaves the same way. Starting at (3,0,10) or (10,0,2), she gets no `door_progress`, the door stays `Closed` and she never moves in 3000 ticks.
  Problem: `side` comes from which side of the doorway's infinite plane she is standing on, not from the side her route reaches the door from. Anyone north of or beside the house is on the inner side of the plane z = 26.2, so `approach` lands inside the room. The approach path at :165 is then incomplete and `door_progress` is never set. A permitted resident whose target is behind a shut door does nothing unless she happens to start in front of it. That contradicts the Goal and the SPEC 5.14 text "stopping on her starting side".
  Fix: take the side from the discovery path itself: the position of the `LinkStart` waypoint (or the via's `from_pos`) for that link, projected onto `across()`. Add a test that starts beside or behind the house.

FINDING R1-F2 BLOCKING crates/oxel-nav/src/door.rs:175
  Basis: AC1, "stops outside the swing arc (never inside it while approaching, waiting, or while the leaf moves)".
  Problem: the swing check runs only when `!p.crossing && door.swinging()`, which is the opening swing. Nothing checks the approach walk, the wait before the toggle takes effect, or the close-behind swing, when `crossing` is true and the leaf sweeps the side she is now on. Also, in both fixtures (yard and cottage) the leaf opens away from her (toward -Z). So the one check that exists cannot fail, and the stand-off point is never tested against a leaf that swings toward her.
  Fix: check `flat(feet - hinge) > leaf.x + radius` on every tick where progress exists and she is not crossing, and on every tick the leaf moves, closing included. Add a case where the leaf swings toward her, for example `swing: -90.0`.

FINDING R1-F3 NON-BLOCKING crates/oxel-nav/src/npc.rs:243
  Basis: wrong behaviour for any `Wander` resident that has door keys.
  Problem: the hold branch takes `npc.destination` and then calls `step`. With destination `None`, `step`'s `Activity::Wander` branch picks a new wander target, draws from the RNG, plans a path and moves the walker toward it. Each hold tick she therefore takes a step toward a random point while "waiting" at the door. The saved destination is restored afterwards, but the RNG draws and the movement stay.
  Fix: give the hold its own standing step (a stride with no forward movement plus the animation update), or set her destination to her current feet instead of `None`.

FINDING R1-F4 NON-BLOCKING crates/oxel-nav/src/npc.rs:208
  Basis: a possible deadlock with no recovery.
  Problem: if the door starts `Closing` while she is in the doorway (`auto_close`, or someone else toggling it), she holds there. `step_door` then stops the leaf against her capsule. With `Fallback::Wait` she stands in the doorway for good, and the door stays stuck. With `TurnBack` she abandons her target.
  Fix: while crossing, keep walking to the exit point, because her own capsule already holds the leaf back; or re-request opening if she opened the door.

FINDING R1-F5 NON-BLOCKING crates/oxel-nav/src/npc.rs:171
  Basis: she can get stuck with no timeout.
  Problem: the arrival test compares her feet with the raw `approach`. Her path ends at the mesh's nearest point to `approach`, and that point differs when `approach` is off the mesh (a doorway facing a wall or narrow passage closer than about 1.9 m). She then never gets within `arrival_radius`. She never holds, so `blocked_ticks` never advances, and she stands idle at the path's end indefinitely.
  Fix: store the approach point as the path's last waypoint, or count non-arrival at the end of the path as waiting.

FINDING R1-F6 NON-BLOCKING crates/oxel-nav/src/npc.rs:128
  Basis: simulation cost per tick.
  Problem: on every tick, every resident with a destination and no door progress now runs a full `nav.path(feet, goal)`, including residents with no door keys. Before, she planned only when her path was empty.
  Fix: check `!npc.door_keys.is_empty()` (and ideally `npc.path.is_empty()`) before the discovery query.

FINDING R1-F7 NON-BLOCKING crates/oxel-nav/src/door.rs:476
  Basis: AC3, "fallbacks apply". The held-leaf case runs only with `Fallback::TurnBack`.
  Problem: there is no check that `Fallback::Wait` keeps her outside the swing and still waiting after `wait_ticks`. The close-behind wait is not tested either; there, `TurnBack` sends her back out through the door once the timeout passes.
  Fix: add a held case with `Fallback::Wait`. Consider whether a close-behind timeout should drop only the closing step instead of turning her back.

Checks that came out clean:
- The query-local link override in `mesh.rs` and `query.rs` leaves the shared link state unchanged, and a test covers that.
- Saving `Npc` with the new default fields omitted, and loading older saves, works.
- Door choice is deterministic: `min_by_key`, residents in key order.
- The demo's link indices match the order in which links are added.
- The README change is limited to this feature.
- Both Try-it commands exist and match the tests. `client` is a default feature, so the golden check runs.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-14 11:21)
**Review 2 of WP-0087: changes requested.** Both findings from review 1 are fixed, but the round-2 fix for the swing check introduced a new blocking defect.

No repository files changed. I ran the probes in a scratch copy and then deleted it, and `git status` still shows the same 11 entries.

What I ran:
- **Nav tests:** `cargo test -p oxel-nav resident_opens` passed (1 test), and the full `cargo test -p oxel-nav` passed (33 passed, 1 ignored).
- **Core tests:** `cargo test -p oxel-core npc` passed (2 tests).
- **Demo test:** `cargo test -p oxel-demo --lib permitted_cottage` passed (1 test, including the golden check).
- **Lint:** `make lint` passed.

**Demo probe for R1-F1.** I put the cottage routine, permission and close-behind into the demo village and ran 2400 ticks from four starts. From every start she sets up her door sequence on tick 1, the door opens, she ends within 0.09 m of (2078, 22) and the door ends `Closed`:

| Start | Smallest clearance outside the swing |
|---|---|
| (2078, 0, 30) | 0.216 m |
| (2078, 0, 16) | 0.217 m |
| (2070, 0, 23) | 0.219 m |
| (2086, 0, 23) | 0.214 m |

**Yard probe for the new finding.** Same yard setup and permission, swing 90:

| Start | Goal | Result |
|---|---|---|
| (10, 0, 12.8) | OUTSIDE | stays at start, `door_progress=None`, door `Closed` |
| (10, 0, 15.2) | INSIDE | stays at start, `door_progress=None`, door `Closed` |
| (10, 0, 11.5) | OUTSIDE | approaches, opens, crosses, closes |

RULING R1-F1 RESOLVED: discovery now takes the side from the link entry position (`Via::Link::from`, which `link_steps` sets on the departure side). The yard test covers the starts from review 1, (3, 0, 10) and (10, 0, 2), and my demo probe from the north and side starts that failed in review 1 now opens the door and reaches the target.

RULING R1-F2 RESOLVED: `crates/oxel-nav/src/door.rs` now checks the swing clearance on every tick where door progress exists and she is not crossing, and on every tick the leaf moves, which covers the closing swing while she is crossing. It runs for swing −90 and 90 from all three starts, and every case passes.

FINDING R2-F1 BLOCKING crates/oxel-nav/src/npc.rs:176
  Basis: a defect reproduced on the real code path and the WP's own yard data. In a scratch copy I added `probe_near_door`, which runs `resident_door_case` unchanged except for the start and goal, and ran `cargo test -p oxel-nav probe_near_door -- --nocapture` for 3000 ticks with permission, swing 90 and `Fallback::Wait`. From (10, 0, 12.8) inside, going to OUTSIDE, she ends at `(10.0, 0.0001, 12.8)` with `door=Closed progress=None`. From (10, 0, 15.2) outside, going to INSIDE, she ends at `(10.0, 0.0001, 15.2)` with `door=Closed progress=None`. From (10, 0, 11.5) she approaches, opens and crosses normally.
  Problem: the round-2 segment check starts with `previous = feet`. When she starts within `leaf.x + radius + clearance` (1.75 m) of the hinge, the first segment fails on all 8 stand-off attempts, so `door_progress` is never set. She never holds, so `blocked_ticks` never advances, and no timeout or fallback applies. A permitted resident whose bed or work anchor is next to a door can never leave through it. This is the same symptom as R1-F1, introduced by the R1-F2 fix.
  Fix: reject only segments that move closer to the hinge inside the bound, for example by checking from the first waypoint outside the bound, so walking out of the swing is allowed. Add a yard case that starts next to the door.

FINDING R2-F2 NON-BLOCKING SPEC.md:556
  Basis: a doc claim the code doesn't match, after the R1-F1 fix.
  Problem: SPEC says she stops "on her starting side", and both `DoorProgress` doc comments (crates/oxel-core/src/npc.rs:13 and :15) describe the field as the "starting side". The code now uses the side her discovery route enters the doorway from, which differs from the side she starts on for anyone north of or beside the cottage. SPEC also says "then replans normally", but on `Open` she first plans to a far-side exit point and only replans to her target after clearing the swing.
  Fix: say "the side her route reaches the doorway from" in SPEC and both doc comments, and describe the crossing to the exit point.

FINDING R2-F3 NON-BLOCKING games/demo/src/npc.rs:228
  Basis: tidiness and per-tick cost; behaviour is unchanged.
  Problem: the door snapshot and `sync_door` loop at the top of `step` are now overridden by the per-resident `keyed` snapshot and resync, and its `doors` binding is shadowed.
  Fix: drop the top-of-function snapshot and sync loop.

Where I found nothing:
- Residents without door keys still go straight to `step`, so their behaviour is unchanged. The per-resident resync only matters after an action, and only residents with keys produce actions.
- The new `Npc` fields are left out of saves when empty, and older saves load with none.
- Door choice and processing are deterministic: `min_by_key` and stable key order, with no hash maps.
- The saved state round-trips exactly on every tick of the sequence, closing included.
- Both Try it commands exist and pass.
- The README change is limited to this feature.

Review 1's non-blocking findings R1-F3 through R1-F7 still apply to the code. I haven't raised them again.

VERDICT: CHANGES_REQUESTED
### Review 3, round 3 (claude-opus-high for review, 2026-11-14 11:34)
**Review 3 of WP-0087: changes requested.** The fix for R2-F1 works for the starts that review asked for. One blocking defect remains: a resident who starts beside the hinge, along the wall, never leaves.

No repository files were changed. I ran the probes in a scratch copy and then deleted it. `git status` still shows the same 11 entries.

**What I ran:**
- **Nav tests:** `cargo test -p oxel-nav resident_` passed 4 tests: `resident_opens_crosses_and_closes_with_saved_progress`, `resident_recovers_near_door`, `resident_blocked_recovery_fallbacks`, and one existing resident test.
- **Demo tests:** `cargo test -p oxel-demo --lib npc` passed 12 tests. The existing pins and goldens (`recorded_resident_positions`, `scheduled_residents_match_golden`) still pass, and so does `permitted_cottage_resident_opens_enters_closes_and_replays`.
- **Core tests:** `cargo test -p oxel-core npc` passed 2 tests.
- **Lint:** `make lint` passed.

RULING R2-F1 RESOLVED: the starts (10, 0, 12.8) → OUTSIDE and (10, 0, 15.2) → INSIDE now recover outward, open the door, cross and close it, for swing ±90. `resident_recovers_near_door` covers them and passes. The new failure below has a different cause (route-following versus validated waypoints), so I've filed it as R3-F1 rather than keeping R2-F1 open.

FINDING R3-F1 BLOCKING crates/oxel-nav/src/npc.rs:175
  Basis: a defect reproduced on the real code path and the WP's own yard data. In a scratch copy I added `probe_beside_hinge`, which calls `resident_door_case(true, false, start, goal, swing)` unchanged except for the start and goal, with `Fallback::Wait`, for 3000 ticks. I ran `cargo test -p oxel-nav probe_beside_hinge -- --nocapture`. All of these starts are within R (1.78 m) of the hinge at (9.3, 14), next to the wall:
  - **(8.0, 0, 14.5) → INSIDE, swing ±90:** discovery accepts the path [(8.0, 14.6), (10.0, 19.6)] with `recovering: true`. A trace at `*walker = before` (:309) shows the same move on every tick from 1 to 2500: (8.0, 14.5) → (8.0097, 14.5248), reverted each time. She ends with `waypoint: 1`, `blocked_ticks: 2999`, door `Closed`, still `recovering`.
  - **(7.7, 0, 13.5) → OUTSIDE, swing ±90:** the same result, frozen with `blocked_ticks: 2998`.
  - **(7.7, 0, 14.5) → INSIDE, swing ±90:** all 8 stand-off attempts fail. The fallback at :206 sets `approach: feet` and clears the path, so she holds where she stands for good, with `blocked_ticks: 2998`.
  - **Controls:** (8.3, 14.5) and (8.0, 13.5) pass.
  Problem: two separate causes.
  - **The follower takes a shortcut the check never saw.** The check at :175–:181 validates the planned waypoints from `feet`. The first waypoint is the projected start, 0.1 m away, so the follower skips it (arrival radius at :418) and heads straight for the second. From her feet that direction points toward the hinge (a·δ < 0), so the movement check at :308 reverts it. The revert restores the whole `Walker`, so the next tick tries exactly the same move, and she never gets out.
  - **No direct retreat.** When every stand-off path starts inward, there is no plain outward step to fall back on, even though walking away from the hinge along the wall is open.
  In both cases she never reaches clearance. With Wait she stands there for good; with TurnBack she gives up on her target. That breaks the WP's contract: "A resident initially inside `R` with a Closed door must first retreat to clearance on the reachable entry side."
  Fix: check the recovery prefix the way the follower actually walks it (from her feet to the first waypoint she will really head for, or drop the projected-start waypoint). Add an explicit outward retreat when no stand-off path is monotone, for example a radial step away from the hinge checked with `local_clear`. Add yard cases that start beside the hinge on both sides, such as (8.0, 14.5), (7.7, 14.5) and (7.7, 13.5).

FINDING R3-F2 NON-BLOCKING crates/oxel-nav/src/npc.rs:309
  Basis: robustness; the frozen loop above comes from this.
  Problem: a rejected move restores the whole `Walker`, facing and speed included. Because she can't turn or slow down, a move rejected once is tried again exactly on every later tick. A partial deflection away from the hinge could never happen, even where one exists.
  Fix: when a move is rejected, keep her standing in place but let her turn and update her animation, as the hold branch already does, or limit the move to its outward part.

FINDING R3-F3 NON-BLOCKING crates/oxel-nav/src/npc.rs:311
  Basis: correctness of the timeout count.
  Problem: on a stalled tick, `blocked_ticks.max(blocked_before)` is followed by `waiting()`. If `step` had already counted that tick through its own detour wait, it is counted twice and the timeout runs out early. In the traces above it counted once per tick, so this is only a possibility.
  Fix: add 1 to `blocked_before` only when `step` didn't already increase it.

Where I found nothing:
- **Wall-free starts:** on an approach the toggle is requested only once she is clear and not recovering, and only for `Closed` or `Closing` doors. While she recovers the leaf stays `Closed` and she requests no toggle; the test asserts both.
- **Hold branch:** it uses her current feet as the destination, so a Wander resident no longer steps or draws random numbers while she waits.
- **Docs:** the SPEC 5.14 text and the `DoorProgress` doc comments now name the route's entry side and the crossing to the far-side clearance point, so R2-F2's doc gap is closed.
- **Saves:** every progress tick in the nav fixture round-trips through RON exactly, recovery ticks included. The demo cottage scenario compares dumps after saves in all three phases.
- **Unchanged behaviour:** residents without door keys still bypass discovery. The existing demo pins and goldens pass unchanged.
- **Try it:** both commands exist and pass.
- **README:** the change is limited to this feature.

Review 1's non-blocking findings R1-F4, R1-F5 and R1-F7 still apply in part (crossing while `Closing`, and close-behind TurnBack sending her back through the door). I haven't raised them again.

VERDICT: CHANGES_REQUESTED
### Review 4, round 4 (claude-opus-high for review, 2026-11-14 11:46)
**Review 4 of WP-0087: changes requested.** The fix for R3-F1 works for the starts that review asked for. One new blocking defect remains: the approach check validates a route the follower doesn't actually walk, so a permitted resident who starts beside the wall freezes on the edge of R for good.

No repository file was changed. I ran the probes in a scratch copy, which I've deleted. `git status` shows the same 11 entries as at the start.

**What I ran:**
- **Nav tests:** `cargo test -p oxel-nav resident_` passed 5 tests: `resident_opens_crosses_and_closes_with_saved_progress`, `resident_recovers_near_door`, `resident_recovers_beside_hinge`, `resident_blocked_recovery_fallbacks`, and one existing resident test.
- **Demo test:** `cargo test -p oxel-demo --lib permitted_cottage` passed 1 test.
- **Try it:** both commands exist and pass.

RULING R3-F1 RESOLVED: all three requested starts, (8.0, 0, 14.5) and (7.7, 0, 14.5) to INSIDE and (7.7, 0, 13.5) to OUTSIDE, now recover, open, cross and close for swing ±90 (`resident_recovers_beside_hinge`). There is now a direct outward retreat (npc.rs:233–252). The failure below has a different cause: the approach check, not recovery, and it also hits starts outside R. So I've filed it as R4-F1 rather than keeping R3-F1 open.

FINDING R4-F1 BLOCKING crates/oxel-nav/src/npc.rs:175
  Basis: a defect reproduced on the real code path and the WP's own yard data. In a scratch copy I added probes that call `resident_door_case(true, false, start, goal, swing)` unchanged, with `Fallback::Wait` and 3000 ticks, then ran `cargo test -p oxel-nav probe_fine -- --nocapture` and `probe_one`.
  - **Grid (swing 90):** of 492 starts with x from 7.0 to 9.0 and z from 14.4 to 14.65 or 13.35 to 13.6, 31 fail.
  - **Which starts fail:** every failure starts 0.05 to 0.2 m off the eroded mesh, next to the wall. That includes z = 14.5, the same z as R3-F1's accepted starts.
  - **Starts outside R fail too:** (7.1, 0, 14.5), 2.256 m from the hinge, never enters recovery.
  - **(7.1, 0, 14.5) → INSIDE, swing ±90:** she freezes at (8.1249, 15.3372), 1.780 m from the hinge, which is exactly R. At the end: `door_progress` is approaching (not recovering), `waypoint: 1`, `blocked_ticks: 2949`, door `Closed`. She never reaches her target.
  - **(7.5, 0, 14.5) → INSIDE:** she freezes at (7.6957, 14.7798), 1.784 m from the hinge, with `blocked_ticks: 2986`.
  - **(7.1, 0, 13.5) → OUTSIDE:** the same freeze, mirrored, at (8.1249, 12.6628).
  - **Controls:** every on-mesh start (z 14.6 to 14.65 and 13.35 to 13.4) passes.
  Problem: the check at :175–:186 validates segments from each waypoint's position. The follower doesn't start there:
  - She heads for the next waypoint from wherever she was when she came within `arrival_radius` of the previous one. Here that is up to 0.1 m short of the projected start (x, 14.6).
  - The accepted stand-off segment passes the hinge with almost no margin. For start (7.1, 14.5) the closest approach is 1.814 against R = 1.78. Departing from 0.1 m off the waypoint drops it below R.
  - The movement check at :339 then rejects every step that would enter R. She stops on the bound, and the planned direction never changes because nothing re-plans while `door_progress` is set.
  - With `Wait` she stands there indefinitely and the door never opens. With `TurnBack` she abandons her target.
  This breaks AC1 ("walks through and reaches her target"). It also breaks the WP's contract: "Validate the projected navmesh endpoint and every segment, including actual movement after avoidance or collision deflection; a safe destination alone is insufficient." The R3-F1 answer ("Approach validation skips arrival-distance waypoints just as the follower does") doesn't cover the departure offset.
  Fix: validate approach segments against R plus `arrival_radius`, or prepend her actual feet and validate from where she will really depart. Also, when a non-recovering approach stalls, drop the progress and run discovery again from her current feet instead of freezing. Add yard cases for (7.1, 14.5), (7.5, 14.5) and (7.1, 13.5), for both swing signs.

FINDING R4-F2 NON-BLOCKING crates/oxel-nav/src/npc.rs:237
  Basis: a door rotated away from yaw 0 gets wrong fallback retreat directions.
  Problem: the third and fourth retreat candidates are world `-DVec3::X` and `DVec3::X`, not the door's own along-wall direction. For a door with yaw 90°, those candidates point across the doorway, so the sideways retreat along the wall that this round added for R3-F1 is missing. `blocked_door` and `door_segment` keep her safe, but she can fall back to holding in place inside R.
  Fix: use the hinge-to-free-edge direction of the closed leaf and its negation, which is ±X rotated by `hinge.yaw`.

FINDING R4-F3 NON-BLOCKING crates/oxel-nav/src/door.rs:268
  Basis: test strength.
  Problem: outside recovery, the fixture's clearance assertion uses `leaf.x + capsule.radius` (1.7 m), not the SPEC's R (`leaf.x + leaf.z/2 + radius + clearance` = 1.78 m). A route that cuts up to 8 cm inside R passes the test, even though SPEC 5.14 says "every approach segment stays outside R".
  Fix: assert against R (minus a small epsilon) on approach and wait ticks.

Where I found nothing:
- **Recovery:** in 252 of the 256 grid starts within 1.95 m of the hinge (both swing signs, both goals), she recovers or approaches, opens, crosses, closes and reaches her target. The 4 that failed were off-mesh starts at x = 7.5, the same cause as R4-F1. During recovery the leaf stays `Closed`, her distance to the hinge never decreases, and she requests no toggle.
- **Movement and timeout:** a rejected move now keeps her facing updates, and a stalled tick counts once (R3-F2 and R3-F3).
- **Saves:** every progress tick round-trips through RON exactly, recovery included.
- **Unchanged behaviour:** residents without door keys skip discovery entirely.
- **Docs:** the SPEC 5.14 and 5.22 text and the `DoorProgress` comments match the code apart from R4-F1.
- **README:** the change is limited to this feature.

VERDICT: CHANGES_REQUESTED
### Review 5, round 5 (claude-opus-high for review, 2026-11-14 12:04)
**Review 5 of WP-0087: changes requested.** R4-F1 is fixed. Two new blocking defects turned up, and both appear only when the player is involved: one when the player opens the door, one when she stops to face the player. No repository file changed (`git status` still shows the same 11 entries). The probes ran in a scratch copy at `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-84067f24-bc4fd66c3a87641d/d6e46b72-7c6e-4652-8a35-2f11548915c5/scratchpad/copy`, with its own target directory.

**What I ran:**
- **Nav tests:** `cargo test -p oxel-nav resident_` passed 8 tests in 26.86 s, including `resident_departure_offsets`, `resident_wall_offset_matrix` and `resident_stalled_approach_fallbacks`.
- **Demo tests:** `cargo test -p oxel-demo --lib npc` passed 12 tests. The existing pins and goldens (`recorded_resident_positions`, `scheduled_residents_match_golden`) are unchanged, and `permitted_cottage_resident_opens_enters_closes_and_replays` passes.
- **Scratch copy:** I disabled the fixture's forced route injection (door.rs:250) so the natural sequence runs, then ran `cargo test --release -p oxel-nav probe_ -- --nocapture`:
  - `probe_r4_grid`: review 4's full grid, x 7.0 to 9.0 in 0.05 m steps, z 14.4 to 14.65 → INSIDE and 13.35 to 13.6 → OUTSIDE, swing ±90. Result: `PROBE total 984 fails 0`.
  - `probe_yard`: every 0.5 m start in the yard at least 0.45 m from the walls, with a reachable route, swing ±90. Result: `PROBE total 2610 fails 0`.

RULING R4-F1 RESOLVED: npc.rs:191–201 now checks each approach segment with the clearance widened by `arrival_radius`. The runtime guard at :367–379 clears a stalled route and discovery runs again from her actual feet. All three reported starts pass for swing ±90 in `resident_departure_offsets`. Run without the forced injection, my 984-start grid and 2610-start yard sweep pass every assertion of `resident_door_case`: clearance against the full R on every movement segment, recovery, saves, reaching the target, and the door ending `Closed`.

FINDING R5-F1 BLOCKING crates/oxel-nav/src/npc.rs:241
  Basis: a defect reproduced on the real code path and the WP's own yard data. In the scratch copy, `probe_player_opens` builds the yard exactly as `resident_door_run` does: permission, `close_doors`, `Tuning::default()` (so `face_player: true` and `Fallback::Wait`, the demo's tuning) and goal INSIDE.
  - **Input:** on the tick her approach progress is first set, the player toggles the door and stands within 2.5 m for 120 ticks, so she stops to face him. Then he leaves.
  - **Command:** `cargo test --release -p oxel-nav probe_player -- --nocapture`.
  - **(13, 0, 18), swing ±90:** after 3000 ticks she is at (10.385, 15.412), 5.425 m from the goal and 1.780 m (= R) from the hinge. The door is `Open`, `door_progress` is approaching (`crossing: false`), `path 0`, `blocked 2741`.
  - **(7, 0, 18):** frozen at (9.237, 15.787), 1.788 m from the hinge.
  - **(16, 0, 15):** frozen at (10.774, 15.027), 1.796 m from the hinge.
  - **Controls:** the same starts with no player nearby (`near 0`) reach the goal. The OUTSIDE start passes too, but only because the straight plain route happens to pass through the approach point.
  Problem: the chain that freezes her:
  - Facing the player is a no-movement tick, so :370–379 clears her approach route.
  - On the next tick :129–133 drops the progress so discovery can run. But the door is now `Open` and its link enabled, so the plain path at :143–145 is complete and discovery is skipped.
  - :241 restores the pending approach with an empty path. The hold/crossing branch needs `!npc.path.is_empty()` (:308), so it never runs.
  - `step` plans the plain route to the destination. The guard at :367, still active because she isn't crossing, rejects each step at the R bound and clears the path again.
  - She is stuck for good with the door open, never reaching her target. That contradicts AC1 ("walks through and reaches her target") and the WP's Context ("Once `Open` and the link is enabled, re-plan through it"; "the unobstructed reported starts must complete the door sequence"). Any approach stall while someone else has opened the door leads to the same state.
  Fix: when a non-crossing pending approach comes back with an empty path, plan to `progress.approach` (with the same segment validation) rather than letting `step` plan to the destination. Or, if the door is already passable and its link enabled, start the crossing as soon as she is safe. Add a yard case where the door is opened by someone else during an approach that stalls, from off-axis starts.

FINDING R5-F2 BLOCKING crates/oxel-nav/src/npc.rs:370
  Basis: a defect reproduced on the real code path and the WP's own yard data. In the scratch copy, `probe_facing_turnback` uses the same yard setup with `face_player: true`, `Fallback::TurnBack`, start OUTSIDE and the door left `Closed`. The player stands at (11.2, 0, 16.4) for 300 ticks. Command: `cargo test --release -p oxel-nav probe_facing -- --nocapture`. Output: by tick 250, `blocked 180`, `door_progress None`, and her destination has been switched to her wander origin. At tick 2999 she is still at (10.0, 17.97), 7.97 m from the goal, door `Closed`.
  Problem: the post-step stall check at :370–379 treats every tick she moves less than 2 mm as blocked, including ticks where `step` deliberately stops her to face the player (`NpcState::Alarmed`).
  - With door keys, facing the player for `wait_ticks` therefore uses up the blocked-wait timeout. With TurnBack she abandons her target.
  - SPEC 5.14 says of facing: "She retains her route and resumes after the player leaves range". Before this change, facing never advanced `blocked_ticks`; only `steer` did.
  - The same check also clears her approach route on every facing tick, which is what triggers R5-F1.
  Fix: skip stall accounting and route clearing when `step` left her `Alarmed` (facing the player). Add a facing case with TurnBack.

FINDING R5-F3 NON-BLOCKING crates/oxel-nav/src/door.rs:250
  Basis: test strength.
  Problem: every `resident_door_case` run, matrix and regressions included, injects the hinge as a waypoint once her approach starts. So no committed fixture runs the natural approach without that one forced rejection. My unforced probes show the natural sequence passes, so nothing is hidden today, but a later regression in plain approach following would surface only in the replanned route.
  Fix: force the rejection only in a dedicated case (for example `resident_stalled_approach_fallbacks`, or a new flag on `resident_door_run`), and let the other cases run unforced.

Where I found nothing:
- **Approach and recovery:** with the forced injection off, approach, wait, opening and closing all stay outside R along every segment, and recovery moves outward with the leaf `Closed` and no toggle request, across 3594 starts.
- **Permission refusal and held leaf:** both pass in `resident_opens_crosses_and_closes_with_saved_progress`.
- **Unchanged behaviour:** residents without door keys skip discovery and the door logic. The existing demo pins and goldens pass unchanged (12 demo NPC tests).
- **Saves:** older saves load with no keys (the core test asserts it), and every progress tick round-trips through RON exactly.
- **Determinism:** door permissions use `BTreeSet`, the door is chosen with `min_by_key`, and the discovery override is query-local and leaves `link_enabled` unchanged (asserted in `a_closed_door_blocks_paths_and_an_open_one_lets_them_through`).
- **Docs:** the SPEC 5.14 and 5.22 text matches the code, apart from the facing interaction in R5-F2.
- **README:** the change is limited to this feature.
- **Try it:** `cargo test -p oxel-nav resident_opens` and `cargo test -p oxel-demo --lib permitted_cottage` both exist and pass.

Earlier non-blocking findings R1-F4 and R1-F7 (crossing while `Closing`; close-behind waiting or turning back while someone occupies the swing) still apply. I haven't raised them again.

VERDICT: CHANGES_REQUESTED
### Review 6, round 6 (claude-opus-high for review, 2026-11-14 12:17)
**Review 6 of WP-0087: changes requested.** The fixes for both open findings work for the cases they were reported on. One new blocking defect remains, and the R5-F1 fix itself introduces it.

No repository file was changed, and `git status` still shows the same 11 entries. The probes ran in a scratch copy with its own target directory, which I've deleted.

**What I ran:**
- **Nav tests:** `cargo test --release -p oxel-nav resident_` passed 9 tests, including `resident_player_interactions`.
- **Demo tests:** `cargo test -p oxel-demo --lib npc` passed 12 tests. The existing pins and goldens and `permitted_cottage_resident_opens_enters_closes_and_replays` are unchanged and pass.
- **Lint:** `make lint` passed.
- **Probes** (scratch copy, yard set up exactly as `resident_door_run` does: permission, `close_doors`, default `Tuning` with `face_player` on, a RON save round-trip every tick, 4000 ticks):
  - `probe_facing`, with TurnBack and the player in front for 100, 250 or 400 ticks, over 7 starts and swing ±90: 42 runs, 0 failures.
  - `probe_player`: 7 off-axis starts, swing ±90, another actor opening the door 0 to 130 ticks into the approach, facing pauses of 0 to 400 ticks, and forced route invalidation (the same injection as the builder's tick-150 case) at 10 to 200 ticks: 1680 runs, 45 failures. Every failure is either R6-F1 below or the known R1-F4.
  - `probe_blocker`: 432 runs, 40 failures, all R6-F1.

RULING R5-F1 RESOLVED: the three reported starts, (13, 18), (7, 18) and (16, 15), now complete for swing ±90 when the player opens the door and the approach is invalidated (`resident_player_interactions`). Facing no longer clears her route, so the reported chain no longer happens. The new clause at npc.rs:310–318 picks up an invalidated approach once the door is Open. The failure below has a different cause: the crossing route from off-axis feet. I've filed it as R6-F1 rather than keeping R5-F1 open.

RULING R5-F2 RESOLVED: npc.rs:377 skips stall accounting and route clearing while she is `Alarmed`. `blocked_ticks` and her destination stay unchanged while she faces the player (asserted for ticks 3–150). With TurnBack, a 300-tick facing pause no longer turns her back, and she then opens, crosses and closes. My `probe_facing` sweep found no failures.

FINDING R6-F1 BLOCKING crates/oxel-nav/src/npc.rs:310
  Basis: a defect reproduced on the real code path and the WP's own yard data.
  - **Setup:** the scratch probe builds the yard exactly as `resident_door_run` does. Goal INSIDE, swing −90, player far away at (100, 0, 100).
  - **Input:** another actor toggles the door on the tick her approach progress is first set, or 30 ticks later. A character capsule (radius 0.3, passed in `Context::blockers`) stands 0.6, 0.7 or 0.9 m ahead of her for 60 or 120 ticks, then leaves. There is no forced invalidation.
  - **Command:** `cargo test --release -p oxel-nav probe_blocker -- --nocapture`.
  - **Starts (4, 0, 15) and (5, 0, 16):** after 4000 ticks she stands at (8.9499, 0.02, 15.030), 1.088 m from the hinge and 5.138 m from the goal. The door is `Open` and `door_progress` is `crossing: true, opened: false`, with `blocked 0`. Fallback::Wait and Fallback::TurnBack give the same result.
  - **Controls:** the same blockers with no other actor opening the door (she opens it herself) pass. The east starts (16, 15) and (15, 16) pass for both swing signs. Blockers held for only 20 ticks pass.
  - **Forced invalidation:** `probe_player` reproduces the same freeze from (4, 15), swing −90.
  Problem: the trace (`probe_trace`):
  - **t≈25:** the blocker stall clears her approach route (`path []`, `blocked 9`).
  - **t≈50:** the door is now Open. The new clause (path empty, door passable, link enabled, feet ≥ R) starts the crossing from (4.13, 15.12), 5.29 m off-axis.
  - **The crossing route:** `nav.path(feet, exit)` gives [(4.13, 15.12), (10, 15.03), (10, 12.97), …], running along z≈15.1. With swing −90 the open leaf lies on her side along x≈9.3, z 14 to 15.4. The navmesh doesn't model the open leaf, so the route goes straight into it.
  - **t≈275 onward:** the leaf's collider pins her at x = 8.95. The crossing branch set `blocked_ticks = 0` (:340), and stalled crossing ticks never count as blocked, so neither Wait nor TurnBack ever applies.
  - **Before this round:** a crossing always started from the stand-off point on the doorway axis, so the open leaf never sat between her and the doorway.
  - **Result:** a permitted resident whose approach stalls naturally (a character in the way) while someone else opens the door never reaches her target and is stuck with no timeout. That breaks AC1 ("walks through and reaches her target") and AC3 ("the blocked-wait timeout and fallbacks apply as SPEC 5.14 states"). It also breaks the WP Context's requirement that "the unobstructed reported starts must complete the door sequence", and SPEC 5.14's "Every waiting or stalled … tick counts toward the ordinary blocked timeout and fallback".
  Fix: when an invalidated approach finds the door already Open, re-plan to the validated stand-off point (`progress.approach`, with the same segment checks) and start the crossing only from there. Also count stalled crossing ticks toward the blocked timeout. Add a yard case with a natural blocker stall from a west start with swing −90.

FINDING R6-F2 NON-BLOCKING crates/oxel-nav/src/door.rs:188
  Basis: test strength. `resident_player_interactions` reaches the empty-path-with-Open-door state only by clearing `npc.path` by hand at tick 150, from starts where the open leaf never lies between her and the doorway. No fixture produces the state through the real stall branch (:378–390), and none covers the leaf opening onto the side she approaches from. That gap is why R6-F1 passes the committed tests.
  Problem: the R5-F1 path is tested only through an injected state, in a geometry that hides the crossing defect.
  Fix: add a case where a blocker in `Context::blockers` causes the stall, from a hinge-side start with the leaf opening toward her.

Where I found nothing:
- **Facing (R5-F2):** facing pauses don't advance `blocked_ticks` and keep her route and destination, for both fallbacks.
- **Self-opened sequences:** with no other actor touching the door, every probe passes, including with blockers. Approach and wait stay outside R along every segment.
- **Saves:** every tick of every probe round-trips through RON exactly, the invalidated and crossing states included.
- **Unchanged behaviour:** the existing demo pins and goldens pass unchanged, and residents without door keys skip the door logic.
- **Try it:** both commands exist and pass.
- **README:** the change is limited to this feature.

Earlier non-blocking findings still apply, and I haven't raised them again:
- **R1-F4:** from (10, 18) with swing −90, another actor closing the door 130 ticks into the sequence leaves her holding in the doorway inside R with Wait. These are the remaining 5 `probe_player` failures.
- **R1-F7.**

VERDICT: CHANGES_REQUESTED
### Review 7, round 7 (claude-opus-high for review, 2026-11-14 13:15)
**Review 7 of WP-0087: pass.** R6-F1 is fixed, and I found nothing new that blocks. I changed no repository file: the probes ran in a scratch copy with its own target directory, which I've since deleted, and `git status` still shows the same 11 entries.

**What I ran**
- **Nav tests:** `cargo test --release -p oxel-nav resident_` passed 11 tests in 3.02 s, including `resident_natural_blocker_resumption` and `resident_crossing_stall_fallbacks`.
- **Demo tests:** `cargo test -p oxel-demo --lib npc` passed 12 tests. Round 7 didn't rerun these, and the cottage test pins her exact feet. Its pin and golden, `recorded_resident_positions` and `scheduled_residents_match_golden` all still pass.
- **R6-F1's own inputs (scratch probe):** the yard set up as in `resident_door_run`, goal INSIDE, player at (100, 0, 100), 4000 ticks. Every tick also compares a RON-reloaded state (NPC, walker, animation, RNG) against the unsaved next tick. The probe checks the full R along each actual movement while approaching, waiting or while the leaf moves, and checks that crossing starts within the arrival radius of the stand-off.
  - **Original inputs:** starts (4, 15) and (5, 16), swing −90, another actor opening at once or 30 ticks later, a static radius-0.3 blocker 0.6, 0.7 or 0.9 m ahead for 60 or 120 ticks, both fallbacks. All 48 runs arrive with no violations.
  - **Wider sweep:** 1728 runs over 8 starts, swing ±90, no opener or an opener at 0/30/60 ticks, distances 0.6/0.7/0.9, holds 20/60/120, both fallbacks, with static and following blockers. Result: 1728 arrived, 0 bad.
  - **Invalidation really happens:** the static blocker 0.6 m ahead from (5, 16) and every following-blocker case invalidate the route (1 to 120 times), and all of them still arrive.
  - **Trace of (4, 15), swing −90, opener at once, static 0.7 m blocker:** crossing starts at t264 from (9.905, 16.781). The stand-off is (10, 16.82), so that is within the arrival radius, on the doorway axis. She arrives 0.092 m from the goal.

RULING R6-F1 RESOLVED: an approach that loses its route now plans again to the stored stand-off point, even when the door is already Open (npc.rs:241–283). Crossing starts only after she has actually arrived there, is outside R, and the door is Open with its link enabled (:351–378). Assigning the crossing route no longer resets blocked time. After the physics step, a stalled crossing tick counts once, with facing the player still exempt (:399–418). All of R6-F1's reported combinations, plus the 1728-run sweep above, reach the goal with no off-axis crossing, no entry into R and exact save continuation. `resident_crossing_stall_fallbacks` shows both fallbacks with exactly one blocked tick per stalled crossing tick.

FINDING R7-F1 NON-BLOCKING crates/oxel-nav/src/door.rs:426
  Basis: test strength. The committed natural regression re-places its blocker 0.7 m ahead of her on every tick, so it follows her. R6-F1 used a blocker that stays where it was placed. Of my static cases, only (5, 16) at 0.6 m naturally invalidates the route. No committed test covers a static blocker, though my probe shows it passes today.
  Problem: a later regression that only shows up with a stationary character in the way would get through the committed tests.
  Fix: add one static-blocker case to `resident_natural_blocker_resumption`: start (5, 16), 0.6 m ahead, held 60 ticks, swing −90, opener at once, both fallbacks.

Earlier non-blocking finding R1-F4 still applies (npc.rs:347). New evidence from a scratch probe: another actor opens the door when her approach starts, then closes it again 20 to 260 ticks later, from 5 starts, swing ±90, both fallbacks.
- **Result:** 220 of 280 runs arrive. The other 60 all happen after she has entered the crossing phase.
- **Doorway case:** with Wait she holds forever, sometimes inside R while the other actor's leaf closes against her (for example 0.76 m from the hinge).
- **Stand-off case:** she also holds forever at the stand-off in front of a fully Closed door she is permitted to open, because the crossing branch never asks for it to open again.
- **TurnBack:** turns her back in every one of these runs.
- **Re-closed during the approach (20 or 40 ticks):** she opens it again herself and arrives.

ORCHESTRATOR: R1-F4 has stayed non-blocking for seven reviews, and the data above shows it covers every remaining failure when a door is closed on her. Consider a follow-up WP: while crossing, ask for the door to open again (if she is permitted) when it is Closed or Closing and she is not yet in the doorway, and hold outside R rather than in the swing.

ORCHESTRATOR: Step 1 ("Reproduce R6-F1 … before implementation changes") is still unchecked. The Handoff says the failing run was a mutation check made after the implementation, not a run of the original tree. The fix and its regressions hold up; tick the step or record it as waived.

**Where I found nothing**
- **Pending door:** the door, entry side, ownership, destination and blocked time are kept when queries fail or routes are replaced.
- **Opened by someone else:** a door opened only by another actor stays Open and she takes no ownership of closing it (`opened: false`).
- **SPEC text:** the new SPEC 5.14/5.22 text and the `DoorProgress` comments match the code, including "Crossing starts only within the arrival radius … Open and its synchronized link enabled". `Door::passable` is `state == Open`.
- **Unchanged areas:** README, Cargo.lock and Cargo.toml.
- **Try it:** both commands exist and pass.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-nav resident_opens
cargo test -p oxel-demo --lib permitted_cottage
```

The first exercises permission refusal, the full door sequence and a held-leaf timeout. The second runs the separate cottage scenario, compares saves through all three phases and checks the resident-at-door golden on lavapipe.

## Handoff

Round 7 final verification passed (exit 0), setting status to review: nav tests, core NPC tests, make lint, formatting and scoped clippy across nine packages. The verifier formatted the fixture. `git diff --check` passed. The full workspace suite and release binaries were not rerun in this correction round.

Round 7: pending operations now resume directly to their validated stand-off with the same projected endpoint and arrival-disk segment checks, including when another actor has opened the door. Failed queries hold the pending key, side, ownership, destination and elapsed wait. Recovery completion retains that operation. Crossing requires actual horizontal stand-off arrival, full R clearance, Open and an enabled link. Phase changes do not reset waiting. Post-physics stall accounting covers crossing as well as approach, restores the pre-step counter and counts once; Alarmed remains exempt. `cargo test --release -p oxel-nav resident_ -- --nocapture` passed all 11 tests in 3.74 seconds. First WPO verification passed nav and core tests but rejected a collapsible conditional in the fixture; fixed before retrying.

New inline fixtures only: `resident_natural_blocker_resumption` covers west starts (4,15) and (5,16), swing -90, external opening at approach discovery and 30 ticks later, both fallbacks, plus self-opening, opposite-swing and east-start controls (ten sequences). The radius-0.3 blocker is refreshed 0.7 m ahead along the next executable path segment for 120 ticks, then removed. The west cases assert natural route invalidation without editing the route, stand-off crossing entry, existing full-R segment clearance and arrival. A temporary mutation restoring the unsafe empty-route crossing rule and bypassing resumption failed at tick 32, feet (3.8010407,15.7477772), versus stand-off (10,16.82). This mutation check was after implementation, not a pre-edit run of the original tree. Initial fixture checks incorrectly included vertical distance and required positive blocked time before the first invalidation; both assertions were corrected.

`resident_crossing_stall_fallbacks` places a wide static collision barrier 0.6 m ahead after crossing entry, proving Wait retains the pending crossing and TurnBack cancels it, with blocked time increasing exactly once on every stalled crossing tick. Both new fixtures compare a RON-loaded NPC, walker, animation and RNG against the unsaved next tick on every tick, including natural invalidation, Open-door resumption, crossing entry and sustained crossing stalls. Existing recovery, departure, matrix, facing and forced rejection fixtures remain. No demo fixture, pin or golden changed or regenerated; no version change or commit. Final WPO verification follows.

Round 6: fixed R5-F1 by allowing an invalidated, non-recovering approach to enter its crossing phase from clear feet when the door is Open and its link enabled. Opening ownership is preserved, so a door opened by the player remains open. Fixed R5-F2 by excluding Alarmed facing pauses from approach stall accounting and route invalidation. Added `resident_player_interactions`: all three reported off-axis starts, swing ±90, player opening during a 300-tick facing pause, explicit saved route invalidation after Open, and arrival; also TurnBack with a Closed leaf during the pause, unchanged blocked time and destination, then full open/cross/close. Narrow test passed (1 test, eight sequences). Initial test compilation exposed a mutable borrow in the fixture; corrected. Initial facing assertion exposed a test player outside the facing cone; fixture now places the player directly ahead of current facing.

Addressed R5-F3 by limiting forced unsafe route injection to dedicated blocked fallback cases; ordinary yard cases and the wall matrix now run naturally. No demo fixtures, pins or goldens changed or regenerated. No version bump or commit. WPO verification passed (exit 0) and set status to review: nav tests, core NPC tests, make lint, formatting check and scoped clippy across nine packages. The verifier formatted the changed door fixture. No full workspace test or release build was repeated in this round.

Round 5 continuation: R4-F1 answered with implementation and regression evidence. WPO verification passed (exit 0): `cargo test -p oxel-nav`, `cargo test -p oxel-core npc`, `make lint`, formatting check and scoped clippy across nine changed/dependent packages. WPO set status to review. No implementation, demo fixture, pin or golden changed in this continuation; no version bump or commit.

Round 5 final verification passed and WPO set status to review. The verifier applied rustfmt to the two changed nav files, then passed nav tests, core NPC tests, make lint, formatting check and scoped clippy across nine packages. No version bump or commit was made.

Round 5: reproduced R4-F1 before editing implementation (`resident_departure_offsets` failed at 2949 blocked ticks). Approach segment validation now includes the arrival disk, with runtime full-R segment checks after movement. Failed stand-off discovery retreats outward to establish planning clearance instead of toggling at an arbitrary current position. Recovery searches in door-relative wall directions; its projection search extent now matches its permitted projection tolerance. A rejected/stalled approach clears the route and avoidance while retaining the saved pending door and blocked time. Empty approach routes trigger discovery from actual feet; failed recovery queries count waiting. Schedule changes discard the pending operation.

New inline fixtures: `resident_departure_offsets` (all three reported starts, both swing signs), `resident_wall_offset_matrix` (112 combinations of x 7–9 and the two requested wall-offset bands), and `resident_stalled_approach_fallbacks` (zero-speed forced stall, Wait and TurnBack). Yard sequences inject one unsafe waypoint to force runtime rejection and replanning, roundtrip saves before the forced segment and after progress ticks, and assert at most one blocked tick per tick. Clearance assertions now check the minimum along each actual segment against full R, with numerical epsilon; recovery retains its monotone-segment and stationary Closed leaf assertions. All seven resident tests including the matrix passed in 46.10 s before adding the forced-stall fixture; that fixture then passed separately. No demo inputs, pins or goldens were changed or regenerated. Required WPO verification follows.

Round 4: R3-F1 reproduced before implementation: `cargo test -p oxel-nav resident_recovers_beside_hinge` failed with the resident still recovering after 3000 ticks. Recovery now selects a direct outward retreat in deterministic order (radial, route entry direction, negative X, positive X), checking monotone hinge distance, navmesh raycast, closed-door crossing and capsule collision sweeps. Recovery allows the initial feet to lie within one capsule radius of the eroded mesh projection while sweeping from the actual feet. On reaching clearance plus arrival tolerance it discards the recovery path and discovers the safe approach afresh. Approach validation skips arrival-distance waypoints just as the follower does. Rejected movement restores the body while retaining facing updates; stalled ticks count once even when ordinary avoidance already counted them (R3-F2/F3).

The new inline regression covers (8,0,14.5), (7.7,0,14.5) and (7.7,0,13.5), for both swing signs, retaining recovery monotonicity, Closed leaf, save roundtrips, full sequence clearance and destination assertions. The blocked recovery fixture now has two side barriers as well as its original barrier, preventing the newly available sideways retreats. `cargo test -p oxel-nav resident_`: 5 passed. No demo fixture or golden changed in round 4. Required WPO verification passed and set status to review: nav tests, core NPC tests, make lint, formatting and scoped clippy all passed. The first verification rejected an unnecessary lint expectation, removed before the successful run.

Round 3: reproduced R2-F1 first with the three requested near-door/control starts and both swing signs. Added saved `recovering` progress and one segment predicate: inside R, the initial radial derivative must be nonnegative (so the entire segment is outward); outside R, the closest segment point must remain outside R. R includes leaf thickness, capsule and clearance. Projected approach endpoints must include arrival tolerance. The same predicate checks movement after avoidance and collision; rejected movement restores the walker. Recovery keeps the leaf Closed and never requests a toggle. Failed approach queries retain progress and count waiting; exhausted/stalled approaches preserve the blocked counter through the ordinary follower and honor both fallbacks. Hold uses the current feet as its temporary destination, avoiding Wander movement.

New inline regressions: `resident_recovers_near_door` covers (10,0,12.8) to OUTSIDE, (10,0,15.2) to INSIDE and (10,0,11.5) to OUTSIDE for both swing signs. `resident_blocked_recovery_fallbacks` uses a physics barrier and checks Wait and TurnBack. Recovery asserts monotone segment distance, a stationary Closed leaf and no action; the original approach/open/wait/closing clearance assertions remain. Every progress tick, recovery included, serializes and reloads Npc with exact equality before continuing. Existing side/rear and negative-permission tests remain. No demo fixtures or goldens regenerated this round.

Round 2 fixes R1-F1 and R1-F2: approach side comes from the discovery link entry, and approach paths validate every horizontal segment against the swing bound, trying up to eight increasingly distant stand-off points. The expanded yard fixture covers starts beside and behind the house and both swing signs, checking clearance throughout approach, waiting and both moving phases. Its first run exposed a corner cutting the swing bound; segment validation fixed it and the fixture passes. Empty permission sets now skip discovery queries (R1-F6). No fixtures or goldens changed this round; other non-blocking observations remain outside this correction.

Implemented ordered saved door permissions and persistent progress, query-local link overrides, and `step_with_doors`, which returns toggle actions so games can apply them in stable resident order without overlapping world borrows. The demo applies actions immediately and refreshes door snapshots for each resident. Default empty permissions omit the new fields from serialization to preserve existing dumps.

Approach uses a conservative full leaf-width swing bound, plus thickness, capsule radius, clearance and arrival tolerance; it supports either swing direction without relying on a fixed distance. All door waiting counts toward the existing timeout and TurnBack fallback. Closing waits for the resident and supplied blockers to clear the swing region.

New fixtures: `games/demo/data/npc-door.ron` and `games/demo/tests/golden/npc-door.png`. The separate test opts one resident into the cottage route and pins her approach position; existing schedules and goldens are unchanged. Inspected the new golden: resident stands outside the cottage door. Save continuations compare exact dumps after approach, swinging and closing saves.

Final validation: WPO verify passed on the final implementation, including formatting, lint, scoped tests and ownership. Full `make test` passed all workspace targets and documentation tests, including all 43 demo library tests and unchanged resident and village goldens. `make build` passed; release compilation finished in 1m 19s. `git diff --check` passed. No version bump or commit, as required for the builder session.

Narrow checks passed: core NPC tests (2); resident door sequence including permission refusal and held-leaf fallback (1 combined fixture); separate cottage scenario without client (1). Initial test compilation caught a reversed physics character tuple, corrected. Running demo integration tests without client features failed on existing gated client imports; corrected command uses `--lib`. The first rendered scenario run failed because its new golden was absent; copied the captured lavapipe image into its fixture.
