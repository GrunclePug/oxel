---
id: WP-0066
title: Let modular building pieces join on purpose and choose what collides
milestone: M4
lane: assets
status: done
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-asset/**, crates/oxel-physics/src/**, crates/oxel-physics/tests/**, crates/oxel-nav/src/**, crates/oxel-nav/tests/**, games/demo/assets/**, games/demo/tests/building.rs, games/demo/tests/golden/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A building kit can be truly modular: a chimney can pierce a roof, trim can sit over a wall's edge, a gable can meet its roof, and a framed upper wall can rest on a stone plinth, each as a separate reusable piece. Accidental overlaps are still caught, doorways stay clear, and characters collide with simple, solid shapes rather than with every bit of trim.

## Context
- SPEC "Modular buildings" (5.6) and WP-0047 (merged): `crates/oxel-asset/src/building.rs` `assemble` makes a collider for every visible model part (`model.rs` `colliders`) and rejects any positive collider-AABB overlap between different placements ("collision overlaps placement N"). WP-0047's Handoff calls this a deliberate preference for predictable joins. `Part`, `Piece` and `Placement` have no collision choice and no way to declare an intended join.
- A game hit it (2026-11-12): its stone-and-timber houses fail validation at wall/trim, roof/gable and roof/chimney joins. A minimal case with no game content: an 8 m roof slab and a 0.8 m chimney piercing it can't be separate kit pieces, though the identical combined model is accepted. Models already span cells, so this isn't a grid limit.
- **What to add** (pick the exact shape and say why in the Handoff):
  - **Collision choice per part or piece:** a part can be visual only (trim, eaves, finials, window glass) or give a simple collision shape (a box, or the model's existing collider kinds), so collision is solid and cheap. Default: today's behaviour (every part collides), so existing kits and buildings are unchanged.
  - **Declared joins:** a building layout (or the kit, per socket kind) declares which placements are meant to overlap, for example a `joins: [(chimney, roof)]` list or a socket kind marked `overlap`. Overlap between colliders of declared pairs is allowed; undeclared overlaps are still errors with source locations. Visual-only parts never count as overlaps.
  - **Doorways:** clearance checks still apply to every part that collides and to visual parts that hang into a doorway's clearance (a door frame's trim may not block the opening).
- **Physics and navigation:** the composed structure uses only colliding parts; navmesh generation stays correct where colliders overlap (no slivers or holes at a declared join).
- **Demo.** Extend the demo's own kit (independently authored, no game's content) with a roof and chimney join and a trim piece over a wall edge, and a building using them; goldens and a walk round it.

## Deliverables
- Collision choice per part or piece, declared joins, validation rules and errors, physics and nav composition.
- Tests, a demo building, SPEC 5.6 and 9 updates.

## Steps
- [x] Choose the format; implement collision choice and declared joins in validation and assembly.
- [x] Physics composition and navmesh at joins.
- [x] Demo kit pieces and building; goldens; look at every shot.
- [x] SPEC and docs.

## Acceptance criteria
1. Unit tests: a roof and a chimney declared as a join validate; the same pair undeclared fails with the source location; a visual-only trim overlapping a wall validates without a join; a visual part hanging into a doorway's clearance fails.
2. Existing kits and buildings (the demo's hall and village) validate and assemble exactly as before (byte-identical colliders and goldens).
3. A character can't walk through a joined roof and chimney, walks past trim without snagging on it, and the navmesh around a declared join has no holes or slivers (tests show each).
4. The demo building's goldens exist and the Handoff says you looked at each. `make lint` and `make test` pass.

## Verify
```
make lint
make test
```

## Out of scope
- Any game's kit pieces, roofs of other shapes than the demo needs, procedural buildings.

## Progress log
- 2026-11-12 21:07 [runner] round 1 started for builder code-hard
- 2026-11-12 21:11 [builder gpt-sol-high] Implemented per-piece default model, visual-only and box collision with explicit validated placement joins; physics and navigation consume the selected policy. Recorded unchanged hall collider bytes before edits: length 2755, FNV1a64 13287797293823991901. Existing eight building tests including hall golden pass. Next: joined-building traversal, navigation and captures.
- 2026-11-12 21:13 [builder gpt-sol-high] Joined demo building now has roof/chimney and visual trim pieces. Character blocking, trim passage and dense roof navigation samples pass; captured and inspected front, trim and rear lavapipe goldens. Added explicit box-cap collision, navigation policy and minimum polygon-area guards. Next: final verification.
- 2026-11-12 21:14 [builder gpt-sol-high] Completed demo assets, three inspected exterior goldens and traversal/navigation guards; all three joined tests pass including shape choice and sliver checks. SPEC sections 5.6 and 9.11 document the format. Try it and Handoff are filled; release build started.
- 2026-11-12 21:14 [builder gpt-sol-high] Completed format documentation and compatibility evidence; starting required WPO verification.
- 2026-11-12 21:15 [builder gpt-sol-high] Release build passed in 48.68 seconds. WPO verify passed make lint, fmt-check, clippy and ownership and set review. The configured round gate omits workspace tests, so running make test explicitly to satisfy WP acceptance.
- 2026-11-12 21:33 [builder gpt-sol-high] Full make test passed with exit 0: workspace targets and doctests, including existing hall/village goldens, all 11 building tests, headless replay, terrain, pixel stability and previews. Updated Handoff with final evidence; final WPO gate next.
- 2026-11-12 21:33 [runner] builder session ran on gpt-sol-high
- 2026-11-12 21:33 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-12 21:33 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-12 21:36 [runner] reviewer session ran on claude-opus-high
- 2026-11-12 21:36 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-12 21:36)
WP-0066 passes review: I found no blocking problems, and every acceptance criterion holds up against the code and the commands I ran. No files were edited.

What I ran and checked:
- **"Try it" commands:** `cargo test -p oxel-asset building::tests` passed 6/6, and `cargo test -p oxel-demo --test building` passed 11/11. That includes `legacy_collider_bytes` and the three new joined-building tests.
- **Criterion 1:** `declared_joins_and_visual_clearance` covers all four cases. The undeclared roof and chimney fail at line 3, and the trim in a doorway fails at line 3.
- **Criterion 2:** pieces with the default `Collision::Model` take exactly the old path, so the solid and clearance sets are unchanged. `legacy_collider_bytes` checks that the chosen colliders match the pinned bytes and hash, and the hall golden still passes.
- **Criterion 3, physics:** I checked the geometry by hand.
  - The trim belt spans x -2.25 to -1.75 at y about 1 m. The walker's capsule (x -2.6 to -2.2) would hit it if the trim collided, and the wall face at -2.1 leaves it clear. So the no-snag test means something.
  - The chimney box stops walkers at x about ±0.6 from both sides.
  - The roof keeps the walker's height at 4.2.
- **Criterion 3, navigation:** the test checks a polygon-area floor (no slivers) on every tile, and nearest-point plus complete-path checks on a 0.2 m grid across the roof and around the chimney.
- **Criterion 4:** I looked at all three new goldens and they show what the Handoff says. The front and rear views show the chimney through the roof; the trim view shows the belt crossing the wall edge.
- **Box face winding** in `geom.rs` is outward on all six faces.
- **Determinism:** joins are stored in a `BTreeSet`, with no hash maps, wall-clock time or transcendental functions added.
- **SPEC:** the 5.6 paragraph and the new section 9.11 match the code on bounds rules, join validation and doorway checks. The section number fits after 9.10 (Font).
- The README and `Cargo.lock` are unchanged.

FINDING R1-F1 NON-BLOCKING games/demo/src/village.rs:105
  Basis: SPEC 5.6, as changed here, says the composed structure uses the chosen collision. The demo's only runtime building consumer bypasses it.
  Problem: the village places each hall instance through `crate::place`, which uses the model's colliders directly. It never calls `Physics::add_building`, so it ignores `BuildingData.collision`. Nothing changes today because the hall uses only `Model`. But a demo building with `None` or `Box` pieces would collide on every part at runtime.
  Fix: in a later WP (this path is outside this WP's owns), place building physics through `Physics::add_building` or `Collision::colliders`.

FINDING R1-F2 NON-BLOCKING games/demo/tests/building.rs:425
  Basis: this check would still pass if the trim did collide, so it does not prove the trim leaves the route clear.
  Problem: the navigation radius is 0.4 m. If the trim collided, the walkable edge would be about x -2.65; without it, about -2.5. A sample at x -2.6 searching ±0.15 m with a 0.16 m distance limit passes either way. The physics test still covers "walks past trim".
  Fix: sample at about x -2.55, or assert the walkable edge lies inside -2.6.

FINDING R1-F3 NON-BLOCKING crates/oxel-nav/src/geom.rs:23
  Basis: the doc comment no longer describes what the function does.
  Problem: it says "Adds full-detail modular building geometry". It now skips visual-only pieces and adds a box in place of the model for `Box` pieces.
  Fix: say that it follows each piece's collision choice.

FINDING R1-F4 NON-BLOCKING crates/oxel-asset/src/library.rs:763
  Basis: diagnostics are coarser than for other building errors.
  Problem: a bad join is reported at the `joins:` line, not at the offending pair. The test of invalid `Box` bounds only checks `is_err()`, not where the error points.
  Fix: point the error at the offending pair, for example by index, and add a line assertion for the bounds error.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-demo --test building
cargo test -p oxel-asset building::tests
```

The first command walks the joined building past trim and against both sides of the chimney, samples the roof navigation surface and renders three lavapipe views. Inspect `games/demo/tests/golden/joined-front.png`, `joined-trim.png` and `joined-rear.png` for the chimney piercing the roof and the belt trim crossing the wall edge. The second command checks joins, invalid declarations and doorway clearance diagnostics.

## Handoff

Format: a per-piece `collision: Model | None | Box((min,max))` and layout `joins: [(placement_index,placement_index)]`. Piece scope avoids changing model assets or render instances and lets a reusable decorative piece stay visual-only wherever placed. Explicit layout pairs avoid granting every socket of a kind a broad overlap exemption. Existing omitted fields preserve the previous path. Box overrides provide the same simple surface to physics and navigation; default models retain their previous full-detail nav triangles. No dependency or version changes.

Doorway clearance checks both selected collision bounds and original visible-part bounds, including visual-only pieces. Joins do not bypass these checks. Invalid boxes, self/missing/duplicate joins and undeclared overlaps report source locations. Navigation uses its existing merged solid-span rasterization for overlapping surfaces; no navigation algorithm change was necessary.

Before implementation, recorded the existing demo hall collider representation: 2755 bytes, FNV-1a64 13287797293823991901. `legacy_collider_bytes` pins that value and checks the selected collision representation matches it exactly. The village uses this same hall blueprint. Existing hall golden passed unchanged. Validation unit tests pass (6/6); existing building tests passed (8/8). New joined traversal/navigation/golden tests passed (3/3), including the final box-cap collision, navigation policy and minimum polygon-area guards. Initial golden generation failed as expected because the three new files did not exist; the actual lavapipe captures were copied into their golden paths, then passed.

`make build` passed (release, 48.68 s). WPO verify passed lint, formatting, clippy and ownership checks and set status to review. The configured per-round gate runs formatting/clippy, so `make test` was also run explicitly: exit 0, all workspace targets and documentation tests passed, including the unchanged hall/village goldens, all 11 building tests, headless replays, island/terrain captures, pixel-stability measurements and asset previews. Existing ignored diagnostic/long-run tests remain ignored. No existing goldens were rewritten.

Inspected every new golden: front shows the chimney emerging through the roof; trim view clearly shows the belt crossing the wall edge; rear shows the open back and the roof/chimney silhouette. The independently authored joined building is separate from the unchanged hall/village layouts. Walking coverage is automated capsule traversal around its trim and on its roof; the three captured viewpoints cover its exterior.
