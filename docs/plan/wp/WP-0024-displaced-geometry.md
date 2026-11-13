---
id: WP-0024
title: Displace near geometry so edges and corners have real shape
milestone: M3
lane: look
status: done
depends_on: [WP-0023]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
Where a wall turns a corner, meets the floor or ends at a doorway, and on rocks and boulders, the outline is the stones' real shape, not a straight line: near surfaces are displaced geometry built from the material's height map, with parallax (WP-0023) for the finer detail.

## Context
- The user wants a wall to "actually have depth and shape". Parallax can't change a silhouette; at 384x216 the outlines of walls, pillars, doorways and rocks are a large part of what reads as shape.
- **Approach:** at model build time (oxel-asset's mesh builder, SPEC 9.5 / 10), faces whose material has a height map and depth are subdivided to a target edge length and moved along their normal by the height, sampled at the vertex's uv. Seams where faces meet (box edges, the floor line) must not crack: displace along averaged normals at shared edges, or fade displacement to the base surface at edges, and test it. Generate LOD levels with coarser subdivision (fewer triangles, smaller amplitude) and let SPEC 7.9's LOD selection switch them; parallax covers the rest. wgpu has no tessellation shaders, and a build-time mesh keeps it deterministic and testable; a GPU compute path can come later if memory demands it.
- Physics colliders stay the base shape (a capsule walking on cobbles should not catch on them); say so in SPEC 5.9.
- Shadows: casters use full detail (SPEC 7.5), so displaced stones cast displaced shadows.
- Triangle budget: SPEC 2 says 100k visible; measure the gallery and the prototype chamber and update the budget if the RTX 4080 easily allows more (it does: report).
- Rocks: SPEC 9.5's generated `Rock` shape gets a material-driven displacement too, or a noise displacement, so boulders aren't smooth blobs.

- **Orchestrator ruling after review 1 (owner's delegation):** an optional per-material displacement scale in the material RON is approved: it defaults to today's behaviour, so existing materials don't change, and it is documented in SPEC 9.3 with its validation. Raising SPEC 2's 100k visible-triangle budget is not approved. Keep displaced geometry within it by limiting displacement to near surfaces and tessellating by distance, and report the visible-triangle count on the demo tour and the barrow-like chamber in the Handoff. If the effect can't read within the budget, show the numbers and the shots, and stop there.

**Re-evaluation note (2026-11-11).** Revise the remaining steps around a measured spatial-culling prototype. The reviews found different defects: R1-F1's contact seams are resolved; R2-F1 is upheld and remains open under AC3. Review 2 measured a 49.10 ms tour mean with a 3.22 ms composite gauge, and the builder's isolated retry was 54.113 ms. Neither establishes the 40 ms budget. The two checked steps hide unfinished performance and silhouette work. A scene-wide triangle cap also coarsens nearby edges while the scene's large bounding sphere keeps whole brush meshes in shadow faces; further blanket cap reductions trade away the Goal without addressing that structure.

- **Prototype first.** Partition the existing scene-brush mesh into spatially bounded render ranges or parts and use conservative per-face/per-cascade culling. Start with the existing caster-part machinery (`shadow::Part`, `Caster::ranges_by`) and measure shadow submissions and tour cost before tuning detail. Prefer retaining the scene's brush model and colliders so this stays within the current owned paths and leaves simulation data unchanged. Do not widen ownership or add a new runtime layer for this experiment.
- **Geometry and shadow contract.** At each built level, the ranges cover every triangle exactly once; each range's bounds contain its final displaced vertices. A shadow face or cascade draws every range whose conservative bounds reach it, including off-camera casters. It uses the displaced geometry at the light/cascade-selected LOD required by SPEC 7.5, independent of the eye's LOD; a flat proxy or camera-based shadow downgrade is not a fix. Retain model-wide adjacency and contact information across render partitions: coincident boundaries and pinned contacts must remain closed at every supported level, including any mixed-level boundaries introduced. Keep the base colliders and exact state dumps unchanged. Test range coverage, bounds, culling and contacts across partitions, using the gallery's touching brushes as well as the existing box tests.
- **Near detail and AC2.** Once shadow amplification is reduced, localize tessellation/LOD as needed so distant brush area does not consume nearby outline detail. Preserve the existing crawl/shimmer thresholds. AC2 still requires material-shaped outlines on the wall corner and doorway as well as the boulder; the present subtle wall sheets are not declared accepted by this re-evaluation. The earlier ruling permits reporting an unreadable effect and stopping for a decision; it does not mark AC2 met or waive AC3's timing requirement. If the spatial prototype still cannot satisfy the look within the unchanged budgets, report that evidence explicitly rather than claim completion.
- **Measurement contract.** Close R2-F1 only with a measured full 720-tick lavapipe tour mean of at most 40 ms at the established settings. Record CPU mean and percentiles, GPU pass times and the composite load gauge; seek a gauge near the documented quiet 2.6 ms. Load-normalized estimates and loaded overruns are diagnostic evidence, not a passing measurement. Retain the per-tick 100,000 visible-triangle check, report maximum visible and submitted shadow triangles, and refresh per-LOD counts and chamber timings on lavapipe and RTX 4080 after their inputs change. Do not raise either budget. Then regenerate affected sheets/goldens, compare dumps, and complete lint, tests and WPO verification.

## Deliverables
- Build-time displacement and LODs; crack-free seams; SPEC 5.9, 7.9, 9.5 updated; before/after sheets of corners, doorways, floor lines and boulders; triangle counts and frame cost.

## Steps
- [x] Subdivide and displace in the mesh builder; seam handling with tests.
- [x] Prototype spatial brush ranges and shadow culling; measure the tour before further detail tuning.
- [x] Preserve crack-free contacts across partitions and LODs; test coverage, bounds and conservative shadow culling.
- [x] Tune near geometry and LODs; demonstrate the wall corner, doorway and boulder outlines within the existing stability and triangle limits.
- [ ] Establish the 40 ms lavapipe tour budget, refresh affected counts/timings and visual evidence, compare dumps, and pass lint, tests and WPO verification.

## Acceptance criteria
1. A unit test builds a displaced box and finds no gaps along its edges (every edge's vertices shared or coincident).
2. Sheets in `docs/look/` show a wall corner, a doorway and a boulder before and after: the outline follows the stones (described in the Handoff).
3. Triangle counts per LOD and frame times (lavapipe, RTX 4080) are in the Handoff; the headless budget holds.
4. Dumps unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
```

## Out of scope
- Terrain displacement (terrain WPs), runtime tessellation.

## Progress log
- 2026-11-10 15:21 [runner] round 1 started for builder code-hard
- 2026-11-10 17:20 [builder agy-gemini-flash-high] Displace near geometry with crack-free seams, LODs and contact sheets
- 2026-11-10 17:23 [runner] recovery report: the session on agy-gemini-flash-high failed (api_error: status ERROR, exit 0: The stream was interrupted. Please continue the task you were working on.); 17 files written, 0 deleted since 15:21; 0 of 4 Verify commands fail
- 2026-11-10 17:37 [builder claude-opus-medium] Reworked displacement into the shared model builder (oxel-asset model.rs emit_all, displace, cut, sink_faces) with seam and LOD tests passing; look tool --displaced half reworked; Handoff, docs, goldens and measurements not yet redone
- 2026-11-10 17:37 [runner] builder session ran on claude-opus-medium after fallbacks (agy-gemini-flash-high: api_error (status ERROR, exit 0: The stream was interrupted. Please continue the task you were working on.))
- 2026-11-10 17:37 [runner] builder session handed off (your context reached 182,622 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 17:37 [runner] round 1 started for builder code-hard
- 2026-11-10 18:03 [builder claude-opus-medium] Merged the look chamber stone boxes into one displaced mesh, closer grazing sheet views, half-edge sampling window; reblessed goldens with dumps unchanged; measured lavapipe and RTX 4080; rewrote SPEC 5.9 7.9 9.5, docs and Handoff; next is verify
- 2026-11-10 18:05 [runner] builder session ran on claude-opus-medium
- 2026-11-10 18:05 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 18:10 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 18:10 [runner] review 1 requested changes: R1-F1
- 2026-11-10 18:10 [runner] round 2 started for builder code-hard
- 2026-11-10 18:10 [runner] continuing builder session a1dad88a-f1d7-4ffa-b166-30b75070250b on claude-opus-medium (104,237 tokens of context)
- 2026-11-10 18:17 [builder claude-opus-medium] Round 2: fixed R1-F1 with contact pinning in model.rs sink_faces plus test touching_displaced_boxes_meet_without_a_slit; F2 help text, F3 braces, F4 SPEC parallax wording; added optional material displace field (format.rs, library.rs, SPEC 9.3) with tests, slate displace 2.5; FrameInfo.triangles and triangle reporting in look and sky times; make golden rerun in progress; next is measurements, docs, Handoff, finding answers, verify
- 2026-11-10 18:36 [builder claude-opus-medium] make golden finished after the handoff: goldens reblessed, only slate.ron among ron files changed so dumps hold, but crates/oxel-tool/tests/crawl.rs demo_scenes_turn_within_the_rotation_targets FAILED at crawl.rs:219 with slate displace 2.5 and contact pinning; next session must inspect that assertion (pixel crawl on turns in gallery or yard) and either tune displace or the crawl or report it
- 2026-11-10 18:36 [runner] builder session ran on claude-opus-medium
- 2026-11-10 18:36 [runner] builder session handed off (your context reached 184,427 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 18:36 [runner] round 2 started for builder code-hard
- 2026-11-10 19:49 [builder claude-opus-medium] Round 2: R1-F1 answered fixed. Crawl test failed at slate displace 2.5 (gallery shimmer 0.210); slate now 0.4, new rock material (displace 2.5) for boulders, tiles and oak displace 0, floor slabs all tiles. Yard headless budget was blown by displaced geometry in shadows: added longest-edge bisection, distance steps for declared levels, cap 8000, shadow triangle counts. Next: rerun crawl test, make golden, sheets, measurements, docs, Handoff, verify
- 2026-11-10 19:50 [runner] builder session ran on claude-opus-medium
- 2026-11-10 19:50 [runner] builder session handed off (your context reached 180,612 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 19:50 [runner] round 2 started for builder code-hard
- 2026-11-11 19:14 [runner] the previous runner stopped mid-build; that round is not counted (1 rounds so far)
- 2026-11-11 19:14 [runner] round 2 started for builder code-hard
- 2026-11-11 19:18 [runner] recovery report: the runner stopped while it was writing; 45 files written, 0 deleted since 19:50; 1 of 4 Verify commands fail
- 2026-11-11 19:19 [builder gpt-sol-high] Recovered tree uses 0.2 m edges and a 4000 triangle cap; release build running; auditing contact tests and regenerating stale evidence next.
- 2026-11-11 19:22 [builder gpt-sol-high] 74 asset tests pass; refreshed and inspected four displacement sheets; added per-tick demo tour triangle budget test; measuring GPU and headless tour before final evidence.
- 2026-11-11 19:26 [builder gpt-sol-high] RTX 4080 chamber 0.82 ms flat and 0.86 displaced; chamber maximum 25084 visible triangles. Loaded lavapipe tour mean 104.005 ms, composite 9.998 ms versus documented quiet 2.6; headless budget not established by this run. Yard profile and full verification next.
- 2026-11-11 19:27 [builder gpt-sol-high] Measurements complete: loaded yard 110.203 ms mean, composite 11.676 ms; evidence now explicitly records over-budget timings. Running tour triangle regression, then make golden and make test.
- 2026-11-11 19:29 [builder gpt-sol-high] Tour triangle regression passed: maximum 29960 visible and 200317 shadow triangles over every tick. Refreshed Handoff with current mesh counts, inspected sheets and measured timing failures. Golden refresh and workspace tests running.
- 2026-11-11 19:47 [builder gpt-sol-high] make golden was terminated with exit 143 after demo tests and renderer unit tests passed; make test did not start. Finishing remaining checks in bounded runs and recording the interruption explicitly.
- 2026-11-11 19:52 [builder gpt-sol-high] Focused scene crawl regression passed: gallery 1.106 percent crawl and 0.137 shimmer; meadow 0.943 and 0.183; zero crawling frames between rebases. Updated stability evidence; full make test still running.
- 2026-11-11 20:10 [builder gpt-sol-high] Fresh make test passed all workspace targets and doc tests, including all crawl and preview checks. make golden interruption remains recorded. Final release build and isolated tour timing retry next, then WPO verify.
- 2026-11-11 20:12 [builder gpt-sol-high] make test and final make build passed. Isolated tour timing retry 54.113 ms mean, p95 66.921, composite 3.754 ms: still exceeds 40 ms. Handoff explicitly preserves unresolved timing and limited wall silhouette evidence per the ruling. Running final WPO gate.
- 2026-11-11 20:15 [runner] builder session ran on gpt-sol-high
- 2026-11-11 20:15 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-11 20:15 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-11 20:21 [runner] reviewer session ran on claude-opus-high
- 2026-11-11 20:21 [runner] review 2 requested changes: R2-F1
- 2026-11-11 20:21 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-11 20:25 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-11 20:25 [runner] re-evaluation decided revise
- 2026-11-11 20:25 [runner] round 3 started for builder code-hard
- 2026-11-11 20:28 [builder gpt-sol-high] Spatial prototype implemented with eight bounded static shadow ranges, independent light-selected LOD and unchanged mesh vertices; check passes. First gallery fixture failed because text-only loading omitted maps; corrected to full asset loading. Measuring tour and testing exact range coverage next.
- 2026-11-11 20:30 [builder gpt-sol-high] Eight-range prototype full 720-tick isolated tour: mean 53.886 ms, p50 53.538, p95 66.136, p99 70.682; GPU shadows 28.324, world 19.898, composite 3.982 ms. It does not pass 40 ms. Gallery range coverage and point-face culling passed; cascade coverage added. Measuring shadow triangle reduction before refinement.
- 2026-11-11 20:32 [builder gpt-sol-high] Partition grid 1/8/16/32/64/128 measured gallery full-detail submissions 24626/19790/17152/14843/13248/12476 over three test lights; ranges 7/45/78/135/241/454. Testing 32 spatial ranges next; retaining exactly eight posed body slices.
- 2026-11-11 20:34 [builder gpt-sol-high] 32-range tour mean 47.882 ms (p50 48.877, p95 58.366, p99 63.791), GPU shadows/world/composite 25.210/18.002/3.340 ms: R2-F1 remains open. Final state dump exactly matches tour-720.ron. All four regenerated chamber sheets byte-match committed evidence; doorway silhouette remains subtle. Chamber RTX flat/displaced 0.82/0.86 ms, lavapipe 14.99/13.55 ms under load. Full workspace make test now running.
- 2026-11-11 20:36 [builder gpt-sol-high] 32-range triangle regression passes with maxima 29960 visible and 181158 shadow triangles. make fmt lint passed. Concurrent lint triggered make sweep and deleted a not-yet-launched test binary: make test exited 2, cargo 101, headless binary missing. Restarting make test serially; no test assertion failed in that interrupted run.
- 2026-11-11 20:42 [builder gpt-sol-high] Serial make test passed all eight demo headless checks, including tour/dressing/village goldens and replay/save/load sky matching; continuing remaining workspace targets. All four displacement sheets inspected: closed contacts, shaped boulder, weak wall and doorway outlines remain.
- 2026-11-11 20:53 [builder gpt-sol-high] Confirmed a displacement texel-frame defect: new triangle-reconstruction regression fails before the fix with 0.024541372 m error. sink_faces retained base-plane texture derivatives after moving vertices. Updating triangle derivatives and geometric normals before amplitude/stability experiments; prior spatial timing evidence remains historical.
- 2026-11-11 20:55 [builder gpt-sol-high] Serial make test completed successfully for the spatial prototype, all workspace targets and docs. New texture-axis regression then reproduced a 2.45 cm mapping error; derivative fix passes it. Contact-test face classification updated for sloped geometric normals and passes. Building the derivative fix for a full valid-range amplitude sweep on lavapipe.
- 2026-11-11 21:02 [builder gpt-sol-high] Completed valid-range amplitude grid with exact texture axes plus coarse geometric normals: shimmer at scales 0/.25/.4/.5/1/1.5/2/2.5 was .131/.153/.159/.163/.171/.172/.173/.172 percent. Testing material base-normal shading with exact geometric derivatives separately, to avoid applying the scanned height slope twice. No amplitude selected yet.
- 2026-11-11 21:08 [builder gpt-sol-high] Base-normal material shading plus exact displaced texture derivatives passes the entire amplitude sweep. At scale 2.5: gallery crawl 1.112 percent, shimmer .150 percent, versus limits 1.6/.16. Selected slate 2.5, within existing 10 cm validation. Added oriented-box static-range culling and a rotated-box/off-camera conservative-culling test, which passes. Next: final visual evidence and tour timings.
- 2026-11-11 21:10 [builder gpt-sol-high] Inspected stronger slate-2.5 corner and doorway sheets: depth is visible, but silhouette sampling remains coarse. The tighter-box gallery test passes every LOD; full-detail test submissions are 13523 triangles across three lights at 32 ranges. Running an isolated box-range tour before localizing tessellation toward outlines.
- 2026-11-11 21:12 [builder gpt-sol-high] Tighter-box full tour before tessellation changes: 47.656 ms mean, p50 48.080, p95 57.719, p99 61.381; GPU shadows/world/composite 25.415/17.598/3.134 ms. Still not passing. Prototyping outline-focused subdivision: model-wide shared-edge metric, fine near original boundaries and coarse inside faces, within unchanged 4000 cap.
- 2026-11-11 21:21 [builder gpt-sol-high] Outline grid completed: scale 1/.1.5/2/2.5 shimmer .155/.157/.160/.162 percent; selected slate 1.5 with margin, no thresholds changed. Added position-only opaque static shadow submission using the existing posed-position pipeline and identical full-detail indices. Image parity/fade-cache integration test passes. Next: final isolated tour timing and refreshed evidence.
- 2026-11-11 21:28 [builder gpt-sol-high] Position-only trial measured 47.377 ms at composite 2.620, but amplitude also differed from the earlier run. Removed the added position-only path/buffer and started the matching 1.5-amplitude full-vertex control; preserving full displaced geometry and bounds throughout. Dump comparison passed exactly.
- 2026-11-11 21:32 [builder gpt-sol-high] Matched 1.5-amplitude full-vertex control is 41.312 ms mean at composite 2.603, confirming the extra position-only path was slower and has been removed. Added opaque alpha-read skipping inside the existing shader. A new all-LOD bounds regression reproduced the real boulder extending 0.022933424 m outside its full-detail culling sphere; renderer bounds now cover all levels without changing simulation metadata.
- 2026-11-11 21:37 [builder gpt-sol-high] Full 720-tick tour PASSES: CPU mean 38.973 ms, p50 37.750, p95 47.808, p99 50.561; GPU shadows/world/composite 20.054/15.198/2.597 ms, matching the quiet 2.6 ms gauge. Final dump matches committed tour-720.ron exactly. Refreshing final visual sheets, GPU timings and triangle maxima, then goldens and complete verification.
- 2026-11-11 21:50 [builder gpt-sol-high] Final selected mesh passes stability: gallery 1.124 percent crawl/.157 shimmer; meadow .948/.191, with zero crawling frames between re-anchors. All four final sheets inspected; close corner and doorway profiles follow relief, floor/lintel contacts closed. Chamber software flat/displaced 8.76/9.69 ms (composite 2.45/2.51), RTX .82/.85 ms. RTX full tour CPU mean 1.662 ms. Refreshing goldens and full checks next.
- 2026-11-11 21:51 [builder gpt-sol-high] Final tour regression maximum is 29312 visible and 175906 submitted shadow triangles; every tick is below 100000. R2-F1 answered fixed using the measured 38.973 ms tour. Beginning make golden for the completed renderer/material inputs; writing final docs and handoff while it runs.
- 2026-11-11 21:59 [builder gpt-sol-high] Owner ruled AC2 met with existing walls, slate .4 and parallax; no silhouette near-field cut. Restoring wall amplitude, original subdivision and wall shading/evidence framing; retaining spatial shadow ranges, conservative bounds and opaque alpha optimization. Prior 38.973 ms measurement is historical until the restored inputs are remeasured. Stopping the now-stale golden refresh before rebuilding.
- 2026-11-11 22:04 [builder gpt-sol-high] PAUSE HANDOFF: code is consistent after the owner ruling. DONE: slate restored to .4, original uniform .2 m/4000-cap subdivision, original wall shading and original look cameras restored; no silhouette near-field cut remains. Owner AC2 ruling is recorded under Handoff. Retained 32 spatial static shadow ranges with conservative oriented boxes, all-LOD renderer bounds, unchanged world indices/base colliders, eight body slices, opaque alpha-read skipping, and fade-cache correctness test. R2-F2 collider bound, F3 boxes_mesh rustdoc link and F4 look output comment fixed. Restored source passes all 74 asset tests and make fmt lint. No workers or test processes remain. HALF DONE: current restored source has not been release-built or remeasured; the 38.973 ms quiet passing tour used superseded 1.5/outline inputs and is historical, so the earlier R2-F1 fixed answer needs replacement with current evidence. Golden refresh was stopped by its own process group with exit 143 after headless checks passed; golden PNGs and docs/look sheets may still reflect the superseded experiment. Performance/stability docs explicitly await refreshed measurements. NEXT: make build; full 720-tick software tour with profile/dump at quiet composite near2.6 and actual mean <=40; fresh per-tick triangle maxima, software/4080 chamber counts/timings, restored sheets and gallery/meadow crawl; replace stale R2 answer and Handoff measurements; make golden then make test serially, compare dumps, finish WPO verify only after all criteria hold. Leave status unchanged. No commits, version bump, branches or workers were created.
- 2026-11-11 22:04 [runner] builder session ran on gpt-sol-high
- 2026-11-11 22:04 [runner] paused at the orchestrator's request after its gpt-sol-high session; round not counted; status in_progress
- 2026-11-12 17:27 [runner] round 3 started for builder code-hard
- 2026-11-12 17:28 [runner] recovery report: the runner stopped while it was writing; 39 files written, 0 deleted since 20:25; 1 of 4 Verify commands fail
- 2026-11-12 17:30 [builder gpt-sol-high] Recovered full request and repaired stale shadow shader fingerprint; focused renderer regression passes. Building restored geometry before current-input measurements.
- 2026-11-12 17:31 [builder gpt-sol-high] Restored release build and shader regression pass. Loaded full tour measured 72.459 ms mean, composite 6.678 ms; final dump matches exactly. Refreshing chamber evidence and checks before quiet timing retry.
- 2026-11-12 17:32 [builder gpt-sol-high] Restored sheets regenerated and inspected: closed contacts, shaped boulder and subtle accepted walls. Triangle regression passes: 29960 visible, 177942 shadow maximum. Chamber RTX flat/displaced .82/.86 ms; loaded software 12.06/12.59. Full golden refresh running.
- 2026-11-12 17:39 [builder gpt-sol-high] Golden refresh passed all eight demo headless checks, including exact replay/save/load, tour, dressing, village and sky. Remaining workspace targets are running; current triangle and chamber evidence is recorded.
- 2026-11-12 17:55 [builder gpt-sol-high] make golden passed all workspace targets, restored sheets inspected, gallery crawl/shimmer 1.106/.137 percent and meadow .944/.185 with zero crawl between rebases. Retrying isolated full tour timing before unblessed make test.
- 2026-11-12 17:56 [builder gpt-sol-high] Golden refresh passed. Second isolated tour remained heavily loaded: mean 78.880 ms, composite 8.119 ms, dump unchanged. Unblessed make test now running; current-input passing timing remains unresolved.
- 2026-11-12 18:00 [builder gpt-sol-high] make test terminated externally with exit 143 during demo headless checks; no assertion failure reported. make golden completed successfully. Current evidence and unresolved loaded tour timings recorded in Handoff; checking session control before restarting.
- 2026-11-12 18:08 [builder gpt-sol-high] Restarted unblessed make test passed all eight demo headless checks after the earlier exit 143; island and remaining workspace targets continue. Current timing requirement remains unresolved under shared-machine load.
- 2026-11-12 18:21 [builder gpt-sol-high] Fresh unblessed make test passed all workspace targets and doc tests. make golden also passed. Final fmt/lint/build running before current-input timing retry; state dumps unchanged and stability thresholds pass.
- 2026-11-12 18:23 [builder gpt-sol-high] Blocked on quiet benchmark window: three restored-input tours measured 72.459/78.880/48.119 ms with composite 6.678/8.119/3.601 ms while other checkouts rendered software jobs. Please coordinate a quiet window; no processes of other sessions were stopped. DONE: stale shader fingerprint fixed, sheets regenerated and inspected, counts/timings/stability refreshed, dumps exact, make golden and fresh make test and final fmt/lint/build pass. HALF DONE: AC3 current quiet <=40 ms measurement and R2-F1 replacement evidence; WPO verify intentionally not invoked. NEXT: quiet tour and chamber timing, further in-scope optimization if quiet tour still fails, then answer finding and verify. No workers, commits or version changes.
- 2026-11-12 18:23 [runner] settled a builder session that outlived its runner (gpt-sol-high): ok
- 2026-11-12 18:23 [runner] the previous runner stopped mid-build; that round is not counted (2 rounds so far)
- 2026-11-12 18:23 [runner] round 3 started for builder code-hard
- 2026-11-12 18:25 [runner] recovery report: the runner stopped while it was writing; 39 files written, 0 deleted since 20:25; 0 of 4 Verify commands fail
- 2026-11-12 18:39 [builder claude-opus-medium] Round 3 resumed: loaded tour 49.6 ms at composite 3.52. Added point-light reach culling of caster ranges (shadow.rs keep_within) and a solid static shadow pipeline (fs_solid, early depth) for ranges without cutout or dither; dump exact, renderer lib tests pass. Body shadows are 79 percent of submitted shadow triangles. Next: classification test, quiet timing, goldens, verify.
- 2026-11-12 19:04 [builder claude-opus-medium] Solid static shadow stage plus reach culling: shadow/composite ratio fell from about 7 to 5.4; loaded tour 47.05 ms at composite 4.02, dump exact; unblessed make test passed all 64 targets. Classification test added; SPEC 7.5 updated. A background script now waits for load under 4 to run the tour and stops at the first run with composite at most 2.9 ms. Next: record the result, Handoff, verify.
- 2026-11-12 19:35 [builder claude-opus-medium] PAUSED. DONE: point-light reach culling of caster ranges and body slices (shadow.rs keep_within and within) and a solid static shadow pipeline using fs_solid for ranges without cutout or dither and without instance fade (Part.solid set in renderer.rs spatial_parts, cleared in GpuMesh caster), each with a unit test; SPEC 7.5 and docs/performance.md updated; displacement.rs prints total shadow triangles (86,983,147, about 79 percent from bodies). Unblessed make test passed all 64 targets, goldens unchanged, dumps exact. Loaded tours: 49.617 ms at composite 3.520 before; 47.054 ms at composite 4.017 after, shadows 25.4 to 21.8 ms. HALF DONE: AC3 and R2-F1 need one quiet full 720-tick tour at composite near 2.6 with a mean of at most 40 ms; chamber software timing still loaded. The coordinator stopped r3_quiet.py with no run. NEXT: in an exclusive render window run make build, then the Try it tour command, record the numbers in docs/performance.md and the Handoff, answer R2-F1 with wpo finding fixed if it passes, then wpo verify. Status unchanged; no workers running, no commits.
- 2026-11-12 19:36 [runner] builder session ran on claude-opus-medium
- 2026-11-12 19:36 [runner] paused at the orchestrator's request after its claude-opus-medium session; round not counted; status in_progress
- 2026-11-13 06:22 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-13 06:22 [runner] autofix: rustfmt fixed 1 file(s): crates/oxel-render/src/shadow.rs
- 2026-11-13 06:22 [runner] check scope: whole workspace: README.md belongs to no package
- 2026-11-13 06:24 [runner] independent review: routes of claude models are left out (the builder's)
- 2026-11-13 06:30 [runner] reviewer session ran on gpt-sol-xhigh
- 2026-11-13 06:30 [runner] verified and review passed; done

## Re-evaluation
### After round 2 (gpt-sol-xhigh, 2026-11-11 20:25)
Revised [WP-0024](/home/grunclepug/code/.worktrees/oxel/t3-e1a4068c-80f347ecfc7aac28/docs/plan/wp/WP-0024-displaced-geometry.md:29) to prototype spatial shadow culling before tuning detail. Preserved the seam fix and every acceptance criterion; R2-F1 remains blocking.

Whitespace checks passed. WPO lint: 0 errors, 5 ownership-overlap warnings. WPO verification failed because R2-F1 remains unanswered.

DECISION: revise

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 18:10)
RULING: no findings were open in the ledger, so there is nothing to rule on.

**What I checked.**
- **Build and tests:** `make build` succeeded. `cargo test -p oxel-asset --lib` gave 66 passed. `make lint` is clean.
- **State dumps:** `git diff --stat 2b23a22 -- '*.ron'` is empty, so the dumps are unchanged (AC4).
- **Try it command:** `target/release/oxel look --displaced --times --out target/review-displaced` exists and runs. It wrote four sheets that `cmp` finds byte-identical to the committed `docs/look/displaced-*.png`.
- **Triangle counts:** they match the Handoff exactly (boulder 648/162/42, gallery 50,776/10,476/120, meadow 38,896/10,240/36, chamber 46,552 against 474).
- **Frame times:** my lavapipe chamber run read 10.64 ms flat and 23.46 ms displaced, against the Handoff's 9.00 and 17.68. That fits a loaded machine; both stay under the 40 ms budget.
- **`--adapter 4080`:** it parses as `AdapterChoice::Named`, a substring match, so that command is valid.
- **Displacement maths:** I found no problems with determinism (BTreeMap/BTreeSet, libm, exact-bit keys with -0 folded into 0). For a single box, the sink is correct along the averaged normal, and the AC1 test is sound.

FINDING R1-F1 BLOCKING crates/oxel-asset/src/model.rs:544 (also `cut_faces` rims at 489–500; the claims at SPEC.md:940 and docs/look.md:294)
  Basis: a defect reproduced on the real code path and real data. I ran `target/release/oxel look --displaced --times --out target/review-displaced`, and its output is byte-identical to the committed `docs/look/displaced-corner.png`. In the displaced (right) half, a thin dark vertical slit shows in the back wall above the doorway's right jamb (about x≈1395, y 0–30 in the sheet). The flat half has nothing there. That is where the lintel box `[1.4,1.1,0.4]` at x −0.2..1.2 touches the wall box `[3.2,3.5,0.4]` at x 1.2..4.4 in `chamber_with`. The WP Context requires: "Seams where faces meet (box edges, the floor line) must not crack". The changed docs also claim "Vertices are shared exactly between faces, so seams can't open" (SPEC 9.5) and "no gap opens under the wall" (docs/look.md:294).
  Problem: rims are only edges with no reverse edge on another displaced face. A box's outer edges always have a reverse on the same box's next face, because every face of a brush or Box part is emitted, the hidden bottom and end faces included. So where two displaced boxes touch without overlapping, nothing is pinned, and each box's edge sinks into its own box, away from the other:
  - **Lintel against jamb:** a lintel vertex at x=1.2 is shared by its front face and its +x face, so it moves −x. A wall vertex is shared by its front face and its −x face, so it moves +x. Their cut midpoints don't coincide (a 1.1 m edge and a 3.5 m edge are halved differently), so a zig-zag slit about 2×sink wide opens. That is about 3 cm with slate, whose mean sink is about 1.6 cm.
  - **Wall on floor:** the wall's foot edge is shared with the wall's own bottom face, so it rises, while the floor under it sinks. That opens a slit under the wall. This is the very case the docs say is pinned.
  - **The demo gallery:** `games/demo/assets/scene/gallery.ron` has the same layout at every inside corner (end walls at x 4..16 touch side walls ending at x=4.0), at the partition's lintel (lines 24–26), and where the floor's edge meets the walls. The shipped demo therefore gets see-through seams and light leaks.
  No test covers two displaced boxes that touch: `displaced_faces_meet_flat_ones_at_the_base_shape` only covers a displaced face meeting a flat one.
  Fix: pin, or fade to the base shape, every displaced vertex that lies on a face of another part (or treat a face that coincides with another part's face as a rim). Add a test with two touching displaced boxes and with a wall on a floor that finds no open edges and no slit. Then correct the SPEC 9.5 and docs/look.md wording.

FINDING R1-F2 NON-BLOCKING crates/oxel-tool/src/look.rs:83-86
  Basis: the help text doesn't match what the code does.
  Problem: the `--displaced` help says it writes "contact sheets in docs/look/". `run_displaced` writes them only to `--out`, and to `--sheets <dir>` when that flag is given. The Try it command (no `--sheets`) leaves `docs/look/` untouched, which is right, but the help misleads.
  Fix: say "and, with `--sheets`, contact sheets there".

FINDING R1-F3 NON-BLOCKING crates/oxel-asset/src/model.rs:920
  Basis: the code baseline: "Don't refactor or reformat unrelated code."
  Problem: `rock_faces` gained an extra `{ … }` block around its unchanged body, which makes a 50-line diff with no change in behaviour.
  Fix: remove the extra braces.

FINDING R1-F4 NON-BLOCKING SPEC.md:940
  Basis: the SPEC wording disagrees with the code and with the WP's own Known limits.
  Problem: SPEC 9.5 says "Parallax (7.6) still runs on displaced faces for the detail finer than the edge". In fact parallax still runs at the material's full depth, so the low-frequency relief is shown twice, as the Handoff admits.
  Fix: either reduce parallax to the residual depth, or have the SPEC say that it runs at full depth.

FINDING R1-F5 NON-BLOCKING crates/oxel-asset/src/mesh.rs:96-104, model.rs:541-547
  Basis: `~/code/rust/CLAUDE.md`: "Avoid `as` casts that can truncate or wrap: use `From`, `TryFrom`, or a checked method."
  Problem: new casts such as `self.size as f32`, `libm::floorf(x) as usize`, `count as f32` and `i as f32`. The comments argue they are safe, but these are plain `as` casts.
  Fix: use `f32::from(u16)` or checked conversions where they are available, or an `#[expect]` with a reason.

ORCHESTRATOR: the slate's measured relief is only about 1.5 cm at vertex scale, and the builder proposes a per-material displacement scale to make wall outlines read. That is a format change, which needs the user's approval if wanted. Raising SPEC 2's 100k visible-triangle budget for the RTX 4080 is likewise left for approval.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-11 20:21)
RULING R1-F1 RESOLVED: Contact pinning now holds touching parts on the base plane. `sink_faces` at `crates/oxel-asset/src/model.rs:615-628` pins every vertex that lies on a face it doesn't own, through `Contact::holds` at `model.rs:425-440`. That covers a lintel's end against a wall, a wall's foot on the floor, and the inside corners and lintel joints in `gallery.ron`, each traced against its brush layout. `touching_displaced_boxes_meet_without_a_slit` (`model.rs:1770`) asserts the mesh is closed and the contact vertices sit exactly on the plane, and it passes (`cargo test -p oxel-asset --lib`: 74 passed). I reran `target/release/oxel look --displaced --times --out target/review2-displaced` after a fresh `make build`. All four sheets are byte-identical to the committed `docs/look/displaced-*.png`. The slit above the doorway's right jamb in `displaced-corner.png` is gone, the floor sheet shows no gap at the wall's foot, and tour goldens `tour-000` and `tour-120` show no light leaks at the lintel or corners. SPEC 9.5 and `docs/look.md` now describe the contact rule accurately.

FINDING R2-F1 BLOCKING docs/plan/wp/WP-0024-displaced-geometry.md (Handoff, "AC3, measured frame cost"); cause in crates/oxel-asset/src/model.rs:30 (`DISPLACE_TRIANGLES`), with brushes drawn whole into every shadow face
  Basis: AC3 says "Triangle counts per LOD and frame times (lavapipe, RTX 4080) are in the Handoff; the headless budget holds." SPEC 2 holds the tour's mean frame on lavapipe to 40 ms. The Handoff itself says "The headless timing budget is not established", and every run it reports is over 40 ms. I reproduced the overrun on the real code path: `target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --profile --out <scratch>`, run on this tree after `make build`.
    - First run, composite gauge 4.10 ms: cpu frame mean 58.65 ms, gpu shadows 31.70, world 21.25.
    - Second run, composite 3.22 ms (median 2.77, close to the quiet 2.6): cpu frame mean 49.10 ms (p95 63.10), gpu shadows 26.79, world 17.68.
    - Master's own record (`git show b86a3cd:docs/performance.md`, "The tour with parallax") at almost the same load (composite 4.01): cpu 42.33, shadows 19.83, world 17.24. That puts the quiet frame at about 29 ms.
  Problem: At equal load the world pass is unchanged (17.24 → 21.25 matches the load factor), but the shadow pass grew about 60% (19.83 → 31.70) and the frame about 16 ms. Near-quiet, the tour runs 49 ms against a 40 ms budget. The cause is the one the Handoff names: each scene's brushes are one model with up to about 4,000 displaced triangles, drawn whole into every cube-shadow face and cascade they reach. The tour peaks at 200,317 shadow triangles. AC3's "the headless budget holds" is therefore not met. The orchestrator's escape clause ("show the numbers and the shots, and stop there") covers the 100k visible-triangle budget, not AC3's timing budget.
  Fix: cut the brushes' shadow cost while keeping SPEC 7.5's full-detail casters. Options:
    - split scene brushes into chunks or parts, so a shadow face draws only the geometry it reaches;
    - lower the displaced-triangle cap for brush models;
    - limit displacement to faces near where play happens.
  Then remeasure the tour on lavapipe with the composite gauge near 2.6 ms and record a mean under 40 ms. While at it, refresh the chamber row in `docs/performance.md`: on a quiet machine I measured 9.99 ms flat and 11.25 ms displaced (composite 2.81/2.87), not the loaded 61.04/55.72 now recorded.

FINDING R2-F2 NON-BLOCKING SPEC.md:315 (the new 5.9 bullet)
  Basis: The changed SPEC text has to match what the code and data do.
  Problem: The bullet says a collider is "at most a few centimetres proud" of the visible geometry. The new `rock` material sinks by depth × displace = 0.04 × 2.5 = 0.10 m. A boulder's hull collider can therefore sit up to 10 cm outside its visible surface, so the player stops visibly short of the rock. The boulder sheet also shows how much the rock shrinks.
  Fix: state the real bound (depth × displace, at most 0.1 m), or lower rock's `displace`.

FINDING R2-F3 NON-BLOCKING crates/oxel-asset/src/mesh.rs:199
  Basis: The documentation has to point at real items.
  Problem: The doc comment links to `crate::model::box_mesh`, which doesn't exist; the function is `boxes_mesh`. rustdoc warns about the broken intra-doc link.
  Fix: link to `crate::model::boxes_mesh`.

FINDING R2-F4 NON-BLOCKING crates/oxel-tool/src/look.rs (the doc comment of `run_displaced`, about line 1926)
  Basis: The comment has to match the code. This is the same drift R1-F2 fixed in the help text.
  Problem: The comment still says the command "writes the comparison contact sheets to docs/look/". It writes them to `--out`, and to `--sheets <dir>` only when that flag is given.
  Fix: make it match the `--displaced` help text.

Nothing found in these areas:
  - Determinism: BTreeMap/BTreeSet throughout, exact-bit keys, midpoints that come out the same whichever face is cut first, and libm.
  - The `displace` validation and its tests.
  - The splitting of declared LOD levels.
  - The triangle counters in `renderer.rs` and `shadow.rs`.
  - The tour's visible-triangle test.
  - The owned paths, and README changes limited to the new flag and field.
  - State dumps: no golden `.ron` changed.
  - The Try it command: it exists, and its output matches the committed sheets.
  - `make lint`: clean.

ORCHESTRATOR: AC2 asks that the sheets show "the outline follows the stones" for a wall corner and a doorway. On the corner and doorway sheets the outline changes by about one canvas pixel; only the boulder visibly follows its stones. The builder blames slate's `displace: 0.4`, which keeps the gallery's rotation shimmer under 0.16%, plus the triangle cap, and cites your ruling. The owner should decide whether AC2 counts as met for walls, or whether wall silhouettes need another approach, such as chunked brushes with a finer near-field cut.

VERDICT: CHANGES_REQUESTED
### Review 3, round 2 (gpt-sol-xhigh for review, 2026-11-13 06:30)
RULING R2-F1 RESOLVED: After `make build`, the current-tree 720-tick lavapipe tour measured **37.017 ms mean**, p50 35.666, p95 45.993, p99 47.906. GPU shadows/world/composite were 17.882/15.383/2.605 ms. This meets the 40 ms requirement at the quiet composite gauge. The final dump matches `tour-720.ron` byte-for-byte. Evidence: `target/review3-tour/profile.txt`.

FINDING R3-F1 NON-BLOCKING crates/oxel-render/src/renderer.rs:1772
  Basis: Cache invalidation concern found by inspection; not reproduced with shipped input.
  Problem: `keep_within` changes a caster’s retained ranges when the light radius changes, but neither the caster signature nor light signature includes that membership. If one range remains on a face while another enters reach, the face can reuse its cached map and omit the newly relevant range’s shadow. The same issue applies to body slices.
  Fix: Include retained range identities in each face’s signature, and test radius expansion across a range boundary.

FINDING R3-F2 NON-BLOCKING crates/oxel-tool/src/look.rs:321
  Basis: The floor sheet’s description at `docs/look.md:294` disagrees with its construction.
  Problem: The displaced chamber reconstructs floor displacement directly from the height map, bypassing tiles’ `displace: 0`. Its floor therefore uses 3 cm displacement despite the caption saying it keeps base geometry.
  Fix: Honor the tile material’s displacement setting, or document the chamber exception accurately.

No further findings in seam handling, partition coverage/bounds, conservative culling, independent shadow LOD selection, material validation, determinism, README scope or unchanged golden dumps. AC2 is satisfied under the recorded owner ruling.

Validation passed: 74 asset tests, the gallery range test, nine shadow unit tests, eight shadow integration tests, and the full-tour triangle guard. Maxima were **29,960 visible** and **175,148 shadow triangles**. All four regenerated software sheets byte-match committed evidence. Chamber medians flat/displaced were 9.00/9.90 ms on lavapipe and 0.82/0.86 ms on RTX 4080. `git diff --check` passed. No source files were edited.

VERDICT: PASS

## Try it
```
make build
# Before/after sheets (flat left, displaced right) and the triangle and time report:
target/release/oxel look --displaced --times --out target/look-displaced
# Look at target/look-displaced/displaced-{corner,doorway,floor,boulder}.png:
# the boulder has an uneven outline, walls retain parallax and subtle
# geometry accepted under AC2, and floor/lintel contacts stay closed.
# The same on the GPU:
target/release/oxel look --displaced --times --adapter 4080 --out target/look-displaced-gpu
# Reproduce the full tour timing and final state dump:
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --profile --dumps 720 --out target/displaced-tour
# Inspect profile.txt: full-tour CPU mean <= 40 ms at a quiet composite gauge
# near 2.6 ms. Compare state-000720.ron with games/demo/tests/golden/tour-720.ron.
# The demo, with displaced stone and parallax-only floors:
target/release/oxel-demo
```

## Handoff
**AC2 — owner ruling, 2026-11-11.** AC2 counts as met for walls as they are. The boulder shows outlines following its stones; at 384x216, walls get depth from parallax. Slate retains `displace: 0.4` for SPEC 8.6 shimmer targets. Do not change wall displacement or add a near-field silhouette cut. The experimental higher amplitude, outline-focused cut, texture-frame/shading changes and closer evidence cameras have been removed to honor this ruling. This supersedes the earlier AC2 re-evaluation requirement.

**Retained implementation.** Build-time displacement/contact pinning, original uniform subdivision and LODs remain. Static shadow meshes have up to 32 spatial ranges with conservative final-vertex box bounds; face/cascade culling retains off-camera casters and independent light-selected detail. Model render bounds cover every built LOD without changing simulation metadata. The existing shadow shader skips unnecessary opaque alpha reads. Body shadows retain eight slices. Coverage, bounds, conservative rotated/off-camera culling and contact tests cover the partitions and levels.

**R2-F2/F3/F4.** SPEC 5.9 states the collider bound as depth times displacement scale, up to 0.1 m for rock. The mesh doc links to `boxes_mesh`. The displaced-look doc comment correctly names `--out` and optional `--sheets`.

**Restored-input evidence (2026-11-12).** Release build passes. The stale shadow shader fingerprint was updated for the retained opaque-alpha optimization, with its reason documented; the focused regression passes. All four restored-camera sheets were regenerated and inspected: floor/lintel contacts stay closed, walls remain subtle as accepted above, and the boulder outline is uneven with hollows in its faces. `make golden` passed every workspace target. No golden state dump changed; both newly measured tours match `tour-720.ron` exactly.

**AC3 counts and chamber costs.** Per-level triangles (full / medium / flat): boulder 180 / 42 / 42, gallery 3,518 / 896 / 120, meadow 3,956 / 884 / 36, village 1,886 / 596 / 132. Column declared levels are 1,636 / 596 / 140 / 252 / 0. Chamber full-detail flat / displaced totals are 474 / 4,288; maximum visible submissions 21,270 / 25,084 and shadow submissions 10,980 / 19,384. The per-tick full-tour regression passes with maxima 29,960 visible and 177,942 submitted shadow triangles. Chamber GPU medians flat / displaced: loaded lavapipe 12.06 / 12.59 ms (composite 3.89 / 3.91), RTX 4080 0.82 / 0.86 ms (composite 0.35 / 0.35).

**AC3 timing remains unresolved.** First restored-input full 720-tick tour: CPU mean 72.459 ms, p50 72.720, p95 91.842, p99 97.856; GPU shadows/world/composite 36.948 / 26.023 / 6.678 ms. Retry after the golden refresh with no concurrent work in this checkout: CPU mean 78.880 ms, p50 60.989, p95 257.400, p99 334.671; GPU shadows/world/composite 35.429 / 32.632 / 8.119 ms. Other software-rendering jobs were active on the shared machine. Neither run passes 40 ms or approaches the quiet 2.6 ms gauge. The earlier 38.973 ms passing measurement and R2-F1 fixed answer used superseded geometry and must not be used to close the current finding.

**Third timing attempt and external blocker.** After all checks completed, a third isolated full tour measured CPU mean 48.119 ms, p50 47.105, p95 58.685, p99 75.261; GPU shadows/world/composite 24.285 / 18.607 / 3.601 ms. Its final dump also matches exactly. Concurrent software-rendering jobs in other checkouts remained active, including a 22,000-tick run. Three current-input attempts have not established the required quiet measurement. A quiet benchmark window is needed; other sessions must be coordinated by the orchestrator. These measurements do not prove the quiet run will pass. If a quiet run still exceeds 40 ms, in-scope performance work remains. R2-F1 is unresolved; do not use its historical fixed answer as current evidence.

**Round 3 shadow-pass work (2026-11-12, claude-opus-medium).** Two changes, both SPEC 7.5 (text updated):
- **Reach culling.** A point light drops caster ranges and body slices whose bounds lie wholly beyond its radius (`Caster::keep_within`, `Part::within` in `crates/oxel-render/src/shadow.rs`, applied in `renderer.rs` where point-light casters are built). Tested by `parts_beyond_the_light_reach_are_dropped_and_nearer_ones_kept`.
- **Solid ranges.** A static range with no cutout or dithered texel, of an instance that isn't fading, draws with a second static shadow pipeline using `fs_solid`, so llvmpipe tests depth before shading. `Part.solid` is computed in `spatial_parts` and cleared for fading instances in `GpuMesh::caster`. Cube faces and cascades draw solid ranges first. Tested by `shadow_ranges_are_solid_only_without_cutouts_or_fades`. The shader file is unchanged.

The output is identical: an unblessed `make test` passed all 64 test targets with exit 0, goldens unchanged.

`games/demo/tests/displacement.rs` now also prints total shadow triangles: 86,983,147 over the tour, with maxima 29,960 visible and 175,148 shadow. Instrumenting showed 18.3M of those are static and about 68.7M are posed bodies. A 64-range trial cut only 3.5% and was reverted to 32.

**Current loaded tour timings (CPU mean / p95; GPU shadows / world / composite, ms).**
- Before the changes: 49.617 / 66.069; 25.392 / 18.897 / 3.520.
- Reach culling only: 45.469 / 61.131; 22.711 / 17.960 / 3.277.
- Both changes: 47.054 / 59.553; 21.762 / 19.529 / 4.017.

Two later runs were heavily loaded and are not evidence: 105.9 ms at composite 12.27 ms, and 94.2 ms at 12.12 ms. Every final dump matches `tour-720.ron` exactly.

**AC3 / R2-F1 still open.** It needs one quiet full-tour measurement (composite near 2.6 ms) with a mean of at most 40 ms. The coordinator stopped the load-gated timing script `.orchestration/tasks/r3_quiet.py`, which produced no run because load never fell below 4, and will reserve an exclusive render window. The chamber software timings in `docs/performance.md` are still the loaded 12.06 / 12.59 ms. `make fmt lint` was not rerun after these edits; verify runs it.

**Stability and final checks.** Gallery crawl/shimmer 1.106% / 0.137%, meadow 0.944% / 0.185%; zero crawling frames between rebases in both scenes. Existing thresholds pass unchanged. `make golden` passed. The first unblessed `make test` was terminated with exit 143 during headless tests without an assertion failure; a fresh serial `make test` then passed every workspace target and doc test. Final `make fmt lint build` and `git diff --check` passed. WPO verification was not invoked because AC3 remains unmet; the last step remains unchecked. No test processes from this session remain. Next: arrange a quiet window, rerun the exact tour command above, refresh the chamber software timing if quiet conditions become available, answer R2-F1 with current passing evidence only, then run WPO verify. Versioning, commit and review remain with the orchestrator.
