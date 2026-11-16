---
id: WP-0089
title: Hold near ground to the rotation target when turning at standing height
milestone: M3
lane: world
status: done
depends_on: [WP-0071, WP-0091]
builder: code-hard
reviewer: review
owns: [SPEC.md, docs/street-turn.md, docs/street-turn/**, docs/terrain.md, games/demo/tests/terrain.rs, games/demo/tests/support/**, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
Guard the sharp landed standing-height Haven street turn at its measured
values plus about 10% headroom, under the approved scoped SPEC 8.6
exception (11:35 decision below). Keep zero crawl between re-anchors and
all valley, ridge and near-ground targets unchanged.

## Context
- Split from WP-0071 (distant terrain shimmer) on 2026-11-14, decided with Sol. Read WP-0071's merged code, Context (both decisions), Handoff and its round-4 diagnosis and evidence first.
- **The turn:** the Haven street, camera at standing height, a 120-frame turn, with WP-0071's original camera, settings and metric. With WP-0071's contract correction it measured 3.172% crawl / 1.220% shimmer; WP-0071's experimental containing-triangle lookup (not landed: +1.9 ms RTX, +14.6 ms lavapipe; see WP-0091) only reached 3.115% / 1.136%. Build on the landed contract correction, never on the experimental lookup.
- **What the diagnosis found:** all 107,608 shimmering pixels are terrain under 1 km, at re-anchors. Lookup misses (220), patch crossings (222), changed geometric normals (223) and changed albedos (194) don't explain it; turning SSAO off still fails (2.84% / 0.80%); sun shadows contribute nothing. 75,447 shimmering pixels have no primary-key match among the metric's four samples: after a re-anchor the canvas pixel resolves to a different primary texel. That points at primary-texel selection for near ground seen at a grazing angle from standing height (visibility and minification: which texel a canvas pixel's centre lands on, the dominant projection, the whole mip level), separately from composite-centre and SSAO errors (88,221 pixels with a composite-centre error above 1 mm). The missing keys support this line of investigation; they don't prove the cause.
- Investigate those two separately with short, reversible probes; pick the mitigation the evidence supports. SPEC 8.6's targets stay; no colour history (8.8); rendering never feeds back.
- If the evidence shows the target can't be met without a change to SPEC 7.6, 7.11 or 8.6, report the measurements and the smallest change that would meet it, and stop.

**Re-evaluation note (2026-11-15).** Round 1 reproduced the aggregate
street baseline and rejected three concrete fixes: the slant-clamp grid,
the triangle-normal footprint and the missing composite normal component.
The saved raw logs agree with `docs/street-turn.md`. These results do not
establish that changing the approved re-anchor threshold is necessary.
The exact-key correlations in Context were measured with the rejected
lookup; they have not been reproduced on the landed renderer. The first
completed step below records aggregate reproduction only.

Put a diagnostic spike on the landed renderer before another mitigation
sweep. Keep theta = phi = 3 degrees, the 2-degree lattice, and the original
Haven camera, look, speed, frames and metric. Adapt only the exact-key
readback technique from `games/demo/tests/support/REPORT.md` and
`street-diagnosis-from-df276b46ab.patch` beside it; do not apply the patch
or restore its lookup. Preserve global integer texel coordinates,
projection/sign and whole mip exactly, rather than using half-rounded
positions as keys. Check that diagnostic captures preserve geometry and
reproduce the unchanged full-look counts.

For the actual shimmering pixels at re-anchors, distinguish a changed
projection/sign or mip from a different texel at the same projection and
mip. Report whether the exact key exists among the metric's four previous
samples or elsewhere in the previous image, together with distance and
footprint information. Compare shaded attributes for matching keys, and
keep the SSAO/composite residual separate. A missing key alone does not
prove which selection rule is wrong. Use the dominant measured class to
choose a short, reversible probe that isolates it; holding a projection
or mip for diagnosis is not an acceptance configuration. Do not repeat
the unchanged clamp, normal-offset or triangle-normal grids.

The theta grid is useful evidence about re-anchor frequency, not a cause
diagnosis: theta 3 has 115,544 shimmer pixels over 12 re-anchors, while
theta 16 has 19,062 over two, with different considered counts. The
remaining shimmer per re-anchor is similar. SPEC 8.3 and the settled M1
gate still require the approved defaults; this revision approves no
threshold, sampling-contract or target change. If attribution supports a
specific spec-changing mitigation, report the smallest proposed rule
change and stop for that decision. A retained theta change would also
need display-resolution motion evidence, beyond the existing canonical
stills. Every acceptance criterion remains unchanged. Complete functional
and visual validation before requesting the reserved timing window.

**Prototype decision (2026-11-15 11:25, decided with Sol).** A narrower, sequential prototype is approved.
- **Order:** WP-0091 owns canonical terrain-texel attributes and the renderer edits first. This WP waits until WP-0091 is reviewed and merged, and builds on its result. Neither WP duplicates the lookup, and they don't edit the renderer at the same time.
- **Coverage, only if needed:** first measure the street turn with canonical attributes alone. Only if it still fails, prototype spatial footprint coverage behind a reversible switch. Use one declared approach with a bounded parameter grid.
- **Unchanged:** theta = phi = 3 degrees, the 2-degree lattice, the original Haven camera, path, look and metric, no history, and every acceptance criterion.
- **Cost:** the combined canonical-attribute and coverage change must fit within +1 ms on both adapters, measured against the baseline from before either WP. Each WP does not get its own +1 ms. Screen cost early, then confirm with quiet alternating measurements in a coordinator-reserved window. Do not count on WP-0061 savings.
- **Keeping the SPEC change:** keep SPEC 7.6/7.11 text changes only when the rule passes all of these:
  - the full-look street targets and zero between-anchor crawl;
  - the valley and ridge targets and the pinned near-ground guards;
  - exact texel identity, eye-only morphing, patch and level consistency, containment handling and coherent composite centres.
  Also inspect stills and motion for retained detail; blanket blurring is not acceptable. Dumps must stay unchanged, every changed golden must be named, format, lint, tests and build must pass, and the change must be reviewed.
- **Stop:** if WP-0091 finds no viable representation, or the bounded coverage experiment fails on quality or timing, restore the experimental defaults and report. No further sweep or contract expansion. Then propose a narrowly scoped SPEC 8.6 exception for the grazing street view, pinned to the best sharp result, with all other targets kept.

**Stop rule applied (2026-11-15 11:35, coordinator, under the 11:25 decision made with Sol).** WP-0091 reported that it found no viable constant-cost representation:
- Its float grid cost 45.75 / 3.11 ms (software / RTX) and its packed grid 50.22 / 3.09 ms, against a loaded baseline of 44.60 / 1.65 ms.
- Canonical attributes alone left the street at 3.1248% crawl / 1.2435% shimmer.
- WP-0091 leaves no canonical renderer base.

So this WP does **not** prototype footprint coverage, and changes no renderer or shader code. Instead, it records a narrowly scoped SPEC 8.6 exception for the grazing street view, in the same form SPEC 8.6 already uses for the translation and orbit paths (held to their measured values):
- **Scope:** only the standing-height turn in place on a settlement street over generated terrain: the Haven street, with the original camera, path, look, speed, 120 frames and metric.
- **Where it goes:** a row or sentence in 8.6. It keeps the zero between-anchor crawl target, and states the measured landed values (3.172% / 1.220%) as a regression guard with modest slack. Use the same headroom rule as the ridge guard (about 10%), and say so.
- **Unchanged:** every other 8.6 target, the valley and ridge results, and the pinned near-ground guards.
- **The text names the cause and the open direction in one or two sentences:**
  - primary-texel selection for near ground at grazing angles;
  - WP-0091's rejected representations and their costs;
  - the unbuilt sparse, branch-aware dynamic field.
  Keep the sharpness-first reasoning: the averaged endpoint (1.5348% / 0.3724%) visibly removed detail.
- **Guard test:** make the street report a regression-guarded test, or extend the existing terrain-walk guard to cover the street at the new bound, so it fails on any regression. Keep it as cheap as the existing guards allow. A long run can stay `#[ignore]`d behind `make terrain-street` if the valley and ridge guards are run that way.
- **Clean-up:** remove the uncommitted diagnostic support files (`games/demo/tests/support/street_exact.rs`, `street-exact-readback.*`) unless they are needed as archived evidence. If they are, archive them the way WP-0071 did, as a patch against a pinned export, with no live-tree hooks.
- **Docs:** update `docs/street-turn.md` and `docs/terrain.md` to match.
- **Timing:** no quiet timing window is needed, because nothing in the renderer changes.

## Deliverables
- A narrowly scoped SPEC 8.6 exception for the grazing street turn, held to its measured value as a regression guard, with the cause and the open direction named; a guard test; docs updated.

## Steps
- [x] Reproduce the merged renderer's full-look and SSAO-off street baseline reports.
- [x] Capture exact primary keys and shaded attributes on the landed renderer with the original 3-degree configuration; verify unchanged geometry and full-look counts.
- [x] Classify re-anchor failures by projection/sign, whole mip and texel selection, separately from matching-key attribute and composite/SSAO errors; isolate the dominant class with a reversible probe.
- [x] Write the SPEC 8.6 street exception (see Context, 11:35) and update docs/street-turn.md and docs/terrain.md.
- [x] Add or extend the street-turn regression guard at the new bound; confirm the landed renderer passes it and that valley, ridge and near-ground guards are unchanged.
- [x] Remove or archive the diagnostic support files; run format, lint, workspace tests and build; run WPO verification.

## Acceptance criteria
1. SPEC 8.6 states the grazing street exception: only the standing-height Haven street turn (original camera, path, look, speed, 120 frames, metric), held to its measured landed value plus the stated slack. Zero crawl between re-anchors is still required. Every other 8.6 target is unchanged.
2. The street guard passes on the landed renderer and fails on a regression past its bound. The valley and ridge results and the pinned near-ground ratios (valley 116,045 / 71,938,626, ridge 15,748 / 10,691,078) are unchanged.
3. No renderer, shader or simulation code changes. Dumps and goldens are unchanged, `make lint` and `make test` pass, and no diagnostic hooks stay in the live tree.

## Verify
```
make lint
make test
```

## Out of scope
- Colour history or temporal filtering; foliage and water shimmer.

## Progress log
- 2026-11-15 10:09 [runner] round 1 started for builder code-hard
- 2026-11-15 10:10 [builder gpt-sol-high] Read WP-0071 decisions and historical round-4 diagnosis. Landed baseline is building; next isolate grazing-footprint clamp from SSAO with reversible probes. No production or spec edits.
- 2026-11-15 10:11 [builder gpt-sol-high] Merged street baseline reproduces 3.1719 percent crawl and 1.2197 percent shimmer with zero between-anchor crawl. Running paired full-look and SSAO-off slant clamp grid 0.1, 0.05, 0.02, 0.01, 0.001; restore production afterward.
- 2026-11-15 10:17 [builder gpt-sol-high] Baseline and SSAO-off reproduce prior correction-only results exactly. Clamp 0.05 improves full shimmer only to 1.1888 percent; 0.02 full look is identical. Sweep process exited 143 before 0.02 SSAO-off completed; restored source and resumed lower grid points as a shorter paired batch. Composite-normal-offset and true-plane footprint probes prepared.
- 2026-11-15 10:19 [builder gpt-sol-high] Slant grid completed through 0.001: 0.05, 0.02 full look, 0.01 and 0.001 give identical full counts 297465/112617; completed SSAO-off points give 272653/81440, denominator 9472812. Clamp is not dominant. Production restored; now measure only the discarded composite normal component.
- 2026-11-15 10:21 [builder gpt-sol-high] Composite normal-offset probe worsens shimmer to 1.3304 percent; SSAO-off counts remain exactly baseline. True triangle-normal footprint changes only 17 shimmer pixels: 1.2196 percent full, 0.8905 percent SSAO-off. Neither supports a fix. Production restored; measuring one broad re-anchor threshold grid as a diagnostic alternative before selecting any spec decision.
- 2026-11-15 10:25 [builder gpt-sol-high] Blocked for spec decision: approve a bounded theta=16 degree prototype against unchanged valley/ridge, visual and timing gates before changing SPEC 8.3 and the settled M1 gate? It is the smallest tested passing street threshold at 0.4781/0.1844 percent; 12 degrees still fails at 0.2899 shimmer. Clamp, actual-plane footprint and composite normal-offset probes fail. Production restored, six inspected captures and exact evidence in docs/street-turn.md. No full acceptance or verify claimed.
- 2026-11-15 10:25 [runner] builder session ran on gpt-sol-high
- 2026-11-15 10:25 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 10:25 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 10:30 [runner] evaluator session ran on gpt-sol-xhigh after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 10:30 [runner] re-evaluation decided revise
- 2026-11-15 10:30 [runner] round 2 started for builder code-hard
- 2026-11-15 10:33 [builder gpt-sol-high] Adapted byte-exact key transport only to landed triangle-plane renderer; added geometry and full-look reproduction assertions plus disjoint four-sample selection classes. Running diagnostic before choosing any mitigation.
- 2026-11-15 10:35 [builder gpt-sol-high] Exact landed-renderer diagnosis passed: full 300471/115544 of 9472812, SSAO-off 275660/84368, 12 reanchors and zero between-anchor crawl. Same projection+mip different texel dominates at 75381 shimmer pixels; 97240 shimmer pixels are capped at mip9. Probing only the premature terrain mip cap while retaining camera and thresholds.
- 2026-11-15 10:44 [builder gpt-sol-high] Completed expanded primary-grid cap sweep 9 through 13 with paired full look and SSAO-off. Best cap11 still fails at 2.9440/1.0396 percent; SSAO-off 2.5010/0.5682. Baseline geometry and counts stayed pinned. Next isolate material mip filtering from snapping with the original grid held.
- 2026-11-15 10:50 [builder gpt-sol-high] Filtering-only cap10-13 sweep completed; cap13 still 286920/99001 full and 261981/68810 without SSAO of 9472812. No mitigation retained. Separating grazing SSAO plane-intersection fallback next; original exact-key spike and source-restoration checks remain passing.
- 2026-11-15 10:59 [builder gpt-sol-high] Completed spatial material filter grid +1 through +4 with fixed snap grid. Four extra mips still fail full 175701/59538 and SSAO-off 147158/31179 of 9472812; no contract change retained. Grazing SSAO ray threshold grid slightly worsens counts. Last bounded residual probe uses actual triangle normal only in the attachment, baseline and strongest filtering, preserving BRDF normal and footprint.
- 2026-11-15 11:01 [builder gpt-sol-high] Actual triangle-plane attachment reduces original full shimmer to 0.9428 percent, and strongest +4 filtering to 0.3762 percent with crawl 1.5938. This separates a real composite-plane residual from primary minification. No passing configuration yet; extend only the combined material filtering grid to its fully averaged endpoint to determine whether a sampling-contract proposal can meet the target.
- 2026-11-15 11:11 [builder gpt-sol-high] Blocked for owner contract decision: authorize a bounded canonical global-texel attribute and footprint-coverage prototype replacing SPEC 7.11 derivative extrapolation and SPEC 7.6 centre-only selection? Recommend keeping theta=phi=3, original look and all targets. Landed exact diagnosis and fully averaged endpoint are complete; no tested correction passes and no necessity proof or passing new rule is claimed. Production restored, diagnostic archive and full Handoff written; acceptance and verify remain outstanding.
- 2026-11-15 11:12 [runner] builder session ran on gpt-sol-high
- 2026-11-15 11:12 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-15 11:12 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-15 11:16 [evaluator gpt-sol-xhigh] Re-evaluation supports the contract block: landed exact-key attribution and raw probe reports agree; fully averaged endpoint still fails at 1.5348/0.3724 percent. SPEC 7.6/7.11 explicitly prescribe the rules the proposed prototype replaces. Production restored; acceptance remains incomplete. Recommend a bounded prototype, separating canonical attributes from coverage and coordinating with WP-0091. Owner question: approve one bounded SPEC 7.6/7.11 street-turn prototype of canonical terrain-texel attributes and spatial footprint coverage, keeping 3-degree thresholds, no history and all acceptance gates unchanged?
- 2026-11-15 11:17 [runner] evaluator session ran on gpt-sol-xhigh after fallbacks (agy-opus-5.5-high: session_error ())
- 2026-11-15 11:17 [runner] re-evaluation decided needs-user Approve one bounded SPEC 7.6/7.11 street-turn prototype of canonical terrain-texel attributes and spatial footprint coverage, coordinated with WP-0091, keeping 3-degree thresholds, no history and all acceptance gates unchanged?
- 2026-11-15 11:17 [runner] re-evaluation needs a user decision: Approve one bounded SPEC 7.6/7.11 street-turn prototype of canonical terrain-texel attributes and spatial footprint coverage, coordinated with WP-0091, keeping 3-degree thresholds, no history and all acceptance gates unchanged?

- 2026-11-15 11:25 [orchestrator] prototype decision recorded in Context (decided with Sol); now depends on WP-0091; status todo

- 2026-11-15 11:35 [orchestrator] WP-0091 found no viable representation; stop rule applied; WP rescoped to a SPEC 8.6 street exception with a regression guard (Context, Steps, criteria)
- 2026-11-15 12:46 [runner] round 1 started for builder code-hard
- 2026-11-15 12:48 [builder gpt-sol-high] Added scoped street exception and full-look regression bounds; archived exact diagnostics as a self-contained patch against 21aa1d0; next run landed guards.
- 2026-11-15 12:49 [builder gpt-sol-high] Street regression guard passes on landed renderer: 3.1719 percent crawl and 1.2197 shimmer, zero between-anchor crawl. Full terrain walk and release build running.
- 2026-11-15 12:52 [builder gpt-sol-high] Full terrain path counts reproduce landed valley 0.927/0.148, ridge 0.899/0.183 and street 3.172/1.220 percent; near guards unchanged and all zero between-anchor crawl. Release build passes; workspace tests still running.
- 2026-11-15 13:11 [builder gpt-sol-high] Workspace make test terminated with exit 143 during final preview target after completed suites passed; finishing preview and doc tests separately, no test assertion failures observed.
- 2026-11-15 13:15 [builder gpt-sol-high] Diagnostic archive validated; format, Clippy, release build and terrain guards pass. Full make test exited 143 at final preview target; preceding suites passed and preview, example and workspace docs completed separately with all passing. Final evidence and handoff written.
- 2026-11-15 13:16 [runner] builder session ran on gpt-sol-high
- 2026-11-15 13:16 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-15 13:16 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-15 13:19 [runner] reviewer session ran on claude-opus-high
- 2026-11-15 13:19 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-15 10:30)
Revised [WP-0089](/home/grunclepug/code/.worktrees/oxel/t3-c8734926-7f72e4b593f1aac9/docs/plan/wp/WP-0089-street-turn-primary-texel.md:26) to require exact primary-texel diagnostics on the landed renderer first. Existing probes do not establish that changing the approved threshold is necessary.

All acceptance criteria remain unchanged. `git diff --check` passes; rendering and workspace tests were not rerun.

DECISION: revise

### After round 2 (gpt-sol-xhigh, 2026-11-15)

The builder's stop is supported. Unlike round 1, round 2 completed the
requested landed-renderer attribution before proposing another contract.
The saved baseline report reproduces 300471 crawl / 115544 shimmer of
9472812 considered, twelve re-anchors and zero between-anchor crawl.
The exact-key readback preserves integer identity and checks unchanged
geometry and restored full-look colour. Its disjoint shimmer classes are
40106 exact-four matches, 75381 other texels at the same projection/sign
and mip, zero mip-only mismatches and 57 other projections. Matching-key
attribute changes remain a separate measured failure; missing keys do not
prove that a particular coverage rule will fix selection.

Checked the local raw cap, filtering and triangle-plane reports against
`docs/street-turn.md`, and the saved builder session and run artifacts in
`.orchestration/runs/WP-0089`. The fully averaged endpoint independently
reproduces 145392 / 35279 (1.5348% / 0.3724%): shimmer still fails criterion
1, including 30818 shimmer pixels with SSAO off. Its exact-key test passed
in 61.09 s. Inspected the original and +4-filtered frame-60 shots: the
filter visibly removes surface detail. These results reject the tested
filtering family; they establish neither an impossibility proof nor a
passing replacement sampling rule.

SPEC 7.11 explicitly carries attributes to the centre "along the triangle's
plane by the screen derivatives". SPEC 7.6 requires point sampling at a
whole mip and snapping to its selected texel centre. Resolving canonical
terrain attributes and integrating spatial footprint coverage changes
those rules. The project instruction is explicit: "Changing what the spec
says needs my approval; implementation details it leaves open don't."
The earlier re-evaluation also expressly withheld sampling-contract
approval and required stopping for a supported proposed rule change.
Further implementation of this proposal therefore needs an owner decision;
another unchanged sweep or a higher model tier does not remove that gate.

Recommend one bounded, reversible prototype, separating canonical-attribute
consistency from footprint coverage so their contributions can be measured.
Keep theta = phi = 3 degrees, the 2-degree lattice, original camera, look,
path, metric, no history and every acceptance criterion. WP-0091 already
owns the constant-cost canonical-attribute investigation: coordinate that
shared work rather than independently restarting its rejected lookup here.
This recommendation authorizes no production or SPEC change, and promises
no passing result. If approved, report the smallest measured passing rule
before retaining it, then complete visual, regression and workspace checks
before requesting quiet timing.

Renderer, terrain/composite shaders and terrain fixture have no diff from
`21aa1d0`; the archived source hashes match and the diagnostic patch passes
`git apply --check`. No renderer inputs changed in this evaluation, so no
rendering, workspace tests, build, timing or WPO verification was repeated.
Acceptance remains incomplete. Status is blocked for the contract decision.

DECISION: needs-user Approve one bounded SPEC 7.6/7.11 street-turn prototype of canonical terrain-texel attributes and spatial footprint coverage, coordinated with WP-0091, keeping 3-degree thresholds, no history and all acceptance gates unchanged?
### After round 2 (gpt-sol-xhigh, 2026-11-15 11:17)
Marked [WP-0089 blocked](/home/grunclepug/code/.worktrees/oxel/t3-c8734926-7f72e4b593f1aac9/docs/plan/wp/WP-0089-street-turn-primary-texel.md:128). Saved evidence supports the stop: no tested correction passes, and the proposed prototype changes explicit spec rules requiring owner approval.

All acceptance criteria remain unchanged. Diff checks pass; rendering and tests were not rerun.

DECISION: needs-user Approve one bounded SPEC 7.6/7.11 street-turn prototype of canonical terrain-texel attributes and spatial footprint coverage, coordinated with WP-0091, keeping 3-degree thresholds, no history and all acceptance gates unchanged?

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-15 13:19)
No ledger findings were open, so there are no rulings.

FINDING R1-F1 NON-BLOCKING SPEC.md:910
  Basis: Readers can't find the rule the new text points to. SPEC 8.6 says the street bound follows "the same rule as the ridge guard", but no ridge guard with about 10% headroom exists any more. The ridge is now held to 1.6% / 0.25% plus the exact near-band ratio 15,748 / 10,691,078, with no slack (`games/demo/tests/terrain.rs:422`, `docs/stability.md:432-435`). The 10% guard over 1.507% / 0.933% was retired in WP-0071; its review notes this at `docs/plan/wp/WP-0071-distant-terrain-shimmer.md:1620`. SPEC contains no other mention of a ridge guard. The WP Context asked for this wording ("Use the same headroom rule as the ridge guard (about 10%), and say so"), so it isn't blocking.
  Problem: The sentence cites a rule that is no longer stated anywhere in SPEC or enforced in code.
  Fix: Write "about 10% headroom (the rule WP-0071's former ridge guard used)", or state the 10% rule directly.

FINDING R1-F2 NON-BLOCKING SPEC.md:913
  Basis: The project requires checking every claim in changed docs against the evidence. Nobody captured or looked at the fully averaged endpoint (+13, 1.5348% / 0.3724%). The Round 2 handoff says "Actual-plane and fully averaged probes are numeric diagnosis, not visually accepted candidates". The only images inspected were the +4 material-bias captures (`docs/street-turn/filter-bias-4-*.png`).
  Problem: SPEC 8.6, `docs/street-turn.md:1206-1207` and `docs/terrain.md:28` say the averaged endpoint "visibly removed detail". That is inferred from the +4 shots, not observed at the endpoint. The WP Context dictated this phrasing.
  Fix: Say that +4 filtering visibly removed detail and that the fully averaged endpoint, which averages more, still misses the target.

ORCHESTRATOR: `docs/stability.md:9-10` ("The independent standing-height street still misses its targets") and `docs/stability.md:439` ("The standing-height street remains an independent report for WP-0089") are now stale. The street is held to the scoped SPEC 8.6 guard instead. The file is outside this WP's owns, so updating it needs a follow-up or an added owns entry.

Checked with nothing found:
- **Try it, both commands:** they exist and pass. I ran `cargo test --release --locked -p oxel-demo --test terrain street_ -- --ignored --nocapture --test-threads 1`. It printed `SSAO_true street: 3.1719/1.2197; no-rebase 0` and `SSAO_false street: 2.9100/0.8906; no-rebase 0`, with 2 passed in 18.55 s. This matches the stated expectations. `make terrain-street` runs the same `street_full_probe` test (`Makefile:78-79`).
- **Criterion 1:** the SPEC diff only adds the street row and the scoped paragraph, and no other 8.6 target changed. The bounds are 10% over the landed values: 3.172 × 1.1 ≈ 3.489 → 3.49, and 1.220 × 1.1 = 1.342. The paragraph keeps zero crawl between re-anchors and pins the camera, path, 120 frames, 0.4 degrees per frame, theta = phi = 3 degrees and the 2-degree lattice. The WP-0091 costs it quotes (45.75 / 3.11, 50.22 / 3.09 and 44.60 / 1.65 ms) match `docs/plan/wp/WP-0091-constant-cost-terrain-texel-attributes.md:213-215`.
- **Criterion 2:**
  - Both guards fail past the bound: the `assert!` in `street_probe` (`terrain.rs:630-638`) and the street entry in `walk_report`'s failures (`terrain.rs:424, 492`).
  - The walk's street goes through the same `turn_crawl_with_ssao(..., 120, 0.4, true)` path as the standalone test.
  - The valley/ridge limits and the near ratios 116045 / 71938626 and 15748 / 10691078 are unchanged.
  - Zero between-anchor crawl is now asserted for all three paths.
- **Criterion 3:**
  - `git diff --stat fd9f8e5 -- crates games/demo/src` is empty, so no renderer, shader or simulation code changed.
  - No goldens or dumps were touched; the new PNGs are documentation captures.
  - `street_exact` appears only in `docs/street-turn.md`, so no diagnostic hooks remain in the live tree.
  - The archived `docs/street-turn/landed-exact-readback.patch` passes `git apply --check` on a `git archive` export of 21aa1d0.
  - `git diff --check` is clean.
- **README and Makefile:** each has a one-line description update for `terrain-street`, which this WP changed. Both are within the rule.
- **Determinism:** only test thresholds and docs changed, so there is nothing new here.

VERDICT: PASS

## Try it

```sh
make terrain-street
cargo test --release -p oxel-demo --test terrain street_ssao_probe -- --ignored --nocapture
```

The first guards the original full-look turn at 3.49% crawl / 1.342%
shimmer; expect 3.1719% / 1.2197%. The second is a diagnostic SSAO
knockout, reporting 2.9100% / 0.8906%. Both require zero between-anchor
crawl. `make terrain-walk` also guards the street and the unchanged
valley/ridge targets and near-ground ratios. Archived diagnostics and images are described in
[the investigation](../../street-turn.md).

## Handoff

### Scoped exception implementation (2026-11-15)

Applied the approved 11:35 stop decision, superseding the historical
blocked dispositions below. SPEC 8.6 scopes the exception to the original
standing-height Haven street fixture, 120 frames at 0.4 degrees/frame,
full look, metric and 3-degree defaults. The 3.49% crawl / 1.342% shimmer
bounds give about 10% headroom over the landed result. Both the standalone
street test and full walk now enforce these bounds and zero between-anchor
crawl. Valley/ridge limits and pinned near-band ratios are untouched.

The standalone diagnostic module and readback files are removed from the
live support directory. Their self-contained replacement is
`docs/street-turn/landed-exact-readback.patch`, including the module as a
new-file diff against `21aa1d02b5b4f51abd1733c1b81bbad21db71085`.
Checked application in a disposable export and exact module reproduction.
No live hooks, renderer/shader/simulation changes, version bump or golden
updates. Dumps and goldens retain their existing code and files. No quiet
timing window is required. `make terrain-street` passes (10.13 s) at
3.1719% / 1.2197%, zero between-anchor crawl. `make terrain-walk` passes
(208.94 s): valley 0.927% / 0.148%, ridge 0.899% / 0.183%, street
3.172% / 1.220%, all zero between-anchor crawl. Near counts reproduce
100246 / 71938626 and 15748 / 10691078 against the unchanged ceilings
116045 / 71938626 and 15748 / 10691078. Loaded timing output is incidental,
not performance evidence. `make build` passes; initial WPO verification
passes formatting and Clippy. Explicit `make test` exited 143 with
`make: *** [Makefile:46: test] Terminated` during the last preview target;
no assertion failed. Every preceding target passed, including headless,
terrain, renderer and all three crawl guards. The test inventory confirms
only preview and the body_proto example remained. Completed these with
`cargo test -p oxel-tool --test preview` (3 passed, 167.45 s) and
`cargo test --workspace --example body_proto` (3 passed), followed by
`cargo test --workspace --doc` (passed). All test targets therefore passed
across the interrupted run and its scoped completion; an uninterrupted
`make test` pass is not claimed. Goldens and pinned dumps passed unchanged.

### Round 2: landed exact-key diagnosis and sampling-contract boundary

Production source is restored byte for byte to `21aa1d0`: renderer,
terrain/composite shaders and terrain fixture have no diff. No experimental
lookup, default, SPEC, version, golden or simulation change is retained.
The diagnostic module, checked readback patch and original-source hashes
are archived in `games/demo/tests/support/street_exact.rs` and
`street-exact-readback.{patch,json}`. The patch adapts only the byte-exact
readback technique; it adds no historical lookup. Apply it only in a
disposable export as described in [the investigation](../../street-turn.md).

The original 3-degree configuration reproduces exactly 300471 crawl /
115544 shimmer / 9472812 considered; SSAO-off 275660 / 84368. Twelve
re-anchors, zero between-anchor crawl, all actual shimmer under-1-km
terrain. Every readback pass asserts unchanged geometry; restoring the
ordinary pipeline asserts unchanged full-look colour. The corrected
exact-key test passes in 55.41 s. Keys add integer patch origins to the
already selected local integer texel, preserving projection, sign and mip.
An initial origin-before-floor diagnostic differed by 28 four-key matches;
only the corrected key report is used for attribution.

Disjoint full-look shimmer classes: 40106 exact keys among the metric
four; 75381 different texels at the same projection/sign and mip; zero
mip-only mismatches; 57 without that projection/sign. 44571 lack their
exact key anywhere in the previous terrain image. Of matching keys,
20633 positions, 13526 geometric normals, 10752 albedos, 13631 mapped
normals, 13451 direct and 10313 indirect values differ at the recorded
tolerances. 97240 shimmer pixels use mip 9 and 94602 lie beyond 100 m.
Original full composite reconstruction error exceeds 1 mm on 96132
shimmer pixels; 83983 also shimmer with SSAO off. Correlations are not
additive or proof of a particular replacement selection rule.

Evidence-supported reversible probes, all at the original camera and
3-degree defaults, are recorded with exact counts and recipes:

* Extend the primary grid cap from 9 through 13. Best cap 11 still fails
  at 2.9440% crawl / 1.0396% shimmer; SSAO-off 2.5010% / 0.5682%.
* Extend only material sampling while keeping the original snap grid.
  Cap 13 still fails at 3.0289% / 1.0451%; SSAO-off 2.7656% / 0.7264%.
* Lower the SSAO grazing ray/plane threshold through 0.000001. It slightly
  worsens counts; no change retained.
* Add 1 through 4 material mip levels with the original snap grid.
  Four levels still fail full look at 1.8548% / 0.6285%; SSAO-off
  1.5535% / 0.3291%, and visibly erase foreground detail.
* Use the actual triangle normal only in the normal/offset attachment,
  preserving BRDF and footprint normals. Original full shimmer improves
  to 0.9428%; with four extra material levels, 1.5938% / 0.3762% still
  fails. This differs from round 1's footprint-normal and offset probes.
* Extend that combined diagnostic to +5, +6, +7, +8 and +13 levels. The
  fully averaged endpoint saturates at 145392 crawl / 35279 shimmer
  (1.5348% / 0.3724%), still failing. No material-only filtering fix in
  this tested family is supported.

An additional endpoint exact-key test passes in 61.09 s, reproducing the
independently measured full counts and preserving geometry. SSAO-off is
141574 / 30818. Shimmer classes are 10820 exact-four, 24420 same-projection
and mip but another texel, zero mip-only, 39 other projection; 15186
keys are absent anywhere previously. Among exact-key matches, 10596
positions, 8471 geometric normals and 8432 direct-light values differ.
Composite error >1 mm drops to 1228 pixels, while 30486 still shimmer
without SSAO. Material detail and the original composite-plane error do
not account for the remaining failures. Canonical attributes and coverage
are separate unresolved requirements; a missing key does not identify
which new coverage rule would solve them.

Blocked for this concrete contract decision: authorize a bounded prototype
that resolves terrain attributes at a canonical global texel centre and
filters its surface-footprint coverage, replacing SPEC 7.11's raster-triangle
derivative extrapolation and SPEC 7.6's single primary centre sampling?
Recommend investigating this spatial contract at theta=phi=3 degrees,
keeping all targets, the original look, no history and no render feedback.
The current contract explicitly requires the derivative reconstruction;
implementing that proposed replacement needs owner approval. No smallest
passing sampling rule has been established, and this proposal is not a
claim that the target is impossible within every untested implementation.
The measured theta-16 option remains frequency evidence only, without
display-resolution motion validation or authorization.

Inspected original, expanded-cap-10, filtering-cap-13 and material-bias-4
frame-60 captures; retained matching frame-0 captures in `docs/street-turn`.
The material-bias-4 shot is visibly unsuitable. Actual-plane and fully
averaged probes are numeric diagnosis, not visually accepted candidates.
No new golden or accepted after-image is claimed. Original near-ground
shots from round 1 remain the baseline.

Scoped release Clippy passed on the active diagnostics. All completed
probe reports passed execution assertions, not street acceptance. Final
production restoration and `git diff --check` pass. No workspace tests,
build, valley/ridge acceptance, dumps, timing window or WPO verification
is claimed; those remain necessary after an approved correction. No
timing reservation was requested for rejected probes. The initial cap-9
capture copy failed because the test wrote relative to the demo crate;
sources were restored, copying corrected, and caps 10-13 resumed. Generated
demo-local capture files were removed. No running probe remains.

### Round 1: diagnosis and spec decision

Baseline reproduced on landed `21aa1d02b5b4f51abd1733c1b81bbad21db71085`.
Read WP-0071 decisions, landed attachment code, historical round-4
correlations and final handoff. Historical lookup correlations were read,
not rerendered or substituted for current-renderer evidence.

[docs/street-turn.md](../../street-turn.md) records exact counts, recipes,
limits and inspected captures. The 0.1/0.05/0.02/0.01/0.001 slant grid
saturates at 0.05, still 3.1402% / 1.1888%. Removing SSAO still fails.
Carrying the discarded normal component in the composite increases full
shimmer to 1.3304%; SSAO-off counts are exactly baseline. Using the actual
triangle normal only for the footprint removes just 17 shimmer pixels.
Neither supports retaining a sampling or attachment change.

A separate threshold grid (3, 5, 8, 12, 16, 24 degrees; full original look,
camera and metric) finds 16 the smallest tested passing street threshold:
0.4781% / 0.1844%, two re-anchors, zero between-anchor crawl. At 12 degrees,
0.2899% shimmer still fails. This is evidence for a bounded prototype, not
a proof that every possible solution at 3 degrees fails. Reducing the
frequency of rerasterization helps; these probes do not establish the
precise primary-key failure mechanism on the landed renderer.

Blocked for the required spec decision: approve a bounded 16-degree
threshold prototype, changing SPEC 8.3 and the settled M1 gate only if
unchanged valley/ridge, visual and performance criteria pass? Recommend
reviewing the display distortion before approving a new default. No
SPEC 8.6 relaxation, history or feedback is proposed.

All production shader/test bytes are restored; git diff confirms no
production diff. No SPEC, golden, version, commit or push change. Six
small captures retain baseline, normal-offset diagnostic and theta-16
at frames 0/60; all were inspected. The theta-16 captures retain detail
but shift framing at frame 60 because the anchor differs; they do not
validate display warp during motion.

Failures: initial slant sweep terminated with exit 143 during 0.02 SSAO
off; remaining lower points completed in a shorter batch. The centre
probe finished both tests, then hit a same-file capture copy error; its
finally restored production and the measurements were not repeated.
The copy was corrected before the separate plane probe.

Acceptance 1 still fails for production. No new valley/ridge result,
dump check, quiet timing, full workspace lint/test/build or WPO verify
is claimed. Those remain necessary after a candidate is approved and
implemented; no performance window was requested for a rejected probe.
Local logs and exploratory scripts remain in target/wp89-probes and
.orchestration/tasks/wp89_*.py; durable measurements and recipes are in
the investigation, independent of those temporary files.
