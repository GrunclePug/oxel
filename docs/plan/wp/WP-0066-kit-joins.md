---
id: WP-0066
title: Let modular building pieces join on purpose and choose what collides
milestone: M4
lane: assets
status: todo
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
- [ ] Choose the format; implement collision choice and declared joins in validation and assembly.
- [ ] Physics composition and navmesh at joins.
- [ ] Demo kit pieces and building; goldens; look at every shot.
- [ ] SPEC and docs.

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

## Review

## Try it

## Handoff
