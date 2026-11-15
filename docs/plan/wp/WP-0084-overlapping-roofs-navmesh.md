---
id: WP-0084
title: Keep the floor walkable under overlapping roof pieces
milestone: M4
lane: nav
status: done
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-nav/src/**, crates/oxel-nav/tests/**, SPEC.md, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A building whose roof pieces overlap (two roof slopes crossing at their eaves, a ridge cap over both slopes) bakes a navmesh whose floor stays walkable under the overlap, just as it does under a single roof.

## Context
- Reported on 2026-11-13 by a game baking a longhouse. Two roof pieces overlap at their eaves, and the bake marks a strip of the floor unwalkable across the whole room below the overlap, cutting the room in two. The floor plus the two roofs alone reproduce it. Two plain floor boxes that abut don't. The game works around it by leaving pieces wholly above 2 m out of its navigation input. That workaround drops real geometry, such as a loft or a gallery, so it should go once this is fixed.
- **Likely place:** `crates/oxel-nav/src/heightfield.rs`. `rasterize_tri` marks a span `solid_above` when a downward-facing triangle tops it, merging overlapping spans at about line 187, and `fill_solids` (line 77) joins each such span with the one above it, so closed geometry is solid inside. With two closed solids overlapping in one column, the downward faces and the spans' order can pair the wrong surfaces, so the fill can run down to the floor, or from the floor up to a roof. Find the actual cause with a failing test before changing anything. Fixes that help: decide solidity from enter and exit crossings along the column, which counts overlapping solids correctly; or keep each solid's own interval when spans merge.
- Merged solids must still not open walkable cracks (SPEC 5.6, building layout joins: "Overlapping solids rasterize into merged navigation spans; internal faces do not create walkable cracks"). Boxes, lintels and ceiling slabs must stay solid inside, and an underside must still block a character standing beneath anything lower than her height.
- **The reported trigger, reproduced (2026-11-13, plain boxes against oxel-nav 0.86.0).** It is neither the roof overlap nor a thin floor: it is the seam between two abutting floor slabs, tilted slightly, with any solid above them. Geometry (metres, local frame): floors are two boxes 8.0 x 0.20 x 8.0 (x, y, z), y -0.20..0, centred at z = 0 and z = 8, so they abut at z = 4 with coplanar tops. Above each half (same z centre): a ceiling box 8.0 x 0.16 x 8.0 at y 3.12; three rafters 0.18 x 0.28 x 8.0 at y 2.94, x = -3, 0, 3; two slabs 5.25 x 0.22 x 8.8 at x = -2.18 and +2.18, y 4.3, rotated about z by -29 and +29 degrees. Whole set posed by a quarter turn about y and a 0.363 degree tilt: quaternion (x -0.0031141501739440696, y 0.7071032408362269, z 0.0005618420634875949, w 0.7071032408362269); the tilt alone is (x -0.0025993, y 0, z -0.0018048, w 0.999995). Bake config: cell_height 0.025, radius 0.3, height 1.75, min_height and max_height the posed geometry's own y bounds padded by 2 m (lowest y minus 2, highest y plus 2: about -2.2 and 7.6 here; an earlier version of this WP misread this as -2 and +2, which leaves every overhead piece above max_height, so the bake never sees it), otherwise `Config::default()` (cell 0.2, climb 0.4, max slope 45, tile 64). Result: z 3.5..4.5 (about 1 m centred on the seam) is lost across the full width. Axis-aligned or turned only: all walkable. Tilted: lost, also with one 16 m roof, with the slabs alone, with 0.5 m floors; not lost with one 16 m floor, or with no solid above. Likely cause: at that tilt the slabs' facing end faces lean just past the `down` threshold (`n.y / len < -1e-3` in `rasterize`), so one counts as an underside and the fill joins the floor to the solid above. Fix it so near-vertical faces don't decide solidity (or so the crossing count from R1-F1 nets the two end faces to zero), and test this exact case.
- Determinism: the bake's output for unchanged inputs must be byte-identical (no change to the demo's navmesh unless this bug affected it; if it did, say where in the Handoff).

**Re-evaluation note (2026-11-13).** Decision: revise after round 3. The builder's block is real: the previous shared-depth contract contradicts required case F. Re-running `cargo test -p oxel-nav open_surfaces_do_not_hollow_closed_solids -- --nocapture` gives 0 passed, 1 failed at `case=F top=1.02 reverse=false` (exit 101); `cargo test -p oxel-nav overlapping_plinth_and_block_stay_solid` still passes (1 passed, 0 failed). At column (6,6), the prescribed recurrence produces depths 1,0,1,0,1,0,0 for the crossings listed in the Handoff: the open quad at 0.5 consumes the plinth's depth, and its real top at 1.02 then consumes the block's depth. R2-F1 is upheld for its reproduced AC3 defect and remains open, but its suggested clamp-only remedy is insufficient and is superseded below. R1-F1 remains resolved and must not regress. The structural direction is to establish closed-volume occupancy independently of open surface coverage, then union the occupied intervals. No escalation or split is needed; the next round starts with a small prototype of this distinction before replacing the fill.

- **Crossing contract.** Keep conservative surface rasterization separate from solid filling. At each column centre, count each crossed surface once, using a half-open projected edge rule so a face's shared triangle diagonal is not counted twice. For an admitted crossing, take entry (+1, downward) or exit (-1, upward) from the sign of the same normal component used to admit it. Exactly vertical and degenerate faces contribute no crossing. Any numerical rejection threshold must be symmetric; the separate walkable-slope or `down` threshold must not turn a shallow downward face into an exit. Retain unquantized crossing heights even when surfaces share a voxel.
- **Volume and surface contract.** Retain or derive enough boundary provenance to determine each closed volume's column intervals independently; an upward-facing open surface contributes conservative surface coverage and its area, but no entry or exit to another volume's depth. Union the closed-volume intervals before filling conservative spans. In F, the closed intervals at (6,6) are ground [-0.5,0], plinth [0,1.02] and block [1,4], whose union is [-0.5,4]; inserting the open quad at 0.5 must not change that union or expose a walkable surface inside it. This applies even when the open quad is `Area::WALK`, as in the regression; filtering only `Area::WATER` is not a fix. Preserve the existing unannotated `Geometry::add_triangle`/`add_mesh` and `build_tile` paths. Recovering the necessary distinction internally in owned navigation code is authorized; no new caller-supplied solid IDs, game annotations or dependencies are required. A topology-based approach must account for duplicate-position vertices from `add_triangle`, coincident/touching piece faces and tile selection; it must not infer that a closed volume is open merely because tile culling removed its other faces, or depend on triangle insertion ranges.
- **Depth and clipping contract.** Apply signed crossings within the independently established volume boundaries, never as one pooled recurrence containing unrelated open surfaces. Within a volume, sort by increasing unquantized height, with exits before entries at exactly equal heights, and keep depth nonnegative after each crossing. Establish occupancy before discarding height-clipped boundary faces, then intersect occupied intervals with the bake's height range (or use an equivalent initialization that preserves the same occupancy). A deep slab whose underside is below `min_height` must remain solid up to its top without affecting another volume's depth. Fill gaps covered by the union of occupied intervals; outside that union, retain conservative surface spans and normal clearance filtering. Quantized thin floors must not fill to a high roof, overlapping blocks must remain solid, and triangle or piece order must not change the result. The previous requirement to pool all crossings and clamp that shared depth is withdrawn; the independent-occupancy invariant is the rule to implement and review.
- **Reproduction gate.** AC6 and the corrected Context require the posed geometry's bounds padded by 2 m. Derive the range from `g.bounds()` after posing, bake every touched tile, and transform the query points with the same pose. The recorded bounds give approximately -2.2352284..7.7491458; hard-coded -2..8 is supporting evidence, and -2..2 is an optional clipping check. The earlier Handoff's range discrepancy is resolved by the orchestrator's correction; it is not a remaining user decision. Retain the 33 seam samples and require all three cross-seam corridors to be complete, preserving resolved R3-F2.
- **Regression and evidence gate.** Cover all R2-F1 inputs A, B, C, E and F through `build_tile`, including equal-height exit/entry permutations, and retain the resolved R1-F1 regression. Document the final rule in both the Closed solids and Method passages of `docs/nav.md` (R2-F2), alongside tests of the normal-sign rule (R2-F3). AC5 requires the exact Verify block, including `make test`, after the final classifier change; earlier passing runs do not cover it. Preserve the pinned mesh hash and demo references; update the Handoff with measured seam results and any remaining limitation.

**Re-evaluation note (2026-11-13).** Decision: revise after round 5. R3-F1 is upheld and remains open: reviews 3 and 4 reproduce the same AC3 defect, an open surface sharing edges with a closed shell removes the shell's crossings. The WP supports the reviewer; these are ordinary terrain and deck inputs within the existing volume/surface contract. Source inspection confirms that `closed_faces` still propagates openness over whole edge-connected components after sheet removal and exact-triangle deduplication. Those filters pass the original examples but fail the changed diagonal, raised terrain rim and flush deck. Another sheet-filter exception is insufficient. Replace that component-wide decision with shell-level boundary recovery, starting with the prototype below. R1-F1, R2-F1 and R3-F2 stay resolved. This note refines the earlier contracts; no split, new dependency, caller annotation or spec change is needed.

- **Shell occupancy invariant.** For the supported inputs here (closed outward-wound pieces plus upward-facing open terrain, water or deck surfaces), adding an open surface must not remove or extend an existing closed piece's occupied column intervals, even when it shares edges or coincides with a face. Changing an open quad's diagonal or corner of emission must not change those intervals. At (6,6), the terrain/box and flush-deck cases retain [0,3]; the closed-ground/plinth/block case retains the union [-0.5,4]. Open surfaces still contribute conservative coverage and area, and remain walkable outside the solid where clearance permits. Do not satisfy the blocked-interior queries by discarding all touching geometry or filling unrelated free space.
- **Boundary recovery contract.** Recover closed shells, not closure of the entire welded edge-connected component. In a half-edge implementation, each nondegenerate half-edge admitted to a shell has one matched opposite half-edge within that shell; an unmatched edge on an attached open sheet cannot invalidate a separately closed shell. Prototype geometric pairing/decomposition, such as angular ordering around each welded edge, with an explicit deterministic policy for coplanar ties and coincident coverage. Exact oriented-triangle deduplication alone cannot handle the alternate diagonal. Equivalent same-facing coverage must not create extra occupancy, while opposite faces of touching closed pieces must preserve their occupied union. Do not join all incident faces merely because they share an edge, or propagate an open flag through parallel normals. An equivalent representation is acceptable if it demonstrates the occupancy invariant; general mesh Boolean features are not required.
- **Provenance and ordering gate.** Establish the shell information on complete world geometry before tile or height culling, then retain enough information for the existing crossing and interval-union contracts. Duplicate vertices from `add_triangle`, indexed `add_mesh`, different triangle and piece insertion orders, and pieces spanning tiles must preserve occupancy. Tie-breaking must use geometry, not insertion indices or assumed triangle ranges. A distant change to an attached open terrain sheet must not flip an unchanged box's occupancy in another tile. Keep the canonical half-open crossing arithmetic, symmetric normal-sign rule and pre-clipping crossings already verified.
- **Prototype and regression gate.** First reproduce all three review-4 variants through `Geometry::tiles`, `tile_input` and `build_tile`: the top quad emitted from [(3,4,9),(9,4,9),(9,4,3),(3,4,3)] at plinth tops 1.02/1.05/1.09; the 5x5 terrain grid of 4 m quads with only its outer vertex ring raised to y=1 and the aligned box at x/z 4..8, y 0..3; and the open deck at x 8..12, z 4..8, y=3 adjoining that box on open ground. Retain both original R3-F1 inputs. With extents (0.3,0.5,0.3), `nearest((6,1.1,6))` for the plinth cases and `nearest((6,0.1,6))` for the plain box must be `None`. Compare shell intervals with and without each open sheet, and check exterior terrain/deck and exposed box tops remain available. Rebuild the soup in reversed triangle and piece insertion orders, rather than only reversing `g.tris` after vertex insertion. Record the pairing/tie rule and interval evidence in the Handoff before replacing the production classifier.
- **Completion gate.** The latest session verification log records 32 nav tests passed, 0 failed, 1 ignored, successful lint/format/scoped Clippy, and no `make test` command in that log; the builder separately reports a successful full `make test`. These results precede the shell fix. After it, run the exact Verify block and both resident checks, preserving the pinned hash and goldens. Update both solid-filling descriptions in `docs/nav.md` to match the implemented rule (R4-F2), and report the bounds-derived AC6 result (R4-F1). Performance remains outside this WP; R3-F3/R4-F3 are non-blocking and do not justify another broad timing or render run for this correctness revision.

## Deliverables
- The fix in `oxel-nav`, a unit test with a floor and two overlapping roof pieces, and a building-level test; a SPEC note if the solid-filling rule's wording changes.

## Steps
- [x] Add the three review-4 R3-F1 variants as failing real-bake regressions, retaining both original inputs and checking exposed surfaces as well as blocked interiors.
- [x] Prototype shell-level boundary recovery before changing the production classifier. Record opposite-edge pairing, coplanar/duplicate-coverage ties and occupied intervals with and without attached sheets, including reversed triangle and piece insertion orders, tile-spanning pieces and height clipping.
- [x] Replace the component-wide openness rule with the proven shell recovery; retain provenance before culling and require the full R3-F1 matrix and independent-occupancy invariant to pass together.
- [x] Retain existing thin-floor roof/loft coverage and the resolved closed-ground plinth/block regression.
- [x] Reproduce AC6's tilted abutting-floor seam with the supplied pose and config; compare `master` with the current tree and record transformed bounds, affected columns and cross-seam routes.
- [x] Recheck independent occupancy on F: ground/plinth/block union [-0.5,4] with and without the `Area::WALK` quad at 0.5. Run A/B/C/E/F, the resolved R1-F1 regression, equal-height permutations, deep clipped slab, shared diagonals, shallow faces and thin-floor roof/loft coverage against the new classifier.
- [x] Derive AC6's height range from the posed geometry bounds plus 2 m padding and verify every seam sample and complete cross-seam route. Recheck room/loft connectivity, low underside clearance, closed boxes, lintels, ceilings, joined solids and doorways.
- [x] Update both solid-filling descriptions and the Handoff with the final shell rule and measured evidence; answer R3-F1, run the exact Verify block and both resident checks, and retain all pinned references.

## Acceptance criteria
1. A test bakes a floor under two roof pieces that overlap at their eaves (sloped, both well above head height), and every floor cell under the overlap is walkable and connected to both halves of the room. It fails before the fix.
2. The same test with a third roof piece overlapping both, and with a loft floor between the roofs and the ground floor: both floors are walkable where open, and the loft's underside still blocks standing under it where it is low.
3. The existing heightfield and building navigation tests pass unchanged: closed boxes stay solid inside, joined overlapping solids leave no walkable cracks, and doorways still pass.
4. The demo's navmesh and NPC positions are unchanged (recorded resident positions, npc goldens).
5. `make lint` and `make test` pass.
6. A test bakes the reported seam case from Context (two abutting 0.2 m slabs, the solids above, the given pose and config, with the height range padded from the geometry's bounds so the overhead pieces are inside it) and every floor cell along the seam, z 3.5..4.5 at x = -2, 0 and 2, is walkable and connected across it. It fails before the fix.

## Verify
```
cargo test -p oxel-nav
make lint
make test
```

## Out of scope
- Any game's content; navmesh performance; new navigation features.

## Progress log
- 2026-11-13 20:06 [runner] round 1 started for builder code
- 2026-11-13 20:10 [builder gpt-sol-medium] Initial floor plus intersecting sloped slabs passes the unchanged heightfield; checking the baked mesh and loft before selecting a fix.
- 2026-11-13 20:10 [builder gpt-sol-medium] Reproduced missing floor with overlapping sloped roofs: 0.02 m floor at y=0.03 collapses both faces into one voxel; tied underside flag fills floor through roof to span 10085. Thick-floor heightfield and room path tests passed before fix.
- 2026-11-13 20:12 [builder gpt-sol-medium] Fixed fill direction using unquantized surface heights; 27 active nav tests pass with original pinned mesh hash and solid interiors. Added overlapping-roof building-model loft routes and quantization/order regression sweep; next required workspace verification.
- 2026-11-13 20:12 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:12 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 20:12 [runner] round 1 started for builder code
- 2026-11-13 20:13 [builder gpt-sol-medium] Fixed the constant-size chunk Clippy error in the building test helper; rerunning required verification.
- 2026-11-13 20:13 [builder gpt-sol-medium] Resumed existing fix and regression coverage; checking unchanged demo resident references before the final WPO verification gate.
- 2026-11-13 20:14 [builder gpt-sol-medium] Final WPO verify passed and set review status; navigation regression tests, lint, formatting and dependent Clippy checks pass. Recorded demo resident positions pass unchanged.
- 2026-11-13 20:14 [builder gpt-sol-medium] Demo scheduled_residents_match_golden also passed unchanged (1 passed, 0 failed); recorded_resident_positions passed (1 passed, 0 failed). All WP steps complete; verification passed and review status retained.
- 2026-11-13 20:14 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:14 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 20:14 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 20:20 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 20:20 [runner] review 1 requested changes: R1-F1
- 2026-11-13 20:20 [runner] round 2 started for builder code
- 2026-11-13 20:21 [builder gpt-sol-medium] Reproduced R1-F1 at plinth top 1.02 before changes; column-centre winding crossings now pass all 28 active nav tests with the original pinned hash. Updating loft coverage and handoff before verification.
- 2026-11-13 20:22 [builder gpt-sol-medium] Implemented crossing-based solid filling and addressed thin-floor naming and low loft underside coverage; running final WPO gate.
- 2026-11-13 20:22 [builder gpt-sol-medium] Final WPO verify passed and set review: nav tests, make lint, format check and dependent Clippy passed. Recorded resident positions pass unchanged; scheduled resident golden check is finishing.
- 2026-11-13 20:22 [builder gpt-sol-medium] Scheduled resident golden check completed unchanged: 1 passed, 0 failed. Recorded resident positions also passed: 1 passed, 0 failed. Review handoff complete.
- 2026-11-13 20:23 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:23 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 20:23 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 20:30 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 20:30 [runner] review 2 requested changes: R2-F1
- 2026-11-13 20:30 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-13 20:48 [orchestrator] added the reported trigger (tilted abutting floor slabs under any solid, reproduced by the game with plain boxes) to Context and as criterion 6; this settles R1-F2's open question
- 2026-11-13 20:35 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:35 [runner] re-evaluation decided revise
- 2026-11-13 20:35 [runner] round 3 started for builder code
- 2026-11-13 20:36 [builder gpt-sol-medium] Reproduced R2-F1 case A before fixing; nonnegative per-crossing depth and exits-first ties now pass A B C E F in both triangle orders. Checking exact seam recipe next.
- 2026-11-13 20:37 [builder gpt-sol-medium] Correction: A B C E pass but F fails after the mandated per-crossing clamp. At column 6,6 the water exit at 0.5 consumes plinth depth and plinth exit at 1.02 consumes block depth. Required contract therefore leaves the block hollow. Status blocked pending permission to revise that contract, for example by distinguishing closed-solid crossings from open surfaces. Handoff records exact crossings and failure; R2-F1 remains open.
- 2026-11-13 20:37 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:37 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 20:37 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 20:43 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:43 [runner] re-evaluation decided revise
- 2026-11-13 20:43 [runner] round 4 started for builder code
- 2026-11-13 20:45 [builder gpt-sol-medium] Prototype closed-boundary classification before tile culling passes all 29 active nav tests including A B C E F and pinned hash; exact tilted seam test added and being checked.
- 2026-11-13 20:46 [builder gpt-sol-medium] Recorded seam discrepancy: HEAD passes specified max_height 2 but fails wider max_height 8 at local x -2 z 3.7; prototype passes both. Both resident reference tests pass unchanged. Handoff records remaining topology limitation; running verification for concrete diagnostics.
- 2026-11-13 21:16 [builder gpt-sol-medium] WPO verify passed and set review. Separate exact make test completed exit 0 including all workspace targets and doctests; nav 31 passed 0 failed 1 ignored; demo residents unchanged. Handoff explicitly records AC6 height range discrepancy and remaining component topology limitation.
- 2026-11-13 21:16 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 21:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 21:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 21:29 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 21:29 [runner] review 3 requested changes: R3-F1, R3-F2
- 2026-11-13 21:29 [runner] round 5 started for builder code
- 2026-11-13 21:35 [orchestrator] review 3 note: corrected the seam case's height range in Context and criterion 6 (the game pads its geometry bounds by 2 m; it is not -2/+2); with max_height about 8 the old code fails and this WP's code passes, as review 3 measured
- 2026-11-13 21:32 [builder gpt-sol-medium] Fixed R3-F1 real-bake inputs in both triangle orders, strengthened AC6 to require complete corridors, canonicalized shared edge arithmetic, documented manual input limits and historical timings. Running final gate.
- 2026-11-13 21:33 [builder gpt-sol-medium] WPO verify passed and set review: nav tests, make lint, format check and scoped Clippy passed. Its command report again omits make test; running exact make test separately before handoff.
- 2026-11-13 21:33 [builder gpt-sol-medium] Seam recipe bounds and master discrepancy recorded; both ranges pass 33 samples and three complete corridors in the current tree.
- 2026-11-13 21:33 [builder gpt-sol-medium] A B C E F, resolved plinth regression, roof and loft routes, joined solids and pinned mesh references pass the final nav gate.
- 2026-11-13 21:33 [builder gpt-sol-medium] Crossing sign, canonical half-open edges and height clipping pass with thin floor and roof regressions.
- 2026-11-13 21:33 [builder gpt-sol-medium] Room and loft connectivity, low underside clearance, closed boxes, joins and doorway tests pass unchanged.
- 2026-11-13 21:58 [builder gpt-sol-medium] Final exact make test exited 0: all workspace targets and doctests passed; nav 32 passed 0 failed 1 ignored, both demo resident references and all goldens unchanged. WPO verify passed and status remains review. Handoff and Try it updated; AC6 range discrepancy remains documented for orchestrator.
- 2026-11-13 21:58 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 21:58 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 21:58 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 22:03 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 22:03 [runner] review 4 requested changes: R3-F1
- 2026-11-13 22:03 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-13 22:09 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 22:09 [runner] re-evaluation decided revise
- 2026-11-13 22:09 [runner] round 6 started for builder code
- 2026-11-13 22:11 [builder gpt-sol-medium] Added the review 4 matrix and rebuilt reversed soups. Existing classifier fails the raised-rim input through the real bake; prototyping shell edge pairing next.
- 2026-11-13 22:12 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 22:12 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 22:12 [runner] round 6 started for builder code
- 2026-11-13 22:13 [builder gpt-sol-medium] Resumed shell prototype: all five attached-sheet variants pass in both rebuilt insertion orders. Checking full nav suite before promoting the classifier; prototype uses opposite half-edge pairing and rejects nonpositive-volume sheets.
- 2026-11-13 22:15 [builder gpt-sol-medium] Shell pairing prototype and direct interval probes pass all five attached-sheet variants, both rebuilt orders, and exposed terrain/deck/top queries. Production component classifier removed; bounds-derived seam passes all 33 samples and three complete routes.
- 2026-11-13 22:15 [builder gpt-sol-medium] Shell recovery promoted before culling; prior full nav run passed 32 active tests and pinned hash. Final exact verification next.
- 2026-11-13 22:16 [builder gpt-sol-medium] Final classifier passes A B C E F, closed plinth, roof and loft coverage, shared diagonals and normal-sign regression in the 32-test nav run. Independent interval evidence and exposed-surface checks also pass.
- 2026-11-13 22:16 [builder gpt-sol-medium] Bounds-derived AC6 range passes all 33 seam samples and three complete cross-seam corridors; optional clipped range passes too.
- 2026-11-13 22:16 [builder gpt-sol-medium] WPO verify passed and set review: nav tests, make lint, format and dependent Clippy pass. Both resident references pass unchanged. Runner again omitted make test from its printed commands, so exact make test is running separately.
- 2026-11-13 22:18 [builder gpt-sol-medium] Strengthened occupancy comparisons with sheet-free baselines and 5 m tiles so shells span tiles; all variants pass. A supporting 6.4 m tile run passed interval assertions but failed an interior nearest query at the tile seam; this query limitation is recorded separately from shell recovery.
- 2026-11-13 22:18 [builder gpt-sol-medium] Exact make test exited 2 because the headless executable disappeared before execution, after preceding tests passed. Overlapping verify likely swept artifacts; rerunning make test alone with no concurrent Cargo or Make commands.
- 2026-11-13 22:40 [builder gpt-sol-medium] Final exact make test completed serially with exit 0: workspace targets, integration goldens and doctests pass. WPO verify passed after final test changes; both resident references and pinned mesh hash unchanged. Handoff includes shell pairing, interval evidence, bounds-derived seam and unresolved supporting 6.4 m tile query. No commit or version change.
- 2026-11-13 22:40 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 22:40 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 22:40 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 22:51 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 22:51 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-13 20:35)
Revised WP-0084 with an explicit solid-filling contract and smaller regression steps. R2-F1 remains upheld. Flagged the reproduction’s apparent height-range mismatch and missing `make test` evidence.

Only Context and Steps changed. Acceptance criteria and review history are intact; diff check passed.

DECISION: revise
### After round 3 (gpt-sol-xhigh, 2026-11-13 20:43)
Revised [WP-0084](docs/plan/wp/WP-0084-overlapping-roofs-navmesh.md): the shared-depth contract contradicts case F. The replacement requires independent solid intervals merged by union.

Confirmed F fails; the resolved plinth/block regression passes. R2-F1 remains open. Acceptance criteria and review history are unchanged; `git diff --check` passes.

DECISION: revise
### After round 5 (gpt-sol-xhigh, 2026-11-13 22:09)
Revised [WP-0084](/home/grunclepug/code/.worktrees/oxel/t3-0261f417-89696d13b0ab3273/docs/plan/wp/WP-0084-overlapping-roofs-navmesh.md:34) with a shell-recovery prototype, explicit occupancy invariants, and regression gates. R3-F1 remains upheld.

Only Context and Steps changed. Acceptance criteria and review history are intact; `git diff --check` passes.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 20:20)
No ledger findings were open, so there are no rulings. I found one blocking problem: the fix opens a walkable floor inside overlapping solids that the old code kept solid.

**What I ran.** I copied the tree at HEAD and the tree with this change into two scratch folders. Each copy got the same integration test, which builds through the real `build_tile` path. Test file: `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-0261f417-89696d13b0ab3273/4b4770dc-bc3f-4b53-a8b9-1ecdcfc63fb5/scratchpad/new/crates/oxel-nav/tests/repro.rs`. All four Try it commands exist and pass (1, 2, 1 and 1 tests).

FINDING R1-F1 BLOCKING crates/oxel-nav/src/heightfield.rs:193
  Basis: AC3, "closed boxes stay solid inside, joined overlapping solids leave no walkable cracks". Also SPEC 5.6, quoted in the WP's Context: "Overlapping solids rasterize into merged navigation spans; internal faces do not create walkable cracks". Defect reproduced with `cargo test --manifest-path <scratch>/{old,new}/Cargo.toml -p oxel-nav --test repro -- --nocapture`. Input: a ground slab from -0.5 to 0, a plinth over x/z 4..8 from 0 to `top`, and a block over x/z 3..9 from 1.0 to 4.0. Query: `nearest((6, 1.1, 6), 0.3)`.
  - Before the fix, with `top` = 1.02, 1.05 or 1.09: `None`. The block stays solid.
  - After the fix, same inputs: `Some(poly 11, (6.0, 1.1000366, 6.0))`. A walkable floor appears inside the 3 m block.
  - With `top` = 1.15 both versions give `Some`. That case was already broken before this change and is not part of this finding.
  Problem: the plinth's top face and the block's underside fall in the same voxel. The old rule broke that tie in favour of the underside, so the fill continued. The new rule compares exact heights instead. The plinth's top is 2 cm higher, so it wins, `solid_above` becomes false, and the block's inside becomes a 2.9 m hollow that a character can stand in. The thin-slab fix trades one wrong case for another whenever an upward face from a second solid lands in the same voxel as an underside.
  Fix: decide whether the space above a span is solid by counting crossings rather than by which surface is highest. Keep a net count per span (+1 for each downward face, -1 for each upward face, avoiding double counts where a face's triangles share a cell), and carry a running depth through `fill_solids`. Add the plinth-under-block case as a regression test.

FINDING R1-F2 NON-BLOCKING crates/oxel-nav/src/heightfield.rs:263
  Basis: the WP Goal is the overlap-specific bug reported from the longhouse. The Handoff itself says "its exact overlap-only trigger is not established".
  Problem: the bug the tests fix is a thin floor (0.01–0.03 m), whose top and underside share one voxel; it does not depend on the roofs overlapping. On the old code my test shows "floor 0.01..0.03, roofs 1: floor found = false", so a single roof is enough. A 0.2 m floor under one or two roofs was walkable before the fix too. The reported behaviour (a strip lost under the overlap, while two abutting floor boxes are fine) is still neither reproduced nor shown to be fixed. AC1 is met as written.
  Fix: name the test geometry for what it covers (a thin floor). In the Handoff, say that the reported overlap trigger is still open and that the game's "leave out pieces above 2 m" workaround should stay until the game's real geometry is confirmed.

FINDING R1-F3 NON-BLOCKING crates/oxel-nav/src/tests.rs:534
  Basis: AC2 asks that "the loft's underside still blocks standing under it where it is low".
  Problem: the loft (y 3.0–3.4) is never low. The blocking check runs against a separate slab at 1.4–1.8 m, so no part of the loft itself is shown to block standing.
  Fix: give the loft a low section, or move the blocking assertion onto a low part of the loft.

ORCHESTRATOR: if R1-F2 holds, the longhouse report needs a follow-up WP with the game's actual roof and floor geometry (or a faithful copy authored for the engine), because this WP fixes a related thin-floor bug rather than the reported one.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-13 20:30)
RULING R1-F1 RESOLVED: R1-F1's exact input (closed ground slab, plinth top 1.02/1.05/1.09, block 1.0–4.0) now stays solid. `overlapping_plinth_and_block_stay_solid` covers it and passes, and I got the same result on the new tree. The same failure still happens when the ground is an open surface instead of a closed slab. That case also breaks plain blocks that don't overlap anything, so I've raised it as a new finding (R2-F1) rather than reopening this one.

**What I ran.** I put HEAD and the working tree in two scratch copies, each with the same integration test going through `build_tile` (`<scratchpad>/{old,new}/crates/oxel-nav/tests/repro.rs`). I ran it with `cargo test --manifest-path <scratch>/{old,new}/Cargo.toml --target-dir <scratch>/target-{old,new} -p oxel-nav --test repro -- --nocapture`. The two copies need separate target dirs: with a shared one, cargo reuses one copy's build for the other, because the artifact hash comes from the workspace-relative path. Both Try it commands for `oxel-nav` exist and pass: `overlapping_` (3 tests, which takes in the first command's test) and `roof_overlap` (2 tests).

FINDING R2-F1 BLOCKING crates/oxel-nav/src/heightfield.rs:81
  Basis: AC3, "closed boxes stay solid inside, joined overlapping solids leave no walkable cracks". The defect reproduces on the real code path with documented input. docs/nav.md:58 says terrain chunks reach the navmesh as "a grid of two triangles per sample square, plus a water quad", and docs/nav.md:53 says "Geometry should be closed, or made of upward-facing surfaces only". Inputs, with the ground as one upward-facing quad over 0..20 at y=0 (what terrain gives):
  - A: a 4×4×3 m block from 0 to 3 standing on it. `nearest((6,0.1,6), (0.3,0.5,0.3))`: old `None`, new `Some(poly 10, (6.0, 0.100, 6.0))`.
  - B: R1-F1's plinth and block on this ground. top=1.02, 1.05 and 1.09: old `None`, new `Some(poly 11, (6.0, 1.100, 6.0))`.
  - C: the block raised 0.2 m off the ground. Old `None`, new `Some(... (6.0, 0.300, 6.0))`.
  - E: a closed ground slab whose bottom is below `min_height` (-2000 to 0), with the block on it. Old `None`, new `Some(... (6.0, 0.100, 6.0))`.
  - F: a closed slab, an open quad at 0.5 (like the test level's pool water), then the plinth and block. Old `None`, new `Some(... (6.0, 1.100, 6.0))`.
  Problem: the winding count includes crossings of open surfaces. An upward terrain or water quad adds -1 with no matching entry. A slab whose underside is clipped below `min_height` adds an exit with no entry. Either way the depth above it is offset by -1. In the A column the crossings are `[(1000.0,-1),(1000.0,1),(1003.0,-1)]`, so the depth at the block's floor span is 0. The inside of any closed solid standing on terrain becomes a walkable hollow, even with no overlap. The old local rule kept A, B (top 1.02–1.09), C, E and F solid.
  Fix: never let the running depth go below zero. Walk the sorted crossings with `depth = max(0, depth + c)`, and at equal heights apply exits before entries so the result doesn't depend on input order. Add the A, B and E cases (open ground quad, deep clipped slab) as regression tests.

FINDING R2-F2 NON-BLOCKING docs/nav.md:49
  Basis: I checked the claims in the changed area's docs against the code. This WP owns `docs/**`.
  Problem: "Closed solids" (lines 49–55) and step 1 (lines 94–95) still say a downward-facing triangle marks the space above it as solid, up to the next surface. The code now fills by signed crossing count at the column centre. The documented caveat about open geometry also no longer describes what happens.
  Fix: rewrite both passages for the winding rule, including how open surfaces count once R2-F1 is fixed.

FINDING R2-F3 NON-BLOCKING crates/oxel-nav/src/heightfield.rs:182
  Basis: a consistency problem in the new rule. It is hypothetical, with no reproduction.
  Problem: two different tests decide a face's direction. A face is an entry (`down`, line 66) only when `n.y/len < -1e-3`. The crossing is pushed when the unnormalised `|normal.y| > 1e-6`. A face that tilts slightly downward, with `n.y/len` between -1e-3 and about 0, is therefore counted as an exit (-1). In a leaning wall, that would offset the depth the same way R2-F1 does.
  Fix: take the crossing's sign from `normal.y` itself, and use one threshold for both the push and the sign.

ORCHESTRATOR: R1-F2 still applies. The longhouse report's overlap trigger hasn't been reproduced, and the Handoff says so. A follow-up WP with the game's real roof and floor geometry is still needed. The game's workaround of leaving out pieces above 2 m should stay until then.

VERDICT: CHANGES_REQUESTED
### Review 3, round 4 (claude-opus-high for review, 2026-11-13 21:29)
**What I ran.** I copied HEAD and the working tree into `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-0261f417-89696d13b0ab3273/e4816246-e0b6-4540-928f-950805f07c58/scratchpad/{old,new}` and added the same integration test to both: `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-0261f417-89696d13b0ab3273/e4816246-e0b6-4540-928f-950805f07c58/scratchpad/repro.rs`. It goes through `tile_input` and `build_tile`. I ran it with `cargo test --manifest-path <scratch>/{old,new}/Cargo.toml --target-dir <scratch>/target-{old,new} -p oxel-nav --test repro -- --nocapture`.

I also ran the release timing evidence in both copies (`cargo test --release ... -p oxel-nav --lib evidence::evidence -- --ignored`), and a crossing-balance probe in the new copy only: 8000 boxes with a random yaw and up to about 0.6° tilt, checking each column's crossings.

In this worktree:
- `cargo test -p oxel-nav`: 31 passed, 0 failed, 1 ignored.
- All four Try it commands exist and pass: 1, 2, 1 and 1 tests.
- `make lint`: exit 0.
- I did not re-run `make test`. The builder reports exit 0.

RULING R2-F1 RESOLVED: All of R2-F1's inputs now stay solid in both triangle orders. That covers A, B, C, E and F, with B and F at top 1.02, 1.05 and 1.09. `open_surfaces_do_not_hollow_closed_solids` covers them and passes, and R1-F1's regression (`overlapping_plinth_and_block_stay_solid`) still passes. A related failure remains when an open surface shares exact edges with a closed shell. That is a different input, so I've raised it as R3-F1.

FINDING R3-F1 BLOCKING crates/oxel-nav/src/geom.rs:229
  Basis: AC3, "closed boxes stay solid inside, joined overlapping solids leave no walkable cracks". The defect reproduces through `build_tile` with the repro test above. The query in both inputs uses extents (0.3, 0.5, 0.3).
  - Input 1: the ground is a terrain-style open grid, two triangles per 4 m square. `sample_m` 4 is a documented terrain option (docs/terrain.md:26). On it stands a closed 4×4×3 m box at x/z 4..8, aligned to the grid. Query: `nearest((6, 0.1, 6))`.
    - HEAD: `None`.
    - New: `Some(poly 10, (6.0, 0.10004, 6.0))`, a walkable floor inside the box.
    - With 2 m and 1 m grids the box's edges don't line up with the grid, and both versions give `None`.
  - Input 2: R1-F1's closed ground, plinth and block, plus an open quad lying exactly on the block's top face (3..9 at y 4). Query: `nearest((6, 1.1, 6))` for top 1.02, 1.05 and 1.09.
    - HEAD: `None`.
    - New: `Some(poly 11, (6.0, 1.10004, 6.0))`.
  Problem: `closed_faces` marks a whole edge-connected component open as soon as one of its edges is unbalanced. An open surface that shares edges with a closed shell therefore removes all of that shell's crossings, and the shell's inside becomes walkable where HEAD kept it solid. The WP's Context asks the topology approach to account for "coincident/touching piece faces", and the Handoff names this as an open limitation. The same coupling also means a change in one tile can flip the closed flags of triangles in a distant tile through a shared component. That contradicts docs/nav.md:31–32: "A change more than the border from a tile's edges needs only that one tile".
  Fix: classify closed shells, not whole components. For example, join faces only across matched pairs of opposite half-edges, so an open surface touching a closed shell doesn't open it. Add both inputs above as regressions.

FINDING R3-F2 BLOCKING crates/oxel-nav/src/tests.rs:804
  Basis: AC6, "every floor cell along the seam, z 3.5..4.5 at x = -2, 0 and 2, is walkable and connected across it". Reproduced with `seam_report` in the repro test. On HEAD with max_height 8, the seam is broken: 20 samples are missing and `path(z=3 → z=5)` returns `Some` with `corridor.complete == false` at x = -2, 0 and 2.
  Problem: `tilted_abutting_floor_seam` checks connectivity with `mesh.path(...).is_some()`. `path` returns a partial path when the ends are disconnected, so that assertion passes on a seam that is cut. Only the `nearest` samples make the test fail before the fix, so "connected across it" is never checked.
  Fix: assert `.expect(..).corridor.complete`, as `roof_overlap_room_routes_and_loft_clearance` already does.

FINDING R3-F3 NON-BLOCKING crates/oxel-nav/src/geom.rs:150
  Basis: performance regression that grows with the world, plus stale docs. docs/nav.md, which this WP changed, still claims the old timings.
  Problem: `tile_input` runs `closed_faces` over the whole `Geometry` on every call, so baking every tile costs O(tiles × world triangles).
  - Release evidence on the town data: one tile went from a 26.5 ms median (HEAD) to 58.1 ms, and the whole 25-tile town from 0.59 s to 1.46 s.
  - docs/nav.md:208 and :210 still say 24–30 ms and 0.61–0.68 s.
  - On a 131k-triangle terrain soup over 36 tiles (debug build), `tile_input` went from 0.54 s to 27.6 s.
  An open world baked tile by tile pays this over and over.
  Fix: classify once per geometry and reuse the result (cache it on `Geometry` or hand it to `tile_input`), or only look at the components that reach the tile. Then re-measure and update the timings table.

FINDING R3-F4 NON-BLOCKING crates/oxel-nav/src/heightfield.rs:136
  Basis: docs/nav.md:96 now says "shared diagonals count once". The probe shows that isn't always true.
  Problem: the two triangles that share an edge evaluate the edge function from opposite endpoints. In f32 the two results are not always exact negatives, so a column centre that lies almost on the shared diagonal can be counted twice or not at all. Out of 5,912,512 columns the probe found 2 unbalanced ones:
  - `[(997.40656, 1), (1002.6197, -1), (1002.61975, -1)]`: a doubled exit, which does no harm.
  - `[(1001.38275, 1), (1001.3831, 1), (1003.7869, -1)]`: a doubled entry from the box's bottom diagonal. Depth stays 1 above the box's top, so in that column the floor would fill up to whatever solid is above it. That is the reported bug class, though it happens about once in 3 million columns.
  Fix: evaluate each edge in a canonical vertex order (for example from the lower welded index) and flip the sign for the reversed edge, so shared edges give exactly opposite values.

FINDING R3-F5 NON-BLOCKING crates/oxel-nav/src/geom.rs:188
  Basis: API and contract consistency.
  Problem: `TileInput` now has a `pub(crate) closed` field.
  - Code outside the crate can no longer build a `TileInput` with a struct literal.
  - Its derived `PartialEq` now compares the `closed` flags.
  - A `TileInput` built by hand falls back to classifying only its own tile-local triangles. That reintroduces the "closed volume looks open because tile culling removed its faces" case the Context rules out.
  No caller in the workspace is affected today.
  Fix: document the fallback's limits on `TileInput`, or keep the flags out of the public type.

FINDING R3-F6 NON-BLOCKING docs/plan/wp/WP-0084-overlapping-roofs-navmesh.md:74
  Basis: WP bookkeeping and Try it coverage.
  Problem: six of the seven Steps are still unchecked although status is review. The Handoff itself says the revised contract is "not yet claimed complete". Try it also leaves out the new AC3 and AC6 tests (`open_surfaces_do_not_hollow_closed_solids`, `tilted_abutting_floor_seam`).
  Fix: tick the Steps that are done, and add both tests to Try it.

ORCHESTRATOR: AC6 can't be met as written. With the given config (`max_height` 2), HEAD already passes: 0 missing samples and complete routes at x = -2, 0 and 2. Every overhead piece sits above 2 m, so `rasterize_tri` drops it. The failure appears only with a wider range: at `max_height` 8, HEAD misses 20 samples and all three routes are incomplete, and the new code passes. The transformed bounds the builder reports match. Either correct AC6's height range (8 reproduces it), or get the game's actual `min_height`/`max_height` and the building's world y offset. Until then, the game's workaround of leaving out pieces above 2 m should stay.

VERDICT: CHANGES_REQUESTED
### Review 4, round 5 (claude-opus-high for review, 2026-11-13 22:03)
I reproduced the remaining failures and the review is ready. The verdict is CHANGES_REQUESTED because R3-F1 is still open.

**What I ran.** I made two scratch copies: the code at HEAD in `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-0261f417-89696d13b0ab3273/2ee24199-ae62-4057-9f1e-391886ed362d/scratchpad/old` and the current working tree in `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-0261f417-89696d13b0ab3273/2ee24199-ae62-4057-9f1e-391886ed362d/scratchpad/new`. Both got the same integration test, `/tmp/claude-1000/-home-grunclepug-code--worktrees-oxel-t3-0261f417-89696d13b0ab3273/2ee24199-ae62-4057-9f1e-391886ed362d/scratchpad/repro.rs`. It builds every tile through `g.tiles`, `tile_input` and `build_tile`, then calls `nearest(p, (0.3, 0.5, 0.3), walking)`. I ran it with `cargo test --manifest-path <scratch>/{old,new}/Cargo.toml --target-dir <scratch>/target-{old,new} -p oxel-nav --test repro -- --nocapture`.
- In this worktree, `cargo test -p oxel-nav` gave 32 passed, 0 failed, 1 ignored.
- I did not re-run `make lint` or `make test`; the runner ran the Verify block and it passed.
- All seven Try it commands are named tests that exist.

RULING R3-F1 STILL-OPEN: The two exact inputs from R3-F1 now pass, but small variations of the same inputs still hollow a closed box where HEAD keeps it solid. The defect is the same one: an open surface sharing edges with a closed shell removes that shell's crossings. Results, HEAD first, then the new code:
- **Input 2, quad drawn from a different corner.** The same open quad on the block's top, written as `[(3,4,9),(9,4,9),(9,4,3),(3,4,3)]`. It has the same orientation but the other diagonal, so its triangles no longer duplicate the box's top triangles.
  - For top = 1.02, 1.05 and 1.09, `nearest((6,1.1,6))`: HEAD `None`, new `Some(poly 11, (6.0, 1.10004, 6.0))`.
  - The unrotated quad gives `None` on both.
- **Input 1, terrain with a raised rim.** The same 5×5 grid of 4 m quads and the same aligned 4×4×3 m box, but the grid's outer ring of vertices sits at y = 1. The flat patch under the box is then never reached by the coplanar propagation, which only starts from triangles with a one-sided edge. That patch stays in the box's edge-connected component, and it opens the component.
  - `nearest((6,0.1,6))`: HEAD `None`, new `Some(poly 10, (6.0, 0.10004, 6.0))`.
  - With the rim at y = 0, both give `None`.
  - Real terrain is rarely flat out to its chunk border, so the flat-rim test hides this.
- **Open deck flush with the box top.** An open ground quad from 0 to 20 at y = 0, the box at x/z 4..8 from 0 to 3, and an open quad x 8..12, z 4..8 at y = 3 sharing the box's top edge. The deck seeds `open_sheet`, and the parallel-normal test then spreads it into the box's top face.
  - `nearest((6,0.1,6))`: HEAD `None`, new `Some(poly 10, (6.0, 0.10004, 6.0))`.
  - Without the deck, both give `None`.

Basis, as in R3-F1: AC3, "closed boxes stay solid inside, joined overlapping solids leave no walkable cracks", reproduced through `build_tile`.

The cause is that `closed_faces` (crates/oxel-nav/src/geom.rs:519–603) still decides open or closed per edge-connected component. The new preprocessing only removes some open surfaces:
- coplanar sheets reachable from a one-sided edge;
- exact duplicates with the same cyclic vertex order.

Any other open surface still couples to the shell. `sheet_neighbors` (geom.rs:535) also tests only for parallel normals, not the same plane, so it can carry `open_sheet` into a closed face.

Fix direction, as R3-F1 asked: classify shells, not components. Join faces only across matched pairs of opposite half-edges, and pick each pair by the angular order of faces around the edge, so a third surface on an edge can't open a shell or join it. Then a shell is closed exactly when every half-edge has a partner. Add the three inputs above as regressions.

RULING R3-F2 RESOLVED: `tilted_abutting_floor_seam` (crates/oxel-nav/src/tests.rs:1237–1246 in the diff) now asserts `.expect("cross-seam route").corridor.complete` at x = -2, 0 and 2. It passes in the worktree. Review 3 measured HEAD with `max_height` 8 giving incomplete corridors, so this assertion fails before the fix.

FINDING R4-F1 NON-BLOCKING crates/oxel-nav/src/tests.rs:1180
  Basis: AC6 asks for the height range "padded from the geometry's bounds". The Context gives about -2.2 and 7.6.
  Problem: the test hard-codes `min_height: -2.0` and `max_height: 2.0 / 8.0`, so it doesn't follow the game's actual rule (bounds ± 2 m). It still catches the regression, because 8.0 puts every overhead piece in range. The 2.0 case only checks the configuration that HEAD already passed.
  Fix: derive `min_height`/`max_height` from `g.bounds()` ± 2.0, the way the game does, and keep 2.0 only as an extra check if wanted.

FINDING R4-F2 NON-BLOCKING docs/nav.md:1265
  Basis: I checked the claims in the changed docs against the code.
  Problem: "Open boundary edges propagate along coplanar sheet continuations" is not what the code tests. `sheet_neighbors` only requires parallel unit normals (`dot > 1 - 1e-12`, geom.rs:535) on faces that share an edge, so it reaches a closed face that has the same normal, as the flush-deck case above shows. Also, "Balanced directed edges identify closed boundaries, including touching shells" holds only when no unremoved open surface touches the shell.
  Fix: state the actual rule, and its limits, once R3-F1's fix settles it.

FINDING R4-F3 NON-BLOCKING docs/nav.md:1297
  Basis: R3-F3's stale-timings point. The builder left this as a follow-up, so I'm not ruling on it again; this is only about the wording.
  Problem: the timings note quotes "Review measured the previous prototype…" and says the table predates the topology pass. The current code's cost is never measured. That is process history inside a user doc, and it leaves the current cost unknown.
  Fix: re-measure with the evidence test (`cargo test --release -p oxel-nav --lib evidence::evidence -- --ignored`) and replace the paragraph with current numbers.

Where I found nothing:
- **Determinism:** `BTreeMap` for welding and edges, f64 `normalize_or_zero`, sorting with `total_cmp` and exits before entries, no `HashMap`, no std transcendental functions added.
- **Shared-diagonal arithmetic:** the canonical edge evaluation gives exactly opposite values for the two triangles on a shared edge.
- **Crossing sign:** taken from `normal.y`, with one threshold for both admitting a crossing and its sign.
- **Height clipping:** crossings are taken before clipping, so case E stays solid.
- **Earlier regressions:** R1-F1 and R2-F1 A/B/C/E/F still pass.
- **README.md and Cargo.lock:** unchanged.

ORCHESTRATOR: R3-F3 (closed-boundary classification running over the whole world for every tile, about 2.5× the town bake time measured in review 3) is still unfixed and is now documented as a follow-up. If open-world baking matters before then, it needs its own WP.

VERDICT: CHANGES_REQUESTED
### Review 5, round 6 (claude-opus-high for review, 2026-11-13 22:51)
RULING R3-F1 RESOLVED: Closed-shell recovery by matching opposite half-edges (`crates/oxel-nav/src/geom.rs:210`–`366`) has replaced the openness flag that spread over a whole connected component. I baked every tile through `g.tiles`, `tile_input` and `build_tile` in a scratch copy of this tree and a copy of HEAD, then queried `nearest(p, (0.3, 0.5, 0.3), walking)`. Results:
- **R3-F1 inputs:** the flat 4 m terrain grid with the box, the grid with its outer ring raised to y = 1, and the closed ground with plinth, block and top quad all return `None` inside, the same as HEAD. I tried tile sizes 4, 5, 8, 12.8 and 64, and plinth tops 1.02, 1.05 and 1.09.
- **New variants, matching HEAD exactly:** grid quads drawn with the other diagonal, a second box stacked on the first so they share a full face, a flush deck beside it, and up to 16×2 wall boxes in a block, each touching its neighbours face to face. Interiors and seams are `None`; exposed tops are `Some`.
- **Demo assets:** every real kit, prop and scene model is recovered as a closed shell (`kit_*`, barrel, column, crate, door, boulders, scene/gallery, meadow, village, and the `hall` and `joined` buildings). Only the foliage cards and the cards on trees stay open, which is correct.
- **6.4 m tile limitation in the Handoff:** this happens on HEAD too. A plain box on a closed slab, with no attached sheet at all, gives `Some(poly 3, (3.5, 0.1, 3.5))` at 6.4 m tiles in both trees. That point is outside the box, so it is query behaviour this WP didn't cause, not a hollow interior.
- **In the worktree:** `cargo test -p oxel-nav` gave 32 passed, 0 failed, 1 ignored. All seven Try it commands exist and pass (1, 2, 1, 1, 1, 1 and 1 tests). `make lint` exited 0. I did not re-run `make test`; the runner's Verify passed and the builder reports a serial exit 0.

FINDING R5-F1 NON-BLOCKING crates/oxel-nav/src/geom.rs:361
  Basis: this crashes the process on valid input. It's non-blocking only because no input in the repository is big enough to trigger it: the largest closed model is `column` at 296 triangles, and the largest building is `hall` at 324.
  Problem: `recover_shell` recurses once per half-edge pair, so the stack grows with the number of triangles in one shell. I tested a closed box whose six faces are n×n grids, welded and outward-wound, running `closed_faces` as `tile_input` does. Debug build on a test thread: n=8 (768 triangles) passes, and n=12 (1,728 triangles) aborts with "has overflowed its stack" (SIGABRT). Release build: n=16 (3,072 triangles) passes and n=32 (12,288 triangles) overflows. Any detailed closed model added through `add_building`, `add_mesh` or `add_triangle` would abort the bake, not just bake slowly. The Handoff only says "pathological nonmanifold soups may be expensive".
  Fix: use an explicit work stack instead of recursion, or pair greedily by angular order and backtrack only on the faces left unmatched. Add a regression test with a closed mesh of more than 5k triangles.

FINDING R5-F2 NON-BLOCKING docs/nav.md:49
  Basis: I checked the claims in the changed docs against the code. The new rule changes what callers have to supply, and the docs don't say so.
  Problem: closed geometry now has to be edge-matched, with bit-identical shared vertex positions, no T-junctions and no zero-area triangles. Otherwise no shell is recovered and the inside becomes walkable. Reproduction: a closed 4×4×3 m box on a closed slab, with its top split into two quads at x=6 and its sides left whole, so there are T-junctions at (6,3,4) and (6,3,8). `nearest((6,0.1,6))` gives HEAD `None` and new `Some(poly 10, (6.0, 0.1, 6.0))`. A slab whose bottom is a fan with collinear vertices is likewise not classified as closed. The old docs' input guidance ("Geometry should be closed, or made of upward-facing surfaces only") was removed, and nothing replaced it.
  Fix: state the input requirement and its failure mode in "Closed solids": edge-matched shells, exact shared positions, no T-junctions or slivers, otherwise the inside is walkable.

FINDING R5-F3 NON-BLOCKING crates/oxel-nav/src/geom.rs:309
  Basis: the WP's Provenance gate says "Tie-breaking must use geometry, not insertion indices or assumed triangle ranges". I did not reproduce a failure.
  Problem: the search seeds start in canonical order, and each edge's candidates are ordered by angle. But the next unpaired half-edge is the first included face by triangle index, and that is insertion order. When a soup has more than one valid decomposition, the backtracking order, and so the shell found, can depend on insertion order. Every reversed-order test I ran gave the same result as the forward order.
  Fix: choose the next half-edge by canonical face key, for example `faces[i]` then `e`, not by index.

ORCHESTRATOR: `closed_faces` runs over the whole `Geometry` on every `tile_input` call, and its cost is now superlinear. Release build, one call:
- An open 256×256 terrain grid (131k triangles) takes 3.9 s. The peel removes one ring per pass, so it makes about n/2 full passes.
- 1,601 boxes (19k triangles) take 181 ms. Every seed allocates `vec![false; faces.len()]`.

Every tile pays this again. This is R3-F3, which stays non-blocking and out of scope here. It should become its own WP, together with R5-F1's recursion, before open-world terrain is baked through `oxel-nav`.

ORCHESTRATOR: R1-F2 still stands. This WP fixes the reproduced tilted-seam trigger (AC6, derived from the bounds) and the thin-floor case. The game can drop its "leave out pieces above 2 m" workaround only after it confirms its longhouse bakes correctly on this version.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-nav overlapping_sloped_roofs_keep_thin_floor_walkable
cargo test -p oxel-nav roof_overlap
cargo test -p oxel-nav open_surfaces_do_not_hollow_closed_solids
cargo test -p oxel-nav shared_edge_open_surfaces_keep_boxes_solid
cargo test -p oxel-nav tilted_abutting_floor_seam
cargo test -p oxel-demo npc::tests::recorded_resident_positions
cargo test -p oxel-demo npc::tests::scheduled_residents_match_golden
```

Expect walkable ground beneath both sloped roof pieces and the third overlapping slab, complete room and loft routes, and blocked standing space beneath the low slab. Resident positions and the NPC golden retain their existing references.

## Handoff

Round 6 final verification: WPO verify passed after the final test changes
(nav tests, make lint, format check and dependent Clippy). Both resident
reference tests passed unchanged. Exact make test then passed serially, exit 0,
including workspace targets, integration goldens and doctests. An earlier
overlapping run exited 2 when a swept executable was missing before launch;
the complete serial rerun supersedes it. No version, spec, dependency, pinned
hash or golden-reference changes were made. R3-F1 is answered fixed; the
supporting 6.4 m tile-query limitation below remains disclosed for review.

Round 6 shell recovery replaces component openness. Exact positions weld with
canonical coordinate IDs and cyclic face order. Each admitted half-edge pairs
with exactly one opposite edge; candidates follow signed angular order around
the directed edge (zero angle last), then canonical face coordinates. Search
backtracks when a boundary cannot close or encloses nonpositive volume.
Unsupported faces peel without invalidating supported shell partners. Exact
same-facing duplicate triangles count once; alternate coincident triangulations
can furnish a boundary, while unused zero-volume sheets do not contribute
occupancy. Opposite faces of touching solids remain eligible. Classification
precedes tile and height culling. Both navigation documentation passages now
describe this rule. Recovery uses recursive search; pathological nonmanifold
soups may be expensive. Performance optimization remains outside this WP.

Prototype evidence: all 32 active nav tests passed, one evidence test ignored.
All five shared-edge variants pass with freshly rebuilt reversed triangle and
piece order. Independent unquantized column probes at (6.13,6.17) retain [0,3]
for terrain (flat and raised rim) and flush deck, and [-0.5,4] for plinth/block
with either top-quad diagonal, at all three plinth heights. Exposed box tops,
exterior ground and flush deck remain queryable. The baseline boxes without
the attached sheets remain covered by A/B/C/E/F and the plinth regression.
The pinned mesh hash remains 0x996a5f3da94e0176.

AC6 now derives its range from posed bounds: -2.235228405448021 through
7.749145824077439 (stored as f32 in Config). All 33 seam samples and all three
complete cross-seam corridors pass, as does the optional clipped -2..2 case.
The older range-discrepancy discussion below is superseded by the corrected
Context and this bounds-derived result. Final verification follows in the log.

Additional evidence: the attached-sheet matrix now compares each occupied
interval with a separately constructed sheet-free baseline and bakes 5 m tiles,
forcing the box across tile boundaries. All cases pass. A supporting run with
6.4 m tiles passed the interval assertions but failed the interior nearest
assertion for the flat-grid variant, top 1.02, forward order. Its cause has not
been isolated; this remains a query/bake limitation at that configuration.

Round 5 final verification: WPO verify passed and set review. Its reported checks were cargo test -p oxel-nav, make lint, cargo fmt --all --check, and scoped Clippy with warnings denied. Exact make test was then run separately: exit 0, all workspace targets and doctests passed. Navigation finished 32 passed, 0 failed, 1 ignored; both demo resident references and all workspace goldens passed unchanged. R3-F1 and R3-F2 are answered fixed in the ledger. No commits or version changes were made.

Verification: WPO verify passed and set review, running nav tests, make lint, format check and dependent Clippy. Because its printed command list omitted make test, make test was run separately to completion: exit 0, all workspace targets and doctests passed. Navigation: 31 passed, 0 failed, 1 ignored. Both demo resident tests passed unchanged separately and again in the workspace run. R2-F1 has a fixed ledger response for the reproduced regression.

Round 4 prototype: weld exact positions and classify balanced directed-edge components before tile selection. Open quads no longer contribute crossings. Closed boundaries retain crossings outside the height range; conservative rasterization remains clipped. A/B/C/E/F pass in both triangle orders, as do all 29 prior active nav tests and the pinned hash. No version, spec, dependency or reference changes.

Seam evidence: exact supplied quaternion and independent boxes, every touched tile. Transformed bounds are (-4.42945210239451,-0.23522840544802087,-4.549059701443099) to (12.38459502874926,5.749145824077439,4.509450490542189). HEAD heightfield passes the exact -2..2 recipe, but fails the additional -2..8 diagnostic at local x=-2,z=3.7. Revised heightfield passes all 33 seam samples and all three cross-seam routes in both ranges. Thus AC6 before-fix failure is established only for the wider range; the specified clipped case does not reproduce. This discrepancy requires orchestrator assessment before claiming AC6 is met.

Round 5: open boundary edges now propagate through coplanar sheet continuations before balanced boundary classification, and duplicate oriented faces contribute occupancy once. Both R3-F1 inputs pass through the real bake, including reversed triangle order and all three plinth heights. Temporarily disabling the new preprocessing reproduces the prior classifier failure at grid=true top=1.02 reverse=false (0 passed, 1 failed, exit 101). The strengthened seam test passes in both height ranges with complete corridors. Shared-edge arithmetic now evaluates canonical endpoint order, ensuring opposite edge functions on shared diagonals. TileInput documents that hand-built inputs must retain complete shells. Topology remains computed per tile; performance work is outside this WP, and docs mark previous timings historical. No version, dependency, spec or golden-reference changes.

The AC6 range discrepancy above remains for orchestrator assessment; this round does not change its criterion. Final verification results follow in the progress log.
