---
id: WP-0047
title: Assemble modular building kits from text layouts
milestone: M4
lane: life
status: done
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

**Re-evaluation note (2026-11-11).**
Rounds 1 and 2 rejected the same behaviour: a traversable room boundary without
an interior blend transition. The second patch fixed the front doorway and deck,
but its seven passing building tests never sample the open stair exit at local
z = 0. The verification log ends with passing checks; this is a missing modelling
and coverage contract, not evidence that a stronger builder tier is needed.
R2-F1 is upheld and remains open for the builder to fix. R1-F1 and R1-F2 remain
resolved; the other review findings retain their recorded severity.

Use the following contract for the remaining work, implementing SPEC 5.22 within
the existing modular-building scope:

- Every traversable opening of a declared hall interior has a transition owned
  by that room, including an opening without a door leaf or doorway model.
  Author named room openings in the text blueprint and retain their ownership
  in the resolved building data. Each specifies a floor threshold centre,
  horizontal quarter-turn inward facing, half width and height in building-local
  metres. The hall entry owns both the front opening at z = -4, facing +Z, and
  the stair opening at z = 0, facing -Z. The open deck stays outdoors.
- Validate the owning room, finite coordinates, positive dimensions, threshold
  on that room's boundary and facing into it; report invalid declarations at
  their source lines. Keep piece doorway clearances for obstruction validation.
  Construct each room's runtime `Doorway`s from its resolved openings, transform
  threshold points and inward vectors with `BuildingPose`, and remove the demo's
  assignment of every building doorway to every room. Audit the actual hall
  openings; automatic inference of enclosure from arbitrary meshes is outside
  this repair.
- Across each opening, preserve the existing `InteriorSpace::weight` smoothstep
  contract: 0 at `blend` outside, 0.5 on the threshold, 1 at `blend` inside.
  Extend `village_hall_blends_at_doorway_and_deck_stays_outdoors` first: at local
  x = 0, y = 1.6, with blend = 0.5, the back-exit samples
  `(z, weight) = (-0.6, 1), (-0.25, 0.84375), (0, 0.5),
  (0.25, 0.15625), (0.6, 0)` must agree within 1e-10. Retain the front and deck
  assertions and add coverage that openings are attached only to their owning
  room. Keep collision, stair traversal, navigation and platform checks intact.

Next round: establish the failing back-exit regression, implement and validate
the room-opening data, then rerun the focused building tests and the committed
hall walk. Include ticks 450 and 452 alongside 378, 384, 526 and 534 in both
shots and dumps; inspect the changed captures and record the transition weights.
Finish with the existing Verify gate and answer R2-F1 through the findings
ledger. Keep the Goal, acceptance criteria and resolved dependency boundary
unchanged; any schema documentation belongs in the already scoped SPEC 5.6.

## Deliverables
- Kit piece and building layout RON schema and build-time validator in `oxel-asset`.
- Runtime building assembler generating instances, physics colliders, and navmesh triangles.
- Integration with settlement platform placement in `oxel-terrain`.
- Demo village buildings with walkable stairs and rooms.
- Previews and golden test captures.
- SPEC 5.6 and 5.19 updates.

