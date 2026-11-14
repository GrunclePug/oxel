---
id: WP-0080
title: Key shadow faces by their retained ranges and account for the shadow triangle total
milestone: M3
lane: look
status: done
depends_on: [WP-0024]
builder: code
reviewer: review
owns: [crates/oxel-asset/src/library.rs, crates/oxel-asset/src/model.rs, crates/oxel-render/src/shadow.rs, crates/oxel-render/src/renderer.rs, crates/oxel-render/tests/**, crates/oxel-tool/src/look.rs, games/demo/tests/**, docs/**]
delegate: none
mode: single
skills: []
---

## Goal
A point light's cached shadow face is redrawn whenever the set of geometry ranges it keeps changes, the displaced-floor contact sheet matches its caption, and the change in the tour's shadow triangle total after WP-0024 merged with master is accounted for.

## Context
- Follows WP-0024 (displaced near geometry), whose review 3 passed with two non-blocking findings, and the review of its merge with master (commit 531afd3), which left one question. Read WP-0024's merged code, Handoff and Review 3 first.
- **R3-F1, stale shadow faces (`crates/oxel-render/src/renderer.rs:1772`, `shadow.rs:861`).** `keep_within` changes which spatial ranges of a caster a face keeps when the light's radius changes, but neither the caster signature nor the light signature includes that membership. If one range stays on a face while another comes into reach, the face can reuse its cached map and miss the new range's shadow. Body slices have the same issue. Include the retained range identities in each face's signature, and test a radius growing across a range boundary.
- **R3-F2, floor sheet caption (`crates/oxel-tool/src/look.rs:321`, `docs/look.md:294`).** The displaced chamber rebuilds floor displacement straight from the height map, bypassing tiles' `displace: 0`, so its floor has 3 cm displacement while the caption says it keeps base geometry. Honour the tile material's displacement setting, or describe the chamber's exception accurately; say which in the Handoff.
- **Merge question, the shadow triangle total.** WP-0024's Handoff recorded 86,983,147 shadow triangles in all over the tour (maxima 29,960 visible, 175,148 shadow); after the merge with master the displacement test reports 86,850,311, with both maxima unchanged. That is 132,836 fewer (0.153%). The merge reviewer ruled out the new per-instance counting (this tour has no streamed foliage and its casters are single-instance) and found no lost or duplicated draw, but nothing explains it. Find the first tick where the per-tick totals differ between WP-0024's parent tree (`d8d0151`) and the merge, and name the change on master that causes it (for example LOD selection, culling or cascade changes in master's 94 commits); if it is a lost draw, fix it.
- **From the review of WP-0024's base-shape navigation fix (bd8bd5d), both non-blocking.** (a) `crates/oxel-asset/src/library.rs` (around 1700): `build_base` rebuilds and triangulates every model at load, then discards the result for models whose level 0 isn't displaced; reuse the first build's displacement flag so only displaced models pay for it. (b) `games/demo/tests/headless.rs:57`: the hostile and ranged dump checks compare a run against its own save continuation, so after re-blessing their goldens they can't show the hostiles still move exactly as on master. Pin the hostiles' positions at a few ticks, like the residents' `recorded_resident_positions`.

**Re-evaluation note (2026-11-13).** The ownership block is real: `build_model` in `model.rs` computes the level-0 `displaced` flag, returns only the LOD meshes, and discards the flag; `library.rs::build_one` then calls `build_base` unconditionally. Reusing that first flag requires changing `model.rs`, so it is now included in `owns`. All other WPs whose paths cover that file are done. Keep this change limited to the load optimization and its tests; do not duplicate displacement detection in `library.rs` to work around the former boundary.

Preserve the existing retained-range signatures, radius regressions, documented floor-chamber exception and hostile position pins. The interrupted session is not an implementation failure. The continuation reports focused checks and byte-identical sheets, but there is no verification log and the historical triangle comparison has not been attempted. Resume at the smaller steps below; neither escalation nor a user decision is needed to resolve the scope omission. Every acceptance criterion remains required.

## Deliverables
- Face signatures that include retained ranges, with a test; the floor sheet and its caption consistent; a written account of the triangle-total change (and a fix if it reveals a lost draw).

## Steps
- [x] Reproduce R3-F1 with a radius change across a range boundary; fix the signature.
- [x] Floor sheet versus caption.
- [x] Collect per-tick shadow triangle totals from the exact `d8d0151` and `531afd3` trees, using the same tour script, seed, software adapter and persistent-renderer loop through ticks 0 to 720 inclusive as `games/demo/tests/displacement.rs`. Record both totals and the first differing tick with its two counts; do not substitute the later working tree for either historical baseline.
- [x] At the first divergence, compare point-light versus cascade submissions, static versus body casters, selected LODs, retained ranges and cache redraws as needed. Identify the causal change on master with a controlled comparison and account for the full 132,836-triangle delta. Fix and test any lost draw; write the commit, first tick, counts and explanation in the Handoff.
- [x] Reuse the first model build's displacement flag so asset loading calls `build_base` only for a displaced level 0. Add focused coverage for displaced and undisplaced models, including `displace: 0`, while preserving base navigation geometry.
- [x] Verify the existing hostile position pins against the unchanged master baseline and rerun them after the asset-load optimization; format the new test with the project formatter.
- [x] Complete the Verify commands and WPO verification, preserving tour goldens and dumps unless a demonstrated fix changes them. Reuse the existing sheet evidence unless its inputs change; document every intentional output change.

## Acceptance criteria
1. A test grows a point light's radius so a second range of a caster comes into reach while the first stays; the face is redrawn and the new range's shadow appears (fails before the fix).
2. The displaced floor contact sheet and `docs/look.md` agree, and the regenerated software sheets byte-match the committed evidence where nothing was meant to change.
3. `build_base` runs only for models with a displaced level 0, and the hostile encounter's positions are pinned at a few ticks (tests).
4. The Handoff names the first differing tick and the cause of the 132,836-triangle difference, with numbers; any lost draw is fixed and tested.
5. Tour goldens and dumps are unchanged unless the fix changes them, each change named. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-demo --test displacement
make lint
make test
```

## Out of scope
- New displacement or shadow features; performance work beyond what a fix needs.

## Progress log
- 2026-11-13 19:16 [runner] round 1 started for builder code
- 2026-11-13 19:18 [builder gpt-sol-medium] Added retained face range signatures for static and skinned casters, unit radius boundary regression and fresh-renderer comparison; documented existing chamber floor exception. Focused test compiling; triangle history and hostile pins remain.
- 2026-11-13 19:18 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:18 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 19:18 [runner] round 1 started for builder code
- 2026-11-13 19:19 [builder gpt-sol-medium] Radius boundary unit regression passed for static boxes and body spheres. Rendered cache comparison is compiling. Base-build flag is private in model.rs outside owns; investigating an implementation within library.rs before requesting any ownership change.
- 2026-11-13 19:20 [builder gpt-sol-medium] Scope extension needed: add crates/oxel-asset/src/model.rs to owns so build_model can expose its existing displaced flag to build_one without rebuilding. Current public result contains only LodMesh values and discards the flag. Continuing independent regression work.
- 2026-11-13 19:20 [builder gpt-sol-medium] Retained-range unit and software-renderer radius expansion regressions both pass. Recorded unchanged hostile positions at ticks 100 180 400 600 and added exact assertions. Release build started to regenerate displaced sheets. Historical per-tick comparison remains undone.
- 2026-11-13 19:21 [builder gpt-sol-medium] Release make build passed. Regenerated all four displaced contact sheets on llvmpipe; SHA-256 matches each committed PNG exactly. Exact hostile position regression passed. Asset optimization requires model.rs ownership extension; triangle history remains outstanding.
- 2026-11-13 19:21 [builder gpt-sol-medium] Blocked on writable scope: criterion 3 explicitly requires reusing the first build displacement flag, but model.rs owns that local flag and is outside this session contract. Please add crates/oxel-asset/src/model.rs to WP owns and writable repository paths. Handoff records passing focused tests and sheet evidence plus unfinished historical triangle comparison. No verify pass claimed.
- 2026-11-13 19:22 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:22 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-13 19:22 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-13 19:24 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 19:24 [runner] re-evaluation decided revise
- 2026-11-13 19:24 [runner] round 2 started for builder code
- 2026-11-13 19:26 [builder gpt-sol-medium] Read WP-0024 Review 3 and Handoff. Added internal model build result preserving displacement flag and conditional base build. Focused base geometry and hostile pin tests compiling. Requested historical source export permission for exact baseline comparisons; no cause claimed.
- 2026-11-13 19:26 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:26 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 19:26 [runner] round 2 started for builder code
- 2026-11-13 19:26 [builder gpt-sol-medium] Focused base geometry and hostile position tests passed. Added material displacement zero coverage. Historical baseline script prepared under ignored orchestration tasks; concrete execution approval WP-0080-A2 pending. Full acceptance remains incomplete.
- 2026-11-13 19:27 [builder gpt-sol-medium] First-build displacement flag reuse is implemented; focused base-shape test passed. Historical comparison script revised per A2 denial and resubmitted as A4. Parent predates hostile module so hostile pins run on merge baseline only.
- 2026-11-13 19:28 [builder gpt-sol-medium] Approved A4 historical measurement is running with capped resources and shared target. Focused base geometry, material displacement setting and post-optimization hostile position tests pass. Historical results and full verification remain pending.
- 2026-11-13 19:28 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:28 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 19:28 [runner] round 2 started for builder code
- 2026-11-13 19:29 [builder gpt-sol-medium] Resumed exact historical comparison already running from A4; reviewed WP-0024 Review 3 and Handoff, preserved implementation and evidence. Historical parent build completed and tour measurement is active. No triangle cause claimed.
- 2026-11-13 19:29 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:29 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 19:29 [runner] round 2 started for builder code
- 2026-11-13 19:30 [builder gpt-sol-medium] Hostile position pins passed after optimization (1 test). Corrected asset filter: base_level_is_the_undisplaced_shape passed (1 test), covering first-build displacement flag and base geometry. Historical baseline tour remains active; renderer history inspection found ordinary instance LOD tracking preserved and no causal change established yet.
- 2026-11-13 19:31 [builder gpt-sol-medium] Resumed historical measurement without restarting it; parent tour was progressing through tick 385. Two focused asset base-shape tests passed. Hostile pin regression compiling. Reviewed exact renderer historical diff; cause and first differing tick remain unproven. Waiting for existing measurement and test completion.
- 2026-11-13 19:31 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:31 [runner] builder did not reach review (status in_progress)
- 2026-11-13 19:31 [runner] round 3 started for builder code
- 2026-11-13 19:32 [builder gpt-sol-medium] Exact d8d0151 tour completed: 86850311 total, maxima 29960 visible and 175148 shadow, contradicting the old 86983147 handoff. Exact merge measurement continues. Base-shape focused regression passed; no divergence cause claimed.
- 2026-11-13 19:34 [builder gpt-sol-medium] Exact historical runs have identical 721 per-tick counts and total 86850311: no first divergence exists. Reported 86983147 is not reproducible on d8d0151. Both displacement tests pass; merge hostile pins fail before base-navigation fix as expected. Compact evidence saved and raw logs removed.
- 2026-11-13 19:34 [builder gpt-sol-medium] Historical tours match all 721 ticks and total 86850311; old handoff delta is not reproducible. Recorded CSV and raw logs. Hostile pins pass unchanged HEAD and optimized sources; older merge predates base navigation fix and fails pins as documented. Focused asset and radius regressions pass. Running verification.
- 2026-11-13 19:34 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:34 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 19:34 [runner] round 3 started for builder code
- 2026-11-13 19:34 [builder gpt-sol-medium] Exact historical comparison and corrected baseline evidence recorded in Handoff. No causal commit or differing tick exists. Focused tests pass, outputs preserved. Starting full verification.
- 2026-11-13 19:35 [builder gpt-sol-medium] Historical exact-tree comparison resolves the assumed divergence: all 721 counts match, total 86850311 each; compact evidence and limitations are recorded in Handoff. WPO verification is running.
- 2026-11-13 19:35 [builder gpt-sol-medium] First-build displacement flag is reused and focused displaced, flat and displace-zero coverage passed in the preceding continuation; base navigation geometry is preserved.
- 2026-11-13 19:35 [builder gpt-sol-medium] Hostile position pins passed on unchanged current HEAD and optimized asset sources; verifier applies project formatting. Full verification remains active.
- 2026-11-13 19:36 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:36 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 19:36 [runner] round 3 started for builder code
- 2026-11-13 19:36 [builder gpt-sol-medium] Resumed final verification; found three earlier verification processes still running this checkout displacement test. Preserving their work and checking verification records before starting another run.
- 2026-11-13 19:37 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:37 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 19:37 [runner] round 3 started for builder code
- 2026-11-13 19:38 [builder gpt-sol-medium] Resumed final gate with all implementation and historical evidence preserved; invoking required WPO verification for this session.
- 2026-11-13 19:39 [builder gpt-sol-medium] Verification exposed obsolete radius flicker assertion: 6 to 5.5 drops floor ranges and correctly redraws. Updated cache stability fixture to radii 20 and 20.5 covering all floor ranges; boundary regression remains.
- 2026-11-13 19:39 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 19:39 [runner] builder did not reach review (status in_progress)
- 2026-11-13 19:39 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-13 19:39 [builder gpt-sol-medium] Stopped repository edits after confirming concurrent verification sessions f009c4d0eb74242077b920db36fb1c14 and 0bead0123e3d4e6148c5a85044fcb786 in this same checkout. Coordinator informed. Existing static radius assertion has already been corrected by another session. This session does not claim verify success.
- 2026-11-13 19:39 [builder gpt-sol-medium] Reported verify failure was the older radius flicker assertion. Current fixture holds all floor ranges at radii 20 and 20.5; focused static cache test passes (1 test). Rerunning full verification on current tree.
- 2026-11-13 19:40 [builder gpt-sol-medium] Verification exited 143 while waiting for a build slot; no checks ran in that attempt. Restarting the required verification gate.
- 2026-11-13 19:40 [builder gpt-sol-medium] Exit 143 received for this session verifier. Confirmed another continuation 0bead0123e3d4e6148c5a85044fcb786 is already rerunning verification after correcting the radius fixture. No duplicate gate or repository edits started; leaving completion to the active verifier.
- 2026-11-13 19:41 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 19:41 [runner] re-evaluation decided continue
- 2026-11-13 19:41 [runner] round 4 started for builder code
- 2026-11-13 19:42 [builder gpt-sol-medium] Confirmed remaining make test process belongs to WP-0062 in a different checkout. No verifier remains in this checkout; starting the single required gate with existing implementation and evidence preserved.
- 2026-11-13 19:48 [builder gpt-sol-medium] WPO verify passed and set review: renderer tests, displacement, lint, formatting and clippy passed. Gate output did not list make test; running the explicit required workspace test command to confirm acceptance criterion 5.
- 2026-11-13 20:13 [builder gpt-sol-medium] Explicit make test passed with exit 0: all workspace targets and doc tests, unchanged goldens and dumps. Final evidence recorded; rerunning WPO gate for the completed handoff.
- 2026-11-13 20:21 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:21 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 20:21 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 20:25 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 20:25 [runner] review 1 requested changes: R1-F1
- 2026-11-13 20:25 [runner] round 5 started for builder code
- 2026-11-13 20:27 [builder gpt-sol-medium] R1-F1 image mutation test fails before fix and passes after fix. Removed face signature allocation, corrected cache comment and historical provenance. Running single WPO verification.
- 2026-11-13 20:28 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:28 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 20:28 [runner] round 5 started for builder code
- 2026-11-13 20:29 [builder gpt-sol-medium] Resumed review fixes; confirmed verifier PID 3026741 session 51009dadc10590f6674a4f41aa32c9aa is active in this checkout. Preserving single verifier and awaiting its result; no duplicate launched.
- 2026-11-13 20:30 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:30 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 20:30 [runner] round 5 started for builder code
- 2026-11-13 20:30 [builder gpt-sol-medium] Read complete continuation request. Existing verifier PID 3026741 remains active on renderer tests in this checkout; preserved single verifier and all implementation and evidence. No duplicate launched; verification completion remains pending.
- 2026-11-13 20:31 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:31 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 20:31 [runner] round 5 started for builder code
- 2026-11-13 20:31 [builder gpt-sol-medium] Read complete continuation context and confirmed existing verifier PID 3026741 remains active. Preserved single verification run and all review fixes; awaiting completion without duplicate verification.
- 2026-11-13 20:32 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:32 [runner] builder did not reach review (status in_progress)
- 2026-11-13 20:32 [runner] re-evaluating: 2 rounds failed since the last re-evaluation
- 2026-11-13 20:34 [evaluator gpt-sol-xhigh] Re-evaluation inspected WP-0080 diff, R1-F1 fixed answer, historical evidence and session verification log. Receiver fixture and reported negative-control image failure address R1-F1; latest renderer run exits 0 including all nine shadow tests. Existing verifier PID 3026741 was active; no duplicate verification or code edits started. Remaining work is post-review verification completion and review handoff; continue is supported.
- 2026-11-13 20:34 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-13 20:34 [runner] re-evaluation decided continue
- 2026-11-13 20:34 [runner] round 6 started for builder code
- 2026-11-13 20:35 [builder gpt-sol-medium] Read complete round 6 context; existing verifier has advanced from renderer tests to make lint. Preserving the single gate and awaiting post-fix workspace tests.
- 2026-11-13 20:35 [builder gpt-sol-medium] Review continuation verification passed with exit 0 and status set to review. Renderer tests, displacement tour, lint, formatting and workspace clippy passed. R1-F1 answered with failing old-signature image mutation and passing fixed regression. Prior full make test evidence remains in Handoff.
- 2026-11-13 20:35 [builder gpt-sol-medium] Post-review single WPO verifier completed and set review; renderer, displacement, lint, formatting and clippy pass. Starting required post-fix make test because gate log omits it.
- 2026-11-13 20:36 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 20:36 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 20:36 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 20:39 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 20:39 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-13 19:24)
Revised WP-0080 to add the missing `model.rs` ownership and break the remaining investigation into concrete steps. No active ownership conflicts exist. All acceptance criteria remain unchanged.

`git diff --check` passed. Implementation and full verification remain with the next builder.

DECISION: revise
### After round 3 (gpt-sol-xhigh, 2026-11-13 19:41)
The work is converging. The scope issue is resolved, and the obsolete radius-cache assertion has been corrected. Logs show displacement, lint and formatting passes; full verification remains incomplete. A later run could not launch a compiled test binary amid overlapping verifiers and a build sweep.

The next builder should:

- Coordinate one verifier in this checkout and await its completion without starting duplicates.
- Complete the Verify commands, `make test`, and WPO gate before setting `status: review`.
- Preserve existing sheets, goldens, dumps and historical evidence. Both exact historical trees recorded 86,850,311 triangles with all 721 ticks matching; no differing tick or causal merge commit was demonstrated.

No escalation or WP revision is needed. `git diff --check` passed.

DECISION: continue
### After round 5 (gpt-sol-xhigh, 2026-11-13 20:34)
RULING R1-F1 RESOLVED: the fixture now includes a receiver behind the new blocker. The builder records an image assertion failure with the old signatures and a pass with the fix. The latest renderer run passes all nine shadow tests.

The remaining issue is verification completion. Continue with the existing single verifier, complete post-fix `make test`, update the Handoff to distinguish earlier passes, and reach `review`. Preserve existing evidence and goldens; no scope change or escalation is needed. `git diff --check` passes.

DECISION: continue

## Review
### Review 1, round 4 (claude-opus-high for review, 2026-11-13 20:25)
The ledger has no open findings, so there is nothing to rule on.

FINDING R1-F1 BLOCKING crates/oxel-render/tests/shadows.rs:270
  Basis: AC1, "A test grows a point light's radius so a second range of a caster comes into reach while the first stays; the face is redrawn and the new range's shadow appears (fails before the fix)." This was reproduced on the real code path. In a scratch copy outside the repository I put back the pre-fix signature: `sig.add(c.signature)` in place of `sig.add(c.face_signature(f))` at shadow.rs:873 and 878. I also replaced line 530's `assert!(... .shadow_faces > 0)` with a print. Then I ran `cargo test -p oxel-render --test shadows expanded_radius -- --nocapture`. Output: `PREFIX shadow_faces after growth: 0`, then `test expanded_radius_redraws_retained_ranges_like_a_fresh_renderer ... ok`. The stale cached face, which never drew the far range, gives a canvas byte-identical to the fresh renderer's.
  Problem: Only the redraw-count assertion fails before the fix. The image check, which is meant to show that "the new range's shadow appears", passes on the old code too. The range that comes into reach is the far plate at z≈8, and it is the farthest geometry from the light. It has nothing to shadow: nothing lies behind it, and its rear and side faces face away from the light. So having it in the shadow map or not changes no pixel. The test proves the face redraws, but not that a missing shadow appears.
  Fix: Put a receiver beyond the far range, inside the grown radius but outside the first one: for example a wall at z≈10, or a second instance. The far range's shadow then lands on it. Also check the canvas in a way that fails when the stale map is used, for example a shadowed pixel being darker, or the cached image differing from a capture before the growth. Confirm the image check fails on the pre-fix signature with the redraw assertion removed.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/shadow.rs:224
  Basis: Efficiency on a per-frame path. `face_signature` builds a `Vec` through `ranges(face)` for every caster of every face of every shadowed light on every frame. Before, only drawn faces called `ranges_by`. This costs allocations each frame even when every face is cached.
  Problem: It allocates up to 4 lights × 6 faces × N casters vectors per frame just to compute a hash.
  Fix: Fold each touching part's `first_index` and `index_count` (where `index_count > 0`) straight into the `Signature`, with no `Vec`. Parts are disjoint ranges, so this identifies the retained set just as well.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:1557
  Basis: The comment no longer matches the behaviour, and it is in a file this WP owns.
  Problem: "a flickering radius mustn't redraw shadows every tick" is now only partly true. A radius that crosses a part boundary changes the retained ranges, and the faces redraw. That is correct, and the updated `static_scenes_keep_their_shadows_between_ticks` relies on it (6 → 5.5 now redraws). The demo's lamps keep a constant radius (games/demo/src/lib.rs:1205), so nothing regresses in practice.
  Fix: Reword it: radius changes redraw only when they change which ranges a face keeps.

FINDING R1-F4 NON-BLOCKING docs/plan/wp/WP-0080-displacement-follow-ups.md (Handoff, historical comparison)
  Basis: AC4 asks for "the cause of the 132,836-triangle difference, with numbers".
  Problem: The Handoff says the old figure's inputs are unavailable and calls attributing it "speculation". But git shows where it came from. In `d8d0151`, docs/plan/wp/WP-0024-displaced-geometry.md:146 logs 86,983,147 in a PAUSED progress entry dated 2026-11-12 19:35, on an uncommitted state. That WP's Handoff (line 311) mentions a 64-range trial that was reverted to 32. WP-0024 was squashed into `d8d0151` at 2026-11-13 06:30, and the exact `d8d0151` and `531afd3` measurements match tick for tick. So the delta came from WP-0024's own changes after that log entry, not from master. I accept the conclusion; the Handoff just leaves out evidence that is available.
  Fix: Cite the 19:35 log entry and the squash, and say the delta lies inside WP-0024's uncommitted history before `d8d0151`.

FINDING R1-F5 NON-BLOCKING crates/oxel-asset/src/library.rs:2495
  Basis: Test placement and coverage.
  Problem: The `displace: 0` flag check sits inside `bad_map_sets_name_the_file_and_field`, a test about map errors. AC3's "`build_base` runs only for displaced level 0" is shown only by the returned flag, not through `build_one` or `ModelAsset.base`. I checked the equivalence by reading the code. `emit_all`'s `any` flag (model.rs:367–413) does not depend on `detail`. So `build_base` already returned `None` exactly when the new flag is false, and behaviour is unchanged.
  Fix: Optionally move it into its own test that builds an `AssetSet` and asserts `base.is_some()` for a displaced model and `is_none()` for both a flat model and one with `displace: 0`.

Areas where I found nothing:
- **Signature fix:** It is correct for both static ranges and body slices. Parts are disjoint index ranges, so joined ranges identify the retained set. Neither the light signature (renderer.rs:1555–1561) nor the caster signature contains the radius, so before the fix the face signature could not change when the radius grew.
- **AC2:** The look.rs comment and docs/look.md match the code. The comparison chamber uses `Displacement::from_maps` and ignores `displace`, and tiles.ron has `depth: 0.03` with `displace: 0.0`. I did not regenerate the sheets myself; I relied on the builder's SHA-256 match.
- **Hostile pins:** The test is deterministic (seeded runner, fixed ticks) and uses an existing script, `scripts/hostiles.input.ron`.
- **Try it:** The commands, the test names and the `--adapter`, `--displaced` and `--out` flags all exist.
- **Repository files:** README.md and Cargo.lock are untouched. Nothing mentions agents or AI. There are no determinism problems: no new hash maps, clock reads or float transcendentals.

All my scratch files are deleted, and `git status` shows the repository as the builder left it.

VERDICT: CHANGES_REQUESTED
### Review 2, round 6 (claude-opus-high for review, 2026-11-13 20:39)
RULING R1-F1 RESOLVED: I checked the fix on the real code path. I copied the tree to the scratchpad, put `sig.add(c.signature)` back at both `face_signature(f)` call sites in shadow.rs, and turned the `shadow_faces > 0` assertion into a print. `cargo test -p oxel-render --test shadows expanded_radius -- --nocapture` then failed with `expanded shadow must match a fresh map` (1 failed). The unchanged tree passes the same test (1 passed). The new fixture works because the wall at z=10 is lit only at the grown radius, and the offset far plate at (2, 0, 8) casts onto it. So the image check now catches the missing shadow without the redraw count. I deleted the scratch copy and its target directory afterwards.

FINDING R2-F1 NON-BLOCKING docs/plan/wp/WP-0080-displacement-follow-ups.md (Handoff, "Round 6 verification update")
  Basis: the Handoff is the record a merge relies on, and AC5 asks that "`make lint` and `make test` pass".
  Problem: The first Handoff paragraph says a post-fix `make test` "is running (exec session 80175), and its completion remains to be recorded". The "Final verification" paragraph below it describes the earlier `make test` run, which came before the R1-F1/R1-F2 changes. As written, the Handoff never records a `make test` pass on the final tree. The runner reports that the Verify block, which includes `make test`, passed on this tree. That covers AC5, but the text contradicts it.
  Fix: Replace the "is running" sentence with the result of the post-fix run, or say that the runner's verify covers it.

FINDING R2-F2 NON-BLOCKING docs/wp80-history.txt:1
  Basis: Placement. It is a one-off measurement record for one WP, but it sits at the top of `docs/` next to the user-facing docs (look.md, stability.md).
  Problem: It will stay in the repository's docs as a loose evidence file with no context except the WP Handoff that links to it.
  Fix: Optionally move it under `docs/plan/wp/` (for example `WP-0080-history.txt`) or fold its three lines into the Handoff, and update the link.

Areas where I found nothing:
- **Signature fix (shadow.rs:224, :875, :880):** `face_signature` now folds each retained, touching part's `first_index`/`index_count` straight into the hash, with no allocation, so R1-F2 is addressed. Static and skinned casters both use it. `cargo test -p oxel-render --lib radius_expansion` passes (1 test).
- **Renderer comment (renderer.rs:1557):** it now matches the behaviour (R1-F3).
- **Asset load (model.rs:126, library.rs:1700):** `build_model` delegates to `build_model_with_displacement` and its public signature is unchanged. Both return paths give back the level-0 flag. `build_base` runs only when that flag is true. `base_level_is_the_undisplaced_shape` and `bad_map_sets_name_the_file_and_field` both pass (1 test each). The second covers `displace: 0`.
- **Hostile pins:** `cargo test -p oxel-demo --test hostile_positions` passes (1 test, 4.16 s). The test is deterministic: seeded runner, fixed script, exact positions.
- **Formatting:** `cargo fmt --all --check` is clean.
- **AC2 and AC4:** nothing changed since review 1. The look.rs comment and the docs/look.md caption still agree, and the Handoff now cites the WP-0024 19:35 entry and the `d8d0151` squash (R1-F4).
- **Rules:** README.md and Cargo.lock are untouched. No new hash maps, clock reads or float transcendentals. Nothing mentions agents or AI.
- **Try it:** the commands are unchanged from review 1, which checked them, and the new test name in them is current.

`git status` shows the tree exactly as the builder left it.

VERDICT: PASS

## Try it

```sh
cargo test -p oxel-render --test shadows expanded_radius_redraws_retained_ranges_like_a_fresh_renderer
cargo test -p oxel-demo --test hostile_positions
make build
target/release/oxel look --adapter software --displaced --out target/wp80-displaced
```

The radius expansion must redraw faces and match a fresh renderer. Hostile positions must match the recorded baseline at ticks 100, 180, 400 and 600. The floor sheet shows the comparison chamber exception described in docs/look.md.

## Handoff

Round 6 verification update (20:35): the single post-review verifier completed successfully and set status to review. Its log confirms renderer tests, displacement, lint, formatting and workspace clippy pass after the receiver and signature-allocation fixes. The workspace `make test` pass described below predates those review fixes; the merge gate then ran the full `make test` on the final tree and it passed (merged 2026-11-13 22:00).

Review continuation: R1-F1 now uses an offset far blocker at (2, 0, 8) and a separate non-casting wall at z=10. With both face signatures temporarily reverted to `c.signature` and the redraw assertion removed, `cargo test -p oxel-render --test shadows expanded_radius -- --nocapture` fails at the image comparison (exit 101). Restoring retained-range signatures and the redraw assertion passes (1 test). Thus the image assertion independently detects the missing new shadow. No golden or sheet inputs changed. Also addressed R1-F2 by hashing retained parts directly without allocating ranges, and R1-F3 by correcting the radius cache comment.

Continuation evidence: `radius_expansion_changes_retained_face_signature` passed (1 test), as did the software-rendered `expanded_radius_redraws_retained_ranges_like_a_fresh_renderer` (1 test). Captured hostile positions from the unchanged simulation before asset-load changes at ticks 100, 180, 400 and 600; added exact assertions in `games/demo/tests/hostile_positions.rs`. The final assertion test passed (1 test). `make build` passed. Regenerated all four software contact sheets in `target/wp80-displaced`; each SHA-256 matches its committed PNG. Inspected the regenerated floor sheet. `git diff --check` passed.

Floor resolution: document the existing comparison-chamber exception (3 cm floor displacement); preserve demo tiles and sheet geometry. No golden images or dumps have been edited.

The scope extension is resolved. An internal model builder returns the existing level-zero displacement flag alongside its levels; asset loading calls `build_base` only when that flag is true. The public builder remains compatible. Focused tests cover displaced and flat base shapes and material displacement zero, retaining navigation geometry.

Historical comparison: exact exported `d8d0151` and `531afd3` sources, instrumented only to print the existing per-tick counter, both report **86,850,311** total shadow triangles, **29,960** maximum visible and **175,148** maximum shadow triangles. The tour script is unchanged between them; both use its seed, the software adapter, and one persistent renderer for ticks 0 through 720 inclusive. All **721 per-tick counts match exactly**: there is no first differing tick. Tick 0 is 109,750 in both; tick 720 is 120,829 in both. The count hash (SHA-256 of the tick,count lines) is 5f23a841340f26c385301232d1555fc5afe7402870cb89e582679dab11226ec6 for both trees. Exported sources, shared target and raw logs were deleted after preserving the results, as requested in approval A4. Parent command returned 0; merge command returned 101 solely because of the auxiliary hostile-pin failure described below; both displacement tests passed.

Consequently the claimed 132,836 merge delta is not reproducible: 86,983,147 minus either historical measurement is 132,836, whereas merge minus parent is zero. No master commit causes that delta between these exact trees, and there is no divergent submission to classify or lost draw demonstrated by this comparison. The older figure comes from WP-0024's 2026-11-12 19:35 PAUSED progress entry, explicitly recording an uncommitted state; its Handoff also records a 64-range trial reverted to 32. The squash `d8d0151` was committed on 2026-11-13 at 06:30:49 -0700. The discrepancy therefore lies within WP-0024's transient history before that squash, rather than changes merged from master. The precise transient source state is unavailable, so the range trial alone cannot be named as its cause. This resolves steps 3–4 and AC4's assumed divergence with the exact-tree measurements.

The auxiliary hostile-pin test on `531afd3` failed at tick 100 (old first hostile x/z 2080.6060266635045/29.719137177619523 versus pinned 2072.2143039019156/23.027604231665105). That tree predates the intentional base-navigation fix `bd8bd5d`, which already changed hostile goldens. It is therefore not the unchanged baseline for this optimization. Re-ran the pins against unchanged current HEAD asset sources (`e6b2229`, before this optimization): all four ticks pass. The optimized asset sources also pass. No goldens or dumps were changed in this WP. Radius-expansion software regression passed again. Full WPO verification follows.

Final verification (2026-11-13): WPO verify passed the renderer tests, displacement tour, lint, formatting and workspace clippy, and set the package to review. Because its summary omitted `make test`, ran that command explicitly afterward: workspace all-target tests and doc tests passed with exit 0, including all ten demo headless checks, hostile position pins, nine shadow integration tests, terrain, crawl and preview goldens. No sheets, goldens or dumps changed. The only other observed workspace test process belonged to WP-0062 in a different checkout; this checkout used a single verifier followed by one workspace test run.
