---
id: WP-0047
title: Assemble modular building kits from text layouts
milestone: M4
lane: life
status: todo
depends_on: [WP-0036, WP-0046, WP-0053]
builder: code-hard
reviewer: review
owns: [crates/oxel-asset/**, crates/oxel-terrain/**, crates/oxel-physics/**, crates/oxel-nav/**, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Define a plain text asset format for modular building kit pieces (walls, floors, roofs, stairs, doorways) snapped to a standard metric grid, assembled into complete structures via text building layouts, and placed onto settlement platforms with automatically generated collision and navmesh geometry.

## Context
- Builds on WP-0036 (settlement sites and platforms) and WP-0046 (doors and interiors).
- Open-world settlements (villages, forts, towns) need buildings placed on procedural platforms (SPEC 5.19) without authoring each building as a monolithic custom model.
- **Kit Pieces**:
  - Defined in RON under `assets/kit/<kit_name>.ron`: grid cell size (e.g. 2 m or 4 m grid), module definitions (`wall`, `wall_window`, `doorway`, `floor`, `roof_slope`, `roof_corner`, `stairs`).
  - Each piece references standard models or brushes with proper snap sockets and aligned collision hulls (SPEC 5.9).
- **Building Layouts**:
  - Defined in RON (`assets/building/*.ron`): 3D grid layout or blueprint placing kit pieces by cell coordinate `(x, y, z)` and rotation (0°, 90°, 180°, 270°).
  - Can declare door placements (linking to WP-0046 `Door`), room bounds, and interior zones.
- **Settlement Placement**:
  - Buildings are placed at settlement sites (WP-0036) aligned with settlement platform planes.
  - Composite colliders for rapier physics are generated from piece collision shapes.
  - Navmesh geometry: The assembled building feeds walkable triangles (floors, stairs, doorways) into `oxel-nav` (WP-0032).
- **Build-time validation**:
  - `build.rs` compiles and validates building layouts: checks that referenced kit pieces exist, pieces do not intersect illegally, stairs connect valid elevations, and doorways are unobstructed.

## Deliverables
- Kit piece and building layout RON schema and build-time validator in `oxel-asset`.
- Runtime building assembler generating instances, physics colliders, and navmesh triangles.
- Integration with settlement platform placement in `oxel-terrain`.
- Demo village buildings with walkable stairs and rooms.
- Previews and golden test captures.
- SPEC 5.6 and 5.19 updates.

## Steps
- [ ] Define modular kit schema and building layout format in `oxel-asset`.
- [ ] Implement build-time validation for kit pieces and building blueprints.
- [ ] Implement runtime building placement, entity generation, and collider assembly.
- [ ] Feed building geometry into `oxel-nav` navmesh generation.
- [ ] Place sample buildings on demo settlement platforms and verify with tests.

## Acceptance criteria
1. Buildings can be assembled from text layouts on a 2m/4m grid with snapped walls, floors, roofs, and stairs.
2. Character walks up modular stairs and through modular doorways without collision snagging.
3. `oxel-nav` generates walkable navmesh paths traversing floors and stairs between rooms.
4. Invalid building layouts (missing pieces, mismatched socket rotations) fail the build with exact source lines.
5. Buildings placed on settlement platforms align flush with platform planes.
6. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-nav
cargo test -p oxel-physics
cargo test -p oxel-demo
```

## Out of scope
- Destructible buildings / procedural destruction.

## Progress log

## Review

## Try it

## Handoff