## Steps
- [x] Define modular kit schema and building layout format in `oxel-asset`.
- [x] Implement build-time validation for kit pieces and building blueprints.
- [x] Implement runtime building placement, entity generation, and collider assembly.
- [x] Feed building geometry into `oxel-nav` navmesh generation.
- [x] Place sample buildings on demo settlement platforms and verify with tests.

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
make lint
make build
```

## Out of scope
- Destructible buildings / procedural destruction.

## Progress log
- 2026-11-11 01:44 [runner] round 1 started for builder code-hard
- 2026-11-11 01:49 [builder gpt-sol-high] Defined typed kit and building assets with socket, clearance and collision validation; runtime transforms now shared by terrain physics and navigation; adding sample and regression tests
- 2026-11-11 01:52 [builder gpt-sol-high] Build-time diagnostics tests pass including exact source lines; navigation reaches the loft and all platform floor rotations are flush to 1e-12 metres; sample halls and initial golden capture added
- 2026-11-11 01:54 [builder gpt-sol-high] Runtime module entities and composite colliders implemented with shared transforms; capsule ascent and doorway traversal passed; adding descent regression and final visual checks
- 2026-11-11 01:54 [builder gpt-sol-high] Full-detail building triangles feed navmesh generation; path across modular stairs reaches the upper room
- 2026-11-11 01:54 [builder gpt-sol-high] All four focused behavior tests pass; final lavapipe hall capture inspected and stored as golden; Try it and handoff describe sample placement and conservative collision validation
- 2026-11-11 02:03 [builder gpt-sol-high] Gate passed asset nav physics all five building tests and release build; fixed the as_chunks lint and inspected and updated village 420 and 470 goldens showing the new halls; rerunning verification
- 2026-11-11 02:16 [runner] builder session ran on gpt-sol-high
- 2026-11-11 02:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-11 02:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-11 02:23 [runner] reviewer session ran on claude-opus-high
- 2026-11-11 02:23 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-11 02:23 [runner] round 2 started for builder code-hard
- 2026-11-11 02:27 [builder gpt-sol-high] Fixed hall doorway blending and removed open deck interior; terrain now returns a plain platform frame; added transform and diagnostic regressions; running focused checks before final verification
- 2026-11-11 02:28 [builder gpt-sol-high] Both blocking findings fixed; seven building tests pass; inspected reproduced hall walk captures with doorway weights 0.2342 and 0.7374 and deck weight zero; final WPO verification next
- 2026-11-11 02:41 [runner] builder session ran on gpt-sol-high
- 2026-11-11 02:41 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-11 02:41 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-11 02:46 [runner] reviewer session ran on claude-opus-high
- 2026-11-11 02:46 [runner] review 2 requested changes: R2-F1
- 2026-11-11 02:46 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-11 19:13 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-11 19:13 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-11 19:13 [runner] re-evaluation decided revise
- 2026-11-11 19:13 [runner] round 3 started for builder code-hard
- 2026-11-11 19:15 [builder gpt-sol-high] Reproduced stair-exit regression at z=-0.25 with weight 1 instead of 0.84375; added room-owned opening schema and runtime mapping; validation and replay coverage next
- 2026-11-11 19:16 [builder gpt-sol-high] Room-owned openings and source-line validation pass focused asset tests; fixed front and stair blend samples pass with traversal navigation and platform checks; rendering committed hall walk next
- 2026-11-11 19:18 [builder gpt-sol-high] All focused tests pass and six lavapipe captures inspected; stair exit eases from 0.568713 to 0.408746 at ticks 450 and 452; handoff and Try it updated; running final Verify gate
- 2026-11-11 19:36 [runner] builder session ran on gpt-sol-high
- 2026-11-11 19:36 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-11 19:36 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-11 19:40 [runner] reviewer session ran on claude-opus-high
- 2026-11-11 19:40 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-11 19:13)
Revised [WP-0047’s Context](/home/grunclepug/code/.worktrees/oxel/t3-7315f7d3-552fd2e7340c832c/docs/plan/wp/WP-0047-modular-building-kits.md:35). Both failures concern missing interior transitions, so the next round now has an explicit contract for room-owned openings, exact stair-exit samples, and replay coverage.

R2-F1 remains upheld and open. Earlier resolutions and acceptance criteria are unchanged. Document diff checks passed; runtime tests were not rerun.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-11 02:23)
The ledger has no open findings, so there are no rulings.

FINDING R1-F1 BLOCKING games/demo/src/village.rs:110-117
  Basis: I reproduced the defect on the real code path with the real data. I ran `target/release/oxel-demo headless --script <scratch>/hall2.input.ron --out <scratch>/run4 --ticks 545 --shots 378,384,526,534 --dumps 378,384,526,534 --adapter software`. The script presses Visit at tick 10, turns right by 78 counts for ticks 20-29, holds Forward for ticks 40-279, turns right by 78 counts for ticks 290-299, then holds Forward for ticks 310-549. That is the Try it walk: through the east hall's doorway, up the stairs, onto the deck. The dumps show `Indoors` jumping in a single step at the doorway: at tick 378 (z 35.81) the weight is 0.0, and at tick 384 (z 36.16) it is `Some((44)), weight: 1.0`. It jumps the same way on the open deck: at tick 526 (y 2.02, z 43.76) the weight is 0.0, and at tick 534 (z 44.22) it is `Some((45)), weight: 1.0`. The screenshots match. shot-000526 has a blue sky over the open deck, and shot-000534, eight ticks later, is flat grey indoor fog with no sky. Shots 378 and 384 at the doorway pop the same way.
  Problem: Each hall room becomes an `InteriorSpace` with `doorways: Vec::new()`, so its weight is a step function at the room's box. The hall's real doorway, which is in `BuildingData::doorways`, is never passed in. The "loft" is an open deck with no walls or roof, but it is made an interior. SPEC 5.22 says "A room never has a sky", so standing on an open-air deck turns off the sun and sky and snaps to the cottage's dim interior. SPEC 5.22 also says interiors change "smoothly across its doorways", and this hall doesn't.
  Fix: Build each hall interior's `Doorway` from `building.doorways`, transformed by the pose. Don't make the open deck an `InteriorSpace`: either drop the room or enclose it with walls and a roof.

FINDING R1-F2 BLOCKING crates/oxel-terrain/Cargo.toml:12 (used at crates/oxel-terrain/src/settlement.rs:58)
  Basis: Project rule, CLAUDE.md (oxel): "`SPEC.md` is the approved design ... Changing what the spec says needs my approval." SPEC.md:95 says "`oxel-terrain` (M3) depends on `oxel-core` only, for chunk coordinates, the `ChunkSource` trait and water bodies". The WP authorises updates to SPEC 5.6 and 5.19 only, not to the dependency graph in section 4.
  Problem: The WP adds `oxel-asset` as a dependency of `oxel-terrain`, only so `Site::building_pose` can return `oxel_asset::building::BuildingPose` and call `BuildingPose::instance`. The code now contradicts the approved dependency graph, and the WP doesn't change the spec to match.
  Fix: Have `oxel-terrain` return plain glam data, for example `Site::platform_frame(x, z) -> Option<(DVec3, DQuat)>` with the origin and the up-alignment rotation. Compose the snapped yaw in `oxel-asset`, for example with `BuildingPose::on_platform(origin, tilt, turns)`, and drop the `oxel-asset` dependency from `oxel-terrain`.

FINDING R1-F3 NON-BLOCKING games/demo/src/village.rs:113-114
  Basis: The room bounds are placed wrongly as soon as a hall is rotated or sits on a graded platform, which SPEC 5.19 says `building_pose` supports.
  Problem: The interior bounds are `pose.origin + bounds`, which ignores `pose.rotation`. `BuildingData` gives no helper to transform room or doorway bounds into world space. The demo only works because it uses `turns = 0` on a flat green.
  Fix: Add a `BuildingPose` method that maps a local box to a world box using quarter turns, and use it for rooms and doorways.

FINDING R1-F4 NON-BLOCKING crates/oxel-asset/src/building.rs:255, crates/oxel-asset/src/library.rs:670 and :689
  Basis: Criterion 4 asks for "exact source lines". Some error locations are only approximate.
  Problem:
  * A failed connection is always reported at the second endpoint's placement line. If the first piece is the one wrongly rotated, the error points at the other piece.
  * A connection index out of range falls back to the `kit:` line.
  * Every bad kit socket is reported at the first `sockets:` in the file.
  * Bad room bounds are reported at `kit:`.
  Fix: Locate connection errors at the n-th connection entry, socket errors at the socket's quoted name, and room errors at the room's quoted name.

FINDING R1-F5 NON-BLOCKING SPEC.md:235
  Basis: The review brief says to check every claim in changed docs against the code.
  Problem: "Stair risers use the character controller step budget." Nothing enforces this. The stairs check only requires `upper.pos[1] > lower.pos[1]` (building.rs:271). It holds for the demo kit (12.5 cm risers against a 15 cm autostep) only because the kit was authored that way.
  Fix: Reword it as authoring guidance, or validate the riser height against the step limit.

VERDICT: CHANGES_REQUESTED

What I found nothing wrong with:
* **Placement math:** `turn()` and the quarter-turn quaternions agree.
* **Glam rotation:** glam 0.33's `from_rotation_arc` only snaps to identity within 2ε, so graded platforms stay flush.
* **Overlap and doorway checks:** they come out correct for the hall.
* **Error lines:** the missing-piece and rotation errors land on the lines the tests assert.
* **Determinism:** `BTreeMap`/`BTreeSet` throughout, and no transcendental functions in the simulation.
* **README and Cargo.lock:** both diffs stay within what the WP changes.
* **Try it:** both commands work. `make run` exists, and G is `Act::Visit` (games/demo/src/lib.rs:56). `cargo test -p oxel-demo --test building` passed 5 of 5 when I ran it here.
* **Criterion 2:** the real demo climbs to y 2.02 on the deck with no snag (run2 dumps, ticks 450-540).
### Review 2, round 2 (claude-opus-high for review, 2026-11-11 02:46)
RULING R1-F1 RESOLVED: I re-ran the Try it walk: `make run ARGS="headless --script games/demo/tests/scripts/hall.input.ron --out <scratch>/hall --ticks 545 --shots 378,384,526,534 --dumps 378,384,526,534 --adapter software"`. At the front doorway the weight now eases: 0.2342 at tick 378 and 0.7374 at tick 384. On the deck, ticks 526 and 534 report `interior: None, weight: 0.0`, and shot-000534 shows the open sky. The front doorway and the deck are fixed. A separate pop at the room's open back is raised below as R2-F1.

RULING R1-F2 RESOLVED: `git diff bea4746 --stat -- crates/oxel-terrain` shows that only `settlement.rs` changed. `crates/oxel-terrain/Cargo.toml` is untouched, and `Site::platform_frame` returns `(DVec3, DQuat)` from glam. `BuildingPose::on_platform` in `oxel-asset` now adds the yaw. `oxel-nav` gains an `oxel-asset` dependency. That doesn't break SPEC §4, because the dependency graph there doesn't list `oxel-nav` at all.

FINDING R2-F1 BLOCKING games/demo/src/village.rs:969-1002 (with games/demo/assets/building/hall.ron:16)
  Basis: I reproduced the defect on the real code path with the real data. I ran `target/debug/oxel-demo headless --script games/demo/tests/scripts/hall.input.ron --out <scratch>/hall2 --ticks 480 --dumps 436,438,...,470 --shots 440,...,460 --adapter software`, which is the WP's own Try it walk. The dumps show the weight jumping in one step. At tick 450 (feet z 39.954) it is `Indoors: (interior: Some((44)), weight: 1.0)`. At tick 452 (feet z 40.061) it is `(interior: None, weight: 0.0)`. In a second run with `--shots 450,452`, shot-000450 is flat grey indoor fog with no sky. shot-000452, two ticks later, is full blue sky and sunlight. SPEC 5.22 says an interior gives a room "its own light and air, changing smoothly across its doorways", and that the weight is "1 inside the box and 0 outside, except across a doorway".
  Problem: The `entry` room is the box from local z −4 to 0. It is walled at x ±2 and roofed, but it is open at z = 0, where the stairs begin. That back opening is a real way in and out, and the Try it route goes through it. It isn't a `Doorway` (`BuildingData::doorways` holds only the front doorway piece), so walking from the room onto the stairs snaps from interior to sky in one tick. This is the same visible pop that R1-F1 reported, now at the room's other opening.
  Fix: Declare the back opening as a doorway, so the entry room's weight eases across z = 0. One way is a doorway (or wall-with-doorway) piece or an opening on the room. Another is to close the back with a wall and move the stairs outside it. Then add a fixed-sample assertion across z = 0 to `village_hall_blends_at_doorway_and_deck_stays_outdoors`.

FINDING R2-F2 NON-BLOCKING games/demo/src/village.rs:972-993
  Basis: The code is right for the demo's single room, but it gives the wrong answer as soon as a blueprint has more than one room.
  Problem: Every doorway in `building.doorways` is attached to every room. The inward direction is guessed from the aspect ratio of the doorway's box and the room's centre. A doorway that belongs to a different room still gets its blend band, pointing "inward" toward a room it doesn't open into. The engine gives no mapping from rooms to doorways.
  Fix: Attach to a room only the doorways whose threshold lies on that room's boundary. Alternatively, move the conversion from doorway bounds to a `Doorway` into `oxel-asset`, with an explicit facing taken from the piece's rotation.

FINDING R2-F3 NON-BLOCKING crates/oxel-asset/src/library.rs:592-594 and crates/oxel-asset/src/building.rs:1213
  Basis: The error report's quality, under criterion 4.
  Problem: A bad kit grid is reported at the kit's `grid:` line. It is reported again at `kit:` in every building that uses the kit. A single error in the kit gives N+1 diagnostics, and N of them point at building files that are fine.
  Fix: Drop the grid check from `assemble`, or skip assembling buildings whose kit already failed.

FINDING R2-F4 NON-BLOCKING crates/oxel-asset/src/library.rs:522-554
  Basis: `connection()` finds the n-th entry by scanning the raw text for `(`, `)` and `]`.
  Problem: A socket name containing a bracket or parenthesis makes it miscount the entries. So does a `connections:` that appears earlier inside a comment. Either moves the error to the wrong line. The hall assets don't hit this.
  Fix: Skip quoted strings and comments while scanning, or record span information when deserializing.

What I found nothing wrong with:
* **Tests:** `cargo test -p oxel-demo --test building` passed 7 of 7, and `cargo test -p oxel-asset building` passed 3 of 3.
* **Try it:** all three commands exist and run. The `make run ARGS=...` command reproduces the weights the handoff states, exactly.
* **Doorway weights:** the front doorway's samples, its transforms and `BuildingPose::bounds` are correct.
* **Graded platforms:** flush to 1e-12 for all four quarter turns.
* **Saving and loading:** they rebuild the hall colliders from `Prop` entities (lib.rs:848-857), so loading a saved game keeps the walls.
* **Determinism:** no new hash collections or transcendental functions.
* **README, SPEC and Cargo.lock:** the README and SPEC 5.6/5.19 claims match the code, and the Cargo.lock changes follow from the WP's Cargo.toml changes.

VERDICT: CHANGES_REQUESTED
### Review 3, round 3 (claude-opus-high for review, 2026-11-11 19:40)
**RULING R2-F1 RESOLVED:** The stair exit now has its own opening and blends smoothly. `hall.ron:16-19` declares two openings for the `entry` room: `"front"` at z = −4 facing +Z, and `"stairs"` at z = 0 facing −Z with half width 1.9 and height 3.0. `village.rs:110-131` now builds each room's `Doorway`s only from `room_openings(name)`, transformed by `Opening::world_frame(pose)`, so the old assignment of every building doorway to every room is gone.

I re-ran the Try it walk on lavapipe: `target/release/oxel-demo headless --script games/demo/tests/scripts/hall.input.ron --out <scratch>/hall3 --ticks 545 --shots 378,384,444,450,452,456,526,534 --dumps 378,384,436,440,…,470,526,534 --adapter software`. Interior weights by tick:

| Tick | Weight |
| --- | --- |
| 436, 440 | 1.0 |
| 444 | 0.9287 |
| 446 | 0.8088 |
| 448 | 0.7165 |
| 450 | 0.5687 |
| 452 | 0.4087 |
| 454 | 0.2854 |
| 456 | 0.1539 |
| 460 | 0.0071 |
| 464, 470 | 0.0 |

- **Weights:** they ease off with no step. Ticks 450 and 452 match the handoff exactly. At tick 450 the eye is at local z = −0.046, and smoothstep(0.546) = 0.5687, which agrees with the threshold contract.
- **Captures:** shot 444 is indoor fog, 452 is partly blended, and 456 is almost full sky.
- **Front doorway:** ticks 378 and 384 are unchanged at 0.2342 and 0.7374.
- **Deck:** ticks 526 and 534 are `None` with weight 0.0.

`village_hall_blends_at_doorway_and_deck_stays_outdoors` asserts the five back-exit samples the WP lists, as well as the front and deck samples.

FINDING R3-F1 NON-BLOCKING crates/oxel-asset/src/building.rs:151-156 (used at games/demo/src/village.rs:116)
  Basis: The runtime contract is broken whenever the platform is graded, and SPEC 5.19 now says placement supports graded platforms. `oxel_core::Doorway::inward` is documented as a "Horizontal unit vector pointing into the interior" (crates/oxel-core/src/interior.rs:73). `InteriorSpace::weight` relies on that: it measures height with `off.y`, and it builds `side` from only `inward.x` and `inward.z` (interior.rs:116-122).
  Problem: `world_frame` returns `pose.rotation * turn(Z, facing)`, and that rotation includes the platform tilt. On a graded platform `inward` then has a y component and its horizontal length is below 1. The eye's height leaks into `along`: with a 0.1 tilt, an eye 1.6 m up moves the 0.5 crossing by about 16 cm. `side` also comes out shorter than unit length, so the doorway's width shrinks. The demo green is flat, so the demo isn't affected. The asset test `openings_retain_ownership_and_transform_points_and_vectors` asserts the tilted vector, so it encodes the wrong contract.
  Fix: In `world_frame`, set `inward.y` to 0 and normalise it, or rotate by the yaw alone. Then change the test to expect a horizontal unit vector.

Everything else I checked was sound:
- **Tests:** `cargo test -p oxel-asset building` passed 5 of 5, and `cargo test -p oxel-demo --test building` passed 7 of 7, including the golden.
- **Opening validation** (building.rs:379-418):
  - Each facing is paired with the correct room edge: 0 → min z, 1 → min x, 2 → max z, 3 → max x.
  - The checks for floor level, width fitting the boundary, and height are correct.
  - Errors land on the declaration line, which the test checks at line 5 for all 11 mutations.
- **Ownership:** `room_openings` filters by room, and the two-room test covers it.
- **Hall audit:**
  - The walls cover z −3.9 to −0.1 at x = ±2. The 0.1 m gaps are narrower than the 0.3 m capsule radius.
  - The doorway jambs and lintel leave the 1.4 m half width clear.
  - The roof at y = 4 sits above the room box, which ends at y = 3.
- **Determinism:** no hash collections, wall-clock time or transcendental functions are added.
- **Docs:** the opening paragraph in SPEC 5.6 and the README bullet both match the code.
- **Try it:** the commands exist, and the replay reproduces the weights in the handoff.

VERDICT: PASS

## Try it

```sh
make run
# Press G to visit the village. Walk east of the cottage to the two halls
# at local (44,40) and (54,48). Enter the stone doorway and climb the wooden
# stairs to the raised deck; walk back down without jumping.
cargo test -p oxel-demo --test building
# Checks real capsule ascent/descent and door clearance, a nav path to the
# deck, graded platform alignment, diagnostics and the modular-hall golden.
make run ARGS="headless --script games/demo/tests/scripts/hall.input.ron --out target/hall-review-r3 --ticks 545 --shots 378,384,450,452,526,534 --dumps 378,384,450,452,526,534 --adapter software"
# Entry and stair-exit samples blend gradually; both deck samples retain the outdoor sky.
```

## Handoff

Round 3: named blueprint openings now retain explicit room ownership, floor
thresholds, inward quarter-turn facing and clear dimensions. The demo creates
each room's runtime doorways only from its own resolved openings. The hall audit
found the front opening at z=-4 (+Z inward, half width 1.4, height 2.4) and the
full-width stair exit at z=0 (-Z inward, half width 1.9, height 3); side walls
and roofs bound the entry, and the deck remains outdoors. Piece clearance
volumes still validate model obstructions independently.

Before implementation the fixed-sample regression failed at z=-0.25: weight 1
instead of 0.84375. All five required back-exit samples now pass within 1e-10,
with front and deck assertions retained. Five focused asset tests and all seven
building integration tests pass, including the unchanged hall golden. New asset
tests cover two-room ownership, transformed threshold points and inward vectors
on all four yaws with platform tilt, and source-line diagnostics for invalid
owners, nonfinite coordinates/dimensions, nonpositive dimensions, invalid or
outward facing, displaced thresholds and openings exceeding room bounds.

The committed hall walk was rerun on lavapipe for 545 ticks, with both shots and
dumps at 378,384,450,452,526,534 in `target/hall-review-r3`. All six captures were
inspected. The stair exit now changes gradually; both deck captures retain sky.
Measured interior weights by tick:

| Tick | Weight |
| --- | --- |
| 378 | 0.2342047806387898 |
| 384 | 0.7374158030731913 |
| 450 | 0.5687128788173291 |
| 452 | 0.4087460365105733 |
| 526 | 0.0 |
| 534 | 0.0 |

Ticks 450 and 452 previously jumped from 1 to 0 as recorded by review R2-F1.
Schema documentation stays in SPEC 5.6. No dependency, version or commit change
was made in this round; final verification is recorded by the WPO gate.

Implemented `kit/` and `building/` RON assets, typed IDs, validation and
resolved instances. Models supply their existing render meshes and collision
shapes. Named connections validate facing, position and kind; stairs require
connected lower and upper landings. Collision intersections use conservative
per-shape world axis bounds, so overlapping bounds of disjoint angled hulls
are rejected. This deliberately favours predictable authored modular joins.
Room and doorway bounds are exposed for game-owned interior and door components;
the demo creates entry interiors with transformed doorways for its halls, leaves
the open decks outdoors, and keeps its existing operable cottage
door. `Site::platform_frame` and `BuildingPose::on_platform` align floors to the fitted plane; callers keep the
whole building footprint inside it. The sample village green is an authored flat
site. A graded-platform regression covers all four rotations independently.

The modular hall golden is rendered on lavapipe and inspected by the builder.
No version change or commit; WPO owns those operations.

Round 2: both blocking findings are fixed. The committed hall walk reproduces
the review route. On lavapipe its doorway weights at ticks 378 and 384 are
0.2342047806387898 and 0.7374158030731913 (previously 0 and 1); ticks 526 and
534 both report no interior and weight 0 on the outdoor deck. Captures in
`target/hall-review` were inspected: doorway lighting changes gradually and the
deck retains its sky. All seven building integration tests passed, including
the unchanged modular hall golden. Terrain no longer depends on assets;
graded platform alignment still passes for all four quarter turns. Room boxes
transform all eight corners into conservative world axis bounds. Connection,
socket and room diagnostics now point to their definitions, with regression
coverage. Stair riser limits are documented as authoring guidance.
