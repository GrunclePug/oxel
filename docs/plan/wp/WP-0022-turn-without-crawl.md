---
id: WP-0022
title: Hold rotation crawl to the target on detailed materials
milestone: M3
lane: look
status: done
depends_on: [WP-0038]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/performance.md, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
Turning the camera at moderate speed over detailed scanned materials stays within SPEC 8.6's rotation targets (crawl and shimmer), as it did with flat palette textures, without smearing pixels.

## Context
- WP-0020's `docs/look.md` measured, on the prototype chamber: yaw-slow crawl 0.60% / shimmer 0.26% (meets), yaw-medium crawl 4.39% / shimmer 1.95% against 1.6% / 0.75% (misses). There is no crawl on frames without a re-anchor; all of it comes on re-anchor frames, where continuous-tone texels rarely repeat an exact colour after the canvas jumps. WP-0021 (read its Handoff) made this the only path and recorded the numbers on the demo's scenes in `docs/stability.md`.
- The levers WP-0020 named: a larger re-anchor theta while turning, a coarser mip while turning, or a metric tolerance (comparing colours within a small perceptual distance instead of exact). Also consider: re-anchoring so the new canvas samples the same texel centres (texel snapping makes the shaded value per texel deterministic; if the same texel is visible before and after, why does its colour differ? find out first: lighting evaluated per pixel instead of per texel somewhere, SSAO or fog evaluated in screen space, or mip selection flipping at the anchor). A fix in the cause beats a tolerance. A metric change is a SPEC 8.4 change: allowed, but only if it measures what a viewer sees, and the doc must show both the old and new metric's numbers.
- WP-0026 (sun, sky, cascaded shadows; read its Handoff) measured the sunlit yard's noon turn at 0.596% rotation shimmer, against SPEC 8.6's 0.16% and above the hall's 0.52% regression guard (`crates/oxel-tool/tests/crawl.rs`). Its review deferred the target to this WP.
- **Orchestrator ruling after review 1 (2026-11-10, with the owner's go-ahead).** Keep the two cause fixes and their SPEC rewrites (7.6 step 1, mip from the eye and the surface; 7.6 step 6 and the `canvas_normal` row; 7.8, per-texel SSAO): approved. Pinning the translation and orbit tests to their measured values with slack is also approved. **Rejected: rounding the mip level up (`LOD_ROUND = 1`).** It visibly softens the approved look: `tour-720` and `tour-640` lose the stones' crisp edges and the ceiling and floor go soft, and the wide view drops from 21,045 to 13,016 colours. The look bar is sharp, high-quality pixel art, and WP-0023 (parallax) builds on that detail. Sharpness comes first, and some rotation shimmer outdoors is accepted for it:
  - Measure the mip bias before rounding to nearest at 0, +0.25 and +0.5 of a level. For each, measure rotation crawl and shimmer on the hall, the gallery and the yard, and count the wide view's colours. Write a side-by-side sheet of `tour-640`, `tour-720` and a yard shot at each bias to `docs/stability/mip-bias.png`, with a table in `docs/stability.md`.
  - Choose the smallest bias at which the hall and the gallery still meet SPEC 8.6's rotation targets (1.6% / 0.16%) and the yard's rotation shimmer is at most 0.25%. If even +0.5 can't do that, use 0 and record the numbers.
  - SPEC 8.6: add a row for sunlit outdoor scenes turning in place, with the yard's measured value plus slack as its regression guard (at most 0.25% shimmer), and say why in the note. The crawl test holds the yard to that row.
- No temporal effects (CLAUDE.md conventions). The anchored canvas stays (SPEC 8, decision 15.9); theta and phi are tunable.
- Look at frame strips across a re-anchor before and after (the crawl tool can write frames); describe what visibly changes.

## Deliverables
- The cause of re-anchor crawl on detailed materials, found and written up in `docs/stability.md`; a fix; the crawl table for all SPEC 8.5 paths before and after.

## Steps
- [x] Measure and find the cause on re-anchor frames (per-stage: albedo, lighting, AO, fog).
- [x] Fix; re-measure every path; update SPEC 8 if a parameter or the metric changed.

## Acceptance criteria
1. Every SPEC 8.6 rotation path meets its crawl and shimmer targets on the crawl hall and in the demo's gallery at SPEC 8.5's turn speeds. WP-0026's sunlit yard meets the new outdoor row (shimmer at most 0.25%). Numbers are in `docs/stability.md` beside the WP-0021 numbers. The mip bias is the one the orchestrator's ruling picks (Context), and the wide view's colour count before and after is in the Handoff.
2. Translation and orbit paths are no worse than before (numbers in the doc).
3. The doc names the cause found, with a frame pair that shows it.
4. `make lint` and `make test` pass; goldens that change are looked at and described.

## Verify
```
cargo test -p oxel-render
make crawl
```

## Out of scope
- Parallax and displacement (WP-0023, WP-0024); new camera paths.

## Progress log
- 2026-11-10 11:09 [runner] round 1 started for builder code-hard
- 2026-11-10 11:20 [builder claude-opus-medium] Causes found (canvas-derivative mips and pixel-space SSAO), fixes in progress. Edits backed up in .orchestration/tasks/backup to build old binaries; must be restored with swap.py new
- 2026-11-10 11:22 [builder claude-opus-medium] Step 1 done: causes are canvas-derivative mip selection and pixel-space SSAO. Fixes restored by hand in world.wgsl, composite.wgsl and renderer.rs (swap.py new was denied); tree builds. Old binaries in target/wp22. Next: before-and-after measurements, goldens, tests, docs
- 2026-11-10 11:22 [runner] builder session ran on claude-opus-medium
- 2026-11-10 11:22 [runner] builder session handed off (your context reached 180,661 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 11:22 [runner] round 1 started for builder code-hard
- 2026-11-10 11:59 [builder claude-opus-medium] Step 2 done: mip from eye and surface rounded up, world-fixed SSAO per texel; hall, yard and gallery meet the rotation targets; goldens re-rendered; docs, SPEC and tests updated. Next: verify
- 2026-11-10 12:04 [runner] builder session ran on claude-opus-medium
- 2026-11-10 12:04 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 12:08 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 12:08 [runner] verified and review passed; done
- 2026-11-10 12:42 [runner] round 1 started for builder code-hard
- 2026-11-10 13:07 [builder claude-opus-medium] Ruling applied: mip bias swept at 0, 0.25, 0.5 on hall, gallery, yard; 0.25 chosen (gallery misses at 0); SPEC 8.6 outdoor row added; crawl test holds yard to 0.25; goldens re-blessed; docs and sheet written. Next: verify
- 2026-11-10 13:13 [runner] builder session ran on claude-opus-medium
- 2026-11-10 13:13 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 13:15 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 13:15 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 12:08)
No ledger findings were open; this is the first review.

I checked the following against the code or by running it:
- **Try it commands:** all of them exist. The `make crawl-tour` and `make run` targets are in the Makefile, and `oxel sky` takes `--scene`, `--variants` and `--maps`. I ran `oxel sky --crawl --variants anchored-3` for the yard and for the gallery, `oxel crawl --report target/crawl-tour/anchored --frames 231-349`, and `oxel crawl --variants anchored-3 --paths yaw-medium --maps 100 --out target/maps`.
- **Numbers:** they reproduce exactly. The yard measures 0.817 / 0.137 and the gallery 0.903 / 0.071 (per turn 0.322 / 0.026 and 2.078 / 0.164). The tour's turn measures 4.3658 / 0.4451 with 24 re-anchors. The hall's crawl.txt has rotation 1.1361 / 0.0581, translation 9.5875 / 1.1231 and orbit 7.2168 / 0.5202. Rerunning `oxel look --crawl` gives the docs/look.md table to the digit (both turns, scanned: 0.944 / 0.053) and 13,016 colours in the wide view.
- **Frame pair:** the new `target/maps/anchored-3-yaw-medium-0100.map.png` matches `docs/stability/reanchor-map-after.png`. Next to `-before.png`, the magenta bands along the creases and the arcs across the floor are gone, as the doc says.
- **Lint:** `make lint` passes.
- **Shaders:**
  - Only world.wgsl writes `canvas_normal`.
  - `to_canvas` is the exact inverse of `ray()`.
  - The octahedral normal is rounded to halves before the axes are built, so the world and composite passes agree.
  - No implicit-derivative texture sample is left.
  - T and B are metres per mip-0 texel, the same units as the snapping, so `view_footprint` measures in the right units.
  - The viewmodel's focal length, `proj.focal * k`, equals `focal_length(viewmodel_vfov)`.
- **SPEC 8.6 ratios:** all the percent-of-raw and percent-of-surface figures check out (7.0%, 1.3%, 0.9%, 0.95%, 10.7%, 7.3%, 8.8%, 1.5x, 4%, 3.3x).
- **Nothing found:** no determinism problem (the change is render-only and doesn't feed back into the simulation). `range_table` and `frame_range` behave correctly. AC2's guard against the start-of-WP numbers is sound. AC3 and AC4 are met.

FINDING R1-F1 NON-BLOCKING crates/oxel-tool/tests/crawl.rs:205
  Basis: this test holds the yard to 0.16% shimmer when it measures 0.137%, about 14% headroom. The gallery's `yaw-medium` alone is 0.164%. I measured this on local Mesa 26.2.6 / LLVM 23. CI installs Ubuntu's `mesa-vulkan-drivers`, and the project treats CI's renders as the reference. The other bounds in this file leave about 20% for driver differences.
  Problem: on CI's older lavapipe the yard's turn could cross 0.16% and fail the build even though nothing regressed.
  Fix: check the margin on a CI run before merging. If it is tight there, record CI's number and note the headroom in docs/stability.md.

FINDING R1-F2 NON-BLOCKING docs/stability.md:296 (the "Against SPEC 8.6" rotation bullets)
  Basis: AC1 says "Every SPEC 8.6 rotation path", but the yard and the gallery were only turned at `yaw-slow` and `yaw-medium`. `yaw-fast`, `pitch`, `yaw-pitched` and `roll` were never run there. In the hall, slow and medium together give 0.030% shimmer against 0.058% for all rotation paths. The yard at the same ratio would come to roughly 0.26%, above 0.16%. That is an estimate, not a measurement. SPEC 8.6's new note scopes the claim honestly, but the doc's "**Met.**" bullets don't.
  Problem: the doc reads as if the yard and gallery meet the rotation targets on every rotation path, and that wasn't measured.
  Fix: in those bullets, say the yard and gallery were measured on the two turns only, as SPEC 8.6's note does.

FINDING R1-F3 NON-BLOCKING docs/look.md:87
  Basis: changed docs must match the code. Rerunning `oxel look` now gives 9,003 to 13,994 colours per scanned room view (door 9,003, wall 11,556, first 12,730, wide 13,016, third 13,994).
  Problem: "13,000 to 16,000 colours in a room view" is out of date now that the mips are coarser. The new paragraph lower down in the same file gives 13,016, so the file contradicts itself.
  Fix: update the range, or note there that it predates WP-0022.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:365
  Basis: the texel centre is rebuilt as `dir * dist + offset`, where `dir` is the canvas ray. Viewmodel pixels are drawn through the k-scaled projection, so their `rel_pos` doesn't lie along `dir`. Before this change the fog used the exact `length(p)`.
  Problem: the fog distance for viewmodel pixels is slightly off. At viewmodel range the visible effect is negligible, but the rebuilt centre is wrong for those pixels.
  Fix: for viewmodel pixels use `dist` (or `dist` plus the offset length), or say in a comment that the rebuild assumes the canvas projection.

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:226 and world.wgsl:407
  Basis: the SSAO cost per pixel went up (16 projected taps, each with three texture loads and an octahedral decode, where there were two loads), and `view_footprint` now runs on every world fragment. docs/performance.md is in this WP's owns but has no new frame times.
  Problem: the GPU cost of the new SSAO and mip selection is unmeasured.
  Fix: record `oxel look --times` or `oxel sky --times` before and after in docs/performance.md.

ORCHESTRATOR: SPEC 7.6 step 1 (mip selection), 7.6 step 6 and the `canvas_normal` row, and 7.8 (the SSAO algorithm) were rewritten. The 8.6 note now says the tests hold translation and orbit to their measured values instead of the SPEC ceilings. CLAUDE.md says "Changing what the spec says needs my approval", and the WP only invited SPEC 8 changes. Get the user's approval before merging. The coarser mips are also a visible change to the approved look: the wide view drops about 38% of its colours, and the gallery's ceiling shows large texels at grazing angles.

ORCHESTRATOR: AC1's "on the demo's tour" was read as SPEC 8.5's turn speeds run in the tour's scene, the gallery, with static lights. The tour's own turn measures 0.445% shimmer (0.8°/tick with flicker on). If the user meant the tour itself, or every rotation path on the yard and the gallery, that needs a follow-up WP or a rewording of AC1.

VERDICT: PASS
### Review 2, round 1 (claude-opus-high for review, 2026-11-10 13:15)
**No blocking findings.** I found three small text problems, none of which blocks the merge.

**What I checked:**
- **Hall numbers:** `target/crawl/crawl.txt` matches the doc and SPEC 8.6. Rotation is 1.2273 / 0.0705, translation 10.2022 / 1.1398, orbit 7.6276 / 0.5464, and surface 9.9556 / 0.6556 (rotation), 10.2779 / 1.2208 (translation), 9.8763 / 0.6989 (orbit).
- **Yard and gallery:** I re-ran both and they match the doc exactly.
  - Yard: 0.945 / 0.174 over both turns (0.348 / 0.074 slow, 2.173 / 0.382 medium).
  - Gallery: 1.079 / 0.105 (0.371 / 0.040 slow, 2.510 / 0.237 medium).
  - Neither crawls on a frame without a re-anchor, and the yard redraws no cascade.
- **Binary:** `target/release/oxel` (built 12:57:51) is newer than the last edits to `world.wgsl` (12:51) and `composite.wgsl` (12:56), so these numbers come from the code under review.
- **Bias choice:** at bias 0 the gallery's shimmer is 0.200%, above 0.16%. So +0.25 is the smallest bias the ruling's rule allows, and the code uses it (`world.wgsl:407`, used at `:466`). `LOD_ROUND` is gone.
- **Derived figures:** SPEC 8.6's ratios all check out: 1.227/16.17 = 7.6% of raw, 0.071/4.44 = 1.6%, 0.071/0.656 = 10.8% of surface, 1.14/0.75 = 1.5x, 0.546/0.5 = 9% over. The SPEC note's "about a tenth" of the colours also holds (14,519 to 13,016 is 10.4%).
- **Colour range:** the new range in `docs/look.md:87` ("11,000 to 17,400") matches the measured room views, 10,971 to 17,435.
- **Mip-bias sheet:** `docs/stability/mip-bias.png` exists. Its rows are labelled +0, +0.25 and +0.5, and its columns are tour-640, tour-720 and the yard, as the ruling asked.
- **Tests:** the bounds in `crawl.rs` match SPEC 8.6: hall 1.6 / 0.16, gallery 0.16, yard 0.25. The translation and orbit ceilings, 1.35 and 0.63, leave 18% and 15% above the measured values. The new test's search string matches what `sky.rs:307` prints.
- **Viewmodel focal length:** `renderer.rs:1644` sets it from the k-scaled projection. Only the main and viewmodel frame buffers feed `world.wgsl`, and both set `sun_params.y`.
- **Lint:** `make lint` passes.
- **Try it:** every command exists (`make crawl`, `make crawl-tour`, `oxel sky --scene/--variants`, `oxel crawl --maps`, `make run`).

**Not checked:** I did not run `make test` myself. For AC4 I'm relying on the builder's `make golden` run and the runner's Verify run.

**No problems found in:** determinism (the change is render-only and nothing feeds back into the simulation), the Try it section, AC2 and AC3, `README.md`, and `Cargo.lock` (neither changed).

No finding from review 1 is still open.

FINDING R2-F1 NON-BLOCKING crates/oxel-render/src/renderer.rs:3497
  Basis: the comment at the pinned hash contradicts itself and the code. It says the mip is "rounded up", then "(a quarter-level bias, rounded to nearest)". `world.wgsl:466` rounds to nearest after adding 0.25.
  Problem: someone reading why the hash was re-pinned is told the rejected round-up is still in use.
  Fix: delete ", rounded up".

FINDING R2-F2 NON-BLOCKING docs/plan/wp/WP-0022-turn-without-crawl.md:178
  Basis: the Handoff says the earlier round's notes "still hold". But this line still lists the SPEC change as "7.6 step 1 (mip from the eye and the surface, rounded up)". SPEC.md now says `log2(rho) + 0.25` rounded to nearest.
  Problem: someone reading the Handoff to approve the SPEC changes is told about the round-up the orchestrator rejected.
  Fix: change it to "+0.25 bias, rounded to nearest", or mark it as replaced by this round.

FINDING R2-F3 NON-BLOCKING docs/look.md:200
  Basis: the new "After WP-0022" paragraph and its table were inserted between the "Levers" bullets and the sentence that comments on them, "The third changes SPEC 8.4 and needs the user's decision."
  Problem: that sentence now follows a paragraph that says none of the three levers was needed, so "the third" no longer clearly refers to anything.
  Fix: move the sentence back directly under the Levers bullets, above "**After WP-0022.**".

ORCHESTRATOR: AC1's "every SPEC 8.6 rotation path" was checked the way SPEC 8.6 counts it: all of a scene's rotation paths summed together ("Rotation paths overall"). Taken one at a time, some paths go over the targets: the gallery's `yaw-medium` measures 2.510% / 0.237%, the yard's 2.173% / 0.382%, and the hall's `yaw-fast` 7.574% / 0.408%. That fits how SPEC has always counted rotation and how the rewritten AC1 reads. If you want each path held to the targets on its own, AC1 needs rewording.

VERDICT: PASS

## Try it
```
make crawl                    # hall: target/crawl/crawl.txt, anchored-3 rotation about 1.23 / 0.071
target/release/oxel sky --adapter software --crawl --variants anchored-3 --out target/sky-crawl
target/release/oxel sky --adapter software --scene gallery --crawl --variants anchored-3 --out target/gallery-crawl
make crawl-tour               # tour: anchored about 22.6 / 4.43 (was 34.9 / 15.3)
target/release/oxel crawl --variants anchored-3 --paths yaw-medium --maps 100 --out target/maps
make run                      # turn the camera in the gallery and the yard
```
Look for: in each sky report's "both turns" line, the gallery about 1.08 / 0.105 (under 1.6 / 0.16) and the yard about 0.95 / 0.174 (under SPEC 8.6's new outdoor row, 0.25% shimmer). Open docs/stability/mip-bias.png: rows are bias 0, +0.25 (chosen) and +0.5; the +0.25 row keeps the stone wall's crisp edges in the middle column, which +0.5 softens. In target/maps/anchored-3-yaw-medium-0100.map.png, the magenta bands along the floor-wall creases and the arcs across the floor are gone (compare docs/stability/reanchor-map-before.png). In the game, a turn's re-anchor pops less, and the walls stay sharp.

## Handoff
Round after review 1, following the orchestrator's ruling. `make golden` (the full test suite, crawl tests included) passes on lavapipe; lint is left to `wpo verify`.

What changed in this round:
- **Mip bias.** `LOD_ROUND = 1` is gone. world.wgsl now uses `MIP_BIAS = 0.25`, and the level is `floor(log2(rho) + MIP_BIAS + 0.5)`. The sweep, with rotation crawl / shimmer and wide-view colours:

  | Bias | Hall, all rotation paths | Gallery, both turns | Yard, both turns | Wide-view colours |
  |---|---|---|---|---|
  | 0 | 1.315 / 0.100 | 1.290 / 0.200 | 1.107 / 0.247 | 17,106 |
  | **+0.25** | 1.227 / 0.071 | 1.079 / 0.105 | 0.945 / 0.174 | 14,519 |
  | +0.5 | 1.136 / 0.058 | 0.903 / 0.071 | 0.817 / 0.137 | 13,016 |

  At 0 the gallery misses 0.16%, so +0.25 is the smallest bias that holds (ruling's rule).
  - The +0.5 row comes from the previous round's build. Its images were re-rendered for the sheet.
  - The sheet is `docs/stability/mip-bias.png`. The table and what visibly changes are in docs/stability.md under "Choosing the mip bias".
- **Wide-view colours.** 21,045 at the start of the WP, 14,519 now (13,016 with the rejected round-up).
- **SPEC.**
  - 7.6 step 1 now gives the +0.25 bias, rounded to nearest.
  - 8.6 has a new row for sunlit outdoor scenes turning in place: at most 1.6% crawl and 0.25% shimmer, measured value yard 0.945 / 0.174. The note under the table says why: sharpness comes first.
  - The 8.6 Measured column was updated.
- **Tests.**
  - `crawl.rs` holds the yard to the outdoor row (0.25%) and the gallery to 0.16%.
  - The hall's rotation targets are unchanged.
  - The comments have the new measured values.
  - world.wgsl's hash was re-pinned.
- **AC2, translation and orbit at +0.25.** Translation 10.20 / 1.14 (start of WP 12.32 / 2.50, surface 10.28 / 1.22). Orbit 7.63 / 0.546 (start of WP 9.27 / 1.65, surface 9.88 / 0.699). The test's 1% pinned guard and its 1.35 / 0.63 ceilings hold.
- **Tour.** Anchored 22.57 / 4.43, was 34.86 / 15.30 at the start of the WP. Over its turn (frames 231-349): 5.65 / 0.593.
- **Look chamber.** Both turns, scanned: 1.076 / 0.077 (docs/look.md).
- **Goldens.** The tour, viewmodel, body and preview goldens were re-blessed at +0.25. Checked by eye against the +0.5 versions (sheet): the stone wall at tour-720 has its crisp edges back. Surfaces seen nearly edge-on (the ceiling's far end, far paving) take the coarser level a little sooner than at 0. Lighting is unchanged.
- **Review findings.**
  - R1-F1 (CI headroom): the gallery and the yard now each have about 35% headroom against their bounds.
  - R1-F2: docs/stability.md now says the yard and the gallery were measured on the two turns only.
  - R1-F3: the colour range in docs/look.md now gives the post-WP-0022 range.
  - R1-F4: comment added at the texel-centre rebuild in composite.wgsl.
  - R1-F5 (frame times): not measured; docs/performance.md is unchanged.

The earlier round's notes follow and still hold, except where the numbers above replace them.

Cause (docs/stability.md, "Re-anchoring without shimmer"): two stages changed on every re-anchor beyond plain resampling. (1) The mip level came from screen derivatives, which depend on the anchored projection, so every re-anchor moved every mip boundary. (2) SSAO worked per canvas pixel. Lighting added nothing. Frame pair: docs/stability/reanchor-map-before.png and -after.png (hall, yaw-medium frame 100).

Fix: world.wgsl computes the mip from the eye and the surface (`view_footprint`), (round 1 rounded it up with `LOD_ROUND = 1`; replaced by `MIP_BIAS = 0.25`, above). canvas_normal now carries the octahedral normal and the texel-centre offset; composite.wgsl's SSAO uses 16 world-fixed taps per texel, met against a plane rebuilt per tap. Theta, phi and the metric are unchanged, so SPEC 8.4 needs no old-against-new metric table.

Numbers (crawl / shimmer, before then after): hall rotation 1.67 / 0.434, then 1.136 / 0.058; yard 1.493 / 0.596, then 0.817 / 0.137; gallery 1.789 / 0.669, then 0.903 / 0.071. Translation 12.32 / 2.50, then 9.59 / 1.12; orbit 9.27 / 1.65, then 7.22 / 0.520 (AC2). Before numbers come from a build of the unchanged tree on the same machine.

How AC1's "tour" was read: the tour is mixed motion, and its one turn runs at 0.8 degrees a tick (twice yaw-medium) with flickering flames and a carried lantern, which SPEC 8.4 keeps out of the metric. So the SPEC 8.5 rotation speeds were run in the tour's own scene, the gallery with scanned materials and its lamps static (`oxel sky --scene gallery --crawl`, made to work indoors), and the tour itself is reported in full and over its turn (frames 231-349: 8.79 / 3.17, then 4.37 / 0.445; the doc breaks that down). If the reviewer reads AC1 as the tour's own turn meeting 0.16%, it does not, and can't at that speed with flicker in view.

Tests (crates/oxel-tool/tests/crawl.rs): hall rotation held to SPEC's 1.6 / 0.16 (were 2.0 / 0.52); a new test holds the yard and the gallery to the same (both fail on the start-of-WP renderer, 0.596% and 0.669%); translation and orbit pinned to the start-of-WP numbers with 1% slack, and their shimmer ceilings cut to 1.35 and 0.63. New tool options: `oxel sky --maps`, `--variants`, indoor scenes; `oxel crawl --report ... --frames a-b`.

SPEC changes (SPEC.md is in owns, but these are design changes the user may want to see): 7.6 step 1 (mip from the eye and the surface, rounded up), 7.6 step 6 and the canvas_normal row (texel offset instead of fog distance), 7.8 (SSAO with world-fixed taps per texel), 8.6's Measured column and the note under it.

Goldens: re-rendered tour, viewmodel, body and preview goldens. Light and occlusion look the same; the change is texture detail one mip coarser in places (distant walls and grazing surfaces show larger texels). world.wgsl's pinned hash was re-pinned with a note. docs/look sheets were not regenerated (`make look` rewrites them); docs/look.md has the new turn numbers, and colours in the wide view drop from 21,045 to 13,016.

Still missed, not this WP's target: SPEC 8.6's absolute shimmer ceilings for translation (1.12% against 0.75%) and orbit (0.520% against 0.5%), down from 3.3x each.
